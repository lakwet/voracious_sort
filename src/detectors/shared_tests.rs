//! Unit tests of the plain functions of `v2/detectors/shared.rs`.

use super::*;

/// Same answer as the product it replaces, wherever the product fits.
#[test]
fn too_many_misses_matches_the_product() {
    for per in [1usize, 2, 3, 7, 64] {
        for n in 0..300usize {
            for missed in 0..=n {
                let product = missed * per > n;
                assert_eq!(too_many_misses(missed, n, per), product, "{missed} {n} {per}");
            }
        }
    }
}

/// No overflow where the product would (n and missed near `usize::MAX`).
#[test]
fn too_many_misses_without_overflow() {
    let n = usize::MAX;
    assert!(!too_many_misses(n / 64, n, 64));
    assert!(too_many_misses(n / 64 + 1, n, 64));
    assert!(too_many_misses(n, n, 64));
    // The 32-bit case of the review: 2^26 keys missed out of 2^31.
    assert!(!too_many_misses(1 << 25, 1 << 31, 64));
    assert!(too_many_misses((1 << 25) + 1, 1 << 31, 64));
}
