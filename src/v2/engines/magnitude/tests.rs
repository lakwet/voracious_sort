//! Unit tests of `v2/engines/magnitude.rs`.

use super::*;
use crate::adversarial::Rng;

/// Log-uniform keys: a random bit length from 1 to `top`, random bits below.
fn log_uniform(n: usize, top: u32, seed: u64) -> Vec<u64> {
    let mut r = Rng(seed | 1);
    (0..n)
        .map(|_| {
            let j = (r.next() % top as u64) as u32;
            let low = 1u64 << j;
            low | (r.next() & (low - 1))
        })
        .collect()
}

fn flip(k: u64) -> u64 { k ^ (1 << 63) }

/// Sorts with `magnitude::sort` (`sort_unstable` on each class) and checks
/// the order of the encoded keys and the multiset; returns the classes
/// sorted.
fn sorted_by_magnitude(keys: &[u64], enc: fn(u64) -> u64) -> usize {
    let mut got = keys.to_vec();
    let mut calls = 0;
    sort(&mut got, enc, |c: &mut [u64]| {
        assert!(c.len() > 1, "a class of {} key sorted", c.len());
        calls += 1;
        c.sort_unstable_by_key(|&k| enc(k));
    });
    assert!(got.windows(2).all(|w| enc(w[0]) <= enc(w[1])), "not sorted");
    let mut want = keys.to_vec();
    want.sort_unstable();
    let mut have = got.clone();
    have.sort_unstable();
    assert_eq!(want, have, "keys changed");
    calls
}

/// `class`: the bit length of `e - min`, at the edges of each power of two
/// and of the whole range.
#[test]
fn class_is_the_bit_length_above_min() {
    assert_eq!(class(7, 7), 0);
    assert_eq!(class(8, 7), 1);
    assert_eq!(class(9, 7), 2);
    assert_eq!(class(10, 7), 2);
    assert_eq!(class(11, 7), 3);
    assert_eq!(class((1 << 40) - 1, 0), 40);
    assert_eq!(class(1 << 40, 0), 41);
    assert_eq!(class(u64::MAX, 0), 64);
    assert_eq!(class(u64::MAX, 1), 64);
}

/// `pays`: log-uniform keys over 64 bit lengths, and exactly 8 of the
/// sampled keys in each of 8 classes, pass; uniform keys, a constant array,
/// 9 sampled keys in one class, and fewer than `SAMPLE` keys do not.
#[test]
fn pays_on_classes_holding_at_most_an_eighth() {
    assert!(pays(&log_uniform(10_000, 64, 1), |k| k));
    let mut r = Rng(5);
    let uniform: Vec<u64> = (0..10_000).map(|_| r.next()).collect();
    assert!(!pays(&uniform, |k| k));
    assert!(!pays(&vec![42u64; 1000], |k| k));
    assert!(!pays(&log_uniform(SAMPLE - 1, 64, 2), |k| k));
    // The keys `pays` reads (i * n / SAMPLE) put in 8 classes, 8 each; then
    // one moved from class 1 to class 8: 9 there.
    let n = 6400;
    let build = |classes: [u32; SAMPLE]| {
        let mut a = vec![0u64; n];
        for (i, &c) in classes.iter().enumerate() {
            a[i * n / SAMPLE] = if c == 0 { 0 } else { 1u64 << (c - 1) };
        }
        a
    };
    let even: [u32; SAMPLE] = std::array::from_fn(|i| (i % 8) as u32 * 8 + 1);
    assert!(pays(&build(even), |k| k), "8 a class");
    let mut skewed = even;
    let at = skewed.iter().position(|&c| c == 1).unwrap();
    skewed[at] = 57;
    assert!(!pays(&build(skewed), |k| k), "9 in one class");
}

/// `sort`: log-uniform keys (with and without an offset, through the sign
/// flip of i64 keys around zero), all keys in one class, two keys, sizes
/// around the 4 lanes; each class of two keys or more sorted once.
#[test]
fn sort_orders_classes_and_sorts_each() {
    for &n in &[2usize, 3, 4, 5, 63, 64, 65, 1000, 100_000] {
        let keys = log_uniform(n, 64, n as u64);
        sorted_by_magnitude(&keys, |k| k);
        let offset: Vec<u64> = keys.iter().map(|&k| (k >> 2).wrapping_add(1 << 40)).collect();
        sorted_by_magnitude(&offset, |k| k);
        // i64 keys around zero: half of them negated.
        let signed: Vec<u64> = keys
            .iter()
            .enumerate()
            .map(
                |(i, &k)| {
                    if i % 2 == 0 {
                        (k >> 1) as i64 as u64
                    } else {
                        (-((k >> 1) as i64)) as u64
                    }
                },
            )
            .collect();
        sorted_by_magnitude(&signed, flip);
    }
    // One class: the keys of [2^20, 2^21) above a minimum of 2^20.
    let mut r = Rng(9);
    let one: Vec<u64> = (0..5000).map(|_| (1 << 20) | (r.next() & ((1 << 20) - 1))).collect();
    let mut one_min = one.clone();
    one_min.push(0);
    assert!(sorted_by_magnitude(&one, |k| k) >= 1);
    sorted_by_magnitude(&one_min, |k| k);
    // Every key equal: one class of n keys.
    assert_eq!(sorted_by_magnitude(&vec![7u64; 300], |k| k), 1);
    // 0 and 1 keys: nothing to do.
    let mut none: Vec<u64> = Vec::new();
    sort(&mut none, |k| k, |_: &mut [u64]| panic!("class sorted"));
    let mut single = vec![5u64];
    sort(&mut single, |k| k, |_: &mut [u64]| panic!("class sorted"));
    assert_eq!(single, [5]);
}

