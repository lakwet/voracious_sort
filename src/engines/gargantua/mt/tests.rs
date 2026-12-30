//! Tests of the steps of the sort by the threads, called one by one: a split gathered, what it
//! leaves sorted, parts of an array sorted alone, keys already looked at.

use super::super::crew::with;
#[cfg(feature = "voracious_multithread")] use super::super::tests::shapes;
use super::super::{slot_keys_mt, wc_keys_cfg};
use super::*;
use crate::testing::Rng;

/// The production's variant.
const CFG: Config = Config::mt(false);

/// A split of `n` keys of 64 bits on their top byte, for `t` threads.
fn first(n: usize, t: usize) -> First {
    let lots = super::super::lots::<u64>(CFG, n, t);
    let (k, w) = (slot_keys_mt::<u64>(CFG, n, lots), wc_keys_cfg::<u64>(CFG));
    First { k, w, lots, cfg: CFG, bit: 64, top: Digit { shift: 56, first: 0 }, spanned: None }
}

/// The keys split in 256 buckets by `gather_split`, those of more than `most` keys left.
fn gathered(keys: &mut [u64], split: First, crew: &Crew, most: usize) -> Left<u64> {
    let aux = aux_gather(keys.len(), split.lots, BUCKETS, crew.threads());
    let mut slots = slots_of(keys, split.k, aux, CFG);
    let (mut sh, mut global) =
        Shared::<u64>::new(&mut slots, split.lots, CFG, split.w, split.top.shift);
    sh.taken = Some(Default::default());
    let cur = split_passes(&mut sh, crew, &[split.top.shift], &mut global, &mut None);
    gather_split(&sh, cur, split, crew, None, most)
}

/// `gather_split`: the buckets one after the other over the whole array, each with the keys of
/// its digit, those of `most` keys at most sorted, the others returned with the bit from which
/// their keys are equal; none left, some, all. Then `sort_left`: the array sorted.
#[test]
fn gargantua_gather_split_left() {
    let mut rng = Rng(41);
    let n = 60_000usize;
    let even: Vec<u64> = (0..n).map(|_| rng.next()).collect();
    let uneven: Vec<u64> =
        even.iter().map(|&k| if k % 3 > 0 { k >> 8 | 5 << 56 } else { k }).collect();
    let one = vec![9u64 << 56 | 3; n];
    for (name, keys) in [("even", even), ("uneven", uneven), ("one value", one)] {
        let mut want = keys.clone();
        want.sort_unstable();
        for t in [1, 3] {
            for most in [0, n / 256, n / 10, usize::MAX] {
                let (split, mut got) = (first(n, t), keys.clone());
                with(t, |crew| {
                    let left = gathered(&mut got, split, crew, most);
                    let mut end = 0;
                    for (d, b) in left.buckets.iter().enumerate() {
                        assert!(b.home == end && b.counted == 0);
                        end += b.moved;
                        let bucket = &got[b.home..end];
                        assert!(bucket.iter().all(|k| (k >> 56) as usize == d), "{}", name);
                        assert!(b.moved > most || bucket == &want[b.home..end], "{}", name);
                    }
                    assert_eq!(end, n);
                    let large = left.buckets.iter().filter(|b| b.moved > most);
                    let large: Vec<_> = large.map(|b| (b.home..b.home + b.moved, 56)).collect();
                    assert_eq!((left.most, &left.large), (most, &large));
                    sort_left(&mut got, left, split.k, split.w, crew, CFG, &mut None);
                });
                assert!(got == want, "{}, {} threads, most {}", name, t, most);
            }
        }
    }
}

/// `sort_left`: a bucket whose keys are equal from bit 0 is not sorted again, the counted
/// values are written in the gaps, opened in the buckets it has just sorted.
#[test]
fn gargantua_sort_left_gaps() {
    let mut rng = Rng(43);
    let (moved, counted) = (5000usize, 700usize);
    let low: Vec<u64> = (0..moved).map(|_| rng.next() >> 9).collect();
    let mut keys = low.clone();
    keys.extend(vec![0; counted]);
    let value = 1 << 54;
    let mut want = low;
    want.extend(vec![value; counted]);
    want.sort_unstable();
    // A second bucket of equal keys, told so: left as they are, in disorder here to see it.
    let told = [7u64 << 56 | 2, 7 << 56 | 1];
    keys.extend(told);
    want.extend(told);
    let end = moved + counted;
    let buckets =
        vec![Bucket::new(0, moved, value, counted), Bucket::new(end, 2, u64::default(), 0)];
    let left = Left { buckets, most: 1, large: vec![(0..moved, 56), (end..end + 2, 0)] };
    let split = first(keys.len(), 2);
    with(2, |crew| sort_left(&mut keys, left, split.k, split.w, crew, CFG, &mut None));
    assert!(keys == want);
}

/// `sort_parts`: each part sorted, the keys around them untouched; none, empty ones, many small
/// ones, one that all the threads take beside small ones, the whole array.
#[test]
fn gargantua_sort_parts() {
    let mut rng = Rng(47);
    let n = 400_000usize;
    let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
    let small: Vec<_> = (0..100).map(|i| i * 40 + 3..i * 40 + 3 + i % 37).collect();
    let mut mixed = small.clone();
    mixed.push(5000..n - 1);
    let split = first(n, 4);
    for parts in [vec![], vec![0..0, 9..9, n..n], small, mixed, std::iter::once(0..n).collect()] {
        for t in [1, 4] {
            let (mut got, mut want) = (keys.clone(), keys.clone());
            parts.iter().for_each(|p| want[p.clone()].sort_unstable());
            let known = parts.iter().map(|p| (p.clone(), Known::from(64))).collect();
            with(t, |crew| sort_parts(&mut got, known, split.k, split.w, crew, CFG, &mut None));
            assert!(got == want, "{} parts, {} threads", parts.len(), t);
        }
    }
}

/// `sort_mt_looked`: sorted whatever the keys, those too whose order the detectors left out
/// would have settled (in order, reversed, equal, a few values); no key, one, two, small arrays.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_sort_looked() {
    fn check<T: Key + Ord>(keys: Vec<T>, name: usize) {
        let mut want = keys.clone();
        want.sort_unstable();
        for (t, cfg) in [(1, CFG), (2, Config::small(false)), (5, Config::mt(true))] {
            let mut got = keys.clone();
            sort_mt_looked(&mut got, t, cfg);
            assert!(got == want, "shape {}, {} keys, {} threads", name, keys.len(), t);
        }
    }
    for n in [0usize, 1, 2, 3, 255, 257, 4097, 150_000] {
        for (i, keys) in shapes(n, 64, 5).into_iter().enumerate() {
            check(keys.iter().map(|&k| k as u32).collect(), i);
            check(keys.iter().map(|&k| k as i64).collect(), i);
            check(keys, i);
        }
    }
}
