//! The most frequent value of each bucket, counted by the split pass instead of
//! moved: its keys are read once, take no slot, and are written straight
//! where they go once the rest of the bucket is sorted around their gap.
//! Through the pass and the gather they would fill large buckets, split again
//! digit after digit for keys all equal.
//!
//! No bet: the values come from a sample, and one that turns out rare costs
//! the split pass a comparison per key, no read nor move more.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use super::crew::Crew;
use super::digits::{boxed, Key, BUCKETS};
use super::share::{share_with, PARTS_PER_THREAD};

/// The share of the sample (one key in `SHARE`) that repeated values take, from
/// which they are counted: the comparison costs the split pass about that
/// part of what a key costs in the whole sort.
const SHARE: usize = 16;

/// For each of the `B` values of the digit at `shift`, the value counted among the keys that
/// have it: the most frequent of `sample`, or one of another bucket, that no
/// key of this one equals. `None` when the repeated ones are too few.
pub(crate) fn values<T: Key, const B: usize>(
    mut sample: Vec<T>,
    shift: u32,
) -> Option<Box<[T; B]>> {
    sample.sort_unstable();
    let mut best = vec![(0, T::default()); B];
    for same in sample.chunk_by(|a, b| a == b).filter(|same| same.len() > 1) {
        let best = &mut best[same[0].digit_of::<B>(shift)];
        *best = (*best).max((same.len(), same[0]));
    }
    let taken: usize = best.iter().map(|(times, _)| times).sum();
    let other = best.iter().find(|(times, _)| *times > 0)?.1;
    let mut values = boxed::<T, B>(other);
    for (of_bucket, &(_, value)) in
        values.iter_mut().zip(&best).filter(|(_, (times, _))| *times > 0)
    {
        *of_bucket = value;
    }
    (taken * SHARE >= sample.len()).then_some(values)
}

/// The keys of `sample` that a split pass on the digit at `shift` moves: all of them, or
/// those that are not the value counted in their bucket (`values`). What a choice
/// between two digits is judged on: the counted keys go nowhere, whatever the digit, and
/// with them in, a few values that hold half of the keys decided for the others (four
/// values of 60 % of 3 million floats: the digit of the magnitude chosen or not from
/// one array to the next, 1.0 or 2.3 ns per key).
pub(crate) fn moved<T: Key>(mut sample: Vec<T>, shift: u32) -> Vec<T> {
    if let Some(values) = values::<T, BUCKETS>(sample.clone(), shift) {
        sample.retain(|&k| k != values[k.digit(shift)]);
    }
    sample
}

/// A bucket of the split pass and its place in the output.
pub(crate) struct Bucket<T> {
    /// Its first position, its keys moved by the pass.
    pub(crate) home: usize,
    pub(crate) moved: usize,
    /// The value counted instead (`values`), how many keys have it.
    value: T,
    pub(crate) counted: usize,
    /// The moved keys under the value, once sorted.
    under: AtomicUsize,
}

impl<T: Key> Bucket<T> {
    pub(crate) fn new(home: usize, moved: usize, value: T, counted: usize) -> Self {
        Self { home, moved, value, counted, under: AtomicUsize::new(0) }
    }

    /// Told of all of the bucket's moved keys, sorted, a part at a time: how many
    /// of these go before the gap left for the value.
    pub(crate) fn cut(&self, keys: &[T]) -> usize {
        let under = keys.partition_point(|&k| k < self.value);
        self.under.fetch_add(under, Relaxed);
        under
    }

    /// Opens the gap in the bucket, its moved keys sorted at its start.
    fn open(&self, keys: &mut [T]) {
        let bucket = &mut keys[self.home..self.home + self.moved + self.counted];
        let under = self.cut(&bucket[..self.moved]);
        bucket.copy_within(under..self.moved, under + self.counted);
    }

    /// The gap's positions.
    fn range(&self) -> Range<usize> {
        let start = self.home + self.under.load(Relaxed);
        start..start + self.counted
    }
}

/// Writes the counted values of `buckets` (in the array's order) in their gaps,
/// opened first in those of more than `most` moved keys, sorted in place.
pub(crate) fn fill<T: Key>(keys: &mut [T], buckets: &[Bucket<T>], most: usize, crew: &Crew) {
    let gaps: Vec<_> = buckets.iter().filter(|b| b.counted > 0).collect();
    gaps.iter().filter(|b| b.moved > most).for_each(|b| b.open(keys));
    let at: Vec<_> = gaps.iter().map(|b| (b.range(), b.value)).collect();
    fill_ranges(keys, &at, crew);
}

/// Fills the ranges `at` of `keys` (disjoint, in order), each with its value.
pub(crate) fn fill_ranges<T: Key>(keys: &mut [T], at: &[(Range<usize>, T)], crew: &Crew) {
    let part = keys.len().div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let ranges: Vec<_> = at.iter().map(|(r, _)| r.clone()).collect();
    let (mut parts, mut values) = (Vec::new(), Vec::new());
    for ((_, value), keys) in at.iter().zip(super::share::ranges(keys, &ranges)) {
        for keys in keys.chunks_mut(part) {
            parts.push(keys);
            values.push(*value);
        }
    }
    let bytes = parts.iter().map(|p| size_of_val(*p)).sum();
    share_with(crew.light(bytes), parts, values, crew, |keys, &value: &T| keys.fill(value));
}
