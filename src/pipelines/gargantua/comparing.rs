//! The arrays of a fixed length that several threads sort faster by comparing: by rayon's
//! quicksort, on every thread of its pool, once the detectors on their order have looked at them,
//! unless a sample shows them in disorder. In place, with no memory that grows with the array.
//!
//! No bet: both sorts sort any array, and the detectors only save time.

use crate::detectors::multithread::top::{sample, shuffled, Span};
use crate::engines::gargantua::crew::in_task;
use crate::engines::gargantua::{settled_by_order, Config, Key};
use rayon::slice::ParallelSliceMut;

/// The arrays under which the quicksort wins: over it, its first partitions, one thread each,
/// take too long. Measured (30/12/2026, seven types of 8 to 32 bytes, six shapes, 100 000 to
/// 3 million arrays, against the split by regions or through slots) on a Ryzen 9 3950X, 16
/// threads, and an Apple M2, 8: up to a million arrays of over 16 bytes, which a group's thread
/// sorts by comparing as well, 33 of 36 cells at least as fast on the first, 31 of 36 on the
/// second.
const QUICK_ARRAYS: usize = 1 << 20;

/// The bytes over which that holds: over 8 where the largest cache is an L3 (12 and 16 bytes:
/// 60 of 72 cells at least as fast on the Ryzen), over 16 where it is an L2 (there the quicksort
/// is slower on half of them, Apple M2).
fn least_bytes(l3s: usize) -> usize {
    match l3s {
        0 => size_of::<u128>(),
        _ => size_of::<u64>(),
    }
}

/// Whether most of `keys` are equal on the 64 bits under the first one that differs, without
/// being copies of one another, as far as a sample can tell. A digit leaves them in one bucket:
/// split again on each of their first elements, they took up to 4 times as long as the quicksort
/// (counts of which all but the last are 0, 100 000 to 3 million arrays, the same machines).
fn crowded<T: Key>(keys: &[T]) -> bool {
    let mut sample = sample(keys);
    sample.sort_unstable();
    let (Some(&lo), Some(&hi)) = (sample.first(), sample.last()) else { return false };
    let base = Span::of(lo, hi).base;
    let alike = sample.chunk_by(|a, b| a.high(base) == b.high(base));
    let most = alike.max_by_key(|keys| keys.len()).unwrap_or(&[]);
    let values = most.chunk_by(|a, b| a == b).count();
    base > 0 && 2 * most.len() > sample.len() && 2 * values > most.len()
}

/// Whether `keys` differ in their last 32 bits alone, as far as a sample can tell: a digit or two,
/// or a count, tell them apart, where the quicksort reads every word (arrays of 16 and 32 bytes
/// alike but for the last element: x0.25 to x0.8 of its time; Ryzen 9 3950X).
fn ends<T: Key>(keys: &[T]) -> bool {
    let sample = sample(keys);
    let ends = sample.iter().min().zip(sample.iter().max());
    ends.is_none_or(|(&lo, &hi)| lo.apart(hi) <= u32::BITS)
}

/// Whether `keys` are for the quicksort, on a machine of `l3s` L3 caches.
fn faster<T: Key>(keys: &[T], l3s: usize) -> bool {
    let small = keys.len() <= QUICK_ARRAYS && T::BYTES > least_bytes(l3s);
    small && !ends(keys) || T::BYTES > size_of::<u64>() && crowded(keys)
}

