use crate::block::{Block, ClientID, ItemContent, ItemPtr};
use crate::block_store::BlockStore;
use crate::formatter::{DeltaFormatter, DiffFormatter};
use crate::id_set::DeleteSet;
use crate::lib0::{Decode, Decoder, Encode, Encoder};
use crate::node::{Node, NodePtr, Path, PathSegment, TypeRef};
use crate::node_ref::render_diff;
use crate::slice::ItemSlice;
use crate::transaction::TransactionState;
use crate::transaction::{Origin, TransactionMut};
use crate::update::PendingUpdate;
use crate::{Any, ContentIds, Delta, Number, Out, Str};
use crate::{ID, IdSet, NodeID, Snapshot, StateVector, Transaction, Uuid, uuid_v4, uuid_v4_from};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Borrow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Formatter;

/// A Yrs document type. Documents are the most important units of collaborative resources management.
/// All shared collections live within a scope of their corresponding documents. All updates are
/// generated on per-document basis (rather than individual shared type). All operations on shared
/// collections happen via [Transaction](crate::Transaction), which lifetime is also bound to a document.
///
/// Document manages so-called root types, which are top-level shared types definitions (as opposed
/// to recursively nested types).
pub struct Doc {
    pub(crate) options: Options,

    /// Root types (a.k.a. top-level types). These types are defined by users at the document level,
    /// they have their own unique names and represent core shared types that expose operations
    /// which can be called concurrently by remote peers in a conflict-free manner.
    pub(crate) types: HashMap<Str, Box<Node>>,

    /// A block store of a current document. It represent all blocks (inserted or tombstoned
    /// operations) integrated - and therefore visible - into a current document.
    pub(crate) blocks: BlockStore,

    /// A pending update. It contains blocks, which are not yet integrated into `blocks`, usually
    /// because due to issues in update exchange, there were some missing blocks that need to be
    /// integrated first before the data from `pending` can be applied safely.
    pub(crate) pending: Option<PendingUpdate>,

    /// A pending delete set. Just like `pending`, it contains deleted ranges of blocks that have
    /// not been yet applied due to missing blocks that prevent `pending` update to be integrated
    /// into `blocks`.
    pub(crate) pending_ds: Option<IdSet>,

    /// Sub-documents owned by this store, keyed by their guid.
    pub(crate) subdocs: HashMap<Uuid, Box<Doc>>,

    /// Pointer to a parent block - present only if a current document is a sub-document of another
    /// document.
    pub(crate) parent: Option<ItemPtr>,

    /// Dependencies between items and weak links pointing to these items.
    pub(crate) linked_by: HashMap<ItemPtr, HashSet<NodePtr>>,
}

impl Doc {
    /// Creates a new document with a randomized client identifier.
    pub fn new() -> Self {
        Self::with_options(Options::default())
    }

    /// Creates a new document with a specified `client_id`. It's up to a caller to guarantee that
    /// this identifier is unique across all communicating replicas of that document.
    pub fn with_client_id(client_id: u64) -> Self {
        Self::with_options(Options::with_client_id(ClientID::new(client_id)))
    }

    /// Creates a new document with a configured set of [Options].
    pub fn with_options(options: Options) -> Self {
        Doc {
            options,
            types: HashMap::default(),
            blocks: BlockStore::default(),
            subdocs: HashMap::default(),
            linked_by: HashMap::default(),
            pending: None,
            pending_ds: None,
            parent: None,
        }
    }

    pub(crate) fn new_subdoc(parent: ItemPtr, options: Options) -> Self {
        Doc {
            options,
            types: HashMap::default(),
            blocks: BlockStore::default(),
            subdocs: HashMap::default(),
            linked_by: HashMap::default(),
            pending: None,
            pending_ds: None,
            parent: Some(parent),
        }
    }

    /// Creates a lightweight read-only transaction.
    pub fn transact(&self) -> Transaction<&Doc> {
        Transaction {
            doc: self,
            state: None,
        }
    }

    /// Renders the changes made since `prev` as attributed inserts and deletes, as a delta
    /// modifying every changed root node (a port of Yjs `diffDocsToDelta`). Deleted content no
    /// longer held by this doc is restored from `prev`.
    pub fn diff(&self, prev: &Doc) -> Delta<Out> {
        let diff = ContentIds::doc_diff(prev, self);
        let mut fmt = DiffFormatter::unattributed(&diff);
        fmt.restore_content(&prev.transact());
        render_diff(self, diff, &fmt)
    }

    /// Renders the changes made since `prev` through a formatter `fmt` (see: [Doc::diff]).
    pub fn diff_with<F: DeltaFormatter>(&self, prev: &Doc, fmt: &F) -> Delta<Out> {
        render_diff(self, ContentIds::doc_diff(prev, self), fmt)
    }

