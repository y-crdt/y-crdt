use crate::block::{Block, BlockRange, BlockRef, ClientID, ItemPtr, ID};
use crate::slice::ItemSlice;
use crate::types::TypePtr;
use crate::update::BlockSet;
use crate::utils::client_hasher::ClientHasher;
use crate::*;
use std::cell::UnsafeCell;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::ops::{Index, Range, RangeInclusive};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::vec::Vec;

/// Largest number of blocks in one chunk.
#[cfg(not(test))]
const CHUNK_MAX: usize = 1024;
/// Small in unit tests so every test exercises many chunks.
#[cfg(test)]
const CHUNK_MAX: usize = 8;

/// A list of blocks inserted by a single client, stored as a list of chunks.
///
/// The blocks are split into consecutive chunks, kept in order. Invariants:
/// - I1: no chunk is empty.
/// - I2: every chunk has at most `CHUNK_MAX` blocks.
/// - I3: `starts[c]` is the number of blocks before chunk `c`, and `len` is the total.
/// - I4: any two adjacent chunks hold more than `CHUNK_MAX / 2` blocks together.
/// - I6: `firsts[c]` is the `clock_start()` of the first block of chunk `c`.
///
/// A plain `Vec` made every split and every squash an O(n) memmove, so many splits in one
/// transaction were quadratic. Here a block is inserted into or removed from one small chunk.
///
/// Costs: insert and remove are O(`CHUNK_MAX` + number of chunks) whatever the position.
/// `get` is O(1) for sequential access through the hint, else O(log chunks).
/// `find_index` is O(log n). I4 bounds the number of chunks by `4 * len / CHUNK_MAX + 1`.
#[derive(Default)]
pub(crate) struct ClientBlockList {
    /// Consecutive pieces of the list, in order.
    chunks: Vec<Vec<UnsafeCell<Block>>>,
    /// `starts[c]` is the number of blocks in `chunks[..c]`.
    starts: Vec<usize>,
    /// `firsts[c]` is the `clock_start()` of `chunks[c][0]`.
    firsts: Vec<u32>,
    /// Total number of blocks.
    len: usize,
    /// Chunk index of the last lookup; only a hint, any value is safe.
    hint: AtomicUsize,
}

struct SquashBlockRange {
    range: Range<usize>,
    gc_block: bool,
}

unsafe impl Send for ClientBlockList {}
unsafe impl Sync for ClientBlockList {}

impl ClientBlockList {
    #[cfg(test)]
    fn check_invariants(&self) {
        assert_eq!(self.starts.len(), self.chunks.len());
        assert_eq!(self.firsts.len(), self.chunks.len());
        let mut total = 0;
        for (c, chunk) in self.chunks.iter().enumerate() {
            assert!(!chunk.is_empty(), "empty chunk {}", c);
            assert!(chunk.len() <= CHUNK_MAX, "chunk {} too long", c);
            assert_eq!(self.starts[c], total, "bad start of chunk {}", c);
            assert_eq!(
                self.firsts[c],
                unsafe { &*chunk[0].get() }.clock_start(),
                "bad first clock of chunk {}",
                c
            );
            total += chunk.len();
            if c + 1 < self.chunks.len() {
                assert!(
                    chunk.len() + self.chunks[c + 1].len() > CHUNK_MAX / 2,
                    "chunks {} and {} too small",
                    c,
                    c + 1
                );
            }
        }
        assert_eq!(self.len, total);
    }

    /// Returns `(chunk, offset)` of the block at `index`, or `None` if out of range.
    #[inline]
    fn locate(&self, index: usize) -> Option<(usize, usize)> {
        let h = self.hint.load(Ordering::Relaxed);
        for c in [h, h.wrapping_add(1), h.wrapping_sub(1)].iter().copied() {
            if c >= self.chunks.len() {
                continue;
            }
            let o = index.wrapping_sub(self.starts[c]);
            if o < self.chunks[c].len() {
                if c != h {
                    self.hint.store(c, Ordering::Relaxed);
                }
                return Some((c, o));
            }
        }
        if index >= self.len {
            return None;
        }
        let c = self.starts.partition_point(|&s| s <= index) - 1;
        if c != h {
            self.hint.store(c, Ordering::Relaxed);
        }
        Some((c, index - self.starts[c]))
    }

