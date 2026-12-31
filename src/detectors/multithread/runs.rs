//! Arrays in order, or nearly, settled by all the threads after one look for
//! their sorted runs: one run (sorted, equal or reversed keys) is done or
//! reversed; a few keys out of place are repaired (`near`); a few runs (sorted
//! files put end to end, a sorted array and new keys after it, up then down)
//! are merged, those that go down reversed first, and a stretch in disorder
//! sorted as an array of its own. The merge is the gather of `gather.rs`: the
//! sorted output is cut in parts that fit in the cache, each thread copies
//! what every run holds of the part it takes, merges it there and writes it
//! home, over slots already read. Long plateaus, in any order, first
//! (`plateaus`): to the look they are runs, too many to merge.
//!
//! The runs are looked for in parts of the array; a part with many of them is
//! in disorder, seen after a few dozen keys, and the search stops for every
//! thread once half of the array is: on random keys nothing more is read.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::dense;
use super::digits::Key;
use super::gather::{sort_home, Below, Ends, Source};
use super::near;
use super::share::{each_part, each_range};
use super::slots::Slots;
use super::top::Span;
use crate::detectors::records::spread;
use crate::detectors::verge::{explore_forward_asc, explore_forward_desc, explore_forward_plateau};

/// The most runs in one part of the search: more is disorder. A part is read
/// by one thread, so this is also what random keys cost it: about twice as
/// many keys as runs.
const PART_RUNS: usize = 16;
/// The most sorted runs of keys `T` merged rather than sorted. What a merge costs grows with the
/// runs, to find and to read that many places per part; what it saves is the engine's split, dear
/// on floats, cheap on integers. `in_place`: the engine is the split in place of the small arrays,
/// which asks the system for no buffer when the merge needs its slots.
///
/// Measured on 2 to 64 runs of random keys of 32 and 64 bits, 600 000 to 30 million (Apple M2,
/// Snapdragon X, Core Ultra 185H, Ryzen 9 3950X): 2 % over the best choice of each case on average,
/// 11 % with 64 runs merged whatever the keys (8 on ARM).
pub(crate) fn most_runs<T: Key>(in_place: bool) -> usize {
    let arm = cfg!(target_arch = "aarch64");
    match (T::BYTES, T::FLOATS) {
        (4 | 8, true) if in_place && !arm => 8,
        (4 | 8, false) if in_place && !arm => 2,
        (_, true) => 64,
        (4 | 8, false) => 8,
        _ if arm => 8,
        _ => 64,
    }
}

/// Swaps of a thread at least, in `reverse`: a few KiB, the price of calling
/// another one.
const SWAPS: usize = 1 << 10;

/// Keys read, spread over the array, to tell whether it goes down: random ones
/// do on this many once in 16! arrays.
const PROBES: usize = 16;

/// How the keys of a run go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Up,
    Down,
    /// Many runs, long ones: a few keys out of place in keys that go up, or
    /// short sorted runs.
    NearlyUp,
    NearlyDown,
    Disorder,
}

impl Way {
    fn is_down(self) -> bool { matches!(self, Way::Down | Way::NearlyDown) }

    /// The way of the same keys reversed.
    fn mirrored(self) -> Self {
        match self {
            Way::Up => Way::Down,
            Way::Down => Way::Up,
            Way::NearlyUp => Way::NearlyDown,
            Way::NearlyDown => Way::NearlyUp,
            Way::Disorder => Way::Disorder,
        }
    }
}

/// A run of an array.
pub(crate) type Run = (Range<usize>, Way);

/// Sorts `keys` if they are reversed or made of long plateaus, and says so; else
/// leaves them as they were.
pub(crate) fn plain<T: Key>(keys: &mut [T], crew: &Crew) -> bool {
    goes_down(keys) && turned(keys, crew) || super::plateaus::settled(keys, crew)
}

