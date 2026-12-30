//! Sorted pieces, merged: arrays that a buffer of their own size holds within the largest
//! cache. Each thread sorts a piece of the array where it is; the pieces are then merged in
//! one round, the output cut into a part per thread, each merging what every piece holds of
//! its part (`sort_one_round`).
//!
//! No bet: nothing is read of the keys to share the work, the pieces are even whatever
//! the keys, and so are the parts of the output (`cuts`).

use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::light::{each, parts, Shared};
use crate::engines::merge::merge_two_out;

/// The ends of the runs once merged two by two: every second one, and the last.
pub(super) fn paired(ends: &[usize]) -> Vec<usize> {
    ends.chunks(2).map(|pair| pair[pair.len() - 1]).collect()
}

/// Sorts by `leaf` a piece of `keys` on each thread of `crew`; returns the pieces' ends.
fn sorted<T: Key>(keys: &mut [T], crew: &Crew, leaf: &(impl Fn(&mut [T]) + Sync)) -> Vec<usize> {
    let ends = parts(keys.len(), crew.threads().min(keys.len()).max(1));
    let home = Shared(keys.as_mut_ptr());
    each(ends.len(), crew, |p| {
        let at = if p == 0 { 0 } else { ends[p - 1] }..ends[p];
        // SAFETY: the piece's own places of the array, of which a thread takes each once.
        leaf(unsafe { std::slice::from_raw_parts_mut(home.get().add(at.start), at.len()) });
    });
    ends
}

/// Where the first `r` keys of the merge of the sorted `runs` end in each of them (equal
/// keys taken from the first runs first).
///
/// The cut of each run is closed in on from both sides: the middle key of the run whose
/// cut is the least known is counted in every run; the `r` keys end before it, after its
/// equals, or among them (then it is the last key taken, and its equals fill what is
/// left).
pub(super) fn cuts<T: Key>(runs: &[&[T]], r: usize) -> Vec<usize> {
    let mut lo = vec![0; runs.len()];
    let mut hi: Vec<usize> = runs.iter().map(|run| run.len()).collect();
    loop {
        let widest = (0..runs.len()).max_by_key(|&i| hi[i] - lo[i]);
        let Some(i) = widest.filter(|&i| hi[i] > lo[i]) else { return lo };
        let v = runs[i][lo[i] + (hi[i] - lo[i]) / 2];
        let below: Vec<usize> = runs.iter().map(|run| run.partition_point(|&x| x < v)).collect();
        let upto: Vec<usize> = runs.iter().map(|run| run.partition_point(|&x| x <= v)).collect();
        let (under, with): (usize, usize) = (below.iter().sum(), upto.iter().sum());
        if r < under {
            hi.iter_mut().zip(&below).for_each(|(h, &b)| *h = (*h).min(b));
        } else if r > with {
            lo.iter_mut().zip(&upto).for_each(|(l, &u)| *l = (*l).max(u));
        } else {
            let mut left = r - under;
            return below
                .iter()
                .zip(&upto)
                .map(|(&b, &u)| {
                    let taken = left.min(u - b);
                    left -= taken;
                    b + taken
                })
                .collect();
        }
    }
}

/// What a thread holds of its part of the output between the two steps of
/// `sort_one_round`.
enum Part<T> {
    /// Its keys in one or two sorted runs of `keys`, the first `first` long.
    Runs { keys: Vec<T>, first: usize },
    /// Its values in order, each with its number of keys.
    Values(Vec<(T, usize)>),
}

/// The keys of a value at least, on average, for the values of a part to be counted
/// (`values`): about as many as a thread merges in the time of finding where a value ends in
/// every run (a binary search in each, 8 to 16 runs).
const KEYS_PER_VALUE: usize = 256;

/// The values of the sorted `runs` in order, each with its number of keys; `None` as soon as
/// they prove many (`KEYS_PER_VALUE`). No bet: given up, it has cost at most about what
/// merging the keys it counted would have.
pub(super) fn values<T: Key>(mut runs: Vec<&[T]>) -> Option<Vec<(T, usize)>> {
    let (mut values, mut counted) = (Vec::new(), 0);
    while let Some(least) = runs.iter().filter_map(|run| run.first()).min().copied() {
        let mut equal = 0;
        for run in &mut runs {
            let here = run.partition_point(|&k| k == least);
            *run = &run[here..];
            equal += here;
        }
        values.push((least, equal));
        counted += equal;
        if counted < values.len() * KEYS_PER_VALUE && runs.iter().any(|run| !run.is_empty()) {
            return None;
        }
    }
    Some(values)
}