    #[inline]
    fn cell(&self, index: usize) -> Option<&UnsafeCell<Block>> {
        let (c, o) = self.locate(index)?;
        Some(&self.chunks[c][o])
    }

    /// The position before `(c, o)`, or `None` at the start of the list.
    #[inline]
    fn prev_pos(&self, c: usize, o: usize) -> Option<(usize, usize)> {
        if o > 0 {
            Some((c, o - 1))
        } else if c > 0 {
            Some((c - 1, self.chunks[c - 1].len() - 1))
        } else {
            None
        }
    }

    /// Removes and drops the blocks in `range`.
    fn remove_range(&mut self, range: Range<usize>) {
        assert!(range.end <= self.len, "range out of bounds");
        if range.start >= range.end {
            return;
        }
        let (c1, o1) = self.locate(range.start).unwrap();
        let (c2, o2) = self.locate(range.end - 1).unwrap();
        if c1 == c2 {
            self.chunks[c1].drain(o1..=o2);
            if self.chunks[c1].is_empty() {
                self.chunks.remove(c1);
                self.starts.remove(c1);
                self.firsts.remove(c1);
            }
        } else {
            self.chunks[c2].drain(..=o2);
            self.chunks[c1].drain(o1..);
            // chunks strictly between, plus the ends if they are now empty
            let mut from = c1 + 1;
            let mut to = c2;
            if self.chunks[c2].is_empty() {
                to = c2 + 1;
            }
            if self.chunks[c1].is_empty() {
                from = c1;
            }
            self.chunks.drain(from..to);
            self.starts.drain(from..to);
            self.firsts.drain(from..to);
        }
        self.len -= range.end - range.start;

        // only the chunks at c1 and c1 + 1 can have a new first element
        for k in c1..(c1 + 2).min(self.chunks.len()) {
            self.firsts[k] = unsafe { &*self.chunks[k][0].get() }.clock_start();
        }

        // restore I4 around the removal point
        let lo = c1.saturating_sub(1);
        let mut i = lo;
        while i + 1 < self.chunks.len() && i <= c1 + 2 {
            if self.chunks[i].len() + self.chunks[i + 1].len() <= CHUNK_MAX / 2 {
                let right = self.chunks.remove(i + 1);
                self.starts.remove(i + 1);
                self.firsts.remove(i + 1);
                self.chunks[i].extend(right);
            } else {
                i += 1;
            }
        }
        let mut total = if lo < self.chunks.len() {
            self.starts[lo]
        } else {
            0
        };
        if lo == 0 {
            total = 0;
        }
        for c in lo..self.chunks.len() {
            self.starts[c] = total;
            total += self.chunks[c].len();
        }
        #[cfg(test)]
        if self.chunks.len() <= 128 {
            self.check_invariants();
        }
    }

