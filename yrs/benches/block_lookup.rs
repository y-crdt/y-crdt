use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use yrs::updates::decoder::Decode;
use yrs::{Doc, Map, MapPrelim, Transact, Update};

fn apply_nested_maps(c: &mut Criterion) {
    for count in [1_000, 10_000] {
        let source = Doc::with_client_id(1);
        let root = source.get_or_insert_map("root");
        let mut txn = source.transact_mut();
        for i in 0..count {
            let map = root.insert(&mut txn, i.to_string(), MapPrelim::default());
            for key in ["a", "b", "c", "d", "e", "f", "g", "h"] {
                map.insert(&mut txn, key, i);
            }
        }
        let bytes = txn.encode_update_v1();
        drop(txn);

        c.bench_function(&format!("apply_nested_maps/{}", count), |b| {
            // Keep decoding and document destruction outside the measurement.
            b.iter_batched(
                || (Doc::new(), Update::decode_v1(&bytes).unwrap()),
                |(doc, update)| {
                    doc.transact_mut().apply_update(update).unwrap();
                    doc
                },
                BatchSize::PerIteration,
            );
        });
    }
}

criterion_group!(benches, apply_nested_maps);
criterion_main!(benches);
