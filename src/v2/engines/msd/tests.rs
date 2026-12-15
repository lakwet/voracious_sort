//! Unit tests of `v2/engines/msd.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

/// Records (key, position) by their key: in key order, none lost. Keys
/// of 64 bits (range within u64) and of 128 bits (wider range).
#[test]
fn records() {
    for_each_case::<u64>(|shape, keys| {
        let a: Vec<(u64, u32)> = keys.iter().enumerate().map(|(i, &k)| (k, i as u32)).collect();
        check(&format!("u64 {}", shape), a, |x: &(u64, u32)| x.0 as u128);
    });
    for_each_case::<u128>(|shape, keys| {
        let a: Vec<(u128, u32)> = keys.iter().enumerate().map(|(i, &k)| (k, i as u32)).collect();
        check(&format!("u128 {}", shape), a, |x: &(u128, u32)| x.0);
    });
}

fn check<T: Copy + Ord, E: Fn(&T) -> u128>(what: &str, a: Vec<T>, enc: E) {
    if a.is_empty() {
        return;
    }
    let lo = a.iter().map(&enc).min().unwrap();
    let hi = a.iter().map(&enc).max().unwrap();
    let mut got = a.clone();
    msd(&mut got, &enc, lo, hi);
    assert!(got.windows(2).all(|w| enc(&w[0]) <= enc(&w[1])), "{} n={}: not sorted", what, a.len());
    assert!(same_values(&got, &a), "{} n={}: records lost", what, a.len());
}

/// A key function returning another key on each call: the sort ends (a
/// bucket whose keys do not share the bits above the pass is finished by
/// insertion, never recursed on with the same range) and keeps every
/// record, or panics on a bound check with every record in the slice.
#[test]
fn lying_keys_end_with_every_record() {
    use std::cell::Cell;
    for n in [65usize, 300, 5000, 40_000] {
        let a: Vec<(u64, u32)> = (0..n as u32).map(|i| (i as u64, i)).collect();
        let state = Cell::new(0x9E37_79B9_7F4A_7C15u64);
        let enc = |_: &(u64, u32)| {
            let x = state.get();
            let x = x ^ (x << 13) ^ (x >> 7) ^ (x << 17);
            state.set(x);
            x as u128
        };
        let mut got = a.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            msd(&mut got, &enc, 0, u64::MAX as u128)
        }));
        assert!(same_values(&got, &a), "n={}: records lost", n);
    }
}