    #[inline]
    pub fn last(&self) -> Option<BlockRef<'_>> {
        let cell = self.chunks.last()?.last()?;
        Some(BlockRef::new(cell))
    }

    #[inline]
    pub fn clock(&self) -> u32 {
        match self.last() {
            None => 0,
            Some(block) => block.as_ref().next_clock(),
        }
    }

    #[inline]
    pub(crate) fn get(&self, index: usize) -> Option<BlockRef<'_>> {
        self.cell(index).map(BlockRef::new)
    }

    /// Given a block's identifier clock value, return the index of the block that contains it,
    /// found by binary search, or `None` if no block does.
    pub(crate) fn find_index(&self, clock: u32) -> Option<usize> {
        let last = self.chunks.last()?.last()?;
        let (start, end) = unsafe { &*last.get() }.clock_range();
        let h = self.hint.load(Ordering::Relaxed);
        if start == clock {
            // a common case is to just append a block at the end, so check first if we can do that
            let lc = self.chunks.len() - 1;
            if h != lc {
                self.hint.store(lc, Ordering::Relaxed);
            }
            return Some(self.len - 1);
        }
        if clock > end {
            return None; // clock lands past the last block, so no block owns it.
        }
        let n = self.chunks.len();
        let c = if clock >= self.firsts[n - 1] {
            n - 1
        } else if h + 1 < n && self.firsts[h] <= clock && clock < self.firsts[h + 1] {
            h
        } else {
            let c = self.firsts.partition_point(|&f| f <= clock);
            if c == 0 {
                return None;
            }
            c - 1
        };
        let chunk = &self.chunks[c];
        let (mut lo, mut hi) = (0usize, chunk.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            let (start, end) = unsafe { &*chunk[mid].get() }.clock_range();
            if clock < start {
                hi = mid;
            } else if clock > end {
                lo = mid + 1;
            } else {
                if c != h {
                    self.hint.store(c, Ordering::Relaxed);
                }
                return Some(self.starts[c] + mid);
            }
        }
        None
    }

    /// Attempts to find a Block which contains given clock sequence number within current block
    /// list. Clocks are considered to work in left-side inclusive way, meaning that block with
    /// an ID (<client-id>, 0) and length 2, with contain all elements with clock values
    /// corresponding to {0,1} but not 2.
    fn get_block(&self, clock: u32) -> Option<BlockRef<'_>> {
        let idx = self.find_index(clock)?;
        self.get(idx)
    }

    pub(crate) fn insert(&mut self, index: usize, cell: Block) {
        assert!(index <= self.len, "insertion index out of bounds");
        if index == self.len {
            self.push(cell);
            return;
        }
        let (mut c, mut o) = self.locate(index).unwrap();
        if self.chunks[c].len() == CHUNK_MAX {
            let tail: Vec<_> = self.chunks[c].drain(CHUNK_MAX / 2..).collect();
            self.chunks.insert(c + 1, tail);
            self.starts.insert(c + 1, self.starts[c] + CHUNK_MAX / 2);
            let tail_first = unsafe { &*self.chunks[c + 1][0].get() }.clock_start();
            self.firsts.insert(c + 1, tail_first);
            if o > CHUNK_MAX / 2 {
                c += 1;
                o -= CHUNK_MAX / 2;
            }
        }
        let clock = cell.clock_start();
        self.chunks[c].insert(o, UnsafeCell::new(cell));
        if o == 0 {
            self.firsts[c] = clock;
        }
        for s in &mut self.starts[c + 1..] {
            *s += 1;
        }
        self.len += 1;
        #[cfg(test)]
        if self.chunks.len() <= 128 {
            self.check_invariants();
        }
    }

    /// Pushes a new block at the end of this block list.
    fn push(&mut self, cell: Block) {
        match self.chunks.last_mut() {
            Some(last) if last.len() < CHUNK_MAX => last.push(UnsafeCell::new(cell)),
            _ => {
                self.firsts.push(cell.clock_start());
                self.chunks.push(vec![UnsafeCell::new(cell)]);
                self.starts.push(self.len);
            }
        }
        self.len += 1;
        #[cfg(test)]
        if self.chunks.len() <= 128 {
            self.check_invariants();
        }
    }

    /// Replaces the block at `index`, dropping the old one.
    fn set(&mut self, index: usize, block: Block) {
        let (c, o) = self.locate(index).expect("index out of bounds");
        if o == 0 {
            self.firsts[c] = block.clock_start();
        }
        self.chunks[c][o] = UnsafeCell::new(block);
        #[cfg(test)]
        if self.chunks.len() <= 128 {
            self.check_invariants();
        }
    }

    /// Returns a number of blocks stored within this list.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Iterates over all blocks in order.
    pub fn iter(&self) -> ClientBlockListIter<'_> {
        self.iter_from(0)
    }

    /// Iterates over the blocks at indices `start..len()`; empty when `start >= len()`.
    pub(crate) fn iter_from(&self, start: usize) -> ClientBlockListIter<'_> {
        if start >= self.len {
            return ClientBlockListIter {
                chunks: [].iter(),
                cur: [].iter(),
            };
        }
        let (c, o) = self.locate(start).unwrap();
        ClientBlockListIter {
            chunks: self.chunks[c + 1..].iter(),
            cur: self.chunks[c][o..].iter(),
        }
    }

    /// Attempts to squash multiple blocks within the given range of indices.
    /// For each block in the `indices_range`, it will check if the block can be squashed with its left neighbor.
    /// If consecutive blocks are squashable, they are tracked in a range and processed in bulk to compact
    /// the list efficiently. The function supports both GC and Block cells.
    ///
    /// - For GC blocks: If blocks are consecutive, the range is extended and squashing is deferred until
    ///   all squashable blocks are identified.
    ///
    /// - For Block cells: The function attempts to squash the contents of the right block into the left block.
    ///   If successful, it tracks the blocks to be removed and rewires references in the parent node if necessary.
    ///   Block cells currently don't support range compaction due to the complexity of squashing Blocks.
    ///
    /// The function processes all blocks in reverse order (from the end of the range to the start),
    /// compacts the list by removing squashed blocks, and updates references for any parent-child relationships
    /// affected by the squashing.
    ///
    /// # Arguments
    /// * `indices_range` - A range of indices, where each index represents a block in the list to be examined
    ///   for squashing. The range must be non-empty (`start` must be <= `end`).
    ///
    /// # Panics
    /// * Panics if `indices_range.start()` is greater than `indices_range.end()`.
    ///
    pub(crate) fn squash_left_range_compaction(&mut self, indices_range: RangeInclusive<usize>) {
        assert!(indices_range.start() <= indices_range.end());
        let mut squash_intervals: Vec<SquashBlockRange> = Vec::new();

        let mut right_pos = self.locate(*indices_range.end());
        for right_index in indices_range.rev() {
            let (rc, ro) = right_pos.unwrap();
            let (lc, lo) = self.prev_pos(rc, ro).unwrap();
            right_pos = Some((lc, lo));
            let left = unsafe { &mut *self.chunks[lc][lo].get() };
            let right = unsafe { &mut *self.chunks[rc][ro].get() };

            match (left, right) {
                (Block::GC(_), Block::GC(_)) => {
                    let mut extended = false;
                    match squash_intervals.last_mut() {
                        Some(last_range) if last_range.gc_block => {
                            // Extend if consecutive
                            if last_range.range.start - 1 == right_index {
                                last_range.range.start = right_index;
                                extended = true;
                            }
                        }
                        _ => {}
                    }

                    if !extended {
                        // Add new range if no consecutive block found
                        squash_intervals.push(SquashBlockRange {
                            range: Range {
                                start: right_index,
                                end: right_index,
                            },
                            gc_block: true,
                        });
                    }
                }
                (Block::Item(left), Block::Item(right)) => {
                    let mut left = ItemPtr::from(left);
                    let right = ItemPtr::from(right);
                    if left.try_squash(right) {
                        // Merge right into left Blocks one by one.
                        squash_intervals.push(SquashBlockRange {
                            range: Range {
                                start: right_index,
                                end: right_index,
                            },
                            gc_block: false,
                        });
                    }
                }
                _ => { /* cannot squash incompatible types */ }
            }
        }

        // The intervals are disjoint and come in descending order, and each fix-up reads only
        // indices `start_idx - 1` and `end_idx`, which lie below every pending removal, so
        // deferring the removals changes no index a later fix-up reads; adjacent removals
        // then cost one `remove_range`.
        let mut pending: Option<(usize, usize)> = None;
        for squash_range in &squash_intervals {
            let start_idx = squash_range.range.start;
            let end_idx = squash_range.range.end;
            assert!(start_idx <= end_idx);

            // The start_idx - 1 element is the one want to squash into.
            let left = unsafe { &mut *self.cell(start_idx - 1).unwrap().get() };
            let right = unsafe { &*self.cell(end_idx).unwrap().get() };

            match (left, right) {
                (Block::GC(left), Block::GC(right)) => {
                    left.len = right.clock - left.clock + right.len;
                }
                (Block::Item(left), Block::Item(right)) => {
                    let left = ItemPtr::from(left);
                    let right = ItemPtr::from(right.as_ref());
                    if let Some(key) = right.parent_sub.as_deref() {
                        if let TypePtr::Branch(mut parent) = right.parent {
                            if let Some(e) = parent.map.get_mut(key) {
                                if right == *e {
                                    *e = ItemPtr::from(left);
                                }
                            }
                        }
                    }
                }
                _ => { /* cannot squash incompatible types */ }
            }

            // Finally, remove the BlockCells in bulk (deferred and coalesced).
            match pending {
                Some((ps, pe)) if end_idx + 1 == ps => pending = Some((start_idx, pe)),
                Some((ps, pe)) => {
                    self.remove_range(ps..pe + 1);
                    pending = Some((start_idx, end_idx));
                }
                None => pending = Some((start_idx, end_idx)),
            }
        }
        if let Some((ps, pe)) = pending {
            self.remove_range(ps..pe + 1);
        }
    }

    /// Attempts to squash block at a given `index` with a corresponding block on its left side.
    /// If this succeeds, block under a given `index` will be removed, and its contents will be
    /// squashed into its left neighbor. In such case a squash result will be returned in order to
    /// later on rewire left/right neighbor changes that may have occurred as a result of squashing
    /// and block removal.
    pub(crate) fn squash_left(&mut self, pos: usize) -> usize {
        let (mut rc, mut ro) = self.locate(pos).unwrap();
        let mut right = unsafe { &mut *self.chunks[rc][ro].get() };
        let mut i = pos;
        while i > 0 {
            let (lc, lo) = self.prev_pos(rc, ro).unwrap();
            let left = unsafe { &mut *self.chunks[lc][lo].get() };
            if left.is_deleted() == right.is_deleted()
                && left.same_type(right)
                && left.try_squash(right)
            {
                // update parent's map entry if necessary
                if let Block::Item(right) = right {
                    if let Some(parent_sub) = &right.parent_sub {
                        if let Some(mut parent) = right.parent.as_branch().copied() {
                            let e = parent.map.get_mut(parent_sub).unwrap();
                            if &**e == &**right {
                                *e = left.as_item().unwrap(); // already confirmed they're the same_type
                            }
                        }
                    }
                }
            } else {
                break;
            }

            i -= 1;
            right = left;
            rc = lc;
            ro = lo;
        }

        let merged = pos - i;
        if merged > 0 {
            self.remove_range(i + 1..pos + 1);
        }
        merged
    }
}

