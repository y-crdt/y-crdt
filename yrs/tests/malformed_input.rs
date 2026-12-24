//! Regression tests for decoding and applying malformed (potentially malicious) payloads.
//! None of these inputs should cause a panic, abort or undefined behaviour - they should either
//! be rejected with an error or be handled gracefully.

use yrs::lib0::{Cursor, Decode, DecoderV1, DecoderV2, Encoder, EncoderV1, Error, Write};
use yrs::node::Attrs;
use yrs::{
    Any, ClientID, Delta, DeltaOptions, Doc, IdSet, In, Options, Out, Snapshot, SnapshotFormatter,
    StateVector, Str, Update,
};

#[test]
fn deeply_nested_any_is_rejected() {
    let mut input = Vec::new();
    for _ in 0..100_000 {
        input.push(117); // array
        input.push(1); // of length 1
    }
    input.push(126); // null
    assert!(Any::decode(&mut DecoderV1::new(Cursor::new(&input))).is_err());
}

#[test]
fn moderately_nested_any_is_accepted() {
    let mut value = Any::Null;
    for _ in 0..100 {
        value = Any::from(vec![value]);
    }
    let mut encoder = EncoderV1::new();
    encoder.write_any(&value);
    let bin = encoder.to_vec();
    let decoded = Any::decode(&mut DecoderV1::new(Cursor::new(&bin))).unwrap();
    assert_eq!(decoded, value);
}

#[test]
fn delete_set_range_overflow() {
    // 1 client, client 0, 1 range: clock u32::MAX, len 2
    let input = [1, 0, 1, 0xff, 0xff, 0xff, 0xff, 0x0f, 2];
    assert!(IdSet::decode_v1(&input).is_err());
}

#[test]
fn json_content_reads_declared_number_of_elements() {
    // 1 client, 1 block, client 1, clock 0, info: JSON content (no origins),
    // parent: root type "a", content: 2 JSON strings: "1" and "2", empty delete set
    let input = [1u8, 1, 1, 0, 0x02, 1, 1, b'a', 2, 1, b'1', 1, b'2', 0];
    let update = Update::decode_v1(&input).unwrap();
    let mut doc = Doc::new();
    doc.transact_mut().apply_update(update).ok();
    assert_eq!(doc.transact().node("a").unwrap().len(), 2);
}

fn snapshot_doc() -> Doc {
    let mut doc = Doc::with_options(Options {
        client_id: ClientID::new(1),
        skip_gc: true,
        ..Options::default()
    });
    let mut txn = doc.transact_mut();
    let mut txt = txn.node_mut("text").unwrap();
    txt.insert_text(0, "hello world");
    txt.remove(2, 3);
    drop(txn);
    doc
}

#[test]
fn snapshot_with_zero_clock() {
    let doc = snapshot_doc();
    // empty delete set, state vector: { 1: 0 }
    let snapshot = Snapshot::decode_v1(&[0, 1, 1, 0]).unwrap();
    let mut encoder = EncoderV1::new();
    doc.transact()
        .encode_state_from_snapshot(&snapshot, &mut encoder)
        .unwrap();
}

#[test]
fn snapshot_with_unknown_client_in_delete_set() {
    let doc = snapshot_doc();
    // delete set: { 33: [1..3) }, state vector: { 1: 20 }
    let snapshot = Snapshot::decode_v1(&[1, 33, 1, 1, 2, 1, 1, 20]).unwrap();
    let mut encoder = EncoderV1::new();
    doc.transact()
        .encode_state_from_snapshot(&snapshot, &mut encoder)
        .unwrap();
    let txn = doc.transact();
    let _ = txn
        .node("text")
        .unwrap()
        .formatted(&SnapshotFormatter::single(snapshot))
        .delta(&DeltaOptions::default());
}

