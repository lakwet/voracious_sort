//! The partition mode (`Config::partition`, the rollercoaster's shape in
//! multithread): one pass on the most significant digit puts every key in
//! its bucket (gargantua's last pass, at the final positions), then each
//! bucket, small enough for the caches, is sorted by the single-thread sort
//! of the crate, buckets handed to the threads one at a time (the largest
//! first, so that no thread is left with a big one at the end). Two passes
//! over memory instead of one per digit.

use std::ops::Range;

use super::crew::Crew;
use super::digits::{Key, BUCKETS};
use super::share::{share, share_with, split_at};

/// The buckets of `keys` on the digit at `shift` (the keys sorted on it):
/// their ends, found by binary search (the digit does not decrease).
pub(super) fn bucket_ends<T: Key>(keys: &[T], shift: u32) -> Vec<usize> {
    (0..BUCKETS).map(|d| keys.partition_point(|k| k.digit(shift) <= d)).collect()
}

/// Sorts each bucket of `keys` (sorted on the digit at `shift`) on the
/// threads of `crew`, the buckets taken from a shared list, largest first.
pub(super) fn sort_buckets<T: Key>(keys: &mut [T], shift: u32, crew: &Crew) {
    let ends = bucket_ends(keys, shift);
    let mut parts = split_at(keys, &ends[..BUCKETS - 1]);
    parts.retain(|p| p.len() > 1);
    parts.sort_by_key(|p| p.len());
    share(parts, crew, T::leaf_sort);
}

/// Sorts the ranges `at` of `keys` (disjoint, in order), each by one thread of
/// `crew`, largest first: with `over_caches`, given what comes with the range, those of more
/// than `whole_bytes`, for which the crate's sort may take a buffer as large as they are.
pub(super) fn sort_ranges<T: Key, W: Copy + Send>(
    keys: &mut [T],
    at: &[(Range<usize>, W)],
    crew: &Crew,
    over_caches: impl Fn(&mut [T], W) + Sync,
) {
    let ranges: Vec<_> = at.iter().map(|(range, _)| range.clone()).collect();
    let mut parts: Vec<_> =
        super::share::ranges(keys, &ranges).into_iter().zip(at.iter().map(|&(_, w)| w)).collect();
    parts.sort_by_key(|(part, _)| std::cmp::Reverse(part.len()));
    let (parts, with) = parts.into_iter().unzip();
    let whole = super::gather::whole_bytes();
    share_with(crew.threads(), parts, with, crew, |part, &w| match size_of_val(part) <= whole {
        true => super::routes::on(super::routes::Route::Leaf, part.len(), || T::leaf_sort(part)),
        false => over_caches(part, w),
    });
}

/// The partition depth for `n` keys (the rollercoaster's rule): the fewest
/// top digits that leave groups of at most `LEAF_SLACK x LEAF_KEYS` keys on
/// uniform keys (n / 256^p), at least one; `None` when that takes every one
/// of the `digits` (the plain LSD then).
pub(super) fn depth(n: usize, digits: usize) -> Option<usize> {
    use crate::engines::roller::{LEAF_KEYS, LEAF_SLACK};
    let leaf = LEAF_SLACK * LEAF_KEYS;
    let mut p = 1;
    let mut groups = BUCKETS;
    while n.div_ceil(groups) > leaf && p < digits {
        p += 1;
        groups = groups.saturating_mul(BUCKETS);
    }
    (p < digits).then_some(p)
}

/// Sorts each group of keys equal on their bits from `shift` up (the keys
/// sorted on them) on the threads of `crew`: the array cut at group changes into
/// about `parts` parts (`finish::cuts`) taken one at a time by the threads,
/// each part's groups sorted one by one by the crate's single-thread sort.
pub(super) fn sort_groups<T: Key>(keys: &mut [T], shift: u32, crew: &Crew, parts: usize) {
    let cuts = super::finish::cuts(keys, shift, parts);
    share(split_at(keys, &cuts), crew, |part| sort_groups_one(part, shift));
}

/// The groups of `keys` (equal on their bits from `shift` up), each sorted
/// by the crate's single-thread sort.
fn sort_groups_one<T: Key>(keys: &mut [T], shift: u32) {
    let mut i = 0;
    while i < keys.len() {
        let g = keys[i];
        let j = i + keys[i..].partition_point(|k| k.apart(g) <= shift);
        if j - i > 1 {
            T::leaf_sort(&mut keys[i..j]);
        }
        i = j;
    }
}
