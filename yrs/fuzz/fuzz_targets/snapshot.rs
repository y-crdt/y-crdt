#![no_main]
//! Decodes snapshots and uses them to restore past document state and compute text diffs.

use libfuzzer_sys::fuzz_target;
use yrs::lib0::{Decode, EncoderV1};
use yrs::{DeltaOptions, Snapshot, SnapshotFormatter};

fuzz_target!(|data: &[u8]| {
    for snapshot in [Snapshot::decode_v1(data), Snapshot::decode_v2(data)] {
        if let Ok(snapshot) = snapshot {
            let doc = yrs_fuzz::load_doc(&yrs_fuzz::seeds().state_no_gc_v1, true);
            let txn = doc.transact();
            let mut encoder = EncoderV1::new();
            let _ = txn.encode_state_from_snapshot(&snapshot, &mut encoder);
            let text = txn.node(yrs_fuzz::TEXT).unwrap();
            let current = txn.snapshot();
            for fmt in [
                SnapshotFormatter::single(snapshot.clone()),
                SnapshotFormatter::new(snapshot, current),
            ] {
                let _ = text.formatted(&fmt).delta(&DeltaOptions::default());
            }
        }
    }
});