#[test]
fn delete_set_with_unordered_ranges_is_normalized() {
    // client 1: [5..9), [1..3), empty [4..4), [2..6)
    let input = [1, 1, 4, 5, 4, 1, 2, 4, 0, 2, 4];
    let ids = IdSet::decode_v1(&input).unwrap();
    assert_eq!(ids, IdSet::from_iter([(ClientID::new(1), [1..9])]));
}

#[test]
fn snapshot_with_unordered_delete_set_is_rendered() {
    let mut doc = Doc::with_options(Options {
        client_id: ClientID::new(1),
        skip_gc: true,
        ..Options::default()
    });
    let mut txn = doc.transact_mut();
    let mut array = txn.node_mut("array").unwrap();
    array.insert_range(0, 0..10);
    // delete set: { 1: [6..8), [1..3) }, state vector: { 1: 10 }
    let snapshot = Snapshot::decode_v1(&[1, 1, 2, 6, 2, 1, 2, 1, 1, 10]).unwrap();
    let delta = array
        .formatted(&SnapshotFormatter::single(snapshot))
        .delta(&DeltaOptions::default());
    let expected = [0, 3, 4, 5, 8, 9].map(Out::from);
    assert_eq!(delta, Delta::out().insert_range(expected));
}

#[test]
fn block_next_to_gc_is_garbage_collected() {
    let mut doc = Doc::with_client_id(1);
    doc.transact_mut().node_mut("arr").unwrap().insert(0, 1);
    // client 2: GC block (2#0), followed by an item (2#1) with left origin 1#0 (array element)
    // and right origin 2#0 (GC block). Same as in Yjs, such item must be garbage collected
    // instead of being integrated using parent of its left neighbour.
    let input = [1u8, 2, 2, 0, 0, 1, 0xC8, 1, 0, 2, 0, 1, 125, 5, 0];
    let update = Update::decode_v1(&input).unwrap();
    doc.transact_mut().apply_update(update).ok();
    let txn = doc.transact();
    let values: Vec<_> = txn.node("arr").unwrap().iter().collect();
    assert_eq!(values, vec![Out::from(1)]);
}

/// V2 update describing ~2^32 GC blocks in 27 bytes: info column repeats GC forever and length
/// column repeats `1` for ~2^32 times.
const V2_GC_BOMB: [u8; 27] = [
    0, // feature flag
    0, // key clock column: empty
    1, 1, // client column: client 1
    0, // left clock column: empty
    0, // right clock column: empty
    1, 0, // info column: 0 (GC) repeated forever
    1, 0, // string column: no strings
    0, // parent info column: empty
    0, // type ref column: empty
    6, 0x41, 0xfd, 0xff, 0xff, 0xff, 0x0f, // length column: 1 repeated ~2^32 times
    1, 0xff, 0xff, 0xff, 0xff, 0x0f, 0, // 1 client, ~2^32 blocks, starting at clock 0
    0, // empty delete set
];

#[test]
fn v2_run_length_encoded_blocks_are_limited() {
    assert!(matches!(
        Update::decode_v2(&V2_GC_BOMB),
        Err(Error::Custom(_))
    ));
    assert!(yrs::merge_updates_v2([V2_GC_BOMB.as_slice()]).is_err());
}

#[test]
fn v2_run_length_encoded_json_elements_are_limited() {
    // single block with JSON content of ~2^32 empty strings
    let input = [
        0, // feature flag
        0, // key clock column: empty
        1, 1, // client column: client 1
        0, // left clock column: empty
        0, // right clock column: empty
        1, 2, // info column: JSON content without origins
        7, 0, 0x40, 0xfd, 0xff, 0xff, 0xff, 0x0f, // string column: empty strings ~2^32 times
        1, 1, // parent info column: named root type
        0, // type ref column: empty
        5, 0xbe, 0xff, 0xff, 0xff, 0x1f, // length column: 2^32 - 2
        1, 1, 0, // 1 client, 1 block, starting at clock 0
        0, // empty delete set
    ];
    assert!(matches!(Update::decode_v2(&input), Err(Error::Custom(_))));
}

