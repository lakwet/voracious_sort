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

/// Counters of one byte: as the standard sort, a value counted 255, 256, 257 times and many more,
/// values never seen, keys given in several pieces.
#[test]
fn byte_counts() {
    let mut r = Rng(31);
    for width in [1usize, 2, 300, 1000, 1024] {
        for many in [0usize, 1, 254, 255, 256, 257, 511, 512, 70_000] {
            let mut keys: Vec<u32> = (0..2000).map(|_| (r.next() % width as u64) as u32).collect();
            keys.extend((0..many).map(|_| width as u32 / 2));
            (1..keys.len()).for_each(|i| keys.swap(i, (r.next() % (i as u64 + 1)) as usize));
            let mut want = keys.clone();
            want.sort_unstable();
            let mut counts = ByteCounts::new(width.next_power_of_two());
            keys.chunks(777).for_each(|keys| counts.add(keys, |key| key as usize));
            counts.write(&mut keys, width, |value| value as u32);
            assert!(keys == want, "{} values, one {} times more", width, many);
        }
    }
}

/// As `byte_counts`, for Miri: the surplus of a value written over, to the last key.
#[test]
fn miri_byte_counts() {
    for (width, step) in [(1usize, 1usize), (64, 1), (60, 7), (9, 2)] {
        for n in [1usize, 7, 64, 300] {
            let keys: Vec<u64> = (0..n).map(|i| (i * step % width) as u64).collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            let mut counts = ByteCounts::new(width.next_power_of_two());
            counts.add(&keys, |key| key as usize);
            counts.write(&mut got, width, |value| value as u64);
            assert!(got == want, "{} keys, {} values", n, width);
        }
    }
}

/// `write_values` on counters of every shape, empty at both ends and in between, few keys a value
/// or many, against a plain loop: as many keys as there are, from any place.
fn values_written<K: Copy + PartialEq + std::fmt::Debug>(
    values: &[usize],
    key: impl Fn(usize) -> K + Copy,
) {
    let mut r = Rng(21);
    for &values in values {
        for mean in [0, 1, 2, 5, 12, 40, 200] {
            for (before, after) in [(0, 0), (values / 3, 0), (values / 4, values / 4), (values, 0)]
            {
                let counts: Vec<u32> = (0..values)
                    .map(|value| match (before..values - after).contains(&value) {
                        true => (r.next() % (2 * mean + 1)) as u32,
                        false => 0,
                    })
                    .collect();
                let of = |(value, &count): (usize, &u32)| vec![key(value); count as usize];
                let want: Vec<K> = counts.iter().enumerate().flat_map(of).collect();
                let mut got = vec![key(0); want.len() + 3];
                let end = write_values(&mut got[..want.len() + 3], 3, &counts, key);
                assert_eq!(end, want.len() + 3);
                assert!(got[3..] == want[..], "{} values, {} keys each", values, mean);
            }
        }
    }
}

#[test]
fn counted_values_written() {
    let sizes = [1, 2, 7, 100, 256, 1000];
    values_written(&sizes, |value| value as u16);
    values_written(&sizes, |value| value as u32 + 7);
    values_written(&sizes, |value| (value as u64) << 40);
    values_written(&sizes, |value| value as u128);
}

#[test]
fn miri_counted_values_written() {
    values_written(&[9], |value| value as u16);
    values_written(&[12], |value| value as u32);
    values_written(&[12], |value| value as u64);
}

/// Few keys for each value and a table of `WIDE_TABLE` bytes: counters of one byte; the order is
/// the same on both sides of each limit.
#[test]
fn few_keys_counted_in_bytes() {
    let width = WIDE_TABLE / 4;
    assert!(!few_keys_in_bytes(width, width) && few_keys_in_bytes(width, width + 1));
    assert!(!few_keys_in_bytes(2 * width, width + 1));
    let mut r = Rng(3);
    for width in [width - 1, width, width + 1, 2 * width] {
        for n in [width / 2, width, width * 3 / 2, width * 3 / 2 + 2, 3 * width] {
            let mut keys: Vec<u32> = (0..n).map(|_| (r.next() % width as u64) as u32).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            exact_count(&mut keys, 0, width, |k| k, |k| k);
            assert!(keys == want, "{} keys, {} values", n, width);
            // A value on half of them: its counter of one byte starts again many times.
            keys.iter_mut().step_by(2).for_each(|key| *key = width as u32 - 3);
            let mut want = keys.clone();
            want.sort_unstable();
            exact_count(&mut keys, 0, width, |k| k, |k| k);
            assert!(keys == want, "{} keys, {} values, one on half", n, width);
        }
    }
}