/// Sorts `keys` if they are in order, nearly, or made of few runs, and says
/// so; else leaves a permutation of them. `sort` sorts the stretches in disorder;
/// `slot`: keys per slot; `in_place`: see `most_runs`.
pub(crate) fn settled<T: Key>(
    keys: &mut [T],
    slot: usize,
    in_place: bool,
    crew: &Crew,
    sort: impl FnOnce(&mut [T], Vec<Range<usize>>),
) -> bool {
    let Some(mut runs) = look(keys, crew) else { return false };
    super::crew::mark("runs found");
    if let [] | [(_, Way::Up)] = &runs[..] {
        return true;
    }
    if misplaced(keys, &runs) <= near::budget(keys.len()) {
        let stretches: Vec<_> = runs.iter().map(|(at, w)| (at.clone(), *w == Way::Up)).collect();
        if near::repair(keys, &stretches, near::part_keys::<T>(), crew) {
            return true;
        }
        super::crew::mark("not repaired");
        // Too many in one place: the keys have moved, the runs with them.
        match look(keys, crew) {
            Some(again) => runs = again,
            None => return false,
        }
        if held(&runs, |way| way != Way::Up) > keys.len() / 2 {
            return false;
        }
    }
    if let Some(window) = span(keys, &runs).and_then(dense::Window::all) {
        let threads = crew.light(size_of_val(keys));
        let least = dense::least(crew.threads(), size_of::<T>());
        let tables = dense::tables(window.last, keys.len(), threads, least, crew.beside());
        if tables > 0 {
            return dense::count_sort(keys, window, tables, crew);
        }
    }
    if runs.len() > most_runs::<T>(in_place) {
        return false;
    }
    merge_runs(keys, runs, slot, crew, sort);
    super::crew::mark("runs merged");
    true
}

/// The runs of `keys` (`find`), the keys reversed if most of them go down and so
/// do the runs (`falls`), then each run that still does (`sinks`).
fn look<T: Key>(keys: &mut [T], crew: &Crew) -> Option<Vec<Run>> {
    let mut runs = find(keys, crew)?;
    let n = keys.len();
    if held(&runs, Way::is_down) > n / 2 && falls(keys, &runs) {
        reverse(keys, crew);
        runs.reverse();
        for (at, way) in &mut runs {
            (*at, *way) = (n - at.end..n - at.start, way.mirrored());
        }
    }
    for (at, way) in &mut runs {
        if sinks(&keys[at.clone()], *way) {
            reverse(&mut keys[at.clone()], crew);
            *way = way.mirrored();
        }
    }
    Some(runs)
}

/// Whether a run going `way` is better reversed alone. One nearly in order only
/// if its keys go down from its first quarter to its last: among many equal
/// keys, the few others make half of its short runs go down, for nothing.
pub(crate) fn sinks<T: Key>(run: &[T], way: Way) -> bool {
    let quarter = run.len() / 4;
    way == Way::Down || way == Way::NearlyDown && run[quarter] > run[run.len() - 1 - quarter]
}

/// Whether more of `runs` are under the one before than over it: reversed
/// together, not each in its place, they follow each other. Judged by their
/// middle keys: a key out of place often starts or ends a run. A stretch in
/// disorder counts too: over the keys that go down after it, it is in its place
/// once all are reversed, with nothing to merge.
pub(crate) fn falls<T: Key>(keys: &[T], runs: &[Run]) -> bool {
    let middle = |at: &Range<usize>| keys[at.start + at.len() / 2];
    let steps = runs.windows(2).map(|pair| {
        let (one, next) = (middle(&pair[0].0), middle(&pair[1].0));
        i32::from(next < one) - i32::from(one < next)
    });
    steps.sum::<i32>() > 0
}

/// The keys in the runs whose way is `which`.
fn held(runs: &[Run], which: impl Fn(Way) -> bool) -> usize {
    runs.iter().filter(|(_, way)| which(*way)).map(|(at, _)| at.len()).sum()
}

/// About how many keys are to be moved for `runs` to follow each other
/// (`near::clash` at each limit); `usize::MAX` with a stretch in disorder or
/// that goes down.
fn misplaced<T: Key>(keys: &[T], runs: &[Run]) -> usize {
    if runs.iter().any(|(_, way)| !matches!(way, Way::Up | Way::NearlyUp)) {
        return usize::MAX;
    }
    let limits = runs.windows(2).map(|pair| {
        let (over, under) = near::clash(&keys[pair[0].0.clone()], &keys[pair[1].0.clone()]);
        over + under
    });
    limits.sum()
}

/// The span of the keys, from the ends of `runs`; `None` unless they are all sorted.
fn span<T: Key>(keys: &[T], runs: &[Run]) -> Option<Span> {
    let ends =
        runs.iter().map(|(at, way)| (*way == Way::Up).then(|| (keys[at.start], keys[at.end - 1])));
    let ends: Option<Vec<_>> = ends.collect();
    let ends = ends?.into_iter().reduce(|(lo, hi), (low, high)| (lo.min(low), hi.max(high)));
    ends.map(|(lo, hi)| Span::of(lo, hi))
}