/// The keys of the sorted `runs` in one or two sorted runs of a memory of their own: copied,
/// then merged two by two between its two halves.
fn brought_down<T: Key + 'static>(runs: &[&[T]]) -> Part<T> {
    let len = runs.iter().map(|run| run.len()).sum();
    let mut keys: Vec<T> = Vec::with_capacity(2 * len);
    let mut ends = Vec::with_capacity(runs.len());
    for run in runs {
        keys.extend_from_slice(run);
        ends.push(keys.len());
    }
    keys.resize(2 * len, keys.first().copied().unwrap_or_default());
    let mut front = true;
    while ends.len() > 2 {
        let (a, b) = keys.split_at_mut(len);
        ends = if front { halve(a, &ends, b) } else { halve(b, &ends, a) };
        front = !front;
    }
    if !front {
        keys.copy_within(len.., 0);
    }
    keys.truncate(len);
    Part::Runs { keys, first: ends[0] }
}

/// The sorted runs `from[ends[i - 1]..ends[i]]` merged two by two into `to` (a last one
/// alone copied): the ends of the runs it leaves.
fn halve<T: Key + 'static>(from: &[T], ends: &[usize], to: &mut [T]) -> Vec<usize> {
    let mut start = 0;
    for pair in ends.chunks(2) {
        let (mid, end) = (pair[0], pair[pair.len() - 1]);
        merge_two_out(&from[start..mid], &from[mid..end], &mut to[start..end]);
        start = end;
    }
    paired(ends)
}

/// Sorts `keys` on the threads of `crew`: a piece each, sorted by `leaf`, then merged in
/// one round. The output is cut into a part per thread (`cuts`: what each piece holds of
/// it); a thread first brings its part down to two sorted runs in memory of its own (its
/// pieces of the pieces read from the array, merged two by two), or to its values if they are
/// few, and once every thread has, writes its part of the array. Memory: the part twice, per
/// thread.
pub(super) fn sort_one_round<T: Key + 'static>(
    keys: &mut [T],
    crew: &Crew,
    leaf: &(impl Fn(&mut [T]) + Sync),
) {
    let n = keys.len();
    let ends = sorted(keys, crew, leaf);
    if ends.len() == 1 {
        return;
    }
    let starts: Vec<usize> = std::iter::once(0).chain(ends.iter().copied()).collect();
    let runs: Vec<&[T]> = starts.windows(2).map(|w| &keys[w[0]..w[1]]).collect();
    let outs = parts(n, ends.len());
    // What each run holds of the output before each part's end (and none before the first).
    let found: Vec<Mutex<Vec<usize>>> = outs.iter().map(|_| Mutex::new(Vec::new())).collect();
    each(outs.len(), crew, |p| *found[p].lock().expect("gargantua: lock") = cuts(&runs, outs[p]));
    let mut bounds = vec![vec![0; runs.len()]];
    bounds.extend(found.into_iter().map(|cut| cut.into_inner().expect("gargantua: lock")));
    let held: Vec<Mutex<Option<Part<T>>>> = outs.iter().map(|_| Mutex::new(None)).collect();
    each(outs.len(), crew, |p| {
        let own = (0..runs.len()).map(|i| &runs[i][bounds[p][i]..bounds[p + 1][i]]);
        let own: Vec<&[T]> = own.collect();
        let part = values(own.clone()).map_or_else(|| brought_down(&own), Part::Values);
        *held[p].lock().expect("gargantua: lock") = Some(part);
    });
    let home = Shared(keys.as_mut_ptr());
    each(outs.len(), crew, |p| {
        let part = held[p].lock().expect("gargantua: lock").take().expect("gargantua: a part");
        let start = bounds_start(&outs, p);
        // SAFETY: the part's own places of the array (`outs`), which are no longer read
        // there: every thread holds what it needs of the keys.
        let out = unsafe { std::slice::from_raw_parts_mut(home.get().add(start), outs[p] - start) };
        match part {
            Part::Runs { keys, first } => merge_two_out(&keys[..first], &keys[first..], out),
            Part::Values(values) => fill(&values, out),
        }
    });
}

/// Writes `values` in `out`, each as many times as it says, `out.len()` in all.
pub(super) fn fill<T: Copy>(values: &[(T, usize)], out: &mut [T]) {
    let mut left = out;
    for &(value, keys) in values {
        let (here, after) = left.split_at_mut(keys);
        here.fill(value);
        left = after;
    }
}

/// Where part `p` of the output starts.
fn bounds_start(outs: &[usize], p: usize) -> usize {
    if p == 0 {
        0
    } else {
        outs[p - 1]
    }
}
