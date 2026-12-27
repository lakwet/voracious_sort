//! Unit tests of `v2/detectors/inspect/near_sorted.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// Ascending arrays with a few misplaced elements (at the start, the
/// end, anywhere, equal keys) are repaired; when the repair gives up,
/// the array is a permutation of the input.
#[test]
fn repair() {
    let mut r = Rng(3);
    for &n in [0usize, 1, 2, 10, 100, 1000, 20_000].iter() {
        let base: Vec<u32> = (0..n as u32).map(|i| i / 3).collect();
        assert!(repair_ascending(&mut base.clone()), "sorted n={}", n);
        if n < 2 {
            continue;
        }
        for case in 0..4 {
            let mut a = base.clone();
            match case {
                0 => a.swap(0, n - 1),
                1 => a[n - 1] = 0,
                2 => a[0] = u32::MAX,
                _ => {
                    let i = (r.next() % n as u64) as usize;
                    a[i] = (r.next() % (n as u64 / 3 + 1)) as u32;
                },
            }
            let mut got = a.clone();
            if repair_ascending(&mut got) {
                assert!(sorted_by(&got, |k| k), "case {} n={}: not sorted", case, n);
            }
            assert!(same_values(&got, &a), "case {} n={}: values changed", case, n);
            // Prefix known sorted: same outcome.
            let mut from = a.clone();
            if repair_ascending_from(&mut from, 1) {
                assert!(sorted_by(&from, |k| k), "case {} n={} from 1", case, n);
            }
            assert!(same_values(&from, &a));
        }
        let a: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        let mut got = a.clone();
        if repair_ascending(&mut got) {
            assert!(sorted_by(&got, |k| k), "random n={}", n);
        }
        assert!(same_values(&got, &a), "random n={}: values changed", n);
    }
}

/// The repair without holes (`LOCAL`), on u32 and on i32 (the chain's raw
/// keys), from the start and from a known ascending prefix: local noise
/// (windows reversed: keys up to 3 places away, always repaired), keys
/// moved up to `LOCAL_REACH` places, far outliers (always repaired), two
/// adjacent far outliers, a large key followed by `OUTLIER_REACH` - 1,
/// `OUTLIER_REACH` or + 1 smaller keys, random keys. Sorted when it says
/// so, always the same values.
#[test]
fn repair_local() {
    let mut r = Rng(5);
    for &n in [0usize, 1, 2, 17, 100, 1000, 20_000].iter() {
        let base: Vec<u32> = (0..n as u32).map(|i| 2 * i).collect();
        let mut cases: Vec<(String, Vec<u32>, bool)> = vec![("sorted".into(), base.clone(), true)];
        let mut jitter = base.clone();
        for w in jitter.chunks_mut(4) {
            w.reverse();
        }
        cases.push(("jitter 3".into(), jitter, true));
        let mut moved = base.clone();
        for w in moved.chunks_mut(LOCAL_REACH + 1) {
            w.rotate_left(1);
        }
        cases.push(("moved by the reach".into(), moved, true));
        let mut beyond = base.clone();
        for w in beyond.chunks_mut(LOCAL_REACH + 2) {
            w.rotate_left(1);
        }
        cases.push(("moved beyond the reach".into(), beyond, false));
        if n > 40 {
            let mut far = base.clone();
            far.swap(3, n - 3);
            cases.push(("far swap".into(), far, true));
            let mut two = base.clone();
            two.swap(10, n - 10);
            two.swap(11, n - 11);
            cases.push(("two adjacent far outliers".into(), two, false));
            for reach in [OUTLIER_REACH - 1, OUTLIER_REACH, OUTLIER_REACH + 1] {
                let mut big = base.clone();
                big[n / 2] = base[n / 2 + reach + 1] - 1;
                // `reach` keys after it smaller than it, the key itself included.
                cases.push((format!("big then {} smaller", reach), big, true));
            }
        }
        cases.push(("random".into(), (0..n).map(|_| (r.next() % 64) as u32).collect(), false));
        for (name, a, must) in cases {
            let prefix = a.windows(2).take_while(|w| w[0] <= w[1]).count() + (n > 0) as usize;
            for from in [0, prefix.min(n)] {
                let mut got = a.clone();
                let done = repair_ascending_from_with::<u32, true>(&mut got, from);
                let what = format!("{} n={} from {}", name, n, from);
                if done {
                    assert!(sorted_by(&got, |k| k), "{}: not sorted", what);
                }
                assert!(same_values(&got, &a), "{}: values changed", what);
                assert!(done || !must, "{}: not repaired", what);
                // The same keys as i32 below and above zero.
                let signed: Vec<i32> = a.iter().map(|&k| k as i32 - n as i32).collect();
                let mut got = signed.clone();
                let done_i = repair_ascending_from_with::<i32, true>(&mut got, from);
                assert_eq!(done_i, done, "{}: i32 differs", what);
                if done_i {
                    assert!(got.windows(2).all(|w| w[0] <= w[1]), "{}: i32 not sorted", what);
                }
                let (mut x, mut y) = (got.clone(), signed.clone());
                x.sort_unstable();
                y.sort_unstable();
                assert!(x == y, "{}: i32 values changed", what);
            }
        }
    }
}

