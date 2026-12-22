//! Shared helpers used by yrs fuzz targets.
//!
//! Fuzz targets feed untrusted payloads into decoding and integration routines of yrs and then
//! exercise the resulting document (reading, encoding and editing it). Any panic, abort, timeout
//! or sanitizer report is a bug: malformed input should only ever result in errors.

use std::collections::HashMap;
use std::sync::OnceLock;
use yrs::lib0::{Decode, Encode};
use yrs::node::Attrs;
use yrs::{
    Any, ClientID, Delta, DeltaOptions, Doc, In, NodeID, Options, Out, StateVector, Str,
    TransactionMut, Update,
};

/// Names of root-level collections used by seed documents and local edits.
pub const TEXT: &str = "text";
pub const ARRAY: &str = "array";
pub const MAP: &str = "map";
pub const XML: &str = "xml";

pub fn doc_with_client(client_id: u64, skip_gc: bool) -> Doc {
    Doc::with_options(Options {
        client_id: ClientID::new(client_id),
        skip_gc,
        ..Options::default()
    })
}

/// Builds a set of documents covering most of the content types and features of yrs.
/// Returns the final document together with incremental updates (v1 and v2) produced
/// by every transaction.
pub fn seed_doc(skip_gc: bool) -> (Doc, Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let mut doc = doc_with_client(1, skip_gc);
    let mut v1 = Vec::new();
    let mut v2 = Vec::new();
    let mut commit = |txn: TransactionMut| {
        v1.push(txn.encode_update_v1());
        v2.push(txn.encode_update_v2());
    };

    let mut txn = doc.transact_mut();
    let mut text = txn.node_mut(TEXT).unwrap();
    text.insert_text(0, "hello 😀 world ąę");
    text.format(0, 5, &Attrs::from([(Str::from("bold"), Any::Bool(true))]));
    commit(txn);

    let mut txn = doc.transact_mut();
    let mut text = txn.node_mut(TEXT).unwrap();
    text.insert(
        3,
        Any::from(HashMap::from([(Str::from("img"), Any::from("x"))])),
    );
    text.remove(1, 2);
    commit(txn);

    let mut txn = doc.transact_mut();
    let mut map = txn.node_mut(MAP).unwrap();
    map.insert_attr("k1", 1);
    map.insert_attr("k2", "v");
    map.insert_attr("k3", vec![1u8, 2, 3]);
    let nested = map.insert_attr("nested", Delta::new().insert_attr("a", 1));
    map.insert_attr("sub", Doc::new());
    txn.node_mut(node_id(nested))
        .unwrap()
        .insert_attr("b", Any::Null);
    commit(txn);

    let mut txn = doc.transact_mut();
    let mut array = txn.node_mut(ARRAY).unwrap();
    array.insert_range(0, [1, 2, 3, 4, 5].map(In::from));
    array.insert(2, Delta::new().insert(true).insert(false));
    array.insert(1, Delta::new().insert_text("abc"));
    commit(txn);

    let mut txn = doc.transact_mut();
    txn.node_mut(ARRAY).unwrap().remove(3, 1);
    let mut map = txn.node_mut(MAP).unwrap();
    map.remove_attr("k1");
    map.insert_attr("k2", "overwritten");
    commit(txn);

    let mut txn = doc.transact_mut();
    let div = Delta::with_name("div").insert_attr("class", "x");
    let div = node_id(txn.node_mut(XML).unwrap().insert(0, div));
    let inner = Delta::new().insert_text("inner");
    let inner = node_id(txn.node_mut(div).unwrap().insert(0, inner));
    txn.node_mut(inner).unwrap().insert_text(2, "zz");
    commit(txn);

    let mut txn = doc.transact_mut();
    let quote = txn.node(TEXT).unwrap().quote(1..4).unwrap();
    txn.node_mut(ARRAY).unwrap().insert(0, Delta::link(quote));
    let quote = txn.node(ARRAY).unwrap().quote(1..3).unwrap();
    txn.node_mut(MAP)
        .unwrap()
        .insert_attr("link", Delta::link(quote));
    commit(txn);

    // concurrent edits of another client
    let mut other = doc_with_client(2, skip_gc);
    let state = doc
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    other
        .transact_mut()
        .apply_update(Update::decode_v1(&state).unwrap())
        .unwrap();
    let mut txn = other.transact_mut();
    let mut text = txn.node_mut(TEXT).unwrap();
    text.insert_text(4, "XYZ");
    text.remove(0, 1);
    txn.node_mut(ARRAY).unwrap().insert(0, "first");
    commit(txn);
    let state = other
        .transact()
        .encode_state_as_update_v1(&doc.transact().state_vector());
    doc.transact_mut()
        .apply_update(Update::decode_v1(&state).unwrap())
        .unwrap();

    (doc, v1, v2)
}