    /// Creates a read-write capable transaction.
    pub fn transact_mut(&mut self) -> TransactionMut<'_> {
        Transaction {
            doc: self,
            state: None,
        }
    }

    /// Creates a read-write capable transaction with an `origin` classifier attached.
    pub fn transact_mut_with<T: Into<Origin>>(&mut self, origin: T) -> TransactionMut<'_> {
        Transaction {
            doc: self,
            state: Some(Box::new(TransactionState::new(Some(origin.into())))),
        }
    }

    /// A unique client identifier, that's also a unique identifier of current document replica
    /// and it's subdocuments.
    ///
    /// Default: randomly generated.
    pub fn client_id(&self) -> ClientID {
        self.options.client_id
    }

    /// A globally unique identifier, that's also a unique identifier of current document replica,
    /// and unlike [Doc::client_id] it's not shared with its subdocuments.
    ///
    /// Default: randomly generated UUID v4.
    pub fn guid(&self) -> &Uuid {
        &self.options.guid
    }

    /// Returns a unique collection identifier, if defined.
    ///
    /// Default: `None`.
    pub fn collection_id(&self) -> Option<&Str> {
        self.options.collection_id.as_ref()
    }

    /// Informs if current document is skipping garbage collection on deleted collections
    /// on transaction commit.
    ///
    /// Default: `false`.
    pub fn skip_gc(&self) -> bool {
        self.options.skip_gc
    }

    /// If current document is subdocument, it will automatically for a document to load.
    ///
    /// Default: `false`.
    pub fn auto_load(&self) -> bool {
        self.options.auto_load
    }

    /// Whether the document should be synced by the provider now.
    /// This is toggled to true when you call [Doc::load]
    ///
    /// Default value: `true`.
    pub fn should_load(&self) -> bool {
        self.options.should_load
    }

    /// Returns lib0 used to count offsets and lengths in text operations.
    pub fn offset_kind(&self) -> OffsetKind {
        self.options.offset_kind
    }

    /// Sends a load request to a parent document. Works only if current document is a sub-document
    /// of a document.
    pub fn load(&mut self, parent_txn: &mut TransactionMut) {
        let was_loaded = self.options.should_load;
        self.options.should_load = true;
        if !was_loaded && self.is_subdoc() {
            let guid = self.options.guid.clone();
            parent_txn.subdocs_mut().loaded.insert(guid);
        }
    }

    /// Destroys a current document and its subdocuments. If `parent_txn` is given, the document is
    /// replaced with an unloaded copy in its parent.
    pub fn destroy(&mut self, parent_txn: Option<&mut TransactionMut<'_>>) {
        // Recursively destroy subdocs
        let subdoc_guids: Vec<_> = self.subdocs.keys().cloned().collect();
        for guid in subdoc_guids {
            if let Some(subdoc) = self.subdocs.get_mut(&guid) {
                subdoc.destroy(None);
            }
        }
        if let Some(parent_txn) = parent_txn {
            if let Some(mut item) = self.parent.take() {
                let parent_ref = item.clone();
                let is_deleted = item.is_deleted();
                if let Some(opts) = item.content.as_subdoc_options() {
                    let mut options = opts.clone();
                    options.should_load = false;
                    let guid = options.guid.clone();
                    let new_doc = Box::new(Doc::new_subdoc(parent_ref, options.clone()));
                    parent_txn.doc.subdocs.insert(guid.clone(), new_doc);
                    // Update ItemContent with new options
                    item.content = ItemContent::Doc(None, options);
                    if !is_deleted {
                        parent_txn.subdocs_mut().added.insert(guid.clone());
                    }
                    parent_txn.subdocs_mut().removed.insert(guid);
                }
            }
        }
    }

    /// If current document has been inserted as a sub-document, returns a reference to a parent
    /// document, which contains it.
    pub fn parent_doc(&self) -> Option<Uuid> {
        self.transact().parent_doc()
    }

    pub fn node(&self, node_id: NodeID) -> Option<NodePtr> {
        match node_id.into() {
            NodeID::Root(name) => Some(NodePtr::from(self.types.get(&name)?)),
            NodeID::Nested(id) => {
                let item = self.blocks.get_item(&id)?;
                if item.is_deleted() {
                    return None;
                }
                if let ItemContent::Node(node) = &item.content {
                    Some(NodePtr::from(node))
                } else {
                    None
                }
            }
        }
    }

    pub fn node_id(&self) -> Option<NodeID> {
        self.transact().node_id()
    }

    /// Returns a reference to the document's [Options].
    pub fn options(&self) -> &Options {
        &self.options
    }

    /// If there are any missing updates, this method will return a pending update which contains
    /// updates waiting for their predecessors to arrive in order to be integrated.
    pub fn pending_update(&self) -> Option<&PendingUpdate> {
        self.pending.as_ref()
    }

    /// Returns a mutable reference to the pending update if it exists.
    pub fn pending_update_mut(&mut self) -> Option<&mut PendingUpdate> {
        self.pending.as_mut()
    }

    /// If there are some delete updates waiting for missing updates to arrive in order to be
    /// applied, this method will return them.
    pub fn pending_ds(&self) -> Option<&IdSet> {
        self.pending_ds.as_ref()
    }

    /// Returns a mutable reference to the pending delete set if it exists.
    pub fn pending_ds_mut(&mut self) -> Option<&mut IdSet> {
        self.pending_ds.as_mut()
    }

    pub fn is_subdoc(&self) -> bool {
        self.parent.is_some()
    }

    /// Get the latest clock sequence number observed and integrated into a current store client.
    /// This is exclusive value meaning it describes a clock value of the beginning of the next
    /// block that's about to be inserted. You cannot use that clock value to find any existing
    /// block content.
    pub fn get_local_state(&self) -> u32 {
        self.blocks.get_clock(&self.options.client_id)
    }

    /// Returns a branch reference to a complex type identified by its pointer. Returns `None` if
    /// no such type could be found or was ever defined.
    pub(crate) fn get_type<K: Borrow<str>>(&self, key: K) -> Option<NodePtr> {
        let ptr = NodePtr::from(self.types.get(key.borrow())?);
        Some(ptr)
    }

    /// Returns a branch reference to a complex type identified by its pointer. Returns `None` if
    /// no such type could be found or was ever defined.
    pub(crate) fn get_or_create_type<K: Into<Str>>(
        &mut self,
        key: K,
        type_ref: TypeRef,
    ) -> NodePtr {
        let key = key.into();
        match self.types.entry(key.clone()) {
            Entry::Occupied(e) => {
                let mut branch = NodePtr::from(e.get());
                branch.repair_type_ref(type_ref);
                branch
            }
            Entry::Vacant(e) => {
                let mut branch = Node::new(Some(key), type_ref);
                let branch_ref = NodePtr::from(&mut branch);
                e.insert(branch);
                branch_ref
            }
        }
    }

    /// Encodes all changes from current transaction block store up to a given `snapshot`.
    /// This enables to encode state of a document at some specific point in the past.
    pub fn encode_state_from_snapshot<E: Encoder>(
        &self,
        snapshot: &Snapshot,
        encoder: &mut E,
    ) -> crate::Result<()> {
        if !self.options.skip_gc {
            return Err(crate::Error::Gc.into());
        }
        self.write_blocks_to(&snapshot.state_map, encoder);
        snapshot.delete_set.encode(encoder);

        Ok(())
    }

    /// Encodes blocks covered by `ids`.
    /// Gaps between the ranges of a client are filled with skip blocks.
    pub fn write_selected<E: Encoder>(&self, ids: &IdSet, encoder: &mut E) {
        let mut clients: Vec<_> = ids
            .iter()
            .filter_map(|(client, ranges)| {
                let blocks = self.blocks.get_client(client)?;
                let first = blocks.get(0)?.as_ref().clock_start();
                let last = blocks.last()?.as_ref().next_clock();
                let ranges: Vec<_> = ranges
                    .iter()
                    .map(|r| r.start.max(first)..r.end.min(last))
                    .filter(|r| r.start < r.end)
                    .collect();
                (!ranges.is_empty()).then_some((*client, blocks, ranges))
            })
            .collect();
        // Write items with higher client ids first. This heavily improves the conflict algorithm.
        clients.sort_by(|a, b| b.0.cmp(&a.0));
        encoder.write_var(clients.len());
        for (client, blocks, ranges) in clients {
            let mut count = ranges.len() - 1; // skips between ranges
            for r in ranges.iter() {
                let start = blocks.find_index(r.start).unwrap();
                let end = blocks.find_index(r.end - 1).unwrap() + 1;
                count += end - start;
            }
            let mut clock = ranges[0].start;
            encoder.write_var(count);
            encoder.write_client(client);
            encoder.write_var(clock);
            for r in ranges.iter() {
                if r.start > clock {
                    let skip =
                        crate::block::BlockRange::new(ID::new(client, clock), r.start - clock);
                    crate::slice::BlockSlice::Skip(skip).encode(encoder);
                    clock = r.start;
                }
                let start = blocks.find_index(r.start).unwrap();
                let end = blocks.find_index(r.end - 1).unwrap() + 1;
                for i in start..end {
                    let mut slice = blocks[i].as_slice();
                    let block_end = slice.clock_end() + 1;
                    if clock > slice.clock_start() {
                        slice.trim_start(clock - slice.clock_start());
                    }
                    if block_end > r.end {
                        slice.trim_end(block_end - r.end);
                    }
                    slice.encode(encoder);
                    clock = block_end.min(r.end);
                }
            }
        }
    }

    pub(crate) fn write_blocks_to<E: Encoder>(&self, sv: &StateVector, encoder: &mut E) {
        let local_sv = self.blocks.get_state_vector();
        let mut diff = Vec::with_capacity(sv.len());
        for (&client_id, &clock) in sv.iter() {
            if local_sv.contains_client(&client_id) {
                diff.push((client_id, clock.min(local_sv.get(&client_id))));
            }
        }
        // Write items with higher client ids first
        // This heavily improves the conflict algorithm.
        diff.sort_by(|a, b| b.0.cmp(&a.0));

        encoder.write_var(diff.len());
        for (client, clock) in diff {
            let blocks = self.blocks.get_client(&client).unwrap();
            let clock = clock.min(blocks.clock() + 1);
            let last_idx = blocks.find_index(clock - 1).unwrap();
            // write # encoded structs
            encoder.write_var(last_idx + 1);
            encoder.write_client(client);
            encoder.write_var(0);
            for i in 0..last_idx {
                let block = blocks[i].as_slice();
                block.encode(encoder);
            }
            let last_block = &blocks[last_idx];
            // write first struct with an offset
            let mut slice = last_block.as_slice();
            slice.trim_end(slice.clock_end() - (clock - 1));
            slice.encode(encoder);
        }
    }

    /// Compute a diff to sync with another client.
    ///
    /// This is the most efficient method to sync with another client by only
    /// syncing the differences.
    ///
    /// The sync protocol in Yrs/js is:
    /// * Send StateVector to the other client.
    /// * The other client comutes a minimal diff to sync by using the StateVector.
    pub fn encode_diff<E: Encoder>(&self, sv: &StateVector, encoder: &mut E) {
        //TODO: this could be actually 2 steps:
        // 1. create Diff of block store and remote state vector (it can have lifetime of bock store)
        // 2. make Diff implement Encode trait and encode it
        // this way we can add some extra utility method on top of Diff (like introspection) without need of decoding it.
        self.write_blocks_from(sv, encoder);
        let delete_set = IdSet::tombstones_from(&self.blocks);
        delete_set.encode(encoder);
    }

    pub(crate) fn write_blocks_from<E: Encoder>(&self, sv: &StateVector, encoder: &mut E) {
        let local_sv = self.blocks.get_state_vector();
        let mut diff = Self::diff_state_vectors(&local_sv, sv);

        // Write items with higher client ids first
        // This heavily improves the conflict algorithm.
        diff.sort_by(|a, b| b.0.cmp(&a.0));

        encoder.write_var(diff.len());
        for (client, clock) in diff {
            let blocks = self.blocks.get_client(&client).unwrap();
            let clock = clock.max(
                blocks
                    .get(0)
                    .map(|i| i.as_ref().clock_start())
                    .unwrap_or_default(),
            ); // make sure the first id exists
            let start = blocks.find_index(clock).unwrap();
            // write # encoded structs
            encoder.write_var(blocks.len() - start);
            encoder.write_client(client);
            encoder.write_var(clock);
            let first_block = blocks.get(start).unwrap().as_ref();
            // write first struct with an offset
            let offset = clock - first_block.clock_start();
            let mut slice = first_block.as_slice();
            slice.trim_start(offset);
            slice.encode(encoder);
            for i in (start + 1)..blocks.len() {
                let block = &blocks[i];
                block.as_slice().encode(encoder);
            }
        }
    }

    fn diff_state_vectors(local_sv: &StateVector, remote_sv: &StateVector) -> Vec<(ClientID, u32)> {
        let mut diff = Vec::new();
        for (client, &remote_clock) in remote_sv.iter() {
            let local_clock = local_sv.get(client);
            if local_clock > remote_clock {
                diff.push((*client, remote_clock));
            }
        }
        for (client, _) in local_sv.iter() {
            if !remote_sv.contains_client(client) {
                diff.push((*client, 0));
            }
        }
        diff
    }

    pub fn get_type_from_path(&self, path: &Path) -> Option<NodePtr> {
        let mut i = path.iter();
        if let Some(PathSegment::Key(root_name)) = i.next() {
            let mut current = self.get_type(root_name.clone())?;
            while let Some(segment) = i.next() {
                match segment {
                    PathSegment::Key(key) => {
                        let child = current.map.get(key)?;
                        if let ItemContent::Node(child_branch) = &child.content {
                            current = NodePtr::from(child_branch.as_ref());
                        } else {
                            return None;
                        }
                    }
                    PathSegment::Index(index) => {
                        if let Some((ItemContent::Node(child_branch), _)) = current.get_at(*index) {
                            current = child_branch.into();
                        } else {
                            return None;
                        }
                    }
                }
            }
            Some(current)
        } else {
            None
        }
    }

    /// Consumes current block slice view, materializing it into actual block representation equivalent,
    /// splitting underlying block along [ItemSlice::start]/[ItemSlice::end] offsets.
    ///
    /// Returns a block created this way, that represents the boundaries that current [ItemSlice]
    /// was representing.
    pub(crate) fn materialize(&mut self, mut slice: ItemSlice) -> ItemPtr {
        let id = slice.id().clone();
        let blocks = self.blocks.get_client_mut(&id.client).unwrap();
        let mut links = None;
        let item = &*slice.ptr;
        if item.info.is_linked() {
            links = self.linked_by.get(&slice.ptr).cloned();
        }

        let mut index = None;
        let mut ptr = if slice.adjacent_left() {
            slice.ptr
        } else {
            let mut i = blocks.find_index(id.clock).unwrap();
            if let Some(new) = slice.ptr.splice(slice.start, OffsetKind::Utf16) {
                if let Some(source) = links.clone() {
                    let dest = self
                        .linked_by
                        .entry(ItemPtr::from(new.as_ref()))
                        .or_default();
                    dest.extend(source);
                }
                blocks.insert(i + 1, Block::Item(new));
                i += 1;
                //todo: txn merge blocks insert?
                index = Some(i);
            }
            let ptr = blocks[i].as_item().unwrap();
            slice = ItemSlice::new(ptr, 0, slice.end - slice.start);
            ptr
        };

        if !slice.adjacent_right() {
            // split block on the right side
            let i = if let Some(i) = index {
                i
            } else {
                let last_id = slice.last_id();
                blocks.find_index(last_id.clock).unwrap()
            };
            let new = ptr.splice(slice.len(), OffsetKind::Utf16).unwrap();
            if let Some(source) = links {
                let dest = self
                    .linked_by
                    .entry(ItemPtr::from(new.as_ref()))
                    .or_default();
                dest.extend(source);
            }
            blocks.insert(i + 1, Block::Item(new));
            //todo: txn merge blocks insert?
        }

        ptr
    }

    /// Returns a collection of sub documents linked within the structures of this document store.
    pub fn subdocs(&self) -> impl Iterator<Item = &Doc> {
        self.subdocs.values().map(Box::as_ref)
    }

    /// Returns a collection of sub documents linked within the structures of this document store.
    pub fn subdocs_mut(&mut self) -> impl Iterator<Item = &mut Doc> {
        self.subdocs.values_mut().map(Box::as_mut)
    }

    /// Returns a collection of globally unique identifiers of sub documents linked within
    /// the structures of this document store.
    pub fn subdoc_guids(&self) -> impl Iterator<Item = &Uuid> {
        self.subdocs.keys()
    }

    /// Stores a locally inserted `subdoc` in place of the empty one created when its `item` was
    /// integrated. The document stays at its address.
    pub(crate) fn attach_subdoc(&mut self, item: ItemPtr, mut subdoc: Box<Doc>) {
        subdoc.parent = Some(item);
        self.subdocs.insert(subdoc.options.guid.clone(), subdoc);
    }

    /// Returns a mutable reference to a subdoc by guid.
    pub fn subdoc_mut(&mut self, guid: &Uuid) -> Option<&mut Doc> {
        self.subdocs.get_mut(guid).map(Box::as_mut)
    }

    /// Returns a reference to a subdoc by guid.
    pub fn subdoc(&self, guid: &Uuid) -> Option<&Doc> {
        self.subdocs.get(guid).map(Box::as_ref)
    }

    pub(crate) fn follow_redone(&self, id: &ID) -> Option<ItemSlice> {
        let mut next_id = Some(*id);
        let mut slice = None;
        while let Some(next) = next_id.as_mut() {
            slice = self.blocks.get_item_clean_start(next);
            if let Some(slice) = &slice {
                next_id = slice
                    .ptr
                    .redone
                    .map(|redone| ID::new(redone.client, redone.clock + slice.start));
            } else {
                break;
            }
        }
        slice
    }
}

impl PartialEq for Doc {
    fn eq(&self, other: &Self) -> bool {
        self.options.guid == other.options.guid
    }
}

impl std::fmt::Debug for Doc {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Doc(id: {}, guid: {})",
            self.options.client_id, self.options.guid
        )
    }
}

impl std::fmt::Display for Doc {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Doc(id: {}, guid: {})",
            self.options.client_id, self.options.guid
        )
    }
}

impl Encode for Doc {
    /// Encodes the document state to a binary format.
    ///
    /// Document updates are idempotent and commutative. Caveats:
    /// * It doesn't matter in which order document updates are applied.
    /// * As long as all clients receive the same document updates, all clients
    ///   end up with the same content.
    /// * Even if an update contains known information, the unknown information
    ///   is extracted and integrated into the document structure.
    fn encode<E: Encoder>(&self, encoder: &mut E) {
        self.encode_diff(&StateVector::default(), encoder)
    }
}

