//! Unit tests of the f64 chain (a child module: sees its private items).

use super::{float_order, head_ordered, raw_i64_chain, sort, FloatOrder, ORDER_HEAD};
use crate::v2::testing::*;

/// The order `total_cmp` sees: ascending, descending (both when all equal),
/// or neither.
fn want(v: &[f64]) -> (bool, bool) {
    (
        v.windows(2).all(|p| p[0].total_cmp(&p[1]).is_le()),
        v.windows(2).all(|p| p[0].total_cmp(&p[1]).is_ge()),
    )
}

fn order_of(v: &[f64]) -> FloatOrder {
    let bits: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
    float_order(&bits)
}

/// `float_order` on arrays whose ends have different signs (its callers'
/// condition), against `total_cmp`: sorted, reversed, one key moved at the
/// start, the middle or the end; with repeats, signed zeros, NaNs of both
/// signs, infinities and subnormals; every length around the scan's blocks.
#[test]
fn float_order_matches_total_cmp() {
    let mut r = Rng(97);
    let specials = [
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -f64::NAN,
        f64::MIN_POSITIVE / 2.0,
        -f64::MIN_POSITIVE / 2.0,
        1.0,
        -1.0,
    ];
    for n in [2usize, 3, 4, 31, 32, 33, 34, 63, 64, 65, 100, 1000] {
        for mix in 0..3 {
            let mut v: Vec<f64> = (0..n)
                .map(|_| match mix {
                    0 => (r.next() % 1000) as f64 - 500.0,
                    1 => (r.next() % 7) as f64 - 3.0,
                    _ => specials[(r.next() % 10) as usize],
                })
                .collect();
            v[0] = -2.0;
            v[n - 1] = 2.0;
            v.sort_by(|a, b| a.total_cmp(b));
            let mut cases = vec![v.clone(), v.iter().rev().copied().collect()];
            for &(i, j) in [(0, 1), (n / 2, n - 1), (n - 2, n - 1)].iter() {
                for base in [&cases[0].clone(), &cases[1].clone()] {
                    let mut b = base.clone();
                    b.swap(i, j);
                    cases.push(b);
                }
            }
            for c in cases {
                if (c[0].to_bits() ^ c[n - 1].to_bits()) >> 63 == 0 {
                    continue;
                }
                let got = order_of(&c);
                let what = format!("n={} mix={} {:?}", n, mix, &c[..n.min(8)]);
                match want(&c) {
                    (true, _) => assert_eq!(got, FloatOrder::Ascending, "{}", what),
                    (false, true) => assert_eq!(got, FloatOrder::Descending, "{}", what),
                    _ => assert_eq!(got, FloatOrder::Unsorted, "{}", what),
                }
            }
        }
    }
}

/// One run descending as i64 with mixed ends: descending floats when only
/// the last key is negative, unsorted when two are (a positive run, then
/// negatives descending as i64 = ascending floats).
#[test]
fn float_order_single_run() {
    assert_eq!(order_of(&[3.0, 1.0, -0.5]), FloatOrder::Descending);
    assert_eq!(order_of(&[3.0, 1.0, -2.0, -1.0]), FloatOrder::Unsorted);
    assert_eq!(order_of(&[-1.0, 2.0]), FloatOrder::Ascending);
    assert_eq!(order_of(&[2.0, -1.0]), FloatOrder::Descending);
}

/// `head_ordered`: the first `ORDER_HEAD` raw bits ordered either way as
/// i64 (equal keys count as ordered); a break just inside the head is seen,
/// one just past it is not.
#[test]
fn head_ordered_reads_the_head_only() {
    let up: Vec<u64> = (0..100u64).collect();
    assert!(head_ordered(&up));
    let down: Vec<u64> = up.iter().rev().copied().collect();
    assert!(head_ordered(&down));
    assert!(head_ordered(&[7u64; 50]));
    let mut b = up.clone();
    b.swap(ORDER_HEAD - 2, ORDER_HEAD - 1);
    assert!(!head_ordered(&b));
    let mut b = up.clone();
    b.swap(ORDER_HEAD - 1, ORDER_HEAD);
    assert!(head_ordered(&b));
    // As i64: a negative raw word is below every non-negative one.
    assert!(!head_ordered(&[1u64, 1 << 63, 2]));
    assert!(head_ordered(&[2u64, 1, 1 << 63]));
}

/// `raw_i64_chain` and the whole `sort` give the `total_cmp` order (bit for
/// bit: signed zeros and NaN payloads kept) on every size around the
/// network, the head, and the chains' limits, for random, few-valued,
/// ordered and special-valued keys.
#[test]
fn raw_chain_and_sort_total_order() {
    let mut r = Rng(5);
    let specials =
        [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 1e-310, -1e-310];
    for &n in SIZES.iter() {
        for shape in 0..5 {
            let a: Vec<f64> = (0..n)
                .map(|i| match shape {
                    0 => f64::from_bits(r.next()),
                    1 => (r.next() % 5) as f64 - 2.0,
                    2 => i as f64 - (n / 2) as f64,
                    3 => specials[(r.next() % 8) as usize],
                    _ => (r.next() % 100) as f64 * 0.25,
                })
                .collect();
            let mut want = a.clone();
            want.sort_by(|x, y| x.total_cmp(y));
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
            let mut got = a.clone();
            raw_i64_chain(&mut got);
            assert_eq!(bits(&got), bits(&want), "raw n={} shape={}", n, shape);
            for start in [a.clone(), want.clone(), want.iter().rev().copied().collect()] {
                let mut got = start;
                sort(&mut got);
                assert_eq!(bits(&got), bits(&want), "sort n={} shape={}", n, shape);
            }
        }
    }
}
