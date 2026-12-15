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

/// A key function returning another key on each call, built so that the
/// pass reaches the guard: keys below 2^16 sorted on the range 0..=0xFFFF
/// (the first pass reads bits 8 to 15, which never change, so the cycles
/// complete), a bit 20 toggled on every other call (each bucket's keys then
/// differ above the pass). Each such bucket is finished by insertion (the
/// guard, counted), never recursed on (a recursion on a range spanning bit
/// 20 reads a digit that changes between calls: its cycles index past the
/// array); no panic, every record kept.
#[test]
fn lying_keys_end_with_every_record() {
    use std::cell::Cell;
    let mut r = Rng(59);
    for n in [300usize, 5000, 40_000] {
        let a: Vec<(u64, u32)> = (0..n as u32).map(|i| (r.next() & 0xFFFF, i)).collect();
        let calls = Cell::new(0u64);
        let enc = |x: &(u64, u32)| {
            let c = calls.get();
            calls.set(c + 1);
            (x.0 | (c & 1) << 20) as u128
        };
        INSERTION_GUARD.with(|c| c.set(0));
        let mut got = a.clone();
        msd(&mut got, &enc, 0, 0xFFFF);
        assert!(INSERTION_GUARD.with(|c| c.get()) > 0, "n={}: guard not reached", n);
        assert!(same_values(&got, &a), "n={}: records lost", n);
        assert!(
            got.windows(2).all(|w| w[0].0 >> 8 <= w[1].0 >> 8),
            "n={}: not sorted on the first pass's byte",
            n
        );
    }
}

/// Each element in the region of its digit (`ends` the regions' ends, in
/// order), none lost.
fn in_regions(what: &str, got: &[(usize, u32)], a: &[(usize, u32)], ends: &[usize]) {
    assert!(same_values(got, a), "{}: elements lost", what);
    let mut s = 0;
    for (b, &e) in ends.iter().enumerate() {
        assert!(got[s..e].iter().all(|x| x.0 == b), "{}: bucket {}", what, b);
        s = e;
    }
    assert_eq!(s, got.len(), "{}: regions do not cover the array", what);
}

/// Elements of `n` digits below `k`: random, or skewed (7 in 8 on digit 0,
/// the largest bucket that `permute` never scans).
fn digits(n: usize, k: usize, skew: bool, r: &mut Rng) -> Vec<(usize, u32)> {
    (0..n)
        .map(|i| {
            let d = if skew && !r.next().is_multiple_of(8) {
                0
            } else {
                (r.next() % k as u64) as usize
            };
            (d, i as u32)
        })
        .collect()
}

/// `permute` meeting its contract (the regions count the digits): 1 to 256
/// buckets, sizes around its 4-element rounds, random and skewed digits;
/// every element in its digit's region.
#[test]
fn permute_places_each_element_in_its_region() {
    let mut r = Rng(73);
    for k in [1usize, 2, 3, 9, 256] {
        for n in [0usize, 1, 2, 3, 4, 5, 7, 8, 9, 63, 64, 65, 1000, 5000] {
            for skew in [false, true] {
                let a = digits(n, k, skew, &mut r);
                let mut heads = vec![0usize; k];
                let mut ends = vec![0usize; k];
                let mut sum = 0;
                for b in 0..k {
                    heads[b] = sum;
                    sum += a.iter().filter(|x| x.0 == b).count();
                    ends[b] = sum;
                }
                let mut got = a.clone();
                // SAFETY: the regions count the digits of `got`.
                unsafe { permute(&mut got, &mut heads, &ends, |x: &(usize, u32)| x.0) };
                in_regions(&format!("permute k={} n={} skew={}", k, n, skew), &got, &a, &ends);
            }
        }
    }
}

/// `distribute_blocks` with digits below `k` (its contract): blocks of 1 to
/// 64 elements, 1 to 256 buckets, sizes around a block, random and skewed
/// digits; the returned ends are the counts' prefix sums and every element
/// lies in its digit's region.
#[test]
fn distribute_blocks_places_each_element_in_its_region() {
    fn run<const B: usize>(r: &mut Rng) {
        for k in [1usize, 2, 5, 16, 256] {
            for n in [0usize, 1, 2, B.saturating_sub(1), B, B + 1, 3 * B + 1, 1000, 5000] {
                for skew in [false, true] {
                    let a = digits(n, k, skew, r);
                    let mut got = a.clone();
                    // SAFETY: every digit is below `k`.
                    let ends =
                        unsafe { distribute_blocks::<B, (usize, u32), _>(&mut got, k, |x| x.0) };
                    let mut sum = 0;
                    for (b, &e) in ends.iter().enumerate() {
                        sum += a.iter().filter(|x| x.0 == b).count();
                        assert_eq!(e, sum, "B={} k={} n={}: end of bucket {}", B, k, n, b);
                    }
                    let what = format!("distribute_blocks B={} k={} n={} skew={}", B, k, n, skew);
                    in_regions(&what, &got, &a, &ends);
                }
            }
        }
    }
    let mut r = Rng(79);
    run::<1>(&mut r);
    run::<2>(&mut r);
    run::<4>(&mut r);
    run::<8>(&mut r);
    run::<64>(&mut r);
}