impl Default for Doc {
    fn default() -> Self {
        Doc::new()
    }
}

impl Serialize for Doc {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        self.options.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Doc {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let options = Options::deserialize(deserializer)?;
        Ok(Doc::with_options(options))
    }
}

/// Configuration options of [Doc] instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// Globally unique client identifier. This value must be unique across all active collaborating
    /// peers, otherwise a update collisions will happen, causing document store state to be corrupted.
    ///
    /// Default value: randomly generated.
    pub client_id: ClientID,
    /// A globally unique identifier for this document.
    ///
    /// Default value: randomly generated UUID v4.
    pub guid: Uuid,
    /// Associate this document with a collection. This only plays a role if your provider has
    /// a concept of collection.
    ///
    /// Default value: `None`.
    pub collection_id: Option<Str>,
    /// How to we count offsets and lengths used in text operations.
    ///
    /// Default value: [OffsetKind::Bytes].
    pub offset_kind: OffsetKind,
    /// Determines if transactions commits should try to perform GC-ing of deleted items.
    ///
    /// Default value: `false`.
    pub skip_gc: bool,
    /// If a subdocument, automatically load document. If this is a subdocument, remote peers will
    /// load the document as well automatically.
    ///
    /// Default value: `false`.
    pub auto_load: bool,
    /// Whether the document should be synced by the provider now.
    /// This is toggled to true when you call ydoc.load().
    ///
    /// Default value: `true`.
    pub should_load: bool,

    /// Whenever we receive an update that might remove piece of text, it might turn out that it was
    /// surrounded by the formatting attributes, that now are effectively dead and unrenderable, but
    /// still are considered alive blocks.
    ///
    /// This flag orders cleanup of dangling formatting attributes.
    pub cleanup_formatting: bool,
}

impl Options {
    pub fn with_client_id(client_id: ClientID) -> Self {
        Options {
            client_id,
            guid: uuid_v4(),
            collection_id: None,
            offset_kind: OffsetKind::Bytes,
            skip_gc: false,
            auto_load: false,
            should_load: true,
            cleanup_formatting: true,
        }
    }

    pub fn with_guid_and_client_id(guid: Uuid, client_id: ClientID) -> Self {
        Options {
            client_id,
            guid,
            collection_id: None,
            offset_kind: OffsetKind::Bytes,
            skip_gc: false,
            auto_load: false,
            should_load: true,
            cleanup_formatting: false,
        }
    }

    fn as_any(&self) -> Any {
        let mut m: HashMap<Str, Any> = HashMap::new();
        m.insert("gc".into(), (!self.skip_gc).into());
        if let Some(collection_id) = self.collection_id.as_ref() {
            m.insert("collectionId".into(), collection_id.clone().into());
        }
        let encoding = match self.offset_kind {
            OffsetKind::Bytes => 1,
            OffsetKind::Utf16 => 0, // 0 for compatibility with Yjs, which doesn't have this option
        };
        m.insert("lib0".into(), Any::from(encoding));
        m.insert("autoLoad".into(), self.auto_load.into());
        m.insert("shouldLoad".into(), self.should_load.into());
        Any::from(m)
    }
}

impl Default for Options {
    fn default() -> Self {
        let client_id = ClientID::random();
        let mut rng = fastrand::Rng::new();
        let uuid = uuid_v4_from(rng.u128(..));
        Self::with_guid_and_client_id(uuid, client_id)
    }
}

impl Encode for Options {
    fn encode<E: Encoder>(&self, encoder: &mut E) {
        let guid = self.guid.to_string();
        encoder.write_string(&guid);
        encoder.write_any(&self.as_any())
    }
}

impl Decode for Options {
    fn decode<D: Decoder>(decoder: &mut D) -> Result<Self, crate::lib0::Error> {
        let mut options = Options::default();
        options.should_load = false; // for decoding shouldLoad is false by default
        let guid = decoder.read_string()?;
        options.guid = guid.into();

        if let Any::Map(opts) = decoder.read_any()? {
            for (k, v) in opts.iter() {
                match (&**k, v) {
                    ("gc", Any::Bool(gc)) => options.skip_gc = !*gc,
                    ("autoLoad", Any::Bool(auto_load)) => options.auto_load = *auto_load,
                    ("collectionId", Any::String(cid)) => options.collection_id = Some(cid.clone()),
                    ("lib0", Any::Number(Number::Int(1))) => {
                        options.offset_kind = OffsetKind::Bytes
                    }
                    ("lib0", _) => options.offset_kind = OffsetKind::Utf16,
                    _ => { /* do nothing */ }
                }
            }
        }

        Ok(options)
    }
}

/// Determines how string length and offsets of [Text]/[XmlText] are being determined.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OffsetKind {
    /// Compute editable strings length and offset using UTF-8 byte count.
    Bytes,
    /// Compute editable strings length and offset using UTF-16 chars count.
    Utf16,
}

#[cfg(test)]
mod test {
    use crate::block::{Block, BlockRange, ClientID, ItemContent};
    use crate::lib0::{Decode, Encode, Encoder, EncoderV1, MalformedKind};
    use crate::test_utils::{Blocks, Report, exchange_updates, on_committed};
    use crate::transaction::TransactionMut;
    use crate::update::Update;
    use crate::{
        Any, Delta, Doc, ID, IdSet, In, NodeID, NodeRef, OffsetKind, Options, Out, Snapshot,
        StateVector, Uuid, any, uuid_v4,
    };
    use assert_matches2::assert_matches;
    use std::collections::{BTreeSet, HashSet};
    use std::iter::FromIterator;

    /// Load a subdoc by guid during a transaction.
    fn load_subdoc(txn: &mut TransactionMut, guid: &Uuid) {
        if let Some(mut subdoc) = txn.doc.subdocs.remove(guid) {
            subdoc.load(txn);
            txn.doc.subdocs.insert(guid.clone(), subdoc);
        }
    }

    /// Destroy a subdoc by guid during a transaction.
    fn destroy_subdoc(txn: &mut TransactionMut, guid: &Uuid) {
        if let Some(mut subdoc) = txn.doc.subdocs.remove(guid) {
            subdoc.destroy(Some(txn));
        }
    }

    type SubdocsChange = (Vec<Uuid>, Vec<Uuid>, Vec<Uuid>);

    /// Commits `txn`, returns sorted (added, removed, loaded) subdoc guids or `None` if empty.
    fn commit_subdocs(txn: TransactionMut) -> Option<SubdocsChange> {
        let mut r = Report::new(EncoderV1::new());
        txn.commit(&mut r);
        let sorted = |s: &HashSet<Uuid>| {
            let mut v: Vec<_> = s.iter().cloned().collect();
            v.sort();
            v
        };
        let s = &r.subdocs;
        let e = (sorted(s.added()), sorted(s.removed()), sorted(s.loaded()));
        let empty = e.0.is_empty() && e.1.is_empty() && e.2.is_empty();
        if empty { None } else { Some(e) }
    }

    /// Commits `txn` and returns its lib0 v1 update.
    fn commit_update(txn: TransactionMut) -> Vec<u8> {
        let mut r = Report::new(EncoderV1::new());
        txn.commit(&mut r);
        r.encoder.to_vec()
    }

    #[test]
    fn apply_update_basic_v1() {
        /* Result of calling following code:
        ```javascript
        const doc = new Y.Doc()
        const ytext = doc.getText('type')
        doc.transact(function () {
            for (let i = 0; i < 3; i++) {
                ytext.insert(0, (i % 10).toString())
            }
        })
        const update = Y.encodeStateAsUpdate(doc)
        ```
         */
        let update = &[
            1, 3, 227, 214, 245, 198, 5, 0, 4, 1, 4, 116, 121, 112, 101, 1, 48, 68, 227, 214, 245,
            198, 5, 0, 1, 49, 68, 227, 214, 245, 198, 5, 1, 1, 50, 0,
        ];
        let mut doc = Doc::new();
        let mut txn = doc.transact_mut();
        txn.apply_update(Update::decode_v1(update).unwrap())
            .unwrap();

        let txt = txn.node("type").unwrap();
        let actual = txt.to_string();
        assert_eq!(actual, "210".to_owned());
    }

    #[test]
    fn apply_update_basic_v2() {
        /* Result of calling following code:
        ```javascript
        const doc = new Y.Doc()
        const ytext = doc.getText('type')
        doc.transact(function () {
            for (let i = 0; i < 3; i++) {
                ytext.insert(0, (i % 10).toString())
            }
        })
        const update = Y.encodeStateAsUpdateV2(doc)
        ```
         */
        let update = &[
            0, 0, 6, 195, 187, 207, 162, 7, 1, 0, 2, 0, 2, 3, 4, 0, 68, 11, 7, 116, 121, 112, 101,
            48, 49, 50, 4, 65, 1, 1, 1, 0, 0, 1, 3, 0, 0,
        ];
        let mut doc = Doc::new();
        let mut txn = doc.transact_mut();
        txn.apply_update(Update::decode_v2(update).unwrap())
            .unwrap();

        let txt = txn.node("type").unwrap();
        let actual = txt.to_string();
        assert_eq!(actual, "210".to_owned());
    }

    #[test]
    fn encode_basic() {
        let mut doc = Doc::with_client_id(1490905955);
        let mut t = doc.transact_mut();
        let mut txt = t.node_mut("type").unwrap();
        txt.insert_text(0, "0");
        txt.insert_text(0, "1");
        txt.insert_text(0, "2");

        let encoded = t.encode_state_as_update_v1(&StateVector::default());
        let expected = &[
            1, 3, 227, 214, 245, 198, 5, 0, 4, 1, 4, 116, 121, 112, 101, 1, 48, 68, 227, 214, 245,
            198, 5, 0, 1, 49, 68, 227, 214, 245, 198, 5, 1, 1, 50, 0,
        ];
        assert_eq!(encoded.as_slice(), expected);
    }

    #[test]
    fn integrate() {
        // create new document at A and add some initial text to it
        let mut d1 = Doc::new();
        let mut t1 = d1.transact_mut();
        let mut txt = t1.node_mut("test").unwrap();
        // Question: why YText.insert uses positions of blocks instead of actual cursor positions
        // in text as seen by user?
        txt.insert_text(0, "hello");
        txt.insert_text(5, " ");
        txt.insert_text(6, "world");

        let actual = txt.to_string();
        assert_eq!(actual, "hello world");

        // create document at B
        let mut d2 = Doc::new();
        let mut t2 = d2.transact_mut();
        let sv = t2.state_vector().encode_v1();

        // create an update A->B based on B's state vector
        let mut encoder = EncoderV1::new();
        t1.encode_diff(
            &StateVector::decode_v1(sv.as_slice()).unwrap(),
            &mut encoder,
        );
        let binary = encoder.to_vec();

        // decode an update incoming from A and integrate it at B
        let update = Update::decode_v1(binary.as_slice()).unwrap();
        let (doc, state) = t2.split_mut();
        let pending = update.integrate(doc, state).unwrap();

        assert!(pending.0.is_none());
        assert!(pending.1.is_none());

        // check if B sees the same thing that A does
        let txt = t2.node("test").unwrap();
        let actual = txt.to_string();
        assert_eq!(actual, "hello world");
    }

    #[test]
    fn on_update() {
        let mut counter = 0;
        let mut doc = Doc::new();
        let mut doc2 = Doc::new();
        let mut txn = doc.transact_mut();
        {
            {
                let mut txt = txn.node_mut("test").unwrap();
                txt.insert_text(0, "abc");
            }
            let mut txn2 = doc2.transact_mut();
            let sv = txn2.state_vector().encode_v1();
            let u = txn.encode_diff_v1(&StateVector::decode_v1(sv.as_slice()).unwrap());
            txn2.apply_update(Update::decode_v1(u.as_slice()).unwrap())
                .unwrap();
            let u = Update::decode_v1(&commit_update(txn2)).unwrap();
            for block in Blocks::new(&u.blocks) {
                counter += block.len();
            }
        }
        assert_eq!(counter, 3); // update has been propagated
    }

