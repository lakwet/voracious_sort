//! Unit tests of `v2/engines/counting.rs` (a child module: sees its private items).

use super::*;
use crate::pipelines::devour::keys::{flip16, flip32, flip64, flip8, id16, id32, id64, id8};
use crate::testing::*;

/// The detectors count from `FEW_MIN` keys on: shorter arrays never
/// reach these sorts.
const MIN: usize = crate::detectors::special::FEW_MIN;

/// `domain_count` on 8- and 16-bit keys, unsigned and signed codecs.
macro_rules! domain {
    ($u:ty, $enc:ident) => {
        for_each_case::<$u>(|shape, a| {
            if a.len() < MIN {
                return;
            }
            let mut got = a.clone();
            domain_count(&mut got, $enc, $enc);
            let what =
                format!("domain {} {} {} n={}", stringify!($u), stringify!($enc), shape, a.len());
            assert!(sorted_by(&got, $enc), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
        })
    };
}

#[test]
fn domain() {
    domain!(u8, id8);
    domain!(u8, flip8);
    domain!(u16, id16);
    domain!(u16, flip16);
}

/// `exact_count` over the exact range of the keys (narrow ones), and
/// `window_count` from a sample range: sorted when it returns `true`,
/// untouched otherwise; narrow keys always counted.
macro_rules! ranges {
    ($u:ty, $enc:ident) => {
        for_each_case::<$u>(|shape, a| {
            if a.len() < MIN {
                return;
            }
            let what = format!("{} {} {} n={}", stringify!($u), stringify!($enc), shape, a.len());
            let lo = a.iter().map(|&k| $enc(k)).min().unwrap();
            let hi = a.iter().map(|&k| $enc(k)).max().unwrap();
            let width = (hi - lo) as u128 + 1;
            if width <= 1 << 16 {
                let mut got = a.clone();
                exact_count(&mut got, lo, width as usize, $enc, $enc);
                assert!(sorted_by(&got, $enc), "exact {}: not sorted", what);
                assert!(same_values(&got, &a), "exact {}: values changed", what);
            }
            // The window starts on the range of the first and middle keys,
            // when narrow against the limit (the callers' condition).
            let (x, y) = (a[0], a[a.len() / 2]);
            let (s, t) = if $enc(x) <= $enc(y) { (x, y) } else { (y, x) };
            if 2 * (($enc(t) - $enc(s)) as u128 + 1) >= 1 << 16 {
                return;
            }
            let mut got = a.clone();
            if window_count(&mut got, s, t, 1 << 16, $enc, $enc) {
                assert!(sorted_by(&got, $enc), "window {}: not sorted", what);
                assert!(same_values(&got, &a), "window {}: values changed", what);
            } else {
                assert!(got == a, "window {}: gave up but changed", what);
                assert!(width > 1 << 16, "window {}: narrow keys not counted", what);
            }
        })
    };
}

#[test]
fn exact_and_window() {
    ranges!(u32, id32);
    ranges!(u32, flip32);
    ranges!(u64, id64);
    ranges!(u64, flip64);
}

/// `window_count_runs` on keys in runs of 8 (its blocks of one value
/// counted at once on ARM), with the window's table on 4 lanes and on one
/// (wider than `LANES_MAX_WIDTH`, or more than half the keys), and a window
/// that grows (keys past the first and middle keys' range at the end):
/// sorted when it returns `true`, untouched otherwise.
#[test]
fn window_count_runs_every_lane_count() {
    let mut r = Rng(29);
    // (keys, distinct values, spread of the values)
    let cases = [(10_000, 50, 100), (1_024, 100, 1_000), (100_000, 2_000, 10_000)];
    for &(n, values, spread) in cases.iter() {
        for &late in [false, true].iter() {
            let mut a: Vec<u32> = (0..n / 8)
                .flat_map(|_| {
                    let v = 1_000 + (r.next() % values) as u32 * (spread / values as u32);
                    std::iter::repeat_n(v, 8)
                })
                .collect();
            if late {
                let k = a.len();
                a[k - 8..].fill(1_000 + 3 * spread);
            }
            let what = format!("n={} values={} spread={} late={}", n, values, spread, late);
            let lo = a.iter().copied().min().unwrap();
            let (x, y) = (a[0], a[a.len() / 2]);
            let (s, t) = (x.min(y).min(lo), x.max(y));
            let mut got = a.clone();
            if window_count_runs(&mut got, s, t, 1 << 16, id32, id32) {
                assert!(sorted_by(&got, id32), "{}: not sorted", what);
                assert!(same_values(&got, &a), "{}: values changed", what);
            } else {
                assert!(got == a, "{}: gave up but changed", what);
            }
        }
    }
}

/// u64 keys in a narrow window and one key 2^32 past it, outside the
/// window's first range: counted as outside (the window grows or gives up),
/// never wrapped into the window, on a target whose `usize` has 32 bits too
/// (`window_offset`; a key 2^32 + 50 read as offset 50 replaced a value).
#[test]
fn window_count_far_key_u64() {
    for n in [1_000usize, 5_000] {
        for at in [n / 2, n - 1] {
            let mut a: Vec<u64> = (0..n as u64).map(|i| i % 100).collect();
            a[at] = (1u64 << 32) + 50;
            let mut got = a.clone();
            if window_count(&mut got, 0u64, 99u64, 1 << 16, id64, id64) {
                let mut e = a.clone();
                e.sort_unstable();
                assert!(got == e, "n={} at={}: not the sorted keys", n, at);
            } else {
                assert!(got == a, "n={} at={}: gave up but changed", n, at);
            }
        }
    }
}

/// The wrapped window count's split below the window's base (the split
/// offset saturates at 0) and past its end (at the width): the keys sorted
/// either way, every key kept. Also a split 2^32 + 50 above the base: an
/// offset truncated to 32 bits would fall inside the window, at 50, and
/// write the keys from 1050 first.
#[test]
fn window_count_split_outside_the_window() {
    let mut r = Rng(71);
    for split in [0u64, 50, 1 << 40, 1000 + (1 << 32) + 50] {
        let a: Vec<u64> = (0..2000).map(|_| 1000 + r.next() % 100).collect();
        let mut got = a.clone();
        if window_count_split(&mut got, 1000u64, 1099u64, 1 << 16, id64, id64, split) {
            let mut e = a.clone();
            e.sort_unstable();
            assert!(got == e, "split={}", split);
        } else {
            assert!(got == a, "split={}: gave up but changed", split);
        }
    }
}

/// `exact_count_stack`: counted like `exact_count` while the tables fit the
/// stack budget (4 lanes from 2 keys a counter, else 1), `None` with nothing
/// written beyond; spans at the edges of the budget, keys below the base
/// excluded by the caller (here none).
#[test]
fn exact_count_stack_matches_exact_count() {
    let budget = crate::engines::STACK_BUDGET / 4;
    let mut r = Rng(41);
    for &(n, width) in &[
        (500usize, 1usize),
        (500, 100),
        (1000, 1000),
        (3000, 1500),
        (3000, budget / 4),
        // Keys enough for four lanes, room for one alone.
        (4 * budget, budget / 2),
        (3000, budget),
        (100, budget),
    ] {
        let keys: Vec<u64> = (0..n).map(|_| 5000 + r.next() % width as u64).collect();
        let mut got = keys.clone();
        let done = exact_count_stack(&mut got, 5000u64, width, |k| k, |k| k);
        assert!(done.is_some(), "n={} width={}", n, width);
        let mut want = keys.clone();
        want.sort_unstable();
        assert!(got == want, "n={} width={}", n, width);
    }
    // Beyond the budget: refused, untouched.
    let keys: Vec<u64> = (0..1000).map(|_| r.next() % (budget as u64 + 1)).collect();
    let mut got = keys.clone();
    assert!(exact_count_stack(&mut got, 0u64, budget + 1, |k| k, |k| k).is_none());
    assert!(got == keys);
}
