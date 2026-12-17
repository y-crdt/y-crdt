//! Black-box checks of `ClientBlockList` against a plain `Vec` model, plus doc-level shapes with
//! pinned state hashes. These tests only use the list's public-in-crate API, so they must keep
//! passing unchanged when its internal representation changes.

use crate::block::{Block, BlockRange, ClientID, ID};
use crate::block_store::ClientBlockList;
use crate::undo::UndoManager;
use crate::updates::decoder::Decode;
use crate::{Doc, GetString, ReadTxn, StateVector, Text, Transact, Update};

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform-ish value in `0..n` (n > 0).
    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 11) % n as u64) as usize
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum Kind {
    Gc,
    Skip,
}

impl Kind {
    fn other(self) -> Kind {
        match self {
            Kind::Gc => Kind::Skip,
            Kind::Skip => Kind::Gc,
        }
    }
}

type Entry = (u32, u32, Kind);

fn mk(kind: Kind, clock: u32, len: u32) -> Block {
    let r = BlockRange::new(ID::new(ClientID::new(1), clock), len);
    match kind {
        Kind::Gc => Block::GC(r),
        Kind::Skip => Block::Skip(r),
    }
}

fn describe(b: &Block) -> Entry {
    match b {
        Block::GC(r) => (r.clock, r.len, Kind::Gc),
        Block::Skip(r) => (r.clock, r.len, Kind::Skip),
        _ => panic!("unexpected block kind"),
    }
}

fn append(list: &mut ClientBlockList, model: &mut Vec<Entry>, kind: Kind, len: u32) {
    let clock = model.last().map(|e| e.0 + e.1).unwrap_or(0);
    let at = list.len();
    list.insert(at, mk(kind, clock, len));
    model.push((clock, len, kind));
}

/// Shrinks block `i` to `offset` and inserts the remainder (of `kind`) right after it.
fn split(list: &mut ClientBlockList, model: &mut Vec<Entry>, i: usize, offset: u32, kind: Kind) {
    let (clock, len, k) = model[i];
    {
        let mut r = list.get(i).unwrap();
        match r.as_mut() {
            Block::GC(r) | Block::Skip(r) => r.len = offset,
            _ => unreachable!(),
        }
    }
    list.insert(i + 1, mk(kind, clock + offset, len - offset));
    model[i] = (clock, offset, k);
    model.insert(i + 1, (clock + offset, len - offset, kind));
}

fn retype(list: &mut ClientBlockList, model: &mut Vec<Entry>, i: usize) {
    let (clock, len, k) = model[i];
    let nk = k.other();
    let mut r = list.get(i).unwrap();
    *r.as_mut() = mk(nk, clock, len);
    model[i] = (clock, len, nk);
}

fn model_squash_left(model: &mut Vec<Entry>, pos: usize) -> usize {
    let kind = model[pos].2;
    let mut first = pos;
    while first > 0 && model[first - 1].2 == kind {
        first -= 1;
    }
    if first == pos {
        return 0;
    }
    let total: u32 = model[first..=pos].iter().map(|e| e.1).sum();
    model[first].1 = total;
    model.drain(first + 1..=pos);
    pos - first
}

fn model_compaction(model: &mut Vec<Entry>, a: usize, b: usize) {
    let flagged: Vec<bool> = (0..model.len())
        .map(|j| j >= a && j <= b && model[j - 1].2 == Kind::Gc && model[j].2 == Kind::Gc)
        .collect();
    let mut out: Vec<Entry> = Vec::with_capacity(model.len());
    for (j, e) in model.iter().enumerate() {
        if flagged[j] {
            out.last_mut().unwrap().1 += e.1;
        } else {
            out.push(*e);
        }
    }
    *model = out;
}

fn model_find(model: &[Entry], clock: u32) -> Option<usize> {
    model.iter().position(|e| clock >= e.0 && clock < e.0 + e.1)
}

fn check_full(list: &ClientBlockList, model: &[Entry]) {
    assert_eq!(list.len(), model.len());
    let got: Vec<Entry> = list.iter().map(|b| describe(b.as_ref())).collect();
    assert_eq!(got.as_slice(), model);
    let end = model.last().map(|e| e.0 + e.1).unwrap_or(0);
    assert_eq!(list.clock(), end);
    match (list.last(), model.last()) {
        (Some(l), Some(m)) => assert_eq!(describe(l.as_ref()), *m),
        (None, None) => {}
        _ => panic!("last() mismatch"),
    }
    assert!(list.get(model.len()).is_none());
}

fn check_probes(list: &ClientBlockList, model: &[Entry], rng: &mut Rng) {
    let n = model.len();
    for _ in 0..8 {
        let i = rng.below(n);
        assert_eq!(describe(list.get(i).unwrap().as_ref()), model[i]);
        assert_eq!(describe(&list[i]), model[i]);
    }
    let end = list.clock();
    for _ in 0..8 {
        let c = rng.below(end as usize) as u32;
        assert_eq!(list.find_index(c), model_find(model, c), "clock {}", c);
    }
    assert_eq!(list.find_index(end - 1), Some(n - 1));
    assert_eq!(list.find_index(end), None);
}