    #[test]
    #[cfg(feature = "small-client")]
    fn pending_update_integration() {
        let mut doc = Doc::new();

        let updates = [
            vec![
                1, 2, 242, 196, 218, 129, 3, 0, 40, 1, 5, 115, 116, 97, 116, 101, 5, 100, 105, 114,
                116, 121, 1, 121, 40, 1, 7, 99, 111, 110, 116, 101, 120, 116, 4, 112, 97, 116, 104,
                1, 119, 13, 117, 110, 116, 105, 116, 108, 101, 100, 52, 46, 116, 120, 116, 0,
            ],
            vec![
                1, 1, 242, 196, 218, 129, 3, 2, 40, 1, 7, 99, 111, 110, 116, 101, 120, 116, 13,
                108, 97, 115, 116, 95, 109, 111, 100, 105, 102, 105, 101, 100, 1, 119, 27, 50, 48,
                50, 50, 45, 48, 52, 45, 49, 51, 84, 49, 48, 58, 49, 48, 58, 53, 55, 46, 48, 55, 51,
                54, 50, 51, 90, 0,
            ],
            vec![
                1, 2, 242, 196, 218, 129, 3, 3, 4, 1, 6, 115, 111, 117, 114, 99, 101, 1, 97, 168,
                242, 196, 218, 129, 3, 0, 1, 120, 0,
            ],
            vec![
                1, 1, 242, 196, 218, 129, 3, 4, 168, 242, 196, 218, 129, 3, 0, 1, 120, 1, 242, 196,
                218, 129, 3, 1, 0, 1,
            ],
            vec![
                1, 1, 152, 182, 129, 244, 193, 193, 227, 4, 0, 168, 242, 196, 218, 129, 3, 4, 1,
                121, 1, 242, 196, 218, 129, 3, 2, 0, 1, 4, 1,
            ],
            vec![
                1, 2, 242, 196, 218, 129, 3, 5, 132, 242, 196, 218, 129, 3, 3, 1, 98, 168, 152,
                190, 167, 244, 1, 0, 1, 120, 0,
            ],
            vec![
                1, 1, 242, 196, 218, 129, 3, 6, 168, 152, 190, 167, 244, 1, 0, 1, 120, 1, 152, 190,
                167, 244, 1, 1, 0, 1,
            ],
            vec![
                1, 1, 242, 196, 218, 129, 3, 7, 132, 242, 196, 218, 129, 3, 5, 1, 99, 0,
            ],
            vec![
                1, 1, 242, 196, 218, 129, 3, 8, 132, 242, 196, 218, 129, 3, 7, 1, 100, 0,
            ],
        ];

        for u in updates {
            let mut txn = doc.transact_mut();
            let u = Update::decode_v1(u.as_slice()).unwrap();
            println!("integrate pending update: {u:#?}");
            txn.apply_update(u).unwrap();
        }
        let txn = doc.transact();
        let txt = txn.node("source").unwrap();
        assert_eq!(txt.to_string(), "abcd".to_string());
    }

    #[test]
    fn ypy_issue_32() {
        let mut d1 = Doc::with_client_id(1971027812);
        d1.transact_mut().node_mut("source").unwrap().push_text("a");

        let updates = [
            vec![
                1, 2, 201, 210, 153, 56, 0, 40, 1, 5, 115, 116, 97, 116, 101, 5, 100, 105, 114,
                116, 121, 1, 121, 40, 1, 7, 99, 111, 110, 116, 101, 120, 116, 4, 112, 97, 116, 104,
                1, 119, 13, 117, 110, 116, 105, 116, 108, 101, 100, 52, 46, 116, 120, 116, 0,
            ],
            vec![
                1, 1, 201, 210, 153, 56, 2, 168, 201, 210, 153, 56, 0, 1, 120, 1, 201, 210, 153,
                56, 1, 0, 1,
            ],
            vec![
                1, 1, 201, 210, 153, 56, 3, 40, 1, 7, 99, 111, 110, 116, 101, 120, 116, 13, 108,
                97, 115, 116, 95, 109, 111, 100, 105, 102, 105, 101, 100, 1, 119, 27, 50, 48, 50,
                50, 45, 48, 52, 45, 49, 54, 84, 49, 52, 58, 48, 51, 58, 53, 51, 46, 57, 51, 48, 52,
                54, 56, 90, 0,
            ],
            vec![
                1, 1, 201, 210, 153, 56, 4, 168, 201, 210, 153, 56, 2, 1, 121, 1, 201, 210, 153,
                56, 1, 2, 1,
            ],
        ];
        for u in updates {
            let u = Update::decode_v1(&u).unwrap();
            d1.transact_mut().apply_update(u).unwrap();
        }

        let actual = d1.transact().node("source").unwrap().to_string();
        assert_eq!(actual, "a");

        let mut d2 = Doc::new();
        let state_2 = d2.transact().state_vector().encode_v1();
        let update = d1
            .transact()
            .encode_state_as_update_v1(&StateVector::decode_v1(&state_2).unwrap());
        let update = Update::decode_v1(&update).unwrap();
        d2.transact_mut().apply_update(update).unwrap();

        let source_2 = d2.transact().node("source").unwrap().to_string();
        assert_eq!("a", source_2);

        let update = Update::decode_v1(&[
            1, 2, 201, 210, 153, 56, 5, 132, 228, 254, 237, 171, 7, 0, 1, 98, 168, 201, 210, 153,
            56, 4, 1, 120, 0,
        ])
        .unwrap();
        d1.transact_mut().apply_update(update).unwrap();
        let actual = d1.transact().node("source").unwrap().to_string();
        assert_eq!(actual, "ab");

        let mut d3 = Doc::new();
        let state_3 = d3.transact().state_vector().encode_v1();
        let state_3 = StateVector::decode_v1(&state_3).unwrap();
        let update = d1.transact().encode_state_as_update_v1(&state_3);
        let update = Update::decode_v1(&update).unwrap();
        d3.transact_mut().apply_update(update).unwrap();

        let source_3 = d3.transact().node("source").unwrap().to_string();
        assert_eq!("ab", source_3);
    }

    #[test]
    fn observe_transaction_cleanup() {
        // Setup
        let mut doc = Doc::new();
        let mut cleanup = None;
        {
            let mut txn = doc.transact_mut();

            // Update the document
            {
                let mut text = txn.node_mut("test").unwrap();
                text.insert_text(0, "abc");
                text.remove(1, 2);
            }
            // transaction state is cleared on commit, so compare with what a reporter received
            let mut report = CleanupReport::default();
            txn.commit(&mut (
                &mut report,
                on_committed(|t| {
                    let sv = (t.before_state().clone(), t.after_state().clone());
                    cleanup = Some((sv, t.delete_set().clone()))
                }),
            ));
            let ((before_state, after_state), delete_set) = cleanup.unwrap();

            // Compare values
            assert_eq!(before_state, report.before);
            assert_eq!(after_state, report.after);
            assert_eq!(delete_set, report.deletes);
        }
    }

    /// Captures transaction state vectors and delete set.
    #[derive(Default)]
    struct CleanupReport {
        before: StateVector,
        after: StateVector,
        deletes: IdSet,
    }

    impl crate::Reporter for CleanupReport {
        type Encoder = crate::lib0::EncoderV1;

        fn deletes(&mut self) -> Option<&mut IdSet> {
            Some(&mut self.deletes)
        }
        fn before_state(&mut self) -> Option<&mut StateVector> {
            Some(&mut self.before)
        }
        fn after_state(&mut self) -> Option<&mut StateVector> {
            Some(&mut self.after)
        }
    }

    #[test]
    fn partially_duplicated_update() {
        let mut d1 = Doc::with_client_id(1);
        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(0, "hello");
        let u = d1
            .transact()
            .encode_state_as_update_v1(&StateVector::default());

        let mut d2 = Doc::with_client_id(2);
        d2.transact_mut()
            .apply_update(Update::decode_v1(&u).unwrap())
            .unwrap();

        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(5, "world");
        let u = d1
            .transact()
            .encode_state_as_update_v1(&StateVector::default());
        d2.transact_mut()
            .apply_update(Update::decode_v1(&u).unwrap())
            .unwrap();

        let s1 = d1.transact().node("text").unwrap().to_string();
        let s2 = d2.transact().node("text").unwrap().to_string();
        assert_eq!(s1, s2);
    }

    #[test]
    fn incremental_observe_update() {
        const INPUT: &'static str = "hello";

        let mut d1 = Doc::with_client_id(1);
        let mut acc = String::new();
        for c in INPUT.chars() {
            let mut txn = d1.transact_mut();
            txn.node_mut("text").unwrap().push_text(&c.to_string());
            let u = Update::decode_v1(&commit_update(txn)).unwrap();
            for block in u.blocks.into_blocks(false) {
                if let Block::Item(item) = block {
                    if let ItemContent::String(s) = &item.content {
                        // each character is appended in individual transaction 1-by-1,
                        // therefore each update should contain a single string with only
                        // one element
                        acc.push_str(s.as_str());
                    } else {
                        panic!("unexpected content type")
                    }
                }
            }
        }

        assert_eq!(acc.as_str(), INPUT);

        // test incremental deletes
        let mut acc = vec![];
        for _ in 0..INPUT.len() as u32 {
            let mut txn = d1.transact_mut();
            txn.node_mut("text").unwrap().remove(0, 1);
            let u = Update::decode_v1(&commit_update(txn)).unwrap();
            for (&client_id, range) in u.delete_set.iter() {
                if client_id == ClientID::new(1) {
                    for r in range.iter() {
                        acc.push(r.clone());
                    }
                }
            }
        }

        let expected = vec![(0..1), (1..2), (2..3), (3..4), (4..5)];
        assert_eq!(&acc, &expected);
    }

    #[test]
    fn ycrdt_issue_174() {
        let mut doc = Doc::new();
        let bin = &[
            0, 0, 11, 176, 133, 128, 149, 31, 205, 190, 199, 196, 21, 7, 3, 0, 3, 5, 0, 17, 168, 1,
            8, 0, 40, 0, 8, 0, 40, 0, 8, 0, 40, 0, 33, 1, 39, 110, 91, 49, 49, 49, 114, 111, 111,
            116, 105, 51, 50, 114, 111, 111, 116, 115, 116, 114, 105, 110, 103, 114, 111, 111, 116,
            97, 95, 108, 105, 115, 116, 114, 111, 111, 116, 97, 95, 109, 97, 112, 114, 111, 111,
            116, 105, 51, 50, 95, 108, 105, 115, 116, 114, 111, 111, 116, 105, 51, 50, 95, 109, 97,
            112, 114, 111, 111, 116, 115, 116, 114, 105, 110, 103, 95, 108, 105, 115, 116, 114,
            111, 111, 116, 115, 116, 114, 105, 110, 103, 95, 109, 97, 112, 65, 1, 4, 3, 4, 6, 4, 6,
            4, 5, 4, 8, 4, 7, 4, 11, 4, 10, 3, 0, 5, 1, 6, 0, 1, 0, 1, 0, 1, 2, 65, 8, 2, 8, 0,
            125, 2, 119, 5, 119, 111, 114, 108, 100, 118, 2, 1, 98, 119, 1, 97, 1, 97, 125, 1, 118,
            2, 1, 98, 119, 1, 98, 1, 97, 125, 2, 125, 1, 125, 2, 119, 1, 97, 119, 1, 98, 8, 0, 1,
            141, 223, 163, 226, 10, 1, 0, 1,
        ];
        let update = Update::decode_v2(bin).unwrap();
        doc.transact_mut().apply_update(update).unwrap();

        let actual = doc.transact().node("root").unwrap().to_json();
        let expected = Any::from_json(
            r#"{
              "attrs": {
                "string": "world",
                "a_list": { "children": [{"b": "a", "a": 1}] },
                "i32_map": { "attrs": {"1": 2} },
                "a_map": {"attrs":{
                  "1": {"a": 2, "b": "b"}
                }},
                "string_list": { "children": ["a"] },
                "i32": 2,
                "string_map": { "attrs": {"1": "b"} },
                "i32_list": { "children": [1] }
              }
            }"#,
        )
        .unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn snapshots_splitting_text() {
        let mut options = Options::with_client_id(ClientID::new(1));
        options.skip_gc = true;

        let mut d1 = Doc::with_options(options);
        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(0, "hello");
        let snapshot = d1.transact_mut().snapshot();
        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(5, "_world");

        let mut encoder = EncoderV1::new();
        d1.transact_mut()
            .encode_state_from_snapshot(&snapshot, &mut encoder)
            .unwrap();
        let update = Update::decode_v1(&encoder.to_vec()).unwrap();

        let mut d2 = Doc::with_client_id(2);
        d2.transact_mut().apply_update(update).unwrap();

        let actual = d2.transact().node("text").unwrap().to_string();
        assert_eq!(actual, "hello");
    }