impl Index<usize> for ClientBlockList {
    type Output = Block;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        unsafe { &*self.cell(index).expect("index out of bounds").get() }
    }
}

pub(crate) struct ClientBlockListIter<'a> {
    chunks: std::slice::Iter<'a, Vec<UnsafeCell<Block>>>,
    cur: std::slice::Iter<'a, UnsafeCell<Block>>,
}

impl<'a> Iterator for ClientBlockListIter<'a> {
    type Item = BlockRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(cell) = self.cur.next() {
                return Some(BlockRef::new(cell));
            }
            self.cur = self.chunks.next()?.iter();
        }
    }
}

/// Block store is a collection of all blocks known to a document owning instance of this type.
/// Blocks are organized per client ID and contain a resizable list of all blocks inserted by that
/// client.
#[derive(Default)]
pub(crate) struct BlockStore {
    clients: HashMap<ClientID, ClientBlockList, BuildHasherDefault<ClientHasher>>,
    pub(crate) skips: IdSet,
}

pub(crate) type Iter<'a> = std::collections::hash_map::Iter<'a, ClientID, ClientBlockList>;
pub(crate) type IterMut<'a> = std::collections::hash_map::IterMut<'a, ClientID, ClientBlockList>;

impl BlockStore {
    /// Checks if block store is empty. Empty block store doesn't contain any blocks, neither active
    /// nor tombstoned.
    pub fn is_empty(&self) -> bool {
        self.clients.is_empty()
    }