/// The adversary of `pays` (`magnitude_late`: the keys it reads
/// log-uniform, the others in one class): still sorted.
#[test]
fn sort_on_its_adversary() {
    for &n in &[640usize, 6400, 64_000] {
        let keys: Vec<u64> =
            crate::adversarial::magnitude_late(n, 64, 3).iter().map(|&k| k as u64).collect();
        assert!(pays(&keys, |k| k), "the adversary passes the gate");
        sorted_by_magnitude(&keys, |k| k);
    }
}

/// Miri: the scatter into uninitialised slots and their reading as keys.
#[test]
fn miri_magnitude_sort() {
    for &n in &[2usize, 7, 70] {
        sorted_by_magnitude(&log_uniform(n, 64, 11), |k| k);
        sorted_by_magnitude(&log_uniform(n, 64, 12), flip);
    }
}

/// `pays` reads its sample at `spread(i, SAMPLE, n)`: the positions of the
/// former `i * n / SAMPLE` wherever that product fits (the answer unchanged
/// on 64-bit targets), and no overflow past 68 million keys on 32-bit ones.
#[test]
fn pays_sample_positions() {
    for n in [SAMPLE, SAMPLE + 1, 1000, 65_537, 1 << 20] {
        for i in 0..SAMPLE {
            assert_eq!(spread(i, SAMPLE, n), i * n / SAMPLE);
        }
    }
    let n = 68_174_085usize;
    let last = (SAMPLE as u64 - 1) * n as u64 / SAMPLE as u64;
    assert_eq!(spread(SAMPLE - 1, SAMPLE, n), last as usize);
    for seed in 1..6u64 {
        let keys = log_uniform(10_000, 40, seed);
        let old: [u64; SAMPLE] = std::array::from_fn(|i| keys[i * keys.len() / SAMPLE]);
        let min = old.iter().fold(u64::MAX, |m, &e| m.min(e));
        let mut counts = [0usize; CLASSES];
        old.iter().for_each(|&e| counts[class(e, min)] += 1);
        assert_eq!(pays(&keys, |k| k), counts.iter().all(|&c| 8 * c <= SAMPLE));
    }
}

/// `class_counts` against a naive count (the bit length by `ilog2`), on
/// every length around its quads of 4 lanes (0 to 9, 1000 to 1003): log-
/// uniform keys (identity and the i64 sign flip around zero), `min` the
/// keys' minimum or below it (0), keys all equal to `min` (class 0), keys at
/// 64 bits above `min` (class 64), one class only in one lane and another
/// in the others (consecutive keys of one class, then alternating); the
/// counts sum to n.
#[test]
fn class_counts_match_a_naive_count() {
    let naive = |keys: &[u64], enc: fn(u64) -> u64, min: u64| -> [usize; CLASSES] {
        let mut c = [0usize; CLASSES];
        for &k in keys {
            let d = enc(k) - min;
            c[if d == 0 { 0 } else { d.ilog2() as usize + 1 }] += 1;
        }
        c
    };
    let check = |keys: &[u64], enc: fn(u64) -> u64, what: &str| {
        let min = keys.iter().fold(u64::MAX, |m, &k| m.min(enc(k)));
        for m in [min, 0] {
            let got = class_counts(keys, enc, m);
            assert_eq!(got, naive(keys, enc, m), "{} n={} min={}", what, keys.len(), m);
            assert_eq!(got.iter().sum::<usize>(), keys.len());
        }
    };
    let sizes = [0usize, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1000, 1001, 1002, 1003];
    for n in sizes {
        let keys = log_uniform(n, 64, 7 + n as u64);
        check(&keys, |k| k, "log-uniform");
        let signed: Vec<u64> = keys.iter().map(|&k| (k >> 1).wrapping_neg()).collect();
        check(&signed, flip, "signed");
        check(&vec![42u64; n], |k| k, "equal");
        let ends: Vec<u64> = (0..n).map(|i| if i % 3 == 0 { 0 } else { u64::MAX }).collect();
        check(&ends, |k| k, "0 and u64::MAX");
        let lane: Vec<u64> = (0..n).map(|i| if i % 4 == 0 { 1 << 50 } else { 5 }).collect();
        check(&lane, |k| k, "one lane");
        let halves: Vec<u64> = (0..n).map(|i| if i < n / 2 { 1 << 20 } else { 1 }).collect();
        check(&halves, |k| k, "halves");
    }
}