    #[test]
    fn snapshot_splitting_text_after_first_char() {
        // https://github.com/y-crdt/y-crdt/issues/771
        let mut options = Options::with_client_id(ClientID::new(1));
        options.skip_gc = true;

        let mut d1 = Doc::with_options(options);
        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(0, "h");
        let snapshot = d1.transact_mut().snapshot();
        d1.transact_mut()
            .node_mut("text")
            .unwrap()
            .insert_text(1, "llo");

        let mut encoder = EncoderV1::new();
        d1.transact_mut()
            .encode_state_from_snapshot(&snapshot, &mut encoder)
            .unwrap();
        let update = Update::decode_v1(&encoder.to_vec()).unwrap();

        let mut d2 = Doc::with_client_id(2);
        d2.transact_mut().apply_update(update).unwrap();

        let actual = d2.transact().node("text").unwrap().to_string();
        assert_eq!(actual, "h");
    }

    /// Encodes `snapshot` from `doc` as a v1 and as a v2 update, decodes each and applies it
    /// to a fresh document.
    fn docs_from_snapshot(doc: &Doc, snapshot: &Snapshot) -> [Doc; 2] {
        use crate::updates::encoder::EncoderV2;
        let mut v1 = EncoderV1::new();
        doc.transact()
            .encode_state_from_snapshot(snapshot, &mut v1)
            .unwrap();
        let mut v2 = EncoderV2::new();
        doc.transact()
            .encode_state_from_snapshot(snapshot, &mut v2)
            .unwrap();
        [
            Update::decode_v1(&v1.to_vec()).unwrap(),
            Update::decode_v2(&v2.to_vec()).unwrap(),
        ]
        .map(|update| {
            let restored = Doc::with_client_id(2);
            restored.transact_mut().apply_update(update).unwrap();
            restored
        })
    }

    #[test]
    fn snapshot_clock_inside_array_block_with_right_origin() {
        // https://github.com/y-crdt/y-crdt/issues/696
        let doc = Doc::with_options(Options {
            client_id: ClientID::new(1),
            skip_gc: true,
            ..Options::default()
        });
        let array = doc.get_or_insert_array("array");
        array.insert(&mut doc.transact_mut(), 0, 1); // 1#0
        array.insert(&mut doc.transact_mut(), 0, 2); // 1#1, right origin 1#0
        let snapshot = doc.transact().snapshot();
        assert_eq!(array.to_json(&doc.transact()), Any::from(vec![2, 1]));
        // 1#2 has origin 1#1 and right origin 1#0, so it merges into the block of 1#1
        // and the snapshot clock now falls inside that block.
        array.insert(&mut doc.transact_mut(), 1, 3);

        for restored in docs_from_snapshot(&doc, &snapshot) {
            let array = restored.get_or_insert_array("array");
            assert_eq!(array.to_json(&restored.transact()), Any::from(vec![2, 1]));
            assert_eq!(
                restored.transact().state_vector(),
                StateVector::from_iter([(ClientID::new(1), 2)])
            );
        }
    }

    #[test]
    fn snapshot_clock_inside_text_block_with_right_origin() {
        // https://github.com/y-crdt/y-crdt/issues/696
        // (base, first, first_at, later_at, expected, clock): `first` is inserted into `base`,
        // then the snapshot is taken, then "Y" at `later_at` merges into the block of `first`,
        // so the snapshot clock falls inside that block.
        for (base, first, first_at, later_at, expected, clock) in [
            // The block of `first` has right origin 1#0 and no origin: one-unit and two-unit slices.
            ("abc", "X", 0, 1, "Xabc", 4),
            ("abc", "XZ", 0, 2, "XZabc", 5),
            // The block of `first` has origin 1#0 ('a') and right origin 1#1 ('c').
            ("ac", "X", 1, 2, "aXc", 3),
        ] {
            let doc = Doc::with_options(Options {
                client_id: ClientID::new(1),
                skip_gc: true,
                ..Options::default()
            });
            let txt = doc.get_or_insert_text("text");
            txt.insert(&mut doc.transact_mut(), 0, base);
            txt.insert(&mut doc.transact_mut(), first_at, first);
            let snapshot = doc.transact().snapshot();
            assert_eq!(txt.get_string(&doc.transact()), expected);
            txt.insert(&mut doc.transact_mut(), later_at, "Y");

            for restored in docs_from_snapshot(&doc, &snapshot) {
                let txt = restored.get_or_insert_text("text");
                assert_eq!(txt.get_string(&restored.transact()), expected);
                assert_eq!(
                    restored.transact().state_vector(),
                    StateVector::from_iter([(ClientID::new(1), clock)])
                );
            }
        }
    }

    #[test]
    fn snapshot_non_splitting_text() {
        let mut options = Options::default();
        options.skip_gc = true;

        let mut doc = Doc::with_options(options.clone().into());

        let mut txn = doc.transact_mut();
        {
            let mut txt = txn.node_mut("name").unwrap();
            txt.insert_text(0, "Lucas");
        }
        drop(txn);

        let txn = doc.transact();
        let snapshot = txn.snapshot();

        let mut encoder = EncoderV1::new();
        txn.encode_state_from_snapshot(&snapshot, &mut encoder)
            .unwrap();
        let state_diff = encoder.to_vec();

        let mut remote_doc = Doc::with_options(options);
        let mut txn = remote_doc.transact_mut();
        let update = Update::decode_v1(&state_diff).unwrap();
        txn.apply_update(update).unwrap();

        let actual = txn.node("name").unwrap().to_string();

        assert_eq!(actual, "Lucas");
    }

    #[test]
    fn yrb_issue_45() {
        let diffs: Vec<Vec<u8>> = vec![
            vec![
                1, 3, 197, 134, 244, 186, 10, 0, 7, 1, 7, 100, 101, 102, 97, 117, 108, 116, 3, 9,
                112, 97, 114, 97, 103, 114, 97, 112, 104, 7, 0, 197, 134, 244, 186, 10, 0, 6, 4, 0,
                197, 134, 244, 186, 10, 1, 1, 115, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 3, 132, 197, 134, 244, 186, 10, 2, 3, 227, 129, 149,
                1, 197, 134, 244, 186, 10, 1, 2, 1,
            ],
            vec![
                1, 4, 197, 134, 244, 186, 10, 0, 7, 1, 7, 100, 101, 102, 97, 117, 108, 116, 3, 9,
                112, 97, 114, 97, 103, 114, 97, 112, 104, 7, 0, 197, 134, 244, 186, 10, 0, 6, 1, 0,
                197, 134, 244, 186, 10, 1, 1, 132, 197, 134, 244, 186, 10, 2, 3, 227, 129, 149, 1,
                197, 134, 244, 186, 10, 1, 2, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 4, 132, 197, 134, 244, 186, 10, 3, 1, 120, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 5, 132, 197, 134, 244, 186, 10, 4, 3, 227, 129, 129,
                1, 197, 134, 244, 186, 10, 1, 4, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 6, 132, 197, 134, 244, 186, 10, 5, 1, 107, 0,
            ],
            vec![
                1, 2, 197, 134, 244, 186, 10, 4, 129, 197, 134, 244, 186, 10, 3, 1, 132, 197, 134,
                244, 186, 10, 4, 3, 227, 129, 129, 1, 197, 134, 244, 186, 10, 1, 4, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 7, 132, 197, 134, 244, 186, 10, 6, 3, 227, 129, 147,
                1, 197, 134, 244, 186, 10, 1, 6, 1,
            ],
            vec![
                1, 2, 197, 134, 244, 186, 10, 6, 129, 197, 134, 244, 186, 10, 5, 1, 132, 197, 134,
                244, 186, 10, 6, 3, 227, 129, 147, 1, 197, 134, 244, 186, 10, 1, 6, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 8, 132, 197, 134, 244, 186, 10, 7, 1, 114, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 9, 132, 197, 134, 244, 186, 10, 8, 3, 227, 130, 140,
                1, 197, 134, 244, 186, 10, 1, 8, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 8, 132, 197, 134, 244, 186, 10, 7, 1, 114, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 10, 132, 197, 134, 244, 186, 10, 9, 1, 107, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 11, 132, 197, 134, 244, 186, 10, 10, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 10, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 12, 132, 197, 134, 244, 186, 10, 11, 1, 114, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 13, 132, 197, 134, 244, 186, 10, 12, 3, 227, 130,
                137, 1, 197, 134, 244, 186, 10, 1, 12, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 9, 132, 197, 134, 244, 186, 10, 8, 3, 227, 130, 140,
                1, 197, 134, 244, 186, 10, 1, 8, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 10, 132, 197, 134, 244, 186, 10, 9, 1, 107, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 11, 132, 197, 134, 244, 186, 10, 10, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 10, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 12, 132, 197, 134, 244, 186, 10, 11, 1, 114, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 14, 132, 197, 134, 244, 186, 10, 13, 1, 98, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 16, 132, 197, 134, 244, 186, 10, 15, 1, 103, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 15, 132, 197, 134, 244, 186, 10, 14, 3, 227, 129,
                176, 1, 197, 134, 244, 186, 10, 1, 14, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 17, 132, 197, 134, 244, 186, 10, 16, 3, 227, 129,
                144, 1, 197, 134, 244, 186, 10, 1, 16, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 17, 132, 197, 134, 244, 186, 10, 16, 3, 227, 129,
                144, 1, 197, 134, 244, 186, 10, 1, 16, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 18, 132, 197, 134, 244, 186, 10, 17, 6, 227, 131,
                144, 227, 130, 176, 1, 197, 134, 244, 186, 10, 2, 15, 1, 17, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 20, 132, 197, 134, 244, 186, 10, 19, 1, 103, 0,
            ],
            vec![
                1, 3, 197, 134, 244, 186, 10, 13, 132, 197, 134, 244, 186, 10, 12, 3, 227, 130,
                137, 129, 197, 134, 244, 186, 10, 13, 1, 132, 197, 134, 244, 186, 10, 14, 4, 227,
                129, 176, 103, 1, 197, 134, 244, 186, 10, 2, 12, 1, 14, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 21, 132, 197, 134, 244, 186, 10, 20, 3, 227, 129,
                140, 1, 197, 134, 244, 186, 10, 1, 20, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 23, 132, 197, 134, 244, 186, 10, 22, 3, 227, 129,
                170, 1, 197, 134, 244, 186, 10, 1, 22, 1,
            ],
            vec![
                1, 3, 197, 134, 244, 186, 10, 18, 132, 197, 134, 244, 186, 10, 17, 6, 227, 131,
                144, 227, 130, 176, 129, 197, 134, 244, 186, 10, 19, 1, 132, 197, 134, 244, 186,
                10, 20, 3, 227, 129, 140, 1, 197, 134, 244, 186, 10, 3, 15, 1, 17, 1, 20, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 24, 132, 197, 134, 244, 186, 10, 23, 3, 227, 129,
                132, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 22, 132, 197, 134, 244, 186, 10, 21, 1, 110, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 26, 132, 197, 134, 244, 186, 10, 25, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 25, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 25, 132, 197, 134, 244, 186, 10, 24, 1, 107, 0,
            ],
            vec![
                1, 4, 197, 134, 244, 186, 10, 22, 129, 197, 134, 244, 186, 10, 21, 1, 132, 197,
                134, 244, 186, 10, 22, 6, 227, 129, 170, 227, 129, 132, 129, 197, 134, 244, 186,
                10, 24, 1, 132, 197, 134, 244, 186, 10, 25, 3, 227, 129, 139, 1, 197, 134, 244,
                186, 10, 2, 22, 1, 25, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 27, 132, 197, 134, 244, 186, 10, 26, 1, 100, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 28, 132, 197, 134, 244, 186, 10, 27, 3, 227, 129,
                169, 1, 197, 134, 244, 186, 10, 1, 27, 1,
            ],
            vec![
                1, 2, 197, 134, 244, 186, 10, 27, 129, 197, 134, 244, 186, 10, 26, 1, 132, 197,
                134, 244, 186, 10, 27, 3, 227, 129, 169, 1, 197, 134, 244, 186, 10, 1, 27, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 29, 132, 197, 134, 244, 186, 10, 28, 3, 227, 129,
                134, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 30, 132, 197, 134, 244, 186, 10, 29, 1, 107, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 29, 132, 197, 134, 244, 186, 10, 28, 3, 227, 129,
                134, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 31, 132, 197, 134, 244, 186, 10, 30, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 30, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 30, 132, 197, 134, 244, 186, 10, 29, 1, 107, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 31, 132, 197, 134, 244, 186, 10, 30, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 30, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 32, 135, 197, 134, 244, 186, 10, 0, 3, 9, 112, 97,
                114, 97, 103, 114, 97, 112, 104, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 32, 135, 197, 134, 244, 186, 10, 0, 3, 9, 112, 97,
                114, 97, 103, 114, 97, 112, 104, 0,
            ],
            vec![
                1, 2, 197, 134, 244, 186, 10, 33, 7, 0, 197, 134, 244, 186, 10, 32, 6, 4, 0, 197,
                134, 244, 186, 10, 33, 1, 107, 0,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 35, 132, 197, 134, 244, 186, 10, 34, 3, 227, 129,
                139, 1, 197, 134, 244, 186, 10, 1, 34, 1,
            ],
            vec![
                1, 1, 197, 134, 244, 186, 10, 36, 132, 197, 134, 244, 186, 10, 35, 1, 107, 0,
            ],
        ];

        let mut doc = Doc::new();
        let mut txn = doc.transact_mut();
        for diff in diffs {
            let u = Update::decode_v1(diff.as_slice()).unwrap();
            txn.apply_update(u).unwrap();
        }
    }