#[test]
fn model_random_ops() {
    for seed in 1..=8u64 {
        let mut rng = Rng::new(seed);
        let mut list = ClientBlockList::default();
        let mut model: Vec<Entry> = Vec::new();
        append(&mut list, &mut model, Kind::Gc, 3000);
        for _ in 0..20_000 {
            let n = model.len();
            let roll = rng.below(100);
            let op = if n < 50 {
                match roll {
                    0..=59 => 0,
                    60..=69 => 1,
                    70..=79 => 2,
                    80..=89 => 3,
                    _ => 4,
                }
            } else if n > 400 {
                match roll {
                    0..=9 => 0,
                    10..=14 => 1,
                    15..=59 => 2,
                    60..=94 => 3,
                    _ => 4,
                }
            } else {
                match roll {
                    0..=34 => 0,
                    35..=49 => 1,
                    50..=69 => 2,
                    70..=84 => 3,
                    _ => 4,
                }
            };
            match op {
                0 => {
                    let mut done = false;
                    for _ in 0..8 {
                        let i = rng.below(n);
                        if model[i].1 >= 2 {
                            let off = 1 + rng.below(model[i].1 as usize - 1) as u32;
                            let k = if rng.below(4) == 0 {
                                model[i].2.other()
                            } else {
                                model[i].2
                            };
                            split(&mut list, &mut model, i, off, k);
                            done = true;
                            break;
                        }
                    }
                    if !done {
                        let k = if rng.below(2) == 0 {
                            Kind::Gc
                        } else {
                            Kind::Skip
                        };
                        let len = 1 + rng.below(5) as u32;
                        append(&mut list, &mut model, k, len);
                    }
                }
                1 => {
                    let i = rng.below(n);
                    retype(&mut list, &mut model, i);
                }
                2 if n >= 2 => {
                    let i = 1 + rng.below(n - 1);
                    let expected = model_squash_left(&mut model, i);
                    assert_eq!(list.squash_left(i), expected);
                }
                3 if n >= 2 => {
                    let a = 1 + rng.below(n - 1);
                    let max_b = (n - 1).min(a + 63);
                    let b = a + rng.below(max_b - a + 1);
                    model_compaction(&mut model, a, b);
                    list.squash_left_range_compaction(a..=b);
                }
                _ => {
                    let k = if rng.below(2) == 0 {
                        Kind::Gc
                    } else {
                        Kind::Skip
                    };
                    let len = 1 + rng.below(5) as u32;
                    append(&mut list, &mut model, k, len);
                }
            }
            check_full(&list, &model);
            check_probes(&list, &model, &mut rng);
        }
    }
}

#[test]
fn large_list_sequential() {
    let mut rng = Rng::new(99);
    let mut list = ClientBlockList::default();
    let mut model: Vec<Entry> = Vec::new();
    let mut ops = 0usize;
    for i in 0..5000 {
        let k = if i % 2 == 0 { Kind::Gc } else { Kind::Skip };
        append(&mut list, &mut model, k, 2);
        ops += 1;
        if ops % 250 == 0 {
            check_full(&list, &model);
        }
    }
    check_full(&list, &model);
    // descending positions
    for i in (3000..5000).rev() {
        let k = model[i].2;
        split(&mut list, &mut model, i, 1, k);
        ops += 1;
        if ops % 250 == 0 {
            check_full(&list, &model);
            check_probes(&list, &model, &mut rng);
        }
    }
    // ascending positions: original block k now lives at index 2k
    for k in 0..2000 {
        let i = 2 * k;
        let kind = model[i].2;
        split(&mut list, &mut model, i, 1, kind);
        ops += 1;
        if ops % 250 == 0 {
            check_full(&list, &model);
            check_probes(&list, &model, &mut rng);
        }
    }
    check_full(&list, &model);
    let start = list.len();
    for i in (1..start).rev() {
        let expected = model_squash_left(&mut model, i);
        assert_eq!(list.squash_left(i), expected);
        ops += 1;
        if ops % 250 == 0 {
            check_full(&list, &model);
            check_probes(&list, &model, &mut rng);
        }
    }
    check_full(&list, &model);
    check_probes(&list, &model, &mut rng);
}

// ---- doc-level pinned shapes ----

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn sync(from: &Doc, to: &Doc) {
    let sv = to.transact().state_vector();
    let diff = from.transact().encode_diff_v1(&sv);
    to.transact_mut()
        .apply_update(Update::decode_v1(&diff).unwrap())
        .unwrap();
}

fn text_of(doc: &Doc) -> String {
    let t = doc.get_or_insert_text("t");
    let txn = doc.transact();
    t.get_string(&txn)
}