/// `far_outlier` and `local_slot` at their limits, on keys without
/// duplicates: the last kept key is a far outlier when exactly
/// `OUTLIER_REACH` following keys stay below it; local noise is inserted
/// at most `LOCAL_REACH` keys back.
#[test]
fn local_limits() {
    let kept = 100;
    for below in [OUTLIER_REACH - 1, OUTLIER_REACH, OUTLIER_REACH + 1] {
        // Kept keys 0, 10, ..., 990; then `below + 1` keys under 990, then large.
        let arr: Vec<u32> = (0..200u32)
            .map(|j| {
                if j < kept as u32 {
                    10 * j
                } else if (j as usize) <= kept + below {
                    500 + j
                } else {
                    5000 + j
                }
            })
            .collect();
        assert_eq!(
            far_outlier(&arr, kept, kept),
            below >= OUTLIER_REACH,
            "far_outlier below {}",
            below
        );
    }
    // At the end of the array: nothing after, not an outlier.
    let arr: Vec<u32> = (0..101u32).map(|j| if j < 100 { 10 * j } else { 5 }).collect();
    assert!(!far_outlier(&arr, 100, 100), "far_outlier at the end");
    for d in [1usize, 15, 16, 17, 30] {
        // `x` belongs `d` places back; the key after it is large (not an outlier).
        let x = 10 * (kept - 1 - d) as u32 + 1;
        let arr: Vec<u32> = (0..200u32)
            .map(|j| {
                if (j as usize) < kept {
                    10 * j
                } else if j as usize == kept {
                    x
                } else {
                    5000 + j
                }
            })
            .collect();
        let slot = local_slot(&arr, kept, kept, x);
        let want = if d <= LOCAL_REACH { Some(kept - d) } else { None };
        assert_eq!(slot, want, "local_slot {} back", d);
    }
}

/// `repair_ascending` on 4000 random arrays (duplicates, far and adjacent swaps, a quarter
/// of the keys moved, reversed): the sorted result when it says so, a permutation of the
/// input in every case.
#[test]
fn repair_random_disorder() {
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for case in 0..4000 {
        let n = 1 + (next() % 3000) as usize;
        let dups = case % 3 == 0;
        let mut arr: Vec<u32> =
            (0..n).map(|i| if dups { (i / 7) as u32 } else { i as u32 }).collect();
        // Disorder: a few far swaps, adjacent swaps, moved blocks, or random.
        let swaps = match case % 5 {
            0 => 0,
            1 => 1 + (next() % 4) as usize,
            2 => 1 + (next() % 40) as usize,
            3 => n / 4 + 1,
            _ => 3,
        };
        for _ in 0..swaps {
            let i = (next() % n as u64) as usize;
            let j = if case % 2 == 0 { (next() % n as u64) as usize } else { (i + 1).min(n - 1) };
            arr.swap(i, j);
        }
        if case % 7 == 0 {
            arr.reverse();
        }
        let mut expected = arr.clone();
        expected.sort_unstable();
        {
            let mut a = arr.clone();
            let sorted = repair_ascending(&mut a);
            if sorted {
                assert!(a == expected, "case {} n {} sorted wrongly", case, n);
            } else {
                let mut b = a.clone();
                b.sort_unstable();
                assert!(b == expected, "case {} n {} not a permutation", case, n);
            }
        }
    }
}
