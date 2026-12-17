use criterion::*;
use rand::distributions::Alphanumeric;
use rand::prelude::StdRng;
use rand::{Rng, RngCore, SeedableRng};
use std::cell::Cell;
use std::collections::HashMap;
use yrs::lib0::{Cursor, Decode, Read};
use yrs::{Doc, In, Str, TransactionMut, Update};

const N: usize = 6000;
const SQRT_N: usize = 77 * 20;
const SEED: u64 = 0xdeadbeaf;

enum TextOp {
    Insert(u32, String),
    Delete(u32, u32),
}

enum ArrayOp {
    Insert(u32, Vec<u32>),
    Delete(u32, u32),
}

fn b1_1<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let sample: Vec<_> = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|c| c.to_string())
        .collect();

    (0..size as u32)
        .into_iter()
        .zip(sample)
        .map(|(i, str)| TextOp::Insert(i, str))
        .collect()
}

fn b1_2<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let s: String = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|c| c as char)
        .collect();
    vec![TextOp::Insert(0, s)]
}

fn b1_3<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let sample: Vec<_> = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|c| c.to_string())
        .collect();

    (0..size as u32)
        .into_iter()
        .zip(sample)
        .map(|(_, str)| TextOp::Insert(0, str))
        .collect()
}

fn b1_4<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let sample: Vec<_> = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|c| c.to_string())
        .collect();

    (0..size as u32)
        .into_iter()
        .zip(sample)
        .map(|(i, str)| {
            let idx = rng.gen_range(0..i.max(1));
            TextOp::Insert(idx, str)
        })
        .collect()
}

fn gen_string<R: RngCore>(rng: &mut R, min: usize, max: usize) -> String {
    let len = rng.gen_range(min..max);
    rng.sample_iter(&Alphanumeric)
        .take(len)
        .map(|x| x as char)
        .collect()
}

fn b1_5<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    (0..size as u32)
        .into_iter()
        .map(|i| {
            let str = gen_string(rng, 2, 10);
            let idx = rng.gen_range(0..i.max(1));
            TextOp::Insert(idx, str)
        })
        .collect()
}

fn b1_6<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let s: String = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|x| x as char)
        .collect();
    let len = s.len() as u32;
    vec![TextOp::Insert(0, s), TextOp::Delete(0, len)]
}

fn b1_7<R: RngCore>(rng: &mut R, size: usize) -> Vec<TextOp> {
    let total_len = Cell::new(0u32);
    (0..size as u32)
        .into_iter()
        .map(|_| {
            let total = total_len.get();
            let idx = if total == 0 {
                0
            } else {
                rng.gen_range(0..total)
            };
            if total == idx || rng.gen_bool(0.5) {
                let str = {
                    let len = rng.gen_range(2..10);
                    total_len.set(total + len);
                    rng.sample_iter(&Alphanumeric)
                        .take(len as usize)
                        .map(|x| x as char)
                        .collect()
                };
                TextOp::Insert(idx, str)
            } else {
                let hi = (total - idx).min(9);
                let len = if hi == 1 { 1 } else { rng.gen_range(1..hi) };
                total_len.set(total - len);
                TextOp::Delete(idx, len)
            }
        })
        .collect()
}