#[test]
fn v2_many_empty_shared_types_within_limits() {
    // run-length encoding legitimately describes many consecutive empty shared types
    // using a very small payload
    let mut doc = Doc::with_client_id(1);
    {
        let mut txn = doc.transact_mut();
        let mut array = txn.node_mut("array").unwrap();
        array.insert_range(0, (0..150_000).map(|_| In::from(Delta::new())));
    }
    let update = doc
        .transact()
        .encode_state_as_update_v2(&StateVector::default());
    assert!(update.len() < 100);

    let mut doc2 = Doc::new();
    doc2.transact_mut()
        .apply_update(Update::decode_v2(&update).unwrap())
        .ok();
    assert_eq!(doc2.transact().node("array").unwrap().len(), 150_000);

    // the limit can be adjusted
    let mut decoder = DecoderV2::new(Cursor::new(&update))
        .unwrap()
        .with_element_limit(1000);
    assert!(Update::decode(&mut decoder).is_err());
    let mut decoder = DecoderV2::new(Cursor::new(&V2_GC_BOMB))
        .unwrap()
        .with_element_limit(1000);
    assert!(Update::decode(&mut decoder).is_err());
}

#[test]
fn block_clock_overflow_is_rejected() {
    let mut doc = Doc::with_client_id(1);
    doc.transact_mut()
        .node_mut("t")
        .unwrap()
        .insert_text(0, "abc");
    // client 1: GC block at clock 2^32-2 of length 2, followed by a string block, which clock
    // overflows to 0 - overlapping with already integrated "abc". Such block used to replace
    // (and free) integrated item still referenced by the document (use-after-free).
    let input = [
        1u8, 2, 1, 0xfe, 0xff, 0xff, 0xff, 0x0f, // 1 client, 2 blocks, client 1, clock 2^32-2
        0, 2, // GC block of length 2
        4, 1, 1, b't', 1, b'x', // string "x" in root type "t"
        0,    // empty delete set
    ];
    assert!(Update::decode_v1(&input).is_err());
    assert_eq!(doc.transact().node("t").unwrap().to_string(), "abc");
}

#[test]
fn pending_update_does_not_poison_document() {
    // fuzzer-generated update with JSON content: when it couldn't be integrated it was stored
    // as pending, and every subsequent attempt to encode document state panicked
    let input = [
        1u8, 2, 10, 0, 196, 89, 74, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 29, 1,
    ];
    let mut doc = Doc::with_client_id(100);
    if let Ok(update) = Update::decode_v1(&input) {
        doc.transact_mut().apply_update(update).ok();
    }
    let txn = doc.transact();
    let _ = txn.encode_state_as_update_v1(&StateVector::default());
    let _ = txn.encode_state_as_update_v2(&StateVector::default());
}

#[test]
fn pending_update_is_kept_when_state_exceeds_element_limit() {
    // V1 update with a single block of `count` empty JSON strings. V2 encodes them using
    // a constant number of bytes, so document state goes over the limit of a default V2 decoder.
    let count = DecoderV2::DEFAULT_ELEMENT_LIMIT + 10_000;
    let mut encoder = EncoderV1::new();
    for byte in [1u8, 1, 1, 0, 0x02, 1, 1, b'a'] {
        encoder.write_u8(byte);
    }
    encoder.write_var(count as u32);
    let mut input = encoder.to_vec();
    input.resize(input.len() + count, 0); // empty strings
    input.push(0); // empty delete set
    let mut doc = Doc::with_client_id(100);
    doc.transact_mut()
        .apply_update(Update::decode_v1(&input).unwrap())
        .unwrap();

    // second update of another client, received before the first one
    let mut other = Doc::with_client_id(2);
    let mut txn = other.transact_mut();
    txn.node_mut("text").unwrap().insert_text(0, "first ");
    let first = txn.encode_update_v1();
    drop(txn);
    let mut txn = other.transact_mut();
    txn.node_mut("text").unwrap().insert_text(6, "second");
    let second = txn.encode_update_v1();
    drop(txn);
    doc.transact_mut()
        .apply_update(Update::decode_v1(&second).unwrap())
        .unwrap();

    let state = doc
        .transact()
        .encode_state_as_update_v2(&StateVector::default());
    let mut decoder = DecoderV2::new(Cursor::new(&state))
        .unwrap()
        .with_element_limit(usize::MAX);
    let mut restored = Doc::with_client_id(101);
    let mut txn = restored.transact_mut();
    txn.apply_update(Update::decode(&mut decoder).unwrap())
        .unwrap();
    txn.apply_update(Update::decode_v1(&first).unwrap())
        .unwrap();
    assert_eq!(txn.node("a").unwrap().len(), count as u32);
    assert_eq!(txn.node("text").unwrap().to_string(), "first second");
}

