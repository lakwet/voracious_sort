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
/// and signed order, with and without its order guard, plus the keys equal
/// to the block padding (255) and the lengths around the 16-key blocks.
#[test]
fn rank_sort_every_length() {
    for n in 0..=rank::RANK_MAX {
        let mut cases = shapes(n, n as u64 + 7);
        cases.push(("all 255", vec![255; n]));
        let ends = (0..n as u64).map(|i| if i % 3 == 0 { 0 } else { 255 }).collect();
        cases.push(("255 and 0", ends));
        let cases = cases.into_iter().flat_map(|c| [(c.clone(), false), (c, true)]);
        for ((shape, raw), guard) in cases {
            let a: Vec<u8> = raw.iter().map(|&x| (x ^ x >> 8 ^ x >> 16) as u8).collect();
            let mut expected = a.clone();
            expected.sort_unstable();
            let mut got = a.clone();
            rank::rank_sort(&mut got, 0, guard);
            assert!(got == expected, "rank_sort u8 {} n={} guard={}", shape, n, guard);
            let mut got = a.clone();
            rank::rank_sort_with(&mut got, 0, guard, true);
            assert!(got == expected, "rank_sort on_keys u8 {} n={} guard={}", shape, n, guard);
            let s: Vec<i8> = a.iter().map(|&x| x as i8).collect();
            let mut expected = s.clone();
            expected.sort_unstable();
            let mut got: Vec<u8> = a.clone();
            rank::rank_sort(&mut got, 0x80, guard);
            let got: Vec<i8> = got.iter().map(|&x| x as i8).collect();
            assert!(got == expected, "rank_sort i8 {} n={} guard={}", shape, n, guard);
            let mut got: Vec<u8> = a.clone();
            rank::rank_sort_with(&mut got, 0x80, guard, true);
            let got: Vec<i8> = got.iter().map(|&x| x as i8).collect();
            assert!(got == expected, "rank_sort on_keys i8 {} n={} guard={}", shape, n, guard);
        }
    }
}
