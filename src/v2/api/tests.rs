//! Unit tests of `v2/api.rs` (a child module: sees its private items).

// `voracious_mt_sort`, deprecated since 2.2, is still called here on purpose.
#![allow(deprecated)]

use super::*;
use crate::v2::testing::Rng;

/// The multithread sort of floats in the order of the other sorts
/// (`total_cmp`): -0.0 before +0.0, also when the 1.x sort leaves the array
/// as it is (two keys, presorted for its `<=` check) or takes its
/// comparison sort (up to 800 000 keys) or peeka (beyond).
#[test]
fn mt_sort_orders_signed_zeros() {
    let mut r = Rng(101);
    for n in [2usize, 3, 1000, 100_000, 900_000] {
        for threads in [1, 4] {
            let mut a: Vec<f64> = (0..n)
                .map(|_| match r.next() % 4 {
                    0 => 0.0,
                    1 => -0.0,
                    _ => (r.next() % 100) as f64 - 50.0,
                })
                .collect();
            a[0] = 0.0;
            a[n - 1] = -0.0;
            let mut want = a.clone();
            want.sort_unstable_by(|x, y| x.total_cmp(y));
            let mut got = a.clone();
            got.voracious_mt_sort(threads);
            assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f64 n={}", n);
            let a32: Vec<f32> = a.iter().map(|&x| x as f32).collect();
            let mut want = a32.clone();
            want.sort_unstable_by(|x, y| x.total_cmp(y));
            let mut got = a32.clone();
            got.voracious_mt_sort(threads);
            assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f32 n={}", n);
        }
    }
}