fn nested_any(depth: usize) -> Any {
    (0..depth).fold(Any::Null, |value, _| Any::from(vec![value]))
}

#[test]
fn deepest_accepted_values_can_be_decoded() {
    let value = nested_any(512);
    let attrs = Attrs::from([(Str::from("key"), nested_any(127))]);
    let mut doc = Doc::with_client_id(1);
    let mut txn = doc.transact_mut();
    txn.node_mut("map")
        .unwrap()
        .insert_attr("key", value.clone());
    txn.node_mut("array").unwrap().insert(0, value.clone());
    let mut text = txn.node_mut("text").unwrap();
    text.insert_text_fmt(0, "abc", &attrs);
    drop(txn);

    let txn = doc.transact();
    let v1 = txn.encode_state_as_update_v1(&StateVector::default());
    let v2 = txn.encode_state_as_update_v2(&StateVector::default());
    for update in [Update::decode_v1(&v1), Update::decode_v2(&v2)] {
        let mut doc = Doc::new();
        let mut txn = doc.transact_mut();
        txn.apply_update(update.unwrap()).unwrap();
        let expected = Out::from(value.clone());
        assert_eq!(txn.node("map").unwrap().attr("key"), Some(expected.clone()));
        assert_eq!(txn.node("array").unwrap().get(0), Some(expected));
        assert_eq!(
            txn.node("text").unwrap().delta(&DeltaOptions::default()),
            Delta::out().insert_text_fmt("abc", &attrs)
        );
    }
}

#[test]
#[should_panic(expected = "inserted value is nested deeper than 512 levels")]
fn too_deep_map_value_is_rejected_on_insert() {
    let mut doc = Doc::new();
    let mut txn = doc.transact_mut();
    txn.node_mut("map")
        .unwrap()
        .insert_attr("key", nested_any(513));
}

#[test]
#[should_panic(expected = "inserted value is nested deeper than 512 levels")]
fn too_deep_array_value_is_rejected_on_insert() {
    let mut doc = Doc::new();
    let mut txn = doc.transact_mut();
    txn.node_mut("array").unwrap().insert(0, nested_any(513));
}

#[test]
#[should_panic(expected = "formatting attribute is nested deeper than 127 levels")]
fn too_deep_attribute_is_rejected_on_insert() {
    let mut doc = Doc::new();
    let mut txn = doc.transact_mut();
    let attrs = Attrs::from([(Str::from("key"), nested_any(128))]);
    let mut text = txn.node_mut("text").unwrap();
    text.insert_text_fmt(0, "abc", &attrs);
}

#[test]
#[should_panic(expected = "formatting attribute is nested deeper than 127 levels")]
fn too_deep_attribute_is_rejected_on_format() {
    let mut doc = Doc::new();
    let mut txn = doc.transact_mut();
    let attrs = Attrs::from([(Str::from("key"), nested_any(128))]);
    let mut text = txn.node_mut("text").unwrap();
    text.insert_text(0, "abc");
    text.format(0, 3, &attrs);
}