/// Builds doc A with 3000 lines, three clients' random single-char inserts merged back.
fn base_doc() -> Doc {
    let a = Doc::with_client_id(1);
    let t = a.get_or_insert_text("t");
    {
        let mut txn = a.transact_mut();
        for i in 0..3000 {
            let at = t.len(&txn);
            t.insert(&mut txn, at, &format!("line {} foo bar\n", i));
        }
    }
    let mut rng = Rng::new(7);
    for c in 2..=4u64 {
        let d = Doc::with_client_id(c);
        sync(&a, &d);
        let dt = d.get_or_insert_text("t");
        for _ in 0..1000 {
            let mut txn = d.transact_mut();
            let len = dt.len(&txn) as usize;
            let pos = rng.below(len + 1) as u32;
            let ch = (b'a' + rng.below(26) as u8) as char;
            dt.insert(&mut txn, pos, &ch.to_string());
        }
        sync(&d, &a);
    }
    a
}

fn occurrences(s: &str) -> Vec<u32> {
    s.match_indices("foo").map(|(i, _)| i as u32).collect()
}

fn replace_all(doc: &Doc, ascending: bool) {
    let t = doc.get_or_insert_text("t");
    let text = text_of(doc);
    let occ = occurrences(&text);
    let mut txn = doc.transact_mut();
    if ascending {
        for (k, idx) in occ.iter().enumerate() {
            let at = idx + 3 * k as u32;
            t.remove_range(&mut txn, at, 3);
            t.insert(&mut txn, at, "barbaz");
        }
    } else {
        for idx in occ.iter().rev() {
            t.remove_range(&mut txn, *idx, 3);
            t.insert(&mut txn, *idx, "barbaz");
        }
    }
}

fn check_pin(name: &str, doc: &Doc, pin: (u64, u64), reencode: bool) {
    let v1 = doc
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    let v2 = doc
        .transact()
        .encode_state_as_update_v2(&StateVector::default());
    let got = (fnv1a64(&v1), fnv1a64(&v2));
    eprintln!("PIN {} {:#018x} {:#018x}", name, got.0, got.1);
    let fresh = Doc::with_client_id(99);
    fresh
        .transact_mut()
        .apply_update(Update::decode_v1(&v1).unwrap())
        .unwrap();
    assert_eq!(text_of(&fresh), text_of(doc));
    let v1b = fresh
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    if reencode {
        assert_eq!(v1, v1b, "{}: re-encoded v1 differs", name);
    }
    assert_eq!(got, pin, "{}: pinned hashes differ", name);
}

const PIN_A: (u64, u64) = (0x78c4759dd8df76ea, 0x118148c4b40ac059);
const PIN_B: (u64, u64) = (0xe1a182480b4271a6, 0x83fb0a4a101b07d3);
const PIN_C: (u64, u64) = (0xe64b06f666a2bb01, 0xfa47567dd3ea49c6);
const PIN_D: (u64, u64) = (0x9107359c930f0c2e, 0xc8fd97dbaa1b8031);

fn replace_shape(ascending: bool) -> (Doc, Doc) {
    let a = base_doc();
    let c5 = Doc::with_client_id(5);
    sync(&a, &c5);
    replace_all(&c5, ascending);
    sync(&c5, &a);
    (a, c5)
}

#[test]
fn replace_all_descending() {
    let (a, _) = replace_shape(false);
    assert!(!text_of(&a).contains("foo"));
    check_pin("a", &a, PIN_A, true);
}

#[test]
fn replace_all_ascending() {
    let (a, _) = replace_shape(true);
    assert!(!text_of(&a).contains("foo"));
    check_pin("b", &a, PIN_B, true);
}

#[test]
fn delete_set_many_ranges() {
    let a = Doc::with_client_id(1);
    let t = a.get_or_insert_text("t");
    t.insert(&mut a.transact_mut(), 0, &"a".repeat(20_000));
    let b = Doc::with_client_id(2);
    sync(&a, &b);
    let bt = b.get_or_insert_text("t");
    {
        let mut txn = b.transact_mut();
        let mut i = 19_999u32;
        loop {
            bt.remove_range(&mut txn, i, 1);
            if i < 2 {
                break;
            }
            i -= 2;
        }
    }
    sync(&b, &a);
    assert_eq!(text_of(&a).len(), 10_000);
    check_pin("c", &a, PIN_C, true);
}

#[test]
fn undo_after_replace_all() {
    let a = base_doc();
    let c5 = Doc::with_client_id(5);
    sync(&a, &c5);
    let t5 = c5.get_or_insert_text("t");
    let mut mgr: UndoManager<()> = UndoManager::new();
    mgr.expand_scope(&c5, &t5);
    let before = text_of(&c5);
    replace_all(&c5, false);
    assert!(!text_of(&c5).contains("foo"));
    // The state right after the replace-all is deterministic and pinned. The state after the undo
    // is not byte-stable between runs (the undo manager's internals iterate hash sets), so only its
    // text is checked.
    check_pin("d", &c5, PIN_D, false);
    assert!(mgr.undo_blocking());
    assert_eq!(text_of(&c5), before);
    drop(mgr);
    let v1 = c5
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    let fresh = Doc::with_client_id(99);
    fresh
        .transact_mut()
        .apply_update(Update::decode_v1(&v1).unwrap())
        .unwrap();
    assert_eq!(text_of(&fresh), before);
}
