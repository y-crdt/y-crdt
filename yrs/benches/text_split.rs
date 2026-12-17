use criterion::*;
use yrs::updates::decoder::Decode;
use yrs::{Doc, Text, Transact, Update};

// One long text block, then one update whose delete set has n single-character ranges in
// ascending order, each cutting the block twice. Before the smaller-side split fix this was
// quadratic in n.
fn var_uint(buf: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        buf.push((n as u8 & 0x7f) | 0x80);
        n >>= 7;
    }
    buf.push(n as u8);
}

fn setup(n: u32) -> (Doc, Update) {
    let doc = Doc::with_client_id(1);
    let text = doc.get_or_insert_text("t");
    text.insert(&mut doc.transact_mut(), 0, &"a".repeat(2 * n as usize + 10));

    let mut bytes = Vec::new();
    var_uint(&mut bytes, 0); // no structs
    var_uint(&mut bytes, 1); // one client in the delete set
    var_uint(&mut bytes, 1); // client id
    var_uint(&mut bytes, n as u64); // number of ranges
    for i in 0..n {
        var_uint(&mut bytes, 2 * i as u64 + 1); // clock
        var_uint(&mut bytes, 1); // length
    }
    (doc, Update::decode_v1(&bytes).unwrap())
}

fn bench_delete_ranges(c: &mut Criterion) {
    let mut g = c.benchmark_group("text_split/delete_ranges");
    g.sample_size(10);
    for n in [10_000u32, 50_000, 100_000] {
        g.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, &n| {
            b.iter_batched(
                || setup(n),
                |(doc, update)| {
                    doc.transact_mut().apply_update(update).unwrap();
                    doc
                },
                BatchSize::LargeInput,
            )
        });
    }
    g.finish();
}

criterion_group! {
    name = text_split_benches;
    config = Criterion::default();
    targets = bench_delete_ranges,
}
criterion_main!(text_split_benches);