    // TODO(unified-api): depends on typed root casts (TextRef/ArrayRef/MapRef/Xml*) not yet in new API
    #[test]
    fn root_refs() {
        let mut doc = Doc::new();
        let mut refs: HashSet<_> = HashSet::from_iter(["text", "array", "map", "xml_elem"]);
        {
            let mut txn = doc.transact_mut();
            for &name in refs.iter() {
                txn.node_mut(name);
            }
        }

        let txn = doc.transact();
        for (key, _) in txn.root_refs() {
            assert!(refs.remove(key));
        }
        assert!(refs.is_empty());
    }

    // TODO(unified-api): depends on nested ArrayPrelim + cast::<ArrayRef> not yet in new API
    #[test]
    fn integrate_block_with_parent_gc() {
        let mut d1 = Doc::with_client_id(1);
        let mut d2 = Doc::with_client_id(2);
        let mut d3 = Doc::with_client_id(3);

        {
            let mut t1 = d1.transact_mut();
            let mut root = t1.node_mut("array").unwrap();
            root.push_back(Delta::new().insert("A".to_string()));
        }

        exchange_updates(&mut [&mut d1, &mut d2, &mut d3]);

        {
            let mut t2 = d2.transact_mut();
            let mut root = t2.node_mut("array").unwrap();
            root.remove(0, 1);
            d1.transact_mut()
                .apply_update(Update::decode_v1(&t2.encode_update_v1()).unwrap())
                .unwrap();
        }

        {
            let mut t3 = d3.transact_mut();
            let root = t3.node_mut("array").unwrap();
            let a3 = root.get(0).unwrap().node_id().unwrap();
            let mut a3 = t3.node_mut(a3).unwrap();
            a3.push_back("B".to_string());
            // D1 got update which already removed a3, but this must not cause panic
            d1.transact_mut()
                .apply_update(Update::decode_v1(&t3.encode_update_v1()).unwrap())
                .unwrap();
        }

        exchange_updates(&mut [&mut d1, &mut d2, &mut d3]);

        let r1 = d1.transact().node("array").unwrap().to_json();
        let r2 = d2.transact().node("array").unwrap().to_json();
        let r3 = d3.transact().node("array").unwrap().to_json();

        assert_eq!(r1, r2);
        assert_eq!(r2, r3);
        assert_eq!(r3, r1);
    }

