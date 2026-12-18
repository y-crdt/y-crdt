use criterion::*;
use yrs::updates::decoder::Decode;
use yrs::{Doc, Text, Transact, Update};

fn var_uint(buf: &mut Vec<u8>, mut n: u32) {
    while n > 0x7f {
        buf.push(0x80 | (n & 0x7f) as u8);
        n >>= 7;
    }
    buf.push(n as u8);
}

// n unmergeable two-character blocks of one client, then one update whose delete set cuts each
// block once. With a Vec-backed block list every cut moved all later blocks, so this was
// quadratic in n.
fn bench_delete_ranges(c: &mut Criterion) {
    let mut g = c.benchmark_group("block_list/delete_ranges");
    g.sample_size(10);
    for n in [10_000u32, 50_000, 100_000] {
        g.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, &n| {
            b.iter_batched(
                || {
                    let doc = Doc::with_client_id(1);
                    let text = doc.get_or_insert_text("t");
                    for _ in 0..n {
                        let mut txn = doc.transact_mut();
                        text.insert(&mut txn, 0, "aa");
                    }
                    let mut buf = Vec::new();
                    var_uint(&mut buf, 0); // no structs
                    var_uint(&mut buf, 1); // one delete-set client
                    var_uint(&mut buf, 1); // client id
                    var_uint(&mut buf, n); // ranges
                    for k in 0..n {
                        var_uint(&mut buf, 2 * k + 1); // clock
                        var_uint(&mut buf, 1); // len
                    }
                    let update = Update::decode_v1(&buf).unwrap();
                    (doc, update)
                },
                |(doc, update)| {
                    doc.transact_mut().apply_update(update).unwrap();
                    doc
                },
                BatchSize::LargeInput,
            );
        });
    }
    g.finish();
}

criterion_group! {
    name = block_list_benches;
    config = Criterion::default();
    targets = bench_delete_ranges,
}
criterion_main!(block_list_benches);