/// Sorts those of `runs` that are not, then merges them.
fn merge_runs<T: Key>(
    keys: &mut [T],
    runs: Vec<Run>,
    slot: usize,
    crew: &Crew,
    sort: impl FnOnce(&mut [T], Vec<Range<usize>>),
) {
    let rough = runs.iter().filter(|(_, way)| *way != Way::Up);
    sort(keys, rough.map(|(at, _)| at.clone()).collect());
    super::crew::mark("stretches sorted");
    let ends = joined(keys, runs.into_iter().map(|(at, _)| at.end));
    if ends.len() > 1 {
        merge(keys, &ends, near::part_keys::<T>(), slot, crew);
    }
}

/// The ends of the sorted runs ending at `ends`, those that follow each other
/// in order made one.
fn joined<T: Key>(keys: &[T], ends: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for end in ends {
        // The run before ends where this one starts.
        if out.last().is_some_and(|&start| keys[start - 1] <= keys[start]) {
            out.pop();
        }
        out.push(end);
    }
    out
}

/// The runs of `keys`, in order; `None` when more than half of the keys are in
/// disorder.
pub(crate) fn find<T: Key>(keys: &[T], crew: &Crew) -> Option<Vec<Run>> {
    let disorder = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    each_part(keys, crew, |r| {
        if disorder.load(Relaxed) > keys.len() / 2 {
            return;
        }
        let runs = runs_of(keys, r);
        disorder.fetch_add(held(&runs, |way| way == Way::Disorder), Relaxed);
        found.lock().expect("gargantua: lock").extend(runs);
    });
    if disorder.into_inner() > keys.len() / 2 {
        return None;
    }
    let mut found = found.into_inner().expect("gargantua: lock");
    found.sort_unstable_by_key(|(at, _)| at.start);
    Some(across_parts(keys, found))
}

/// The runs of the part `at` of `keys`: `PART_RUNS` at most, else the whole
/// part in disorder or nearly in order.
fn runs_of<T: Key>(keys: &[T], at: Range<usize>) -> Vec<Run> {
    let part = &keys[..at.end];
    let mut runs = Vec::new();
    let mut start = at.start;
    while start < at.end {
        if runs.len() == PART_RUNS {
            return many(at, runs);
        }
        // The way of the first two keys that differ.
        let turn = explore_forward_plateau(part, start);
        let (end, way) = if turn < at.end && part[turn] < part[turn - 1] {
            (explore_forward_desc(part, turn - 1), Way::Down)
        } else {
            (explore_forward_asc(part, turn - 1), Way::Up)
        };
        runs.push((start..end, way));
        start = end;
    }
    runs
}

/// The runs of the part `at` from its first ones, too many: the longest one
/// alone if it holds most of the keys read and what surrounds it is in
/// disorder (the part where a sorted array ends and new keys start); else the
/// part whole. A run that goes up leaves its ends to the keys in disorder next
/// to them, `PROBES` keys, more than random ones add to it by chance: larger
/// ones that follow it, all in their place, may go on with it. Those that go on
/// with one that goes down are not in their place anyway.
fn many(at: Range<usize>, runs: Vec<Run>) -> Vec<Run> {
    let longest = (0..runs.len()).max_by_key(|&i| runs[i].0.len()).unwrap_or(0);
    let (before, after) = (&runs[..longest], &runs[longest + 1..]);
    let (mut long, way) = runs[longest].clone();
    let messy = |runs: &[Run]| !runs.is_empty() && way_of_many(runs) == Way::Disorder;
    let most = long.len() > 2 * PROBES && 2 * long.len() > held(&runs, |_| true);
    if !most || !messy(before) && !messy(after) {
        return vec![(at.clone(), way_of_many(&runs))];
    }
    if way == Way::Up && !before.is_empty() {
        long.start += PROBES;
    }
    if way == Way::Up && long.end < at.end {
        long.end -= PROBES;
    }
    let parts = [
        (at.start..long.start, way_of_many(before)),
        (long.clone(), way),
        (long.end..at.end, way_of_many(after)),
    ];
    parts.iter().filter(|(at, _)| !at.is_empty()).cloned().collect()
}

/// The way of a part from its first runs, too many: nearly in order when they
/// are fewer than the keys that may be out of place (`near::budget`).
fn way_of_many(runs: &[Run]) -> Way {
    let (all, down) = (held(runs, |_| true), held(runs, Way::is_down));
    match () {
        _ if runs.len() > near::budget(all) => Way::Disorder,
        _ if down > all / 2 => Way::NearlyDown,
        _ => Way::NearlyUp,
    }
}

