//! Unit tests of `v2/inspect/near_sorted.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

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

/// The repair without holes (`LOCAL`): local noise (each key moved a few
/// places), far outliers, a large key followed by exactly `OUTLIER_REACH`
/// smaller keys or one fewer (the outlier test's limit), equal keys,
/// random keys. Sorted when it says so, always the same values; local noise
/// within `LOCAL_REACH` places is repaired.
#[test]
fn repair_local() {
    let mut r = Rng(5);
    for &n in [0usize, 1, 2, 17, 100, 1000, 20_000].iter() {
        let base: Vec<u32> = (0..n as u32).map(|i| i / 2).collect();
        let mut cases: Vec<(&str, Vec<u32>, bool)> = vec![("sorted", base.clone(), true)];
        // Local noise: each key in a window of 4 shuffled in place.
        let mut jitter = base.clone();
        for w in jitter.chunks_mut(4) {
            let k = (r.next() % w.len() as u64) as usize;
            w.swap(0, k);
        }
        cases.push(("jitter", jitter, true));
        if n > 40 {
            let mut far = base.clone();
            far.swap(3, n - 3);
            cases.push(("far swap", far, false));
            for reach in [OUTLIER_REACH - 1, OUTLIER_REACH, OUTLIER_REACH + 1] {
                let mut big = base.clone();
                big[n / 2] = base[n / 2 + reach + 1];
                cases.push(("big then smaller", big, false));
            }
        }
        cases.push(("random", (0..n).map(|_| (r.next() % 64) as u32).collect(), false));
        for (name, a, must) in cases {
            let mut got = a.clone();
            let done = repair_ascending_from_with::<u32, true>(&mut got, 0);
            let what = format!("{} n={}", name, n);
            if done {
                assert!(sorted_by(&got, |k| k), "{}: not sorted", what);
            }
            assert!(same_values(&got, &a), "{}: values changed", what);
            assert!(done || !must, "{}: not repaired", what);
        }
    }
}