fn b1_8<R: RngCore>(rng: &mut R, size: usize) -> Vec<ArrayOp> {
    let ops: Vec<ArrayOp> = (0..size)
        .map(|i| ArrayOp::Insert(i as u32, vec![rng.r#gen()]))
        .collect();
    ops
}

fn b1_9<R: RngCore>(rng: &mut R, size: usize) -> Vec<ArrayOp> {
    let sample: Vec<u32> = (0..size).map(|_| rng.r#gen()).collect();
    vec![ArrayOp::Insert(0, sample)]
}

fn b1_10<R: RngCore>(rng: &mut R, size: usize) -> Vec<ArrayOp> {
    (0..size)
        .map(|_| ArrayOp::Insert(0, vec![rng.r#gen()]))
        .collect()
}

fn b1_11<R: RngCore>(rng: &mut R, size: usize) -> Vec<ArrayOp> {
    (0..size)
        .map(|i| {
            let idx = rng.gen_range(0..(i as u32).max(1));
            let values = vec![rng.r#gen()];
            ArrayOp::Insert(idx, values)
        })
        .collect()
}

fn text_benchmark<F>(c: &mut Criterion, name: &str, gen_ops: F)
where
    F: FnOnce(&mut StdRng, usize) -> Vec<TextOp>,
{
    let mut rng = StdRng::seed_from_u64(SEED);
    let ops = gen_ops(&mut rng, N);

    c.bench_with_input(BenchmarkId::new(name, ops.len()), &ops, |b, ops| {
        b.iter(|| {
            let mut doc = Doc::new();
            for op in ops.iter() {
                let mut txn = doc.transact_mut();
                let mut text = txn.node_mut("text").unwrap();
                match op {
                    TextOp::Insert(idx, txt) => text.insert_text(*idx, txt),
                    TextOp::Delete(idx, len) => text.remove(*idx, *len),
                }
            }
        });
    });
}

fn array_benchmark<F>(c: &mut Criterion, name: &str, gen_ops: F)
where
    F: FnOnce(&mut StdRng, usize) -> Vec<ArrayOp>,
{
    let mut rng = StdRng::seed_from_u64(SEED);
    let ops = gen_ops(&mut rng, N);

    c.bench_with_input(BenchmarkId::new(name, ops.len()), &ops, |b, ops| {
        b.iter(|| {
            let mut doc = Doc::new();
            for op in ops.iter() {
                let mut txn = doc.transact_mut();
                let mut array = txn.node_mut("array").unwrap();
                match op {
                    ArrayOp::Insert(idx, values) => array.insert_range(*idx, values.clone()),
                    ArrayOp::Delete(idx, len) => array.remove(*idx, *len),
                }
            }
        });
    });
}

fn concurrent_text_benchmark<F>(c: &mut Criterion, name: &str, gen_ops: F)
where
    F: FnOnce(&mut StdRng, usize) -> Vec<(TextOp, TextOp)>,
{
    let mut rng = StdRng::seed_from_u64(SEED);
    let ops = gen_ops(&mut rng, N);

    fn apply(txn: &mut TransactionMut, op: &TextOp) {
        let mut txt = txn.node_mut("text").unwrap();
        match op {
            TextOp::Insert(idx, content) => txt.insert_text(*idx, content),
            TextOp::Delete(idx, len) => txt.remove(*idx, *len),
        }
    }

    c.bench_with_input(BenchmarkId::new(name, N), &ops, |b, ops| {
        b.iter(|| {
            let mut d1 = Doc::new();
            let mut d2 = Doc::new();

            for (o1, o2) in ops {
                let mut txn1 = d1.transact_mut();
                apply(&mut txn1, o1);
                let u1 = txn1.encode_update_v1();
                drop(txn1);

                let mut txn2 = d2.transact_mut();
                apply(&mut txn2, o2);
                let u2 = txn2.encode_update_v1();
                drop(txn2);

                d1.transact_mut()
                    .apply_update(Update::decode_v1(u2.as_slice()).unwrap());
                d2.transact_mut()
                    .apply_update(Update::decode_v1(u1.as_slice()).unwrap());
            }
        });
    });
}

fn b2_1<R: RngCore>(rng: &mut R, size: usize) -> Vec<(TextOp, TextOp)> {
    let s1 = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|x| x as char)
        .collect();
    let s2 = rng
        .sample_iter(&Alphanumeric)
        .take(size)
        .map(|x| x as char)
        .collect();
    let a = TextOp::Insert(0, s1);
    let b = TextOp::Insert(0, s2);
    vec![(a, b)]
}

fn b2_2<R: RngCore>(rng: &mut R, size: usize) -> Vec<(TextOp, TextOp)> {
    (0..size as u32)
        .into_iter()
        .map(|i| {
            let ca: char = rng.sample_iter(&Alphanumeric).next().unwrap() as char;
            let ia = rng.gen_range(0..i.max(1));

            let cb: char = rng.sample_iter(&Alphanumeric).next().unwrap() as char;
            let ib = rng.gen_range(0..i.max(1));

            (
                TextOp::Insert(ia, ca.to_string()),
                TextOp::Insert(ib, cb.to_string()),
            )
        })
        .collect()
}

fn b2_3<R: RngCore>(rng: &mut R, size: usize) -> Vec<(TextOp, TextOp)> {
    let total_len1 = Cell::new(0u32);
    let total_len2 = Cell::new(0u32);
    (0..size as u32)
        .into_iter()
        .map(|_| {
            let t1 = total_len1.get();
            let i1 = rng.gen_range(0..t1.max(1));
            let s1 = gen_string(rng, 3, 9);
            total_len1.set(t1 + s1.len() as u32);

            let t2 = total_len2.get();
            let i2 = rng.gen_range(0..t2.max(1));
            let s2 = gen_string(rng, 3, 9);
            total_len2.set(t2 + s2.len() as u32);

            (TextOp::Insert(i1, s1), TextOp::Insert(i2, s2))
        })
        .collect()
}

fn b2_4<R: RngCore>(rng: &mut R, size: usize) -> Vec<(TextOp, TextOp)> {
    let mut total_len1 = Cell::new(0u32);
    let mut total_len2 = Cell::new(0u32);

    fn make_op<R: RngCore>(rng: &mut R, total: &mut Cell<u32>) -> TextOp {
        let t = total.get();
        let idx = rng.gen_range(0..t.max(1));
        if t == idx || rng.gen_bool(0.5) {
            let str = gen_string(rng, 3, 9);
            total.set(t + str.len() as u32);
            TextOp::Insert(idx, str)
        } else {
            let hi = (t - idx).min(9);
            let len = if hi == 1 { 1 } else { rng.gen_range(1..hi) };
            total.set(t - len);
            TextOp::Delete(idx, len)
        }
    }

    (0..size as u32)
        .into_iter()
        .map(|_| {
            let o1 = make_op(rng, &mut total_len1);
            let o2 = make_op(rng, &mut total_len2);

            (o1, o2)
        })
        .collect()
}

fn n_concurrent_map_benchmark<F>(c: &mut Criterion, name: &str, f: F)
where
    F: Fn(&mut TransactionMut, usize),
{
    let updates: Vec<_> = (0..SQRT_N)
        .into_iter()
        .map(|i| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            f(&mut txn, i);
            txn.encode_update_v1()
        })
        .collect();

    c.bench_with_input(BenchmarkId::new(name, SQRT_N), &updates, |b, updates| {
        b.iter(|| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            for update in updates {
                txn.apply_update(Update::decode_v1(update.as_slice()).unwrap())
                    .unwrap();
            }
        });
    });
}

fn b3_1(txn: &mut TransactionMut, i: usize) {
    txn.node_mut("map").unwrap().insert_attr("v", i as u32);
}

fn b3_2(txn: &mut TransactionMut, i: usize) {
    let mut o = HashMap::with_capacity(2);
    o.insert(Str::from("name"), i.to_string());
    o.insert(Str::from("address"), "here".to_string());

    txn.node_mut("map").unwrap().insert_attr("v", In::from(o));
}

fn b3_3(txn: &mut TransactionMut, i: usize) {
    let mut str = String::with_capacity(i * SQRT_N);
    for _ in 0..SQRT_N {
        str.push_str(i.to_string().as_str());
    }
    txn.node_mut("map").unwrap().insert_attr("v", str);
}

fn b3_4(c: &mut Criterion, name: &str) {
    let updates: Vec<_> = (0..SQRT_N)
        .into_iter()
        .map(|i| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            txn.node_mut("array").unwrap().insert(0, i.to_string());
            txn.encode_update_v1()
        })
        .collect();

    c.bench_with_input(BenchmarkId::new(name, SQRT_N), &updates, |b, updates| {
        b.iter(|| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            for update in updates {
                txn.apply_update(Update::decode_v1(update.as_slice()).unwrap());
            }
        });
    });
}

fn b4_1(c: &mut Criterion, name: &str) {
    let input = read_input(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../assets/bench-input/b4-editing-trace.bin"
    ));

    c.bench_with_input(BenchmarkId::new(name, input.len()), &input, |b, input| {
        b.iter(|| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            let mut txt = txn.node_mut("text").unwrap();
            for i in input {
                match i {
                    TextOp::Insert(idx, chunk) => txt.insert_text(*idx, chunk),
                    TextOp::Delete(idx, len) => txt.remove(*idx, *len),
                }
            }
        });
    });
}

fn b4_2(c: &mut Criterion, name: &str) {
    let mut buf = Vec::with_capacity(400 * 1024);
    let mut f = std::fs::File::open(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../assets/bench-input/b4-update.bin"
    ))
    .unwrap();
    std::io::Read::read_to_end(&mut f, &mut buf).unwrap();

    c.bench_with_input(BenchmarkId::new(name, buf.len()), &buf, |b, buf| {
        b.iter(|| {
            let mut doc = Doc::new();
            let mut txn = doc.transact_mut();
            txn.apply_update(Update::decode_v1(buf.as_slice()).unwrap());
        });
    });
}