/// The runs of successive parts, those that go on from one to the next made one.
fn across_parts<T: Key>(keys: &[T], parts: Vec<Run>) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::with_capacity(parts.len());
    for (at, way) in parts {
        match runs.last_mut() {
            Some((last, w)) if *w == way && goes_on(keys, at.start, way) => last.end = at.end,
            _ => runs.push((at, way)),
        }
    }
    runs
}

/// Whether the key at `i` follows the one before it as in a run going `way`.
fn goes_on<T: Key>(keys: &[T], i: usize, way: Way) -> bool {
    match way {
        Way::Up => keys[i - 1] <= keys[i],
        Way::Down => keys[i - 1] >= keys[i],
        Way::NearlyUp | Way::NearlyDown | Way::Disorder => true,
    }
}

/// Merges the sorted runs of `keys` ending at `ends` (two at least, none
/// empty), by parts of about `part` keys, in slots of `slot` keys.
pub(crate) fn merge<T: Key>(keys: &mut [T], ends: &[usize], part: usize, slot: usize, crew: &Crew) {
    let cuts = cuts(keys, ends, part, crew);
    let loose = Ends::of(keys, slot);
    // Enough for a thread to find a vacant slot always, the parts taken in the
    // output's order. A thread waits for one only once its part is read, so
    // if all of them waited, the first R keys of the output would be read and
    // nothing else: their homes are R / slot + 2 slots at most, the keys left
    // of each run lie in their number / slot + 2 slices, and the array has
    // room for all but these 2 per run, a slot per thread and the few of the
    // ends.
    let aux = 2 * ends.len() + 2 * crew.threads() + 6;
    let slots = Slots::new(keys, super::line_head(keys, slot), slot.trailing_zeros(), aux);
    let sp = slots.space();
    // What each run holds of a part: from where the part before ends in it.
    let mut from: Vec<usize> = std::iter::once(0).chain(ends.iter().copied()).collect();
    let mut home = 0;
    let parts = cuts.into_iter().map(|to| {
        let ranges = from.iter_mut().zip(to).map(|(a, b)| std::mem::replace(a, b)..b);
        let ranges: Vec<_> = ranges.collect();
        let at = home;
        home += ranges.iter().map(|r| r.len()).sum::<usize>();
        (at, ranges)
    });
    let source = Source::laid(&sp, &loose, parts);
    let bit = 8 * T::BYTES as u32;
    let below = Below { bit, split: false, known: false };
    // The pieces of the runs, sorted as any keys: faster than merging them, or
    // as fast (saws: 0.4 to 0.7 of the time, four machines).
    sort_home(sp, source, &[], crew, below, T::leaf_sort);
}

/// A key of the sample: its value, its run, its place in the array. The order
/// of the three makes equal keys different: those of the first runs first.
type Sampled<T> = (T, usize, usize);

/// Where each part of the output of about `part` keys (half of it to one and a
/// half) ends in each run: a row per part, a position per run.
pub(crate) fn cuts<T: Key>(
    keys: &[T],
    ends: &[usize],
    part: usize,
    crew: &Crew,
) -> Vec<Vec<usize>> {
    let runs = ends.len();
    // One key in `step` of each run, and a cut every 2 x runs of them: between
    // two cuts, each run holds up to a step more or less than its keys sampled.
    let per_part = 2 * runs;
    let step = (part / per_part).max(1);
    let starts: Vec<usize> = std::iter::once(0).chain(ends.iter().copied()).take(runs).collect();
    let mut sample: Vec<Sampled<T>> = Vec::with_capacity(keys.len() / step);
    for (r, (&start, &end)) in starts.iter().zip(ends).enumerate() {
        sample.extend((start + step - 1..end).step_by(step).map(|i| (keys[i], r, i)));
    }
    sample.sort_unstable();
    // At each cut, how many keys of each run are sampled up to it.
    let (mut seen, mut rows) = (starts.clone(), Vec::new());
    for (i, &(_, r, at)) in sample.iter().enumerate() {
        seen[r] = at + 1;
        if (i + 1) % per_part == 0 {
            rows.push((sample[i], Mutex::new(seen.clone())));
        }
    }
    each_range(rows.len(), crew, |range| {
        for (cut, row) in &rows[range] {
            let mut row = row.lock().expect("gargantua: lock");
            for (r, from) in row.iter_mut().enumerate() {
                *from += before(&keys[*from..ends[r].min(*from + step)], r, cut);
            }
        }
    });
    let mut rows: Vec<_> =
        rows.into_iter().map(|(_, row)| row.into_inner().expect("gargantua: lock")).collect();
    rows.push(ends.to_vec());
    rows
}