fn node_id(value: Out) -> NodeID {
    value.node_id().expect("inserted value should be a node")
}

/// Reads entire document state and encodes it, touching most of the read paths.
pub fn exercise(doc: &Doc) {
    let txn = doc.transact();
    let roots: Vec<_> = txn.root_refs().map(|(name, _)| Str::from(name)).collect();
    for name in roots {
        let node = txn.node(name).unwrap();
        let _ = node.len();
        let _ = node.to_string();
        let _ = format!("{:#}", node.format_xml());
        let _ = node.to_json();
        let _ = node.iter().count();
        let _ = node.attrs().count();
        let _ = node.delta(&DeltaOptions::default());
        let _ = node.delta(&DeltaOptions::deep());
    }
    let _ = txn.encode_state_as_update_v1(&StateVector::default());
    let _ = txn.encode_state_as_update_v2(&StateVector::default());
    let _ = txn.snapshot().encode_v1();
    let sv = txn.state_vector();
    let _ = txn.encode_diff_v1(&sv);
}

/// Performs local edits at valid positions of root-level collections.
pub fn local_edits(doc: &mut Doc) {
    let mut txn = doc.transact_mut();
    let mut text = txn.node_mut(TEXT).unwrap();
    let len = text.len();
    text.insert_text(len / 2, "Z");
    if len > 2 {
        text.remove(0, 1);
    }
    let mut array = txn.node_mut(ARRAY).unwrap();
    let len = array.len();
    array.insert(len / 2, 1);
    if len > 1 {
        array.remove(0, 1);
    }
    txn.node_mut(MAP).unwrap().insert_attr("k2", 5);
    let mut xml = txn.node_mut(XML).unwrap();
    let len = xml.len();
    xml.insert(len / 2, Delta::new().insert_text("t"));
}

/// Encoded seed document state, computed once per process.
pub struct Seeds {
    /// Full state of a seed document (GC enabled), v1 encoding.
    pub state_v1: Vec<u8>,
    /// Full state of a seed document (GC disabled), v1 encoding.
    pub state_no_gc_v1: Vec<u8>,
    /// State vector of a seed document, v1 encoding.
    pub state_vector_v1: Vec<u8>,
    /// Incremental updates produced while building the seed document.
    pub updates_v1: Vec<Vec<u8>>,
    pub updates_v2: Vec<Vec<u8>>,
}

pub fn seeds() -> &'static Seeds {
    static SEEDS: OnceLock<Seeds> = OnceLock::new();
    SEEDS.get_or_init(|| {
        let (doc, updates_v1, updates_v2) = seed_doc(false);
        let (no_gc, _, _) = seed_doc(true);
        let state_no_gc_v1 = no_gc
            .transact()
            .encode_state_as_update_v1(&StateVector::default());
        let txn = doc.transact();
        Seeds {
            state_v1: txn.encode_state_as_update_v1(&StateVector::default()),
            state_no_gc_v1,
            state_vector_v1: txn.state_vector().encode_v1(),
            updates_v1,
            updates_v2,
        }
    })
}

/// Creates a document from a v1-encoded state.
pub fn load_doc(state_v1: &[u8], skip_gc: bool) -> Doc {
    let mut doc = doc_with_client(100, skip_gc);
    {
        let mut txn = doc.transact_mut();
        let _ = txn.apply_update(Update::decode_v1(state_v1).unwrap());
    }
    doc
}

/// Applies an update to a fresh document and to a document with existing state, then reads,
/// encodes and edits both of them.
pub fn apply_update(decode: impl Fn() -> Option<Update>) {
    if let Some(update) = decode() {
        let _ = update.state_vector();
        let mut doc = doc_with_client(100, false);
        let _ = doc.transact_mut().apply_update(update);
        exercise(&doc);
        local_edits(&mut doc);
        exercise(&doc);
    }
    if let Some(update) = decode() {
        let mut doc = load_doc(&seeds().state_v1, false);
        let _ = doc.transact_mut().apply_update(update);
        exercise(&doc);
        local_edits(&mut doc);
        exercise(&doc);
    }
}