fn read_input(fpath: &str) -> Vec<TextOp> {
    use std::fs::File;
    use yrs::lib0::DecoderV1;

    let mut f = File::open(fpath).unwrap();
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut buf).unwrap();
    let mut decoder = DecoderV1::new(Cursor::new(buf.as_slice()));
    let len: usize = decoder.read_var().unwrap();
    let mut result = Vec::with_capacity(len);
    for _ in 0..len {
        let op: usize = decoder.read_var().unwrap();
        match op {
            1 => {
                let idx: u32 = decoder.read_var().unwrap();
                let chunk = decoder.read_string().unwrap();
                result.push(TextOp::Insert(idx, chunk.to_string()));
            }
            2 => {
                let idx: u32 = decoder.read_var().unwrap();
                let len: u32 = decoder.read_var().unwrap();
                result.push(TextOp::Delete(idx, len));
            }
            _ => panic!("unrecognized TextOp: {}", op),
        }
    }
    result
}

fn bench_b1_1(c: &mut Criterion) {
    text_benchmark(c, "B1.1", b1_1)
}
fn bench_b1_2(c: &mut Criterion) {
    text_benchmark(c, "B1.2", b1_2)
}
fn bench_b1_3(c: &mut Criterion) {
    text_benchmark(c, "B1.3", b1_3)
}
fn bench_b1_4(c: &mut Criterion) {
    text_benchmark(c, "B1.4", b1_4)
}
fn bench_b1_5(c: &mut Criterion) {
    text_benchmark(c, "B1.5", b1_5)
}
fn bench_b1_6(c: &mut Criterion) {
    text_benchmark(c, "B1.6", b1_6)
}
fn bench_b1_7(c: &mut Criterion) {
    text_benchmark(c, "B1.7", b1_7)
}
fn bench_b1_8(c: &mut Criterion) {
    array_benchmark(c, "B1.8", b1_8)
}
fn bench_b1_9(c: &mut Criterion) {
    array_benchmark(c, "B1.9", b1_9)
}
fn bench_b1_10(c: &mut Criterion) {
    array_benchmark(c, "B1.10", b1_10)
}
fn bench_b1_11(c: &mut Criterion) {
    array_benchmark(c, "B1.11", b1_11)
}
fn bench_b2_1(c: &mut Criterion) {
    concurrent_text_benchmark(c, "B2.1", b2_1)
}
fn bench_b2_2(c: &mut Criterion) {
    concurrent_text_benchmark(c, "B2.2", b2_2)
}
fn bench_b2_3(c: &mut Criterion) {
    concurrent_text_benchmark(c, "B2.3", b2_3)
}
fn bench_b2_4(c: &mut Criterion) {
    concurrent_text_benchmark(c, "B2.4", b2_4)
}
fn bench_b3_1(c: &mut Criterion) {
    n_concurrent_map_benchmark(c, "B3.1", b3_1)
}
fn bench_b3_2(c: &mut Criterion) {
    n_concurrent_map_benchmark(c, "B3.2", b3_2)
}
fn bench_b3_3(c: &mut Criterion) {
    n_concurrent_map_benchmark(c, "B3.3", b3_3)
}
fn bench_b3_4(c: &mut Criterion) {
    b3_4(c, "B3.4")
}
fn bench_b4_1(c: &mut Criterion) {
    b4_1(c, "B4.1")
}
fn bench_b4_2(c: &mut Criterion) {
    b4_2(c, "B4.2")
}

criterion_group! {
    name = text;
    config = Criterion::default().sample_size(10);
    targets = bench_b1_1, bench_b1_2, bench_b1_3, bench_b1_4, bench_b1_5, bench_b1_6, bench_b1_7,
}

criterion_group! {
    name = arrays;
    config = Criterion::default().sample_size(10);
    targets = bench_b1_8, bench_b1_9, bench_b1_10, bench_b1_11,
}

criterion_group! {
    name = concurrent;
    config = Criterion::default().sample_size(10);
    targets = bench_b2_1, bench_b2_2, bench_b2_3, bench_b2_4,
}

criterion_group! {
    name = n_concurrent;
    config = Criterion::default().sample_size(10);
    targets = bench_b3_1, bench_b3_2, bench_b3_3, bench_b3_4,
}

criterion_group! {
    name = real_world;
    config = Criterion::default().sample_size(10);
    targets = bench_b4_1, bench_b4_2,
}

criterion_main!(text, arrays, concurrent, n_concurrent, real_world);