/// The keys of `keys`, sorted and from run `r`, that come before the cut or
/// are it; none of its own run (its place is known).
fn before<T: Key>(keys: &[T], r: usize, &(value, run, _): &Sampled<T>) -> usize {
    match r.cmp(&run) {
        std::cmp::Ordering::Less => keys.partition_point(|&k| k <= value),
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => keys.partition_point(|&k| k < value),
    }
}

/// Whether `keys` seem to go down, not all equal: `PROBES` of them do, then
/// `SWAPS` that follow each other. Where these do not, the look for runs is
/// better: it leaves a part after a few runs, and the repair reads it.
pub(crate) fn goes_down<T: Key>(keys: &[T]) -> bool {
    let n = keys.len();
    if n < PROBES {
        return false;
    }
    let probe = |i| keys[spread(i, PROBES - 1, n - 1)];
    let middle = &keys[n / 2..n.min(n / 2 + SWAPS)];
    (1..PROBES).all(|i| probe(i - 1) >= probe(i))
        && probe(0) > probe(PROBES - 1)
        && middle.windows(2).all(|w| w[0] >= w[1])
}

/// Reverses `keys`, said to go down, and tells whether they are sorted then: both
/// in one read. The whole array, even once seen not to be: half reversed, it
/// would be left in more runs than it had (keys that go down after a tenth of
/// random ones: 3 times slower on 8 threads than on one).
pub(crate) fn turned<T: Key>(keys: &mut [T], crew: &Crew) -> bool {
    let broken = AtomicBool::new(false);
    // In 32 bits, for as many keys per vector as the loop can take.
    let breaks = |keys: &[T]| -> u32 { keys.windows(2).map(|w| u32::from(w[0] > w[1])).sum() };
    let (half, part) = halves(keys, crew);
    mirrored_parts(keys, part, crew, |low, high| {
        let len = low.len();
        for start in (0..len).step_by(SWAPS) {
            let end = len.min(start + SWAPS);
            swap_mirrored(&mut low[start..end], &mut high[len - end..len - start]);
            // With the keys next to them, swapped before.
            let new = breaks(&low[start.saturating_sub(1)..end])
                + breaks(&high[len - end..len.min(len - start + 1)]);
            if new > 0 {
                broken.store(true, Relaxed);
            }
        }
    });
    // And where the parts meet.
    let inside = (0..half).step_by(part).flat_map(|at| [at, keys.len() - at]);
    let mut limits = inside.chain([half, keys.len() - half]);
    !broken.into_inner() && limits.all(|at| at == 0 || at == keys.len() || keys[at - 1] <= keys[at])
}

/// Reverses `keys`, the threads each swapping a part of the first half with
/// its mirror in the second.
pub(crate) fn reverse<T: Key>(keys: &mut [T], crew: &Crew) {
    mirrored_parts(keys, halves(keys, crew).1, crew, swap_mirrored);
}

/// Swaps each key of `low` with its mirror in `high`, as long.
fn swap_mirrored<T>(low: &mut [T], high: &mut [T]) {
    low.iter_mut().zip(high.iter_mut().rev()).for_each(|(a, b)| std::mem::swap(a, b));
}

/// Half of the number of `keys`, and how many of them a thread swaps.
fn halves<T>(keys: &[T], crew: &Crew) -> (usize, usize) {
    let (half, threads) = (keys.len() / 2, crew.light(size_of_val(keys)));
    (half, half.div_ceil(threads).max(SWAPS))
}

/// Runs `work` on each `part` keys of the first half of `keys` and their mirror in
/// the second, one part per thread at most (`halves`).
fn mirrored_parts<T: Key>(
    keys: &mut [T],
    part: usize,
    crew: &Crew,
    work: impl Fn(&mut [T], &mut [T]) + Sync,
) {
    let half = keys.len() / 2;
    let (low, high) = keys.split_at_mut(half);
    let high_half = high.len() - half;
    let pairs: Vec<_> = low.chunks_mut(part).zip(high[high_half..].rchunks_mut(part)).collect();
    let tasks = pairs.len();
    let pairs = Mutex::new(pairs);
    crew.run(tasks, &|_| {
        let next = pairs.lock().expect("gargantua: lock").pop();
        if let Some((low, high)) = next {
            work(low, high);
        }
    });
}

#[cfg(test)] mod tests;