    pub fn is_missing(&self, id: &ID) -> bool {
        id.clock >= self.get_clock(&id.client) || self.skips.contains(id)
    }

    pub fn contains(&self, id: &ID) -> bool {
        if let Some(clients) = self.clients.get(&id.client) {
            id.clock < clients.clock()
        } else {
            false
        }
    }

    pub fn push(&mut self, block: Block) {
        let id = block.id();
        match self.clients.entry(id.client) {
            Entry::Occupied(mut e) => {
                let list = e.get_mut();
                match list.last() {
                    Some(last) if last.as_ref().next_clock() != block.clock_start() => {
                        // this replaces an integrated skip
                        let clock_start = block.clock_start();
                        let mut index = list.find_index(clock_start).unwrap();
                        let skip = unsafe { &*list.cell(index).unwrap().get() };
                        let diff_start = clock_start - skip.clock_start();
                        let diff_end = skip.next_clock() - block.next_clock();
                        if diff_start > 0 {
                            list.insert(index, Block::Skip(BlockRange::new(skip.id(), diff_start)));
                            index += 1;
                        }
                        if diff_end > 0 {
                            let mut id = block.id();
                            id.clock += block.len();
                            let skip = Block::Skip(BlockRange::new(id, diff_end));
                            list.insert(index + 1, skip);
                        }
                        self.skips.remove_range(&block.range());
                        list.set(index, block);
                    }
                    _ => list.push(block),
                }
            }
            Entry::Vacant(e) => {
                let list = e.insert(ClientBlockList::default());
                list.push(block);
            }
        }
    }

