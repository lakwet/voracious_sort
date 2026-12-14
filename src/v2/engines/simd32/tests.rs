//! Unit tests of `v2/engines/simd32.rs`: the networks called directly (the
//! chains reach them only on some CPUs and sizes; a `sort` that did nothing
//! went unseen by every other test on x86, cargo-mutants 2026-12-14).

use super::*;
use crate::v2::testing::Rng;

/// Inputs of `n` keys: random, few values, sorted, reversed, all equal, the
/// padding value and both ends of the range.
fn shapes(n: usize, rng: &mut Rng) -> Vec<(&'static str, Vec<u32>)> {
    vec![
        ("random", (0..n).map(|_| rng.next() as u32).collect()),
        ("few", (0..n).map(|_| (rng.next() % 4) as u32 * 0x4000_0001).collect()),
        ("sorted", (0..n as u32).collect()),
        ("reversed", (0..n as u32).rev().collect()),
        ("equal", vec![7; n]),
        ("extremes", (0..n).map(|i| [0, u32::MAX, 0x8000_0000, 0x7FFF_FFFF][i % 4]).collect()),
    ]
}

/// The keys of `a` in the order of `k ^ flip`.
fn expected(a: &[u32], flip: u32) -> Vec<u32> {
    let mut e = a.to_vec();
    e.sort_unstable_by_key(|&k| k ^ flip);
    e
}

/// Every size up to `SIMD_MAX` around the blocks of 8 / 64 keys, both key
/// orders (unsigned, signed through the flip): `sort` gives the order of
/// `k ^ flip` and keeps every key.
#[test]
fn sort_orders_every_size() {
    if !available() {
        return;
    }
    let mut rng = Rng(0x5EED_0032);
    let sizes =
        [0usize, 1, 2, 7, 8, 9, 31, 32, 33, 63, 64, 65, 127, 128, 129, 200, 255, 256, 511, 512];
    for &n in sizes.iter() {
        for (shape, a) in shapes(n, &mut rng) {
            for flip in [0u32, 0x8000_0000] {
                let mut got = a.clone();
                sort(&mut got, flip);
                assert!(got == expected(&a, flip), "{} n={} flip={:#x}", shape, n, flip);
            }
        }
    }
}

/// `sort_or_range` up to its limit (128 keys on NEON, `SIMD_MAX` with
/// AVX2): below `narrow` values it writes nothing and returns the encoded
/// range of the keys; otherwise it sorts in place and returns `None`.
#[test]
fn sort_or_range_sorts_or_reports() {
    if !available() {
        return;
    }
    let max = if cfg!(target_arch = "aarch64") { 128 } else { SIMD_MAX };
    let mut rng = Rng(0x5EED_0033);
    for &n in [1usize, 8, 33, 64, 65, 127, 128, max].iter() {
        for (shape, a) in shapes(n, &mut rng) {
            for flip in [0u32, 0x8000_0000] {
                for narrow in [0usize, 16, 1 << 20] {
                    let mut got = a.clone();
                    let what = format!("{} n={} flip={:#x} narrow={}", shape, n, flip, narrow);
                    match sort_or_range(&mut got, flip, narrow) {
                        None => assert!(got == expected(&a, flip), "{}: not sorted", what),
                        Some((lo, hi)) => {
                            assert!(got == a, "{}: written though a range came back", what);
                            let enc: Vec<u32> = a.iter().map(|&k| k ^ flip).collect();
                            let (min, max) =
                                (*enc.iter().min().unwrap(), *enc.iter().max().unwrap());
                            assert!(lo <= min && max <= hi, "{}: range misses keys", what);
                            assert!(((hi - lo) as usize) < narrow, "{}: range not narrow", what);
                        },
                    }
                }
            }
        }
    }
}
