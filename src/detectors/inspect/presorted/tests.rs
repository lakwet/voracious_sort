//! Unit tests of `v2/detectors/inspect/presorted.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// Constant, ascending and descending arrays are sorted (`Ok`); any
/// other comes back permuted (`Err`) with a true ascending prefix.
#[test]
fn presorted_shapes() {
    for_each_case::<u64>(|shape, a| {
        if a.is_empty() {
            return;
        }
        let what = format!("{} n={}", shape, a.len());
        let mut got = a.clone();
        match presorted(&mut got) {
            Ok(()) => assert!(sorted_by(&got, |k| k), "{}: Ok but not sorted", what),
            Err(known) => {
                let p = known.ascending_prefix.min(got.len());
                assert!(sorted_by(&got[..p], |k| k), "{}: wrong ascending prefix", what);
                assert!(!sorted_by(&a, |k| k), "{}: sorted input refused", what);
            },
        }
        assert!(same_values(&got, &a), "{}: values changed", what);
        // (The byte-swapped way of the patterns is not in order.)
        let desc = sorted_by(&a, std::cmp::Reverse);
        if sorted_by(&a, |k| k) || desc {
            assert!(presorted(&mut a.clone()).is_ok(), "{}: not found presorted", what);
        }
    });
}

/// A sorted array (ascending or reversed) with a few elements moved is
/// repaired; a random one is left a permutation.
#[test]
fn nearly_sorted() {
    let mut r = Rng(5);
    for &n in [64usize, 100, 1000, 4096, 20_000].iter() {
        for &reversed in [false, true].iter() {
            for &moved in [1usize, 3].iter() {
                let mut a: Vec<u64> = (0..n as u64).map(|i| i * 3).collect();
                for _ in 0..moved {
                    let (i, j) = ((r.next() % n as u64) as usize, (r.next() % n as u64) as usize);
                    a.swap(i, j);
                }
                if reversed {
                    a.reverse();
                }
                let mut got = a.clone();
                let (sorted, _) = repair_nearly_sorted(&mut got, Unsorted::default());
                assert!(
                    sorted && sorted_by(&got, |k| k),
                    "n={} moved {} reversed {}",
                    n,
                    moved,
                    reversed
                );
            }
        }
        let a: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let mut got = a.clone();
        let (sorted, _) = repair_nearly_sorted(&mut got, Unsorted::default());
        assert!(!sorted || sorted_by(&got, |k| k), "random n={}", n);
        assert!(same_values(&got, &a), "random n={}: values changed", n);
    }
}

/// The 32 probes count every spread pair once.
#[test]
fn probes() {
    let a: Vec<u32> = (0..1000).collect();
    let p = probe_pairs(&a);
    assert_eq!((p.ascending, p.descending, p.equal()), (32, 0, 0));
    let d: Vec<u32> = (0..1000).rev().collect();
    assert_eq!(probe_pairs(&d).descending, 32);
    assert_eq!(probe_pairs(&[7u32; 100]).equal(), 32);
}

/// The reverse-checks on arrays shorter than their blocks (0 to 70 keys:
/// below 2 B for every block size, where `i + B < j - B` underflowed before
/// 2.1.11, and the middle loop's `j - 1` at 0 keys): non-increasing arrays
/// reversed, the others left as they were, every key type of the SIMD paths.
#[test]
fn reverse_checks_short_arrays() {
    for n in 0usize..=70 {
        let desc: Vec<u32> = (0..n as u32).rev().map(|x| x / 2).collect();
        let mut a = desc.clone();
        assert!(reversed_if_desc(&mut a), "u32 n={} desc", n);
        let mut e = desc.clone();
        e.reverse();
        assert_eq!(a, e, "u32 n={} reversed", n);
        let d64: Vec<u64> = desc.iter().map(|&x| x as u64).collect();
        let mut a = d64.clone();
        assert!(reversed_if_desc(&mut a), "u64 n={} desc", n);
        let d16: Vec<u16> = desc.iter().map(|&x| x as u16).collect();
        let mut a = d16.clone();
        if let Some(r) = reversed_if_desc16(&mut a, 0) {
            assert!(r, "u16 n={} desc", n);
        }
        if n >= 2 {
            let mut up: Vec<u32> = desc.clone();
            up[n - 1] = u32::MAX;
            let mut a = up.clone();
            assert!(!reversed_if_desc(&mut a), "u32 n={} not desc", n);
            assert_eq!(a, up, "u32 n={} untouched", n);
        }
    }
}