/// Sorts `keys`, arrays of a fixed length, by comparing if that is the faster way; false, nothing
/// done, if it is not, or from a task of another sort (the key function of a sort by key), which
/// must not wait for jobs of the pool (`crew::in_task`). `threads`: those that look at their order.
pub(crate) fn sort<T: Key>(keys: &mut [T], threads: usize, low_memory: bool) -> bool {
    let faster = !in_task() && faster(keys, crate::cache::l3_count());
    // To call the threads and look at the order took 12 % of the time of 100 000 arrays in
    // disorder, 5 % of 300 000 (Core Ultra 185H, 16 threads).
    let settled = |keys: &mut [T]| settled_by_order(keys, threads, Config::small(low_memory));
    if faster && (shuffled(keys) || !settled(keys)) {
        keys.par_sort_unstable();
    }
    faster
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engines::gargantua::arrays::of_narrow;
    use crate::engines::gargantua::words::of_arrays;
    use crate::testing::Rng;

    /// `count` arrays: the first elements 0 for all but one in `rare`, the last one below `most`.
    fn counts(count: usize, rare: u64, most: u64) -> Vec<[u64; 3]> {
        let mut rng = Rng(5);
        let mut one = |i: u64| {
            let first = if i.is_multiple_of(rare) { rng.next() } else { 0 };
            [first, first >> 7, rng.next() % most]
        };
        (0..count as u64).map(&mut one).collect()
    }

    /// `crowded`: most arrays alike on their first element but not equal; not when they differ
    /// there, are copies, are alike for less than half, or differ in their last 64 bits only.
    #[test]
    fn mt_arrays_crowded() {
        let is = |mut arrays: Vec<[u64; 3]>| crowded(of_arrays(&mut arrays));
        assert!(is(counts(5000, 20, u64::MAX)));
        assert!(!is(counts(5000, 1, u64::MAX)));
        assert!(!is(counts(5000, 20, 3)));
        assert!(!is(counts(5000, 5000, u64::MAX).into_iter().map(|a| [7, 7, a[2]]).collect()));
        let half = (0..5000).map(|i| [if i % 5 < 3 { i + 1 } else { 0 }, i, i]).collect();
        assert!(!is(half));
        assert!(!is(vec![[1, 2, 3]; 5000]) && !is(vec![]));
        // Alike down to the last element, the second one of a few far over 0.
        let second = |i: u64| if i.is_multiple_of(20) { (i + 1) << 40 } else { 0 };
        assert!(is((0..5000).map(|i| [0, second(i), i]).collect()));
    }

    /// `sort` from a task of a crew: nothing done, the arrays left to the crews' own sort.
    #[test]
    fn mt_arrays_not_in_a_task() {
        let mut rng = Rng(367);
        let arrays: Vec<[u64; 3]> = (0..5000).map(|_| [rng.next(), 1, 2]).collect();
        let done = |_: usize| {
            let mut got = arrays.clone();
            let done = sort(of_arrays(&mut got), 2, false);
            assert!(!done && got == arrays);
        };
        crate::engines::gargantua::crew::with(2, |crew| crew.run(2, &done));
        let mut got = arrays.clone();
        assert!(sort(of_arrays(&mut got), 2, false) && got.is_sorted());
    }

    /// `ends`: arrays that differ in their last 32 bits alone, copies, no array; not one bit more.
    #[test]
    fn mt_arrays_ends() {
        let is = |last: &dyn Fn(u64) -> u64| {
            let mut arrays: Vec<[u64; 3]> = (0..5000).map(|i| [9, 9, last(i)]).collect();
            (ends(of_arrays(&mut arrays)), faster(of_arrays(&mut arrays), 1))
        };
        assert_eq!([is(&|i| i << 19), is(&|_| 3)], [(true, false); 2]);
        assert_eq!([is(&|i| i << 20), is(&|i| i << 50)], [(false, true); 2]);
        assert!(ends::<u64>(&[]) && ends(&[1u64 << 40]));
    }

    /// `faster`: by the size of an array, their number and the machine's largest cache.
    #[test]
    fn mt_arrays_faster_by_comparing() {
        let mut rng = Rng(8);
        let mut wide: Vec<[u64; 3]> = (0..QUICK_ARRAYS + 1).map(|_| [rng.next(), 1, 2]).collect();
        let wide = of_arrays(&mut wide);
        assert_eq!([faster(wide, 0), faster(wide, 4)], [false, false]);
        assert_eq!([faster(&wide[1..], 0), faster(&wide[1..], 4)], [true, true]);
        let mut twos: Vec<[u64; 2]> = (0..5000).map(|_| [rng.next(), 1]).collect();
        let twos = of_arrays(&mut twos);
        assert_eq!([faster(twos, 0), faster(twos, 1)], [false, true]);
        let mut narrow: Vec<[u32; 2]> = (0..5000).map(|i| [0, i]).collect();
        assert_eq!([0, 1].map(|l3s| faster(of_narrow(&mut narrow), l3s)), [false, false]);
        // Crowded: whatever their number and the cache.
        let mut many = counts(QUICK_ARRAYS + 9, 20, u64::MAX);
        assert_eq!([0, 1].map(|l3s| faster(of_arrays(&mut many), l3s)), [true, true]);
    }

    /// `sort` against the standard sort: in disorder, nearly in order, reversed, in runs; in
    /// both memory modes; nothing touched when it says no.
    #[test]
    fn mt_arrays_by_comparing() {
        let mut rng = Rng(21);
        let n = 30_000u64;
        let shapes: [Vec<[u64; 3]>; 5] = [
            (0..n).map(|_| [rng.next() % 9, rng.next(), 5]).collect(),
            (0..n).map(|i| [if i % 1000 == 7 { rng.next() } else { i }, i, 5]).collect(),
            (0..n).rev().map(|i| [i, 1, 5]).collect(),
            (0..n).map(|i| [i % 7000, i, 5]).collect(),
            counts(n as usize, 20, 1000),
        ];
        for (shape, arrays) in shapes.iter().enumerate() {
            let mut want = arrays.clone();
            want.sort_unstable();
            for (threads, low_memory) in [(2, false), (4, true)] {
                let mut got = arrays.clone();
                assert!(sort(of_arrays(&mut got), threads, low_memory), "shape {}", shape);
                assert!(got == want, "shape {}, {:?}", shape, (threads, low_memory));
            }
        }
        // What the sample says is false of the others: `faster` is mistaken, the arrays sorted.
        for (name, arrays) in crate::adversarial::misled_words(20_000, 4096, 9) {
            let mut want = arrays.clone();
            want.sort_unstable();
            let mut got = arrays.clone();
            let done = sort(of_arrays(&mut got), 4, false);
            assert!(got == if done { want } else { arrays }, "{}, done {}", name, done);
        }
        let narrow: Vec<[u32; 2]> = (0..5000).map(|_| [rng.next() as u32, 3]).collect();
        let mut same = narrow.clone();
        assert!(!sort(of_narrow(&mut same), 2, false));
        assert!(same == narrow);
    }
}