    /// Returns an iterator over the client and block lists pairs known to a current block store.
    pub fn iter(&self) -> Iter<'_> {
        self.clients.iter()
    }

    /// Returns an iterator over the client and mutable block lists pairs known to a current block store.
    pub fn iter_mut(&mut self) -> IterMut<'_> {
        self.clients.iter_mut()
    }

    /// Returns a state vector, which is a compact representation of the state of blocks integrated
    /// into a current block store. This state vector can later be encoded and send to a remote
    /// peers in order to calculate differences between two stored and produce a compact update,
    /// that can be applied in order to fill missing update information.
    pub fn get_state_vector(&self) -> StateVector {
        let mut map: HashMap<ClientID, u32, _> = self
            .clients
            .iter()
            .map(|(client_id, list)| (*client_id, list.clock()))
            .collect();

        for (client, ranges) in self.skips.iter() {
            if let Some(clock) = ranges.clock_start() {
                map.insert(*client, clock);
            }
        }

        StateVector::new(map)
    }

    pub(crate) fn known_state(&self, ss: &BlockSet) -> IdSet {
        let mut known_state = IdSet::default();
        for (client, _) in ss.clients.iter() {
            if let Some(store_structs) = self.clients.get(client) {
                let last = store_structs.last().unwrap().as_ref();
                known_state.insert(ID::new(*client, 0), last.next_clock());
                // remove known items from ss
                if let Some(skips) = self.skips.get(client) {
                    for (skip, _) in skips.iter() {
                        known_state.remove_range(&BlockRange::new(
                            ID::new(*client, skip.start),
                            skip.end - skip.start,
                        ));
                    }
                }
            }
        }
        known_state
    }

    pub(crate) fn get_client(&self, client_id: &ClientID) -> Option<&ClientBlockList> {
        self.clients.get(client_id)
    }

    pub(crate) fn get_client_mut(&mut self, client_id: &ClientID) -> Option<&mut ClientBlockList> {
        self.clients.get_mut(client_id)
    }

    /// Returns immutable reference to a block, given its pointer. Returns `None` if not such
    /// block could be found.
    pub(crate) fn get_block(&self, id: &ID) -> Option<BlockRef<'_>> {
        let clients = self.clients.get(&id.client)?;
        clients.get_block(id.clock)
    }

    pub(crate) fn get_item(&self, id: &ID) -> Option<ItemPtr> {
        let mut cell = self.get_block(id)?;
        let item = cell.as_item_mut()?;
        Some(ItemPtr::from(&*item))
    }

    /// Returns a block slice that represents a range of data within a particular block containing
    /// provided [ID], starting from that [ID] until the end of the block.
    ///
    /// Example: *for a block `A:1..=5` and id `A:3`, the returned slice will represent `A:3..=5`*.
    pub(crate) fn get_item_clean_start(&self, id: &ID) -> Option<ItemSlice> {
        let ptr = self.get_item(id)?;
        let offset = id.clock - ptr.id().clock;
        Some(ItemSlice::new(ptr, offset, ptr.len() - 1))
    }

    /// Returns a block slice that represents a range of data within a particular block containing
    /// provided [ID], starting from the beginning of the block until the that [ID] (inclusive).
    ///
    /// Example: *for a block `A:1..=5` and id `A:3`, the returned slice will represent `A:1..=3`*.
    pub(crate) fn get_item_clean_end(&self, id: &ID) -> Option<ItemSlice> {
        let ptr = self.get_item(id)?;
        let block_id = ptr.id();
        let offset = id.clock - block_id.clock;
        Some(ItemSlice::new(ptr, 0, offset))
    }

    /// Returns the last observed clock sequence number for a given `client`. This is exclusive
    /// value meaning it describes a clock value of the beginning of the next block that's about
    /// to be inserted. You cannot use that clock value to find any existing block content.
    pub fn get_clock(&self, client: &ClientID) -> u32 {
        if let Some(list) = self.clients.get(client) {
            list.clock()
        } else {
            0
        }
    }

    /// Returns a mutable reference to block list for the given `client`. In case when no such list
    /// existed, a new one will be created and returned.
    pub(crate) fn get_client_blocks_mut(&mut self, client: ClientID) -> &mut ClientBlockList {
        self.clients
            .entry(client)
            .or_insert_with(ClientBlockList::default)
    }

    /// Given block pointer, tries to split it, returning a true, if block was split in result of
    /// calling this action, and false otherwise.
    pub fn split_block(
        &mut self,
        mut block: ItemPtr,
        offset: u32,
        encoding: OffsetKind,
    ) -> Option<ItemPtr> {
        let id = block.id().clone();
        let blocks = self.clients.get_mut(&id.client)?;
        let index = blocks.find_index(id.clock)?;
        let mut right = block.splice(offset, encoding)?;
        let right_ptr = ItemPtr::from(&mut right);
        blocks.insert(index + 1, right.into());

        Some(right_ptr)
    }

    pub(crate) fn split_block_inner(&mut self, block: ItemPtr, offset: u32) -> Option<ItemPtr> {
        self.split_block(block, offset, OffsetKind::Utf16)
    }
}