/// Arrays whose last key is below the first, of `n` keys: non-increasing
/// (with equal keys), the same with one ascent at the front, in the first
/// block, at the middle, near the end and at the last pair, and random.
fn descending_ended(n: usize, r: &mut Rng) -> Vec<Vec<u32>> {
    let desc: Vec<u32> = (0..n as u32).rev().map(|x| 10 + x / 2 * 4).collect();
    let mut all = vec![desc.clone()];
    for &at in [1, 2, n / 4, n / 2, n - 2, n - 1].iter() {
        if at >= 1 && at < n {
            let mut a = desc.clone();
            a[at] = a[at - 1] + 1;
            if a[0] > a[n - 1] {
                all.push(a);
            }
        }
    }
    let mut random: Vec<u32> = (0..n).map(|_| 10 + (r.next() % 1000) as u32).collect();
    random[0] = 5000;
    random[n - 1] = 1;
    all.push(random);
    all
}

/// `reverse_checked_split`, every block size: a non-increasing array is
/// reversed; otherwise `Err(i)` with the first and last `i` keys exchanged
/// and the middle untouched (exchanging them back gives the array as it was).
#[test]
fn reverse_checked_split_keeps_its_contract() {
    fn check<const B: usize>(a: &[u32]) {
        let n = a.len();
        let mut got = a.to_vec();
        let desc = a.windows(2).all(|w| w[0] >= w[1]);
        match reverse_checked_split::<B, u32>(&mut got) {
            Ok(()) => {
                assert!(desc, "B={} n={}: Ok on an array with an ascent", B, n);
                let mut e = a.to_vec();
                e.reverse();
                assert_eq!(got, e, "B={} n={}: not reversed", B, n);
            },
            Err(i) => {
                assert!(!desc, "B={} n={}: a non-increasing array refused", B, n);
                assert!(2 * i <= n && i % B == 0, "B={} n={}: i={}", B, n, i);
                assert_eq!(got[i..n - i], a[i..n - i], "B={} n={}: middle touched", B, n);
                for k in 0..i {
                    got.swap(k, n - 1 - k);
                }
                assert_eq!(got, a, "B={} n={}: ends not exchanged", B, n);
            },
        }
    }
    let mut r = Rng(21);
    for n in (2usize..=140).chain(vec![255, 256, 257, 1000, 4097]) {
        for a in descending_ended(n, &mut r) {
            check::<8>(&a);
            check::<16>(&a);
            check::<32>(&a);
        }
    }
}

/// `presorted_by`, fused or not, blocks of 16 and 32 pairs, on every key
/// type the chains give it (the SIMD forms of 32- and 64-bit integers, the
/// split form of `char`): the same answer, array and ascending prefix as
/// `presorted`, below and beyond the probes' size.
#[test]
fn presorted_by_agrees_with_presorted() {
    fn check<T: Copy + PartialOrd + std::fmt::Debug + 'static>(a: &[T], what: &str) {
        let mut expected = a.to_vec();
        let answer = presorted(&mut expected);
        let prefix = |r: &Result<(), Unsorted>| r.as_ref().err().map(|u| u.ascending_prefix);
        let mut runs: Vec<(&str, Vec<T>, Result<(), Unsorted>)> = Vec::new();
        let mut got = a.to_vec();
        let r = presorted_by::<16, false, T>(&mut got);
        runs.push(("16 plain", got, r));
        let mut got = a.to_vec();
        let r = presorted_by::<16, true, T>(&mut got);
        runs.push(("16 fused", got, r));
        let mut got = a.to_vec();
        let r = presorted_by::<32, false, T>(&mut got);
        runs.push(("32 plain", got, r));
        let mut got = a.to_vec();
        let r = presorted_by::<32, true, T>(&mut got);
        runs.push(("32 fused", got, r));
        for (mode, got, r) in runs {
            let what = format!("{} {} n={}", what, mode, a.len());
            assert_eq!(r.is_ok(), answer.is_ok(), "{}: answer", what);
            assert_eq!(got, expected, "{}: array", what);
            assert_eq!(prefix(&r), prefix(&answer), "{}: prefix", what);
        }
    }
    let mut r = Rng(22);
    let sizes = [2usize, 3, 15, 16, 17, 31, 32, 33, 63, 64, 65, 100, 1000];
    for n in sizes.iter().copied().chain(vec![PROBE_MIN - 1, PROBE_MIN, PROBE_MIN + 1, 5000]) {
        let mut shapes = descending_ended(n, &mut r);
        shapes.push((0..n as u32).collect());
        shapes.push(vec![7; n]);
        shapes.push((0..n).map(|_| r.next() as u32 % 100_000).collect());
        for a in shapes {
            check::<u32>(&a, "u32");
            let v: Vec<i32> = a.iter().map(|&x| x as i32 - 2000).collect();
            check::<i32>(&v, "i32");
            let v: Vec<u64> = a.iter().map(|&x| (x as u64) << 31).collect();
            check::<u64>(&v, "u64");
            let v: Vec<i64> = a.iter().map(|&x| ((x as i64) << 31) - (1 << 40)).collect();
            check::<i64>(&v, "i64");
            let v: Vec<char> = a.iter().map(|&x| char::from_u32(x).unwrap_or('a')).collect();
            check::<char>(&v, "char");
        }
    }
}

