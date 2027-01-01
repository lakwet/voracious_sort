//! Arrays of which a few values hold most of the keys (a handful of values far
//! apart, a default value among others): these keys are counted, not moved, the
//! others sorted as an array of their own at its start, then spread around
//! the plateaus. In place, with a small table per part read.
//!
//! No bet: the values come from a sample; the pass that counts them keeps the
//! others in the array, so that a sample that is wrong costs one read of it.

use std::ops::Range;
use std::sync::Mutex;

use super::apart::fill_ranges;
use super::crew::Crew;
use super::digits::{boxed, Key};
use super::share::{share_with, PARTS_PER_THREAD};

/// The places of the values looked for: one byte of their hash. The table lies
/// in the L1 (4 KiB of 64-bit keys, 8 KiB of counters). Twice the keys of the sample: a hundred
/// values, one in twelve is left out by the best of the hashes, one in seven with half the places.
pub(crate) const PLACES: usize = 1 << 9;

/// The hashes tried, of which the one that keeps the most keys is taken: two
/// values in one place, the rarest is left with the other keys. 16 values fall
/// in places of their own with 2 hashes in 3.
const HASHES: u64 = 8;

/// The part of the sample, in quarters, that the values counted must hold. With
/// half of the keys or fewer, the pass that counts them costs what it saves, or more
/// with several threads (60 % of the keys in 4 values, 1M to 5M keys, 8
/// threads: x1.0 to x1.4 of the sort without it; Snapdragon X).
const HELD: usize = 3;

/// The values counted, each in its place; in the others, one of them too: no
/// key of that place equals it.
pub(crate) struct Values<T> {
    pub(crate) factor: u64,
    at: Box<[T; PLACES]>,
    /// Those of `at`, in order, with their places.
    pub(crate) sorted: Vec<(T, usize)>,
}

/// The keys of each place that equal its value.
pub(crate) type Counts = [[u32; 4]; PLACES];

#[inline(always)]
fn place<T: Key>(key: T, factor: u64) -> usize {
    (key.mixed().wrapping_mul(factor) >> (u64::BITS - PLACES.trailing_zeros())) as usize
}

impl<T: Key> Values<T> {
    /// The values of `sample` (sorted here), if those repeated there hold `HELD` quarters of it.
    /// Those met once are taken too, the last ones, where there is a place: when most values come
    /// back, they do as well (100 values as frequent: a quarter of the keys had one met once).
    pub(crate) fn of(sample: &mut [T]) -> Option<Self> {
        sample.sort_unstable();
        let values = sample.chunk_by(|a, b| a == b).map(|same| (same.len(), same[0]));
        let mut often: Vec<_> = values.collect();
        let enough = |held: usize| 4 * held >= HELD * sample.len();
        let repeated = often.iter().map(|&(times, _)| times).filter(|&times| times > 1).sum();
        if often.is_empty() || !enough(repeated) {
            return None;
        }
        often.sort_unstable_by(|a, b| b.cmp(a));
        // Odd multiples of the golden ratio's bits.
        let factor = |i: u64| 0x9E37_79B9_7F4A_7C15u64.wrapping_mul(2 * i + 1);
        let tried = (0..HASHES).map(|i| Self::placed(&often, factor(i)));
        let (held, values) = tried.max_by_key(|(held, _)| *held)?;
        enough(held).then_some(values)
    }

    /// The values of `often`, first come first placed, and the sampled keys that those repeated
    /// hold.
    fn placed(often: &[(usize, T)], factor: u64) -> (usize, Self) {
        let (mut taken, mut held) = ([false; PLACES], 0);
        let (mut at, mut sorted) = (boxed::<T, PLACES>(often[0].1), Vec::new());
        for &(times, value) in often {
            let p = place(value, factor);
            if !std::mem::replace(&mut taken[p], true) {
                at[p] = value;
                sorted.push((value, p));
                held += if times > 1 { times } else { 0 };
            }
        }
        sorted.sort_unstable();
        (held, Self { factor, at, sorted })
    }

    /// Counts the `keys` that are a value; the others, in their order, are put
    /// at the start: how many there are.
    #[inline(never)]
    pub(crate) fn count(&self, keys: &mut [T], counts: &mut Counts) -> usize {
        let (n, mut others) = (keys.len(), 0);
        for i in 0..n {
            let k = keys[i];
            let p = place(k, self.factor);
            let same = self.at[p] == k;
            counts[p][i % 4] += u32::from(same);
            // SAFETY: at most one key is put there per key read, so `others` <= i.
            unsafe { *keys.get_unchecked_mut(others) = k };
            others += usize::from(!same);
        }
        others
    }
}

/// Sorts `keys`, the `values` counted, the others by `sort`; it is told whether the
/// values held enough of them (a quarter) to look for others in what is left.
pub(crate) fn sort<T: Key>(
    keys: &mut [T],
    values: &Values<T>,
    crew: &Crew,
    sort: impl FnOnce(&mut [T], bool),
) {
    let n = keys.len();
    let (others, counts) = split(keys, values, crew);
    super::crew::mark("values set apart");
    sort(&mut keys[..others], others <= n - n / 4);
    super::crew::mark("others sorted");
    // From the largest value down: the keys over it go to the end, then its plateau.
    let (mut end, mut to, mut gaps) = (others, n, Vec::new());
    for &(value, p) in values.sorted.iter().rev() {
        let over = keys[..end].partition_point(|&k| k < value);
        keys.copy_within(over..end, to - (end - over));
        to -= end - over;
        gaps.push((to - counts[p]..to, value));
        to -= counts[p];
        end = over;
    }
    gaps.reverse();
    fill_ranges(keys, &gaps, crew);
}

/// The keys other than `values` put at the start, by all the threads: how many, and
/// the number of each value's.
fn split<T: Key>(keys: &mut [T], values: &Values<T>, crew: &Crew) -> (usize, [usize; PLACES]) {
    // Read and written.
    let (n, t) = (keys.len(), crew.light(2 * size_of_val(keys)));
    let parts = if t == 1 { 1 } else { t * PARTS_PER_THREAD };
    // Counted in 32 bits.
    let part = n.div_ceil(parts).clamp(1, u32::MAX as usize);
    let left: Vec<_> = (0..n.div_ceil(part)).map(|_| Mutex::new(0)).collect();
    let sums = Mutex::new([0; PLACES]);
    share_with(t, keys.chunks_mut(part).collect(), (0..left.len()).collect(), crew, |keys, &i| {
        let mut counts = [[0; 4]; PLACES];
        *left[i].lock().expect("gargantua: lock") = values.count(keys, &mut counts);
        let mut sums = sums.lock().expect("gargantua: lock");
        for (sum, lanes) in sums.iter_mut().zip(&counts) {
            *sum += lanes.iter().map(|&c| c as usize).sum::<usize>();
        }
    });
    let mut end = 0;
    for (i, left) in left.into_iter().enumerate() {
        let left: usize = left.into_inner().expect("gargantua: lock");
        let from: Range<usize> = i * part..i * part + left;
        if from.start != end {
            keys.copy_within(from, end);
        }
        end += left;
    }
    (end, sums.into_inner().expect("gargantua: lock"))
}