    #[test]
    fn subdoc() {
        let mut doc = Doc::with_client_id(1);
        let uuid_a: Uuid = "A".into();
        let doc_a = Doc::with_options({
            let mut o = Options::default();
            o.guid = uuid_a.clone();
            o
        });
        let actual = {
            let mut txn = doc.transact_mut();
            txn.node_mut("mysubdocs")
                .unwrap()
                .insert_attr("a", In::from(doc_a));
            load_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(
            actual,
            Some((vec![uuid_a.clone()], vec![], vec![uuid_a.clone()]).into())
        );

        let actual = {
            let mut txn = doc.transact_mut();
            load_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(actual, None);

        let actual = {
            let mut txn = doc.transact_mut();
            destroy_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(
            actual,
            Some((vec![uuid_a.clone()], vec![uuid_a.clone()], vec![]))
        );

        let actual = {
            let mut txn = doc.transact_mut();
            load_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(actual, Some((vec![], vec![], vec![uuid_a.clone()])));

        let doc_b = Doc::with_options({
            let mut o = Options::default();
            o.guid = uuid_a.clone();
            o.should_load = false;
            o
        });
        let mut txn = doc.transact_mut();
        txn.node_mut("mysubdocs")
            .unwrap()
            .insert_attr("b", In::from(doc_b));
        let actual = commit_subdocs(txn);
        assert_eq!(actual, Some((vec![uuid_a.clone()], vec![], vec![])));

        let actual = {
            let mut txn = doc.transact_mut();
            load_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(actual, Some((vec![], vec![], vec![uuid_a.clone()])));

        let uuid_c: Uuid = "C".into();
        let doc_c = Doc::with_options({
            let mut o = Options::default();
            o.guid = uuid_c.clone();
            o
        });
        let actual = {
            let mut txn = doc.transact_mut();
            txn.node_mut("mysubdocs")
                .unwrap()
                .insert_attr("c", In::from(doc_c));
            load_subdoc(&mut txn, &uuid_c);
            commit_subdocs(txn)
        };
        assert_eq!(
            actual,
            Some((vec![uuid_c.clone()], vec![], vec![uuid_c.clone()]))
        );

        let guids: BTreeSet<_> = doc.transact().subdoc_guids().cloned().collect();
        assert_eq!(guids, BTreeSet::from([uuid_a.clone(), uuid_c.clone()]));

        let data = doc
            .transact()
            .encode_state_as_update_v1(&StateVector::default());

        let mut doc2 = Doc::new();
        let update = Update::decode_v1(&data).unwrap();
        let mut txn = doc2.transact_mut();
        txn.apply_update(update).unwrap();
        let actual = commit_subdocs(txn);
        // In the new architecture, subdocs index is HashMap<Uuid, ItemPtr> and
        // added is HashSet<Uuid>, so duplicate guids collapse to a single entry.
        assert_eq!(
            actual,
            Some((vec![uuid_a.clone(), uuid_c.clone()], vec![], vec![]))
        );

        let actual = {
            let mut txn = doc2.transact_mut();
            load_subdoc(&mut txn, &uuid_a);
            commit_subdocs(txn)
        };
        assert_eq!(actual, Some((vec![], vec![], vec![uuid_a.clone()])));

        let guids: BTreeSet<_> = doc2.transact().subdoc_guids().cloned().collect();
        assert_eq!(guids, BTreeSet::from([uuid_a.clone(), uuid_c.clone()]));
        let actual = {
            let mut txn = doc2.transact_mut();
            txn.node_mut("mysubdocs").unwrap().remove_attr("a");
            commit_subdocs(txn)
        };
        assert_eq!(actual, Some((vec![], vec![uuid_a.clone()], vec![])));

        let mut guids: Vec<_> = doc2.transact().subdoc_guids().cloned().collect();
        guids.sort();
        // In the new architecture, subdocs index is HashMap<Uuid, ItemPtr>.
        // Removing map entry "a" removes guid "A" from the index entirely,
        // even though "b" also has guid "A", because the index only stores
        // one ItemPtr per guid.
        assert_eq!(guids, vec![uuid_c.clone()]);
    }

    /// A standalone document with `text` in its root node `text`.
    fn doc_with_text(text: &str) -> Doc {
        let mut doc = Doc::new();
        doc.transact_mut().node_mut("text").unwrap().push_text(text);
        doc
    }

    /// Content of the root node `text` of a subdocument `guid`.
    fn subdoc_text(doc: &Doc, guid: &Uuid) -> String {
        let subdoc = doc.subdocs().find(|d| d.guid() == guid).unwrap();
        assert!(subdoc.is_subdoc());
        let txn = subdoc.transact();
        txn.node("text").map(|n| n.to_string()).unwrap_or_default()
    }

    #[test]
    fn inserted_subdoc_retains_content() {
        let mut doc = Doc::with_client_id(1);
        let in_array = doc_with_text("array");
        let in_attr = doc_with_text("attribute");
        let in_delta = doc_with_text("delta");
        let guids = [in_array.guid(), in_attr.guid(), in_delta.guid()].map(Uuid::clone);
        {
            let mut txn = doc.transact_mut();
            let mut docs = txn.node_mut("docs").unwrap();
            docs.insert(0, in_array);
            docs.insert_attr("a", in_attr);
            let nested = Delta::new().insert(in_delta);
            docs.apply_delta(
                Delta::new()
                    .retain(1)
                    .insert(In::Node(Box::new(nested), None)),
            );
        }
        assert_eq!(subdoc_text(&doc, &guids[0]), "array");
        assert_eq!(subdoc_text(&doc, &guids[1]), "attribute");
        assert_eq!(subdoc_text(&doc, &guids[2]), "delta");
    }

    #[test]
    fn inserted_subdoc_stays_editable() {
        let mut doc = Doc::with_client_id(1);
        let subdoc = doc_with_text("hello");
        let guid = subdoc.guid().clone();
        doc.transact_mut()
            .node_mut("docs")
            .unwrap()
            .insert(0, subdoc);
        let subdoc = doc.subdocs_mut().find(|d| d.guid() == &guid).unwrap();
        subdoc
            .transact_mut()
            .node_mut("text")
            .unwrap()
            .push_text(" world");
        assert_eq!(subdoc_text(&doc, &guid), "hello world");
    }

    #[test]
    fn inserted_subdoc_keeps_address() {
        let mut doc = Doc::with_client_id(1);
        let subdoc = Box::new(doc_with_text("hello"));
        let guid = subdoc.guid().clone();
        let addr: *const Doc = &*subdoc;
        {
            let mut txn = doc.transact_mut();
            let mut docs = txn.node_mut("docs").unwrap();
            docs.insert(0, In::Doc(subdoc));
            for i in 1..100 {
                docs.insert(i, Doc::new()); // grows the subdocs map
            }
        }
        let subdoc = doc.subdocs().find(|d| d.guid() == &guid).unwrap();
        assert!(std::ptr::eq(subdoc, addr));
    }

    #[test]
    fn subdoc_load_edge_cases() {
        let mut doc = Doc::with_client_id(1);
        let subdoc_1 = Doc::new();
        let uuid_1 = subdoc_1.guid().clone();

        let last_event = {
            let mut txn = doc.transact_mut();
            txn.node_mut("test").unwrap().insert(0, In::from(subdoc_1));
            let subdoc_ref = txn.doc.subdoc(&uuid_1).unwrap();
            assert!(subdoc_ref.should_load());
            assert!(!subdoc_ref.auto_load());
            commit_subdocs(txn)
        };
        assert_eq!(
            last_event,
            Some((vec![uuid_1.clone()], vec![], vec![uuid_1.clone()]).into())
        );

        // destroy and check whether lastEvent adds it again to added (it shouldn't)
        let destroyed = {
            let mut txn = doc.transact_mut();
            destroy_subdoc(&mut txn, &uuid_1);
            commit_subdocs(txn)
        };
        // After destroy, a new subdoc is created for the same item.
        // Get the uuid of the replacement subdoc.
        let uuid_2 = {
            let txn = doc.transact();
            let out = txn.node("test").unwrap().get(0).unwrap();
            match out {
                crate::Out::Doc(uuid) => uuid,
                _ => panic!("expected YDoc"),
            }
        };

        let last_event = destroyed;
        assert_eq!(
            last_event,
            Some((vec![uuid_2.clone()], vec![uuid_2.clone()], vec![]).into())
        );

        // load
        let last_event = {
            let mut txn = doc.transact_mut();
            load_subdoc(&mut txn, &uuid_2);
            commit_subdocs(txn)
        };
        assert_eq!(last_event, Some((vec![], vec![], vec![uuid_2.clone()])));

        // apply from remote
        let mut doc2 = Doc::with_client_id(2);
        let u = Update::decode_v1(
            &doc.transact()
                .encode_state_as_update_v1(&StateVector::default()),
        );
        let remote = {
            let mut txn = doc2.transact_mut();
            txn.apply_update(u.unwrap()).unwrap();
            commit_subdocs(txn)
        };
        let uuid_3 = {
            let txn = doc2.transact();
            match txn.node("test").unwrap().get(0).unwrap() {
                crate::Out::Doc(uuid) => uuid,
                _ => panic!("expected YDoc"),
            }
        };
        {
            let subdoc_ref = doc2.subdoc(&uuid_3).unwrap();
            assert!(!subdoc_ref.should_load());
            assert!(!subdoc_ref.auto_load());
        }
        let last_event = remote;
        assert_eq!(last_event, Some((vec![uuid_3.clone()], vec![], vec![])));

        // load
        let last_event = {
            let mut txn = doc2.transact_mut();
            load_subdoc(&mut txn, &uuid_3);
            assert!(txn.doc.subdoc(&uuid_3).unwrap().should_load());
            commit_subdocs(txn)
        };
        assert_eq!(last_event, Some((vec![], vec![], vec![uuid_3.clone()])));
    }

    #[test]
    fn subdoc_auto_load_edge_cases() {
        let mut doc = Doc::with_client_id(1);
        let subdoc_1 = Doc::with_options({
            let mut o = Options::default();
            o.auto_load = true;
            o
        });
        let uuid_1 = subdoc_1.guid().clone();

        let inserted = {
            let mut txn = doc.transact_mut();
            txn.node_mut("test").unwrap().insert(0, In::from(subdoc_1));
            commit_subdocs(txn)
        };
        {
            let subdoc_ref = doc.subdoc(&uuid_1).unwrap();
            assert!(subdoc_ref.should_load());
            assert!(subdoc_ref.auto_load());
        }

        let last_event = inserted;
        assert_eq!(
            last_event,
            Some((vec![uuid_1.clone()], vec![], vec![uuid_1.clone()]))
        );

        // destroy and check whether lastEvent adds it again to added (it shouldn't)
        let destroyed = {
            let mut txn = doc.transact_mut();
            destroy_subdoc(&mut txn, &uuid_1);
            commit_subdocs(txn)
        };

        let uuid_2 = {
            let txn = doc.transact();
            match txn.node("test").unwrap().get(0).unwrap() {
                Out::Doc(uuid) => uuid,
                _ => panic!("expected YDoc"),
            }
        };

        let last_event = destroyed;
        assert_eq!(
            last_event,
            Some((vec![uuid_2.clone()], vec![uuid_2.clone()], vec![]))
        );

        let last_event = {
            let mut txn = doc.transact_mut();
            load_subdoc(&mut txn, &uuid_2);
            commit_subdocs(txn)
        };
        assert_eq!(last_event, Some((vec![], vec![], vec![uuid_2.clone()])));

        // apply from remote
        let mut doc2 = Doc::with_client_id(2);
        let u = Update::decode_v1(
            &doc.transact()
                .encode_state_as_update_v1(&StateVector::default()),
        );
        let remote = {
            let mut txn = doc2.transact_mut();
            txn.apply_update(u.unwrap()).unwrap();
            commit_subdocs(txn)
        };
        let uuid_3 = {
            let txn = doc2.transact();
            match txn.node("test").unwrap().get(0).unwrap() {
                crate::Out::Doc(uuid) => uuid,
                _ => panic!("expected YDoc"),
            }
        };
        {
            let subdoc_ref = doc2.subdoc(&uuid_3).unwrap();
            assert!(subdoc_ref.should_load());
            assert!(subdoc_ref.auto_load());
        }
        let last_event = remote;
        assert_eq!(
            last_event,
            Some((vec![uuid_3.clone()], vec![], vec![uuid_3.clone()]))
        );
    }

    #[test]
    fn apply_snapshot_updates() {
        let update = {
            let mut doc = Doc::with_options(Options {
                client_id: ClientID::new(1),
                skip_gc: true,
                offset_kind: OffsetKind::Utf16,
                ..Options::default()
            });
            let mut txn = doc.transact_mut();
            txn.node_mut("test").unwrap().insert_text(0, "hello");

            let snap = txn.snapshot();

            txn.node_mut("test").unwrap().insert_text(5, " world");

            let mut encoder = EncoderV1::new();
            txn.encode_state_from_snapshot(&snap, &mut encoder).unwrap();
            encoder.to_vec()
        };

        let mut doc = Doc::with_client_id(1);
        let mut txn = doc.transact_mut();
        txn.apply_update(Update::decode_v1(&update).unwrap())
            .unwrap();
        let str = txn.node("test").unwrap().to_string();
        assert_eq!(&str, "hello");
    }

    #[test]
    fn out_of_order_updates() {
        let mut updates = vec![];

        let mut d1 = Doc::new();
        let mut insert = |key: &str, value: Any| {
            let mut txn = d1.transact_mut();
            txn.node_mut("map").unwrap().insert_attr(key, value);
            updates.push(Update::decode_v1(&commit_update(txn)).unwrap());
        };
        insert("a", 1.into()); // U1: 'a' => 1
        insert("a", 1.1.into()); // U2: 'a' => 1.1
        insert("b", 2.into()); // U3: 'b' => 2

        assert_eq!(
            d1.transact().node("map").unwrap().to_json(),
            any!({"attrs": {"a": 1.1, "b": 2}})
        );

        let mut d2 = Doc::new();

        {
            let u3 = updates.pop().unwrap(); // 'b' => 2
            let u2 = updates.pop().unwrap(); // 'a' => 1.1
            let u1 = updates.pop().unwrap(); // 'a' => 1
            let mut txn = d2.transact_mut();

            txn.apply_update(u1).unwrap(); // apply: 'a' => 1
            assert_eq!(
                txn.node("map").unwrap().to_json(),
                any!({"attrs": {"a": 1}})
            );

            txn.apply_update(u3).unwrap(); // apply: 'b' => 2 (it's ok, we insert a skip for u2)
            assert_eq!(
                txn.node("map").unwrap().to_json(),
                any!({"attrs": {"a": 1, "b": 2}})
            );

            txn.apply_update(u2).unwrap(); // apply: 'a' => 1.1
            assert_eq!(
                txn.node("map").unwrap().to_json(),
                any!({"attrs": {"a": 1.1, "b": 2}})
            );
        }
    }

    #[test]
    fn out_of_order_updates_replay_pending_when_skip_is_filled() {
        let mut d1 = Doc::with_client_id(1);
        let mut insert = |name: &str, index: u32, chunk: &str| {
            let mut txn = d1.transact_mut();
            txn.node_mut(name).unwrap().insert_text(index, chunk);
            txn.encode_update_v1()
        };
        let updates = [
            insert("a", 0, "A"), // U1: A (1#0)
            insert("a", 1, "B"), // U2: B (1#1), depends on U1
            insert("b", 0, "C"), // U3: C (1#2), independent
        ];

        // For U2 -> U3 -> U1: U2 is pending, U3 is integrated behind a skip over 1#0..1#1,
        // then U1 fills that skip without advancing client's clock. U2 must still be applied.
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let mut d2 = Doc::with_client_id(2);
            let mut txn = d2.transact_mut();
            for i in order {
                txn.apply_update(Update::decode_v1(&updates[i]).unwrap())
                    .unwrap();
            }
            assert_eq!(
                txn.node("a").unwrap().to_string(),
                "AB",
                "order: {:?}",
                order
            );
            assert_eq!(
                txn.node("b").unwrap().to_string(),
                "C",
                "order: {:?}",
                order
            );
            assert!(!txn.has_missing_updates(), "order: {:?}", order);
        }
    }

    #[test]
    fn failed_retry_keeps_pending_update_dependencies() {
        let mut d1 = Doc::with_client_id(1);
        let mut d2 = Doc::with_client_id(2);
        let mut d3 = Doc::with_client_id(3);
        let insert_after = |doc: &mut Doc, after: &str, chunk: &str| {
            let mut txn = doc.transact_mut();
            let mut txt = txn.node_mut("t").unwrap();
            let index = txt
                .to_string()
                .find(after)
                .map_or(0, |i| (i + after.len()) as u32);
            txt.insert_text(index, chunk);
            let mut r = Report::new(EncoderV1::new());
            txn.commit(&mut r);
            r.encoder.to_vec()
        };
        let apply = |doc: &mut Doc, updates: &[&Vec<u8>]| {
            let mut txn = doc.transact_mut();
            for u in updates {
                txn.apply_update(Update::decode_v1(u).unwrap()).unwrap();
            }
        };

        let a = insert_after(&mut d2, "", "a"); // 2#0
        apply(&mut d1, &[&a]);
        let b = insert_after(&mut d1, "a", "b"); // 1#0, waits for a
        let c = insert_after(&mut d1, "b", "c"); // 1#1, never delivered
        let x = insert_after(&mut d3, "", "x"); // 3#0, never delivered
        apply(&mut d2, &[&x]);
        let y = insert_after(&mut d2, "x", "y"); // 2#1, waits for x forever
        apply(&mut d3, &[&a, &b, &c]);
        let z = insert_after(&mut d3, "c", "z"); // 3#1, waits for c forever

        for order in [[&a, &b, &y, &z], [&b, &y, &z, &a]] {
            let mut d4 = Doc::with_client_id(4);
            let mut txn = d4.transact_mut();
            for u in order {
                txn.apply_update(Update::decode_v1(u).unwrap()).unwrap();
            }
            assert_eq!(txn.node("t").unwrap().to_string(), "ab");
            assert!(txn.has_missing_updates()); // y and z
        }
    }

    #[test]
    fn encoding_buffer_overflow_errors() {
        assert_matches!(
            Update::decode_v1(&vec![
                0xe4, 0x9c, 0x10, 0x00, 0x05, 0xff, 0xff, 0x05, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
                0x01, 0x00, 0x00, 0x00, 0xed, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0xfe, 0xb8, 0xc2,
                0xe9, 0xad, 0x87, 0xd9, 0x12, 0x00, 0x00, 0x01, 0x01, 0xff, 0xed, 0xf6,
            ]),
            Err(crate::lib0::Error::Malformed(MalformedKind::EmptyBlock))
        );

        assert_matches!(
            Update::decode_v2(&vec![
                0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x01, 0x02, 0x00, 0x00,
                0x16, 0x02, 0x00, 0x00, 0x01, 0xfd, 0xff, 0xff, 0xff, 0xff, 0x7f, 0x00, 0x00,
            ]),
            Err(crate::lib0::Error::EndOfBuffer(_))
        );
        assert_matches!(
            Update::decode_v2(&vec![
                0xe4, 0x95, 0x00, 0x00, 0x01, 0x18, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x01,
                0x00, 0x00, 0xed, 0x01, 0xbe, 0x82, 0xe3, 0xc3, 0x1c, 0x01, 0x02, 0xe4, 0x95, 0x00,
                0x00, 0x01, 0x18, 0x00, 0x00, 0x01, 0x18, 0x00, 0x00, 0x01, 0x00, 0x01, 0xed, 0x00,
            ]),
            Err(crate::lib0::Error::InvalidVarInt)
        );
        assert_matches!(
            Update::decode_v2(&vec![
                0x8f, 0x01, 0x80, 0x00, 0x00, 0x00, 0x01, 0xaa, 0x01, 0x00, 0x01, 0x02, 0x00, 0x00,
                0x16, 0x02, 0x00, 0xe5, 0xc4, 0x43, 0x14, 0xe7, 0xa6, 0x8b, 0x93, 0xae, 0xb5, 0xfd,
                0x5d, 0xe8, 0x26, 0x9a, 0x8a, 0x59, 0x00, 0x31, 0xd5, 0x0f, 0x12, 0x01, 0x30, 0x00,
                0x00, 0x00,
            ]),
            Err(crate::lib0::Error::EndOfBuffer(_))
        );
        assert_matches!(
            Update::decode_v2(&vec![
                0x00, 0x01, 0x23, 0x00, 0x00, 0x00, 0x01, 0x02, 0x81, 0x00, 0x00, 0x10, 0x00, 0xc7,
                0xdc, 0x00, 0xc4, 0x7a, 0x80, 0x00, 0x41, 0xab, 0xea, 0xd6, 0x00, 0x01, 0x00, 0x00,
                0x01, 0x00, 0x00, 0x84, 0x00, 0x00, 0x10, 0xff, 0xc7, 0xdc, 0xff, 0x00, 0x00, 0x00,
            ]),
            Err(crate::lib0::Error::EndOfBuffer(_))
        );
    }

    #[test]
    fn observe_after_transaction() {
        let mut d1 = Doc::with_client_id(1);
        let commit = |txn: TransactionMut| {
            let mut r = Report::new(EncoderV1::new());
            txn.commit(&mut r);
            (r.before, r.after, r.deletes)
        };

        let mut txn = d1.transact_mut();
        txn.node_mut("text").unwrap().insert_text(0, "hello world");
        let actual = commit(txn);
        assert_eq!(
            actual,
            (
                StateVector::from_iter([(ClientID::new(1), 0)]),
                StateVector::from_iter([(ClientID::new(1), 11)]),
                IdSet::default()
            )
        );

        let mut txn = d1.transact_mut();
        txn.node_mut("text").unwrap().remove(2, 7);
        let actual = commit(txn);
        assert_eq!(
            actual,
            (
                StateVector::from_iter([(ClientID::new(1), 11)]),
                StateVector::from_iter([(ClientID::new(1), 11)]),
                {
                    let mut ds = IdSet::new();
                    ds.insert(ID::new(ClientID::new(1), 2), 7);
                    ds
                }
            )
        );
    }

    fn init_test_data<'tx, 'doc, const N: usize>(
        txn: &'tx mut TransactionMut<'doc>,
        data: [&str; N],
    ) -> NodeRef<&'tx mut TransactionMut<'doc>> {
        let mut map = txn.node_mut("map").unwrap();
        let Out::Node(txt) = map.insert_attr("text", In::from(Delta::new())) else {
            unreachable!()
        };
        let mut txt = txn.node_mut(txt.id).unwrap();
        for chunk in data {
            txt.insert_text(0, chunk);
        }
        txt
    }

    #[test]
    fn force_gc() {
        let mut doc = Doc::with_options(Options {
            client_id: ClientID::new(1),
            skip_gc: true,
            ..Default::default()
        });

        {
            // create some initial data
            let mut txn = doc.transact_mut();
            init_test_data(&mut txn, ["c", "b", "a"]);

            // drop nested type
            let mut map = txn.node_mut("map").unwrap();
            map.remove_attr("text");
        }

        // verify that skip_gc works and we have access to an original text content
        {
            let txn = doc.transact();
            let mut i = 1;
            for c in ["c", "b", "a"] {
                let block = txn
                    .doc()
                    .blocks
                    .get_block(&ID::new(ClientID::new(1), i))
                    .unwrap()
                    .as_item()
                    .unwrap();
                assert!(block.is_deleted(), "`abc` should be marked as deleted");
                assert_eq!(&block.content, &ItemContent::String(c.into()));
                i += 1;
            }
        }

        // force GC and check if original content is hard deleted
        doc.transact_mut().gc(None);

        let txn = doc.transact();
        let block = txn
            .doc()
            .blocks
            .get_block(&ID::new(ClientID::new(1), 1))
            .unwrap()
            .as_ref();
        assert_eq!(block.len(), 3, "GCed blocks should be squashed");
        assert!(block.is_deleted(), "`abc` should be deleted");
        assert_matches!(&block, &Block::GC(_));
    }

    #[test]
    fn force_gc_with_delete_set() {
        let mut doc = Doc::with_options(Options {
            client_id: ClientID::new(1),
            skip_gc: true,
            ..Default::default()
        });
        let s1 = {
            let mut tx = doc.transact_mut();
            let _m0 = tx.node_mut("map");
            let t1 = init_test_data(&mut tx, ["c", "b", "a"]); // <1#1..3>
            assert_eq!(t1.to_string(), "abc");
            tx.snapshot()
        };

        let s2 = {
            let mut tx = doc.transact_mut();
            let t2 = init_test_data(&mut tx, ["f", "e", "d"]); // <1#5..7>
            assert_eq!(t2.to_string(), "def");
            tx.snapshot()
        };

        let _s3 = {
            let mut tx = doc.transact_mut();
            let t3 = init_test_data(&mut tx, ["i", "h", "g"]); // <1#9..11>
            assert_eq!(t3.to_string(), "ghi");
            tx.snapshot()
        };

        // restore data to s1
        {
            let doc_restored = restore_from_snapshot(&doc, &s1).unwrap();
            let txn = doc_restored.transact();
            let m0_restored = txn.node("map").unwrap();
            let txt = m0_restored.attr("text").unwrap().cast::<NodeID>().unwrap();
            let txt = txn.node(txt).unwrap();
            assert_eq!(txt.to_string(), "abc");
        }

        // verify that blocks 'abc' are not GCed and available
        {
            let txn = doc.transact();
            let mut i = 1;
            for c in ["c", "b", "a"] {
                let block = txn
                    .doc()
                    .blocks
                    .get_block(&ID::new(ClientID::new(1), i))
                    .unwrap()
                    .as_item()
                    .unwrap();
                assert!(block.is_deleted(), "`abc` should be marked as deleted");
                assert_eq!(&block.content, &ItemContent::String(c.into()));
                i += 1;
            }
        }

        // garbage collect anything below s2
        doc.transact_mut().gc(Some(&s2.delete_set));

        // verify that we GC 'abc' blocks and compressed them
        let txn = doc.transact();
        let block = txn
            .doc()
            .blocks
            .get_block(&ID::new(ClientID::new(1), 1))
            .unwrap()
            .as_ref();
        assert_eq!(
            block,
            &Block::GC(BlockRange::new(ID::new(ClientID::new(1), 1), 3)),
            "block should be GCed & compressed"
        );

        // try to restore data to s1 again
        let doc_restored = restore_from_snapshot(&doc, &s1).unwrap();
        let txn = doc_restored.transact();
        let m0_restored = txn.node("map").unwrap();
        let txt = m0_restored.attr("text");
        assert!(
            txt.is_none(),
            "we restored snapshot s1, but it's content should be already GCed"
        );

        // verify that blocks from s2 are still accessible
        {
            let doc_restored = restore_from_snapshot(&doc, &s2).unwrap();
            let txn = doc_restored.transact();
            let m0_restored = txn.node("map").unwrap();
            let txt = m0_restored.attr("text").unwrap().node_id().unwrap();
            let txt = txn.node(txt).unwrap();
            assert_eq!(txt.to_string(), "def");
        }
    }

    fn restore_from_snapshot(doc: &Doc, snapshot: &Snapshot) -> crate::Result<Doc> {
        let mut encoder = EncoderV1::new();
        doc.transact()
            .encode_state_from_snapshot(&snapshot, &mut encoder)?;
        let mut doc = Doc::new();
        doc.transact_mut()
            .apply_update(Update::decode_v1(&encoder.to_vec()).unwrap())?;
        Ok(doc)
    }

    #[test]
    fn uuid_generation() {
        let guid = uuid_v4();
        let uuid = uuid::Uuid::parse_str(&guid).unwrap();
        assert_eq!(&*uuid.to_string(), &*guid);
    }

    #[test]
    fn pending_delete_out_of_order() {
        // Test for bug fix: pending deletes should be recorded when the target client
        // doesn't exist in the block store yet
        let mut doc = Doc::new();

        let (upd1, upd2) = {
            let mut doc2 = Doc::new();
            let mut tx = doc2.transact_mut();
            tx.node_mut("example").unwrap().insert_text(0, "foo");
            let upd1 = tx.encode_update_v2();
            drop(tx);

            let mut tx = doc2.transact_mut();
            tx.node_mut("example").unwrap().remove(0, 1);
            let upd2 = tx.encode_update_v2();
            assert_eq!(tx.node("example").unwrap().to_string(), "oo");
            drop(tx);

            (upd1, upd2)
        };

        // Apply delete BEFORE insert (out of order)
        let mut tx = doc.transact_mut();
        tx.apply_update(Update::decode_v2(&upd2).unwrap()).unwrap();

        // Delete should be pending since the blocks don't exist yet
        assert!(tx.has_missing_updates(), "Delete should be pending");

        // Apply insert
        tx.apply_update(Update::decode_v2(&upd1).unwrap()).unwrap();

        // After insert arrives, pending delete should be auto-applied
        assert_eq!(
            tx.node("example").unwrap().to_string(),
            "oo",
            "Pending delete should have been applied"
        );
    }

    #[test]
    fn write_selected() {
        let mut doc = Doc::with_client_id(1);
        doc.transact_mut()
            .node_mut("t")
            .unwrap()
            .insert_text(0, "abc"); // 1:0..3
        doc.transact_mut()
            .node_mut("t")
            .unwrap()
            .insert_text(3, "def"); // 1:3..6
        let client = ClientID::new(1);
        let ids = IdSet::from_iter([(client, [1..2, 4..6])]); // bde
        let mut encoder = EncoderV1::new();
        doc.write_selected(&ids, &mut encoder);
        IdSet::new().encode(&mut encoder);
        let update = Update::decode_v1(&encoder.to_vec()).unwrap();
        assert_eq!(update.insertions(true), ids);
    }
}