/// `repair_nearly_sorted_clear`: random keys of two values (probes about as
/// often up as down) are left untouched, not repaired; a sorted array with
/// two keys swapped, ascending or descending, is repaired, as by
/// `repair_nearly_sorted`; below 64 keys nothing is done.
#[test]
fn repair_only_with_a_clear_direction() {
    let mut r = Rng(31);
    let n = 10_000;
    let binary: Vec<u64> = (0..n).map(|_| r.next() & 1).collect();
    let mut got = binary.clone();
    let (sorted, equal) = repair_nearly_sorted_clear(&mut got, Unsorted::default());
    assert!(!sorted && got == binary, "random binary keys: no repair, untouched");
    assert_eq!(equal, probe_pairs(&binary).equal());
    for desc in [false, true] {
        let mut a: Vec<u64> = (0..n as u64).collect();
        a.swap(100, 5000);
        if desc {
            a.reverse();
        }
        let mut want = a.clone();
        let (want_sorted, _) = repair_nearly_sorted(&mut want, Unsorted::default());
        let (sorted, _) = repair_nearly_sorted_clear(&mut a, Unsorted::default());
        assert_eq!(sorted, want_sorted, "desc={}", desc);
        assert!(sorted && a.windows(2).all(|w| w[0] <= w[1]), "desc={}", desc);
    }
    let mut short: Vec<u64> = (0..63).rev().collect();
    let copy = short.clone();
    assert_eq!(repair_nearly_sorted_clear(&mut short, Unsorted::default()), (false, 0));
    assert!(short == copy);
}

/// `repair_nearly_sorted_clear` at its limits: 64 keys are repaired, 63 are not even looked at; a
/// third of the majority against it is clear enough; the probes it is given are those it goes by.
#[test]
fn repair_clear_limits() {
    let swapped = |n: u64| {
        let mut a: Vec<u64> = (0..n).collect();
        a.swap(10, 40);
        a
    };
    let probed = |ascending, descending| Unsorted {
        probes: Some(Probes { ascending, descending }),
        ..Unsorted::default()
    };
    let mut a = swapped(64);
    assert!(repair_nearly_sorted_clear(&mut a, Unsorted::default()).0 && a.is_sorted());
    // As many up as down: refused, by the number of keys before anything else.
    let mut a = swapped(63);
    assert_eq!(repair_nearly_sorted_clear(&mut a, probed(5, 5)), (false, 0));
    assert_eq!(repair_nearly_sorted_clear(&mut swapped(1000), probed(5, 5)), (false, 22));
    // 3 against 1; 5 against 2 is not clear.
    let mut a = swapped(1000);
    assert!(repair_nearly_sorted_clear(&mut a, probed(3, 1)).0 && a.is_sorted());
    assert!(!repair_nearly_sorted_clear(&mut swapped(1000), probed(5, 2)).0);
    // Nothing to repair: the equal pairs of the probes given, not of the array's.
    let mut r = Rng(43);
    let mut random: Vec<u64> = (0..1000).map(|_| r.next()).collect();
    let (sorted, equal) = repair_nearly_sorted_clear(&mut random, probed(7, 0));
    assert_eq!((sorted, equal), (false, 25));
}

/// Keys all equal but one, at every place that a block, its end or the rest holds, in arrays on both
/// sides of the fewest keys of the AVX2 form.
#[test]
fn all_equal_but_one() {
    macro_rules! check {
        ($($t:ty),*) => {$(
            for n in [1usize, 2, 63, 64, 65, 2999, 3000, 3001, 3100, 3201] {
                let mut keys = vec![7 as $t; n];
                assert!(all_equal(&keys, 7 as $t), "{} keys", n);
                let near = |at: usize| at < 130 || at + 130 > n || at % 128 < 2;
                for at in (0..n).filter(|&at| near(at)) {
                    keys[at] = 8 as $t;
                    assert!(!all_equal(&keys, 7 as $t), "{} keys, another at {}", n, at);
                    keys[at] = 7 as $t;
                }
            }
        )*};
    }
    check!(u8, u16, u32, i32, u64, i64, f32, f64);
}