impl std::fmt::Debug for ClientBlockList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::fmt::Display for ClientBlockList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.chunks.iter().flatten())
            .finish()
    }
}

impl std::fmt::Debug for BlockStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self, f)
    }
}

impl std::fmt::Display for BlockStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut s = f.debug_struct("");
        for (k, v) in self.clients.iter() {
            s.field(&k.to_string(), v);
        }
        s.finish()
    }
}

#[cfg(test)]
mod chunk_tests {
    use super::*;

    fn gc(clock: u32, len: u32) -> Block {
        Block::GC(BlockRange::new(ID::new(ClientID::new(1), clock), len))
    }

    fn labels(list: &ClientBlockList) -> Vec<u32> {
        list.iter().map(|b| b.as_ref().clock_start()).collect()
    }

    #[test]
    fn find_index_any_visit_order() {
        let mut list = ClientBlockList::default();
        for i in 0..1000u32 {
            list.push(gc(i * 2, 2));
        }
        let check = |c: u32| {
            let idx = list.find_index(c);
            assert_eq!(idx, Some((c / 2) as usize));
            let b = list.get(idx.unwrap()).unwrap();
            let (s, e) = b.as_ref().clock_range();
            assert!(s <= c && c <= e);
        };
        for c in 0..2000u32 {
            check(c);
        }
        for c in (0..2000u32).rev() {
            check(c);
        }
        for k in 0..2000u32 {
            check((k * 7919) % 2000);
        }

        let mut state: u64 = 0x9E3779B97F4A7C15;
        let mut removed: Vec<u32> = Vec::new();
        for _ in 0..300 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let i = (state % list.len() as u64) as usize;
            let start = list.get(i).unwrap().as_ref().clock_start();
            removed.push(start);
            removed.push(start + 1);
            list.remove_range(i..i + 1);
        }
        for i in 0..list.len() {
            let start = list.get(i).unwrap().as_ref().clock_start();
            assert_eq!(list.find_index(start), Some(i));
        }
        for c in removed {
            assert_eq!(list.find_index(c), None);
        }
    }

    #[test]
    fn firsts_follow_mutations() {
        let mut list = ClientBlockList::default();
        let mut model: Vec<u32> = Vec::new();
        for i in 0..200u32 {
            list.push(gc(i, 1));
            model.push(i);
        }
        let mut state: u64 = 0x2545F4914F6CDD1D;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut label = 1000u32;
        for _ in 0..3000 {
            match next() % 3 {
                0 => {
                    let pos = (next() % (model.len() as u64 + 1)) as usize;
                    list.insert(pos, gc(label, 1));
                    model.insert(pos, label);
                    label += 1;
                }
                1 => {
                    let start = (next() % (model.len() as u64 + 1)) as usize;
                    let n = (next() % 6) as usize;
                    let end = (start + n).min(model.len());
                    list.remove_range(start..end);
                    model.drain(start..end);
                }
                _ => {
                    if !model.is_empty() {
                        let pos = (next() % model.len() as u64) as usize;
                        list.set(pos, gc(label, 1));
                        model[pos] = label;
                        label += 1;
                    }
                }
            }
            list.check_invariants();
            assert_eq!(labels(&list), model);
        }
    }

    #[test]
    fn push_find_get_iter() {
        let mut list = ClientBlockList::default();
        for i in 0..100 {
            list.push(gc(i, 1));
        }
        assert_eq!(list.len(), 100);
        for i in 0..100u32 {
            assert_eq!(list.find_index(i), Some(i as usize));
            assert_eq!(list.get(i as usize).unwrap().as_ref().clock_start(), i);
        }
        assert_eq!(list.find_index(100), None);
        assert_eq!(labels(&list), (0..100).collect::<Vec<_>>());
    }

    #[test]
    fn positional_ops_match_model() {
        let mut list = ClientBlockList::default();
        let mut model: Vec<u32> = Vec::new();
        let mut state: u64 = 0x2545F4914F6CDD1D;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let mut label = 0u32;
        for _ in 0..3000 {
            let op = next() % 3;
            match op {
                0 => {
                    let pos = (next() % (model.len() as u64 + 1)) as usize;
                    list.insert(pos, gc(label, 1));
                    model.insert(pos, label);
                    label += 1;
                }
                1 if !model.is_empty() => {
                    let start = (next() % model.len() as u64) as usize;
                    let n = (next() % 20) as usize;
                    let end = (start + n).min(model.len());
                    list.remove_range(start..end);
                    model.drain(start..end);
                }
                _ if !model.is_empty() => {
                    let pos = (next() % model.len() as u64) as usize;
                    list.set(pos, gc(label, 1));
                    model[pos] = label;
                    label += 1;
                }
                _ => {}
            }
            assert_eq!(list.len(), model.len());
            assert_eq!(labels(&list), model);
        }
    }

    #[test]
    fn iter_from_matches_model() {
        let mut list = ClientBlockList::default();
        let mut model: Vec<u32> = Vec::new();
        for i in 0..100u32 {
            list.push(gc(i, 1));
            model.push(i);
        }
        let mut state: u64 = 0x9E3779B97F4A7C15;
        for label in 100..130u32 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let pos = (state % (model.len() as u64 + 1)) as usize;
            list.insert(pos, gc(label, 1));
            model.insert(pos, label);
        }
        let len = model.len();
        for start in 0..=len + 2 {
            let got: Vec<u32> = list
                .iter_from(start)
                .map(|b| b.as_ref().clock_start())
                .collect();
            assert_eq!(got, model[start.min(len)..].to_vec());
        }
        assert_eq!(labels(&list), model);
    }

    #[test]
    fn squash_gc_blocks() {
        let mut list = ClientBlockList::default();
        for i in 0..50 {
            list.push(gc(i, 1));
        }
        assert_eq!(list.squash_left(49), 49);
        assert_eq!(list.len(), 1);
        match &list[0] {
            Block::GC(r) => assert_eq!(r.len, 50),
            _ => panic!("expected a GC block"),
        }
    }

    #[test]
    fn compaction_coalesces_adjacent_runs() {
        let mut list = ClientBlockList::default();
        let mut model: Vec<(u32, u32, bool)> = Vec::new();
        for i in 0..300u32 {
            let is_gc = i % 41 != 40;
            let id = ID::new(ClientID::new(1), i);
            if is_gc {
                list.push(Block::GC(BlockRange::new(id, 1)));
            } else {
                list.push(Block::Skip(BlockRange::new(id, 1)));
            }
            model.push((i, 1, is_gc));
        }
        let len = list.len();
        list.squash_left_range_compaction(1..=len - 1);
        let mut expected: Vec<(u32, u32, bool)> = Vec::new();
        for m in model {
            match expected.last_mut() {
                Some(last) if last.2 && m.2 => last.1 += m.1,
                _ => expected.push(m),
            }
        }
        let got: Vec<(u32, u32, bool)> = (0..list.len())
            .map(|i| {
                let b = &list[i];
                let (s, e) = b.clock_range();
                (s, e - s + 1, matches!(b, Block::GC(_)))
            })
            .collect();
        assert_eq!(got, expected);
        list.check_invariants();
    }

    #[test]
    #[should_panic]
    fn index_past_end_panics() {
        let mut list = ClientBlockList::default();
        list.push(gc(0, 1));
        let _ = &list[1];
    }

    #[test]
    #[should_panic]
    fn insert_past_end_panics() {
        let mut list = ClientBlockList::default();
        list.push(gc(0, 1));
        list.insert(2, gc(1, 1));
    }
}
