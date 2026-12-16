//! Unit tests of `v2/engines/small/mod.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

/// Every length up to the limit of each sort, in every shape, unsigned
/// and signed order (codec: flip the sign bit).
macro_rules! check {
    ($u:ty) => {
        let flip = |k: $u| k ^ 1 << (<$u>::BITS - 1);
        for n in 0..=MERGE_MAX {
            for (shape, raw) in shapes(n, n as u64 + 1) {
                for way in 0..2 {
                    let a: Vec<$u> = raw.iter().map(|&x| <$u>::from_raw(x)[way]).collect();
                    let what = format!("{} {} n={}", stringify!($u), shape, n);
                    let mut expected = a.clone();
                    expected.sort_unstable();
                    let mut got = a.clone();
                    merge_sort(&mut got, |k| k, |k| k);
                    assert!(got == expected, "merge_sort {}", what);
                    let mut got = a.clone();
                    merge_sort(&mut got, flip, flip);
                    assert!(
                        sorted_by(&got, flip) && same_values(&got, &a),
                        "merge_sort signed {}",
                        what
                    );
                    let mut got = a.clone();
                    block_merge_sort(&mut got);
                    assert!(got == expected, "block_merge_sort {}", what);
                    if n <= NETWORK_MAX {
                        let mut got = a.clone();
                        network_sort(&mut got, |k| k, |k| k);
                        assert!(got == expected, "network_sort {}", what);
                        let mut got = a.clone();
                        network_sort(&mut got, flip, flip);
                        assert!(
                            sorted_by(&got, flip) && same_values(&got, &a),
                            "network_sort signed {}",
                            what
                        );
                    }
                }
            }
        }
    };
}

#[test]
fn every_length() {
    check!(u8);
    check!(u16);
    check!(u32);
    check!(u64);
    check!(u128);
}

/// The rank sort at every length up to its limit, in every shape, unsigned
/// and signed order, plus the keys equal to the block padding (255) and the
/// lengths around the 16-key blocks: through its entry (AVX2 on x86-64 CPUs
/// that have it) and through the baseline body (NEON, SSE2).
#[test]
fn rank_sort_every_length() {
    for n in 0..=rank::RANK_MAX {
        let mut cases = shapes(n, n as u64 + 7);
        cases.push(("all 255", vec![255; n]));
        let ends = (0..n as u64).map(|i| if i % 3 == 0 { 0 } else { 255 }).collect();
        cases.push(("255 and 0", ends));
        for (shape, raw) in cases {
            let a: Vec<u8> = raw.iter().map(|&x| (x ^ x >> 8 ^ x >> 16) as u8).collect();
            let s: Vec<i8> = a.iter().map(|&x| x as i8).collect();
            let mut want_u = a.clone();
            want_u.sort_unstable();
            let mut want_i = s.clone();
            want_i.sort_unstable();
            let sorts: [(&str, fn(&mut [u8], u8)); 2] =
                [("entry", rank::rank_sort), ("body", rank::rank_sort_body)];
            for (name, sort) in sorts {
                let mut got = a.clone();
                sort(&mut got, 0);
                assert!(got == want_u, "rank {} u8 {} n={}", name, shape, n);
                let mut got = a.clone();
                sort(&mut got, 0x80);
                let got: Vec<i8> = got.iter().map(|&x| x as i8).collect();
                assert!(got == want_i, "rank {} i8 {} n={}", name, shape, n);
            }
        }
    }
}

/// The rank sort's bounds: from two blocks, at most 64 keys (n² / 16 lane
/// compares against the 256-entry count), never past a byte's ranks.
#[test]
fn rank_bounds() {
    let max = rank::rank_max();
    assert!(max == 0 || (rank::RANK_MIN..=64).contains(&max), "rank_max {}", max);
    assert!(max <= rank::RANK_MAX);
    assert_eq!(rank::RANK_MIN, NETWORK_MAX, "the network keeps the arrays under 32 keys");
}

/// The two windows of `sort_exact`: one or two bytes of varying bits
/// sorted, three (4 bits at 0, 20 and 40: at most `EXACT_MAX` bits) or more
/// than `EXACT_KEYS` keys declined with the keys untouched.
#[test]
fn windows64_declines_three_windows() {
    use super::windows64::{sort_exact, windows, EXACT_KEYS};
    assert_eq!(windows(0), None);
    assert_eq!(windows(0xF0), Some(([0, 0], 1)));
    assert_eq!(windows(0xF << 40 | 0xF), Some(([36, 0], 2)));
    assert_eq!(windows(0xF << 40 | 0xF << 20 | 0xF), None);
    let mut r = Rng(97);
    for (var, ok) in
        [(0xFFu64, true), (0xF << 40 | 0xF, true), (0xF << 40 | 0xF << 20 | 0xF, false)]
    {
        for n in [2usize, 100, EXACT_KEYS, EXACT_KEYS + 1] {
            for flip in [0, 1u64 << 63] {
                let a: Vec<u64> =
                    (0..n).map(|_| 0x5500_0000_0000_0000 | (r.next() & var)).collect();
                let mut got = a.clone();
                let done = sort_exact(&mut got, flip, var);
                assert_eq!(done, ok && n <= EXACT_KEYS, "var={:#x} n={}", var, n);
                if done {
                    let mut e = a.clone();
                    e.sort_unstable_by_key(|k| k ^ flip);
                    assert!(got == e, "var={:#x} n={}", var, n);
                } else {
                    assert!(got == a, "var={:#x} n={}: declined but changed", var, n);
                }
            }
        }
    }
}

/// `network_sort`'s hard check: `NETWORK_MAX` keys sorted, one more panics
/// (the networks would sort nothing).
#[test]
fn network_sort_checks_its_length() {
    let mut a: Vec<u32> = (0..NETWORK_MAX as u32).rev().collect();
    network_sort(&mut a, |k| k, |k| k);
    assert!(a.windows(2).all(|w| w[0] <= w[1]));
    let mut over: Vec<u32> = (0..NETWORK_MAX as u32 + 1).rev().collect();
    let r = std::panic::catch_unwind(move || network_sort(&mut over, |k| k, |k| k));
    assert!(r.is_err());
}
