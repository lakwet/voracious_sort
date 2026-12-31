//! Nearly sorted arrays (a few keys out of place, near or far) repaired by all
//! the threads, in place: the array comes cut in stretches, sorted or nearly;
//! each thread sets aside the misplaced keys of the parts it takes
//! (`near_sorted::set_aside`; a sorted part is not read again), those that keep
//! the parts from following each other join them, then each thread writes the
//! final content of each part's place: what the part kept, moved by as many
//! places as keys come or go before it, and the keys set aside that belong
//! between its keys.
//!
//! It gives up, for every thread, at the first part with too many misplaced
//! keys. The array is then a permutation of the input.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::gather::whole_bytes;
use super::share::{each_range_on, ranges, share_with, split_at};
use crate::detectors::inspect::near_sorted::{insert_from_end, set_aside};

/// A part of the array: where the keys it kept are, sorted, and those set
/// aside, as many as the places left around them.
struct Part<T> {
    at: Range<usize>,
    kept: Range<usize>,
    aside: Vec<T>,
}

/// The keys of a part: half of the largest bucket sorted whole, read then
/// moved in the L2.
pub(crate) fn part_keys<T>() -> usize { (whole_bytes() / 2 / size_of::<T>()).max(1) }

/// The most misplaced keys of `n` nearly sorted ones: as `set_aside`.
pub(crate) fn budget(n: usize) -> usize { 8 + n / 32 }

/// A stretch of the array, and whether it is sorted (else nearly so).
pub(crate) type Stretch = (Range<usize>, bool);

/// Sorts `keys`, made of `stretches`, by parts of `part` keys at most, and says
/// so; `false` when too many are out of place, a permutation of them left.
pub(crate) fn repair<T: Key>(
    keys: &mut [T],
    stretches: &[Stretch],
    part: usize,
    crew: &Crew,
) -> bool {
    let Some(mut parts) = set_all_aside(keys, stretches, part, crew) else { return false };
    super::crew::mark("set aside");
    if !in_line(keys, &mut parts, budget(part)) {
        parts.iter().for_each(|p| p.put_back(keys));
        return false;
    }
    super::crew::mark("in line");
    write_places(keys, parts, crew);
    super::crew::mark("written");
    true
}

/// The stretches cut in parts, the misplaced keys of those not sorted set
/// aside; `None` as soon as one has too many (every part then holds a
/// permutation of its keys).
fn set_all_aside<T: Key>(
    keys: &mut [T],
    stretches: &[Stretch],
    part: usize,
    crew: &Crew,
) -> Option<Vec<Part<T>>> {
    let cut = |(at, sorted): &Stretch| {
        let (end, sorted) = (at.end, *sorted);
        at.clone().step_by(part).map(move |i| (i..end.min(i + part), sorted))
    };
    let (clean, rough): (Vec<_>, Vec<_>) =
        stretches.iter().flat_map(cut).partition(|(_, sorted)| *sorted);
    let rough: Vec<_> = rough.into_iter().map(|(at, _)| at).collect();
    let clean = clean.into_iter().map(|(at, _)| Part { kept: at.clone(), at, aside: Vec::new() });
    let done = Mutex::new(clean.collect::<Vec<_>>());
    let gave_up = AtomicBool::new(false);
    let read = rough.iter().map(|at| size_of_val(&keys[at.clone()])).sum();
    share_with(crew.light(read), ranges(keys, &rough), rough, crew, |slice, at| {
        if !gave_up.load(Relaxed) {
            match Part::trimmed(slice, at.start) {
                Some(p) => done.lock().expect("gargantua: lock").push(p),
                None => gave_up.store(true, Relaxed),
            }
        }
    });
    let mut parts = done.into_inner().expect("gargantua: lock");
    if gave_up.into_inner() {
        parts.iter().for_each(|p: &Part<T>| p.put_back(keys));
        return None;
    }
    parts.sort_unstable_by_key(|p| p.at.start);
    Some(parts)
}

impl<T: Key> Part<T> {
    /// The part `slice`, from position `start` on, its misplaced keys set
    /// aside; `None` when they are too many.
    fn trimmed(slice: &mut [T], start: usize) -> Option<Self> {
        // A first key larger than the next two would send them all aside.
        let skip = usize::from(matches!(&*slice, [a, b, c, ..] if a > b && a > c));
        let mut aside = Vec::new();
        let kept = set_aside::<T, false>(&mut slice[skip..], 0, &mut aside)?;
        aside.extend_from_slice(&slice[..skip]);
        let from = start + skip;
        Some(Self { at: start..start + slice.len(), kept: from..from + kept, aside })
    }

    /// Puts the keys set aside in the places left around the kept ones.
    fn put_back(&self, keys: &mut [T]) {
        let (before, after) = self.aside.split_at(self.kept.start - self.at.start);
        keys[self.at.start..self.kept.start].copy_from_slice(before);
        keys[self.kept.end..self.at.end].copy_from_slice(after);
    }
}

/// How many keys to drop from the end of `before` and from the start of
/// `after`, both sorted, for the rest to be in order: the fewer of those over
/// `after`'s first, of those under `before`'s last, and of as many of each
/// (the last key of the one and the first of the other both misplaced).
pub(crate) fn clash<T: Key>(before: &[T], after: &[T]) -> (usize, usize) {
    let (Some(&high), Some(&low)) = (before.last(), after.first()) else { return (0, 0) };
    let over = before.len() - before.partition_point(|&k| k <= low);
    let under = after.partition_point(|&k| k < high);
    let (mut each, mut enough) = (0, before.len().min(after.len()));
    while each < enough {
        let mid = (each + enough) / 2;
        if before[before.len() - 1 - mid] <= after[mid] {
            enough = mid
        } else {
            each = mid + 1
        }
    }
    let ways = [(over, 0), (0, under), (each, each)];
    ways.iter().copied().min_by_key(|(x, y)| x + y).unwrap_or_default()
}

/// Sets aside what is needed for the kept keys of each part to follow those of
/// the part before it (`clash`). `false` when that is over `most` keys at a
/// limit.
fn in_line<T: Key>(keys: &[T], parts: &mut [Part<T>], most: usize) -> bool {
    // The parts so far that kept keys, the last one at the end.
    let mut line: Vec<usize> = Vec::with_capacity(parts.len());
    for i in 0..parts.len() {
        while let Some(&last) = line.last() {
            let (before, after) = (parts[last].kept.clone(), parts[i].kept.clone());
            let (over, under) = clash(&keys[before.clone()], &keys[after.clone()]);
            if over + under > most {
                return false;
            }
            parts[last].aside.extend_from_slice(&keys[before.end - over..before.end]);
            parts[last].kept.end -= over;
            parts[i].aside.extend_from_slice(&keys[after.start..after.start + under]);
            parts[i].kept.start += under;
            if !parts[last].kept.is_empty() {
                break;
            }
            line.pop();
        }
        if !parts[i].kept.is_empty() {
            line.push(i);
        }
    }
    true
}

/// The final place of a part's kept keys, with the keys set aside that go
/// between them, and the kept keys that lie outside it: before, after.
struct Place<'s, T> {
    kept: Range<usize>,
    at: Range<usize>,
    comes: &'s [T],
    before: Vec<T>,
    after: Vec<T>,
}

/// Bytes of kept keys that a thread saves at once at most, on average (`waves`): as large as
/// the buffer that it sorts a group in, in low memory mode.
const SAVED: usize = 4 << 20;

/// Writes the whole sorted array from its `parts`, in line.
fn write_places<T: Key>(keys: &mut [T], parts: Vec<Part<T>>, crew: &Crew) {
    write_places_by(keys, parts, crew.threads() * SAVED / size_of::<T>().max(1), crew)
}

/// As `write_places`, `most` keys saved at once at most (or those of one place).
fn write_places_by<T: Key>(keys: &mut [T], parts: Vec<Part<T>>, most: usize, crew: &Crew) {
    let mut aside: Vec<T> = parts.iter().flat_map(|p| p.aside.iter().copied()).collect();
    aside.sort_unstable();
    super::crew::mark("aside sorted");
    let kept: Vec<_> = parts.into_iter().map(|p| p.kept).filter(|k| !k.is_empty()).collect();
    if aside.is_empty() {
        return;
    }
    // `set_aside` keeps a key at least, `in_line` leaves one side of each limit.
    assert!(!kept.is_empty(), "gargantua: no key kept");
    let mut places: Vec<Place<T>> = Vec::with_capacity(kept.len());
    let (mut start, mut taken) = (0, 0);
    for (i, k) in kept.iter().enumerate() {
        let comes = match kept.get(i + 1) {
            Some(next) => aside.partition_point(|&a| a < keys[next.start]).max(taken),
            None => aside.len(),
        };
        let at = start..start + k.len() + comes - taken;
        start = at.end;
        let place = Place {
            kept: k.clone(),
            at,
            comes: &aside[taken..comes],
            before: Vec::new(),
            after: Vec::new(),
        };
        places.push(place);
        taken = comes;
    }
    for wave in waves(&places, most) {
        write_wave(keys, &mut places[wave], crew);
    }
}

/// The places, in groups of neighbours to write one after the other, each group saving `most`
/// keys at most (or those of one place). Keys that all belong at one end of the array (a missing
/// value written as 0) move every part after them by more than a part: all at once, the places
/// would save the whole array.
///
/// Written in this order, a group covers no key that a later one keeps. Between two neighbours,
/// one at most covers keys of the other: the first one, when it ends after the start of the keys
/// that the second keeps (it then goes after it), or the second, when it starts before the end of
/// those that the first keeps. So: the neighbours tied by the first case from the last to the
/// first, these ties from the start of the array to its end.
fn waves<T: Key>(places: &[Place<'_, T>], most: usize) -> Vec<Range<usize>> {
    let after_next = |i: usize| i + 1 < places.len() && places[i].at.end > places[i + 1].kept.start;
    let mut waves = Vec::new();
    // Whole ties not in a wave yet, and what they save.
    let (mut open, mut saved) = (0..0, 0);
    let mut start = 0;
    while start < places.len() {
        let mut end = start + 1;
        while after_next(end - 1) {
            end += 1;
        }
        let tie: usize = places[start..end].iter().map(Place::outside).sum();
        if saved + tie > most && !open.is_empty() {
            waves.push(std::mem::replace(&mut open, start..start));
            saved = 0;
        }
        if tie <= most {
            (open, saved) = (open.start..end, saved + tie);
        } else {
            let mut last = end;
            while last > start {
                let (mut first, mut sum) = (last - 1, places[last - 1].outside());
                while first > start && sum + places[first - 1].outside() <= most {
                    first -= 1;
                    sum += places[first].outside();
                }
                waves.push(first..last);
                last = first;
            }
            open = end..end;
        }
        start = end;
    }
    if !open.is_empty() {
        waves.push(open);
    }
    waves
}

/// Writes these places, neighbours: what one of them covers of another's kept keys is saved
/// first.
fn write_wave<T: Key>(keys: &mut [T], wave: &mut [Place<'_, T>], crew: &Crew) {
    let (Some(first), Some(last)) = (wave.first(), wave.last()) else { return };
    let (start, end) = (first.at.start, last.at.end);
    let places: Vec<_> = wave.iter_mut().map(Mutex::new).collect();
    let threads = crew.light(size_of_val(&keys[start..end]));
    each_range_on(threads, places.len(), crew, |_, r| {
        places[r].iter().for_each(|p| p.lock().expect("gargantua: lock").save(keys));
    });
    let cuts: Vec<usize> = wave.iter().skip(1).map(|p| p.at.start - start).collect();
    // With their copies: each is freed by the thread that has written it.
    let written: Vec<Place<'_, T>> = wave.iter_mut().map(Place::take).collect();
    let write = |slice: &mut [T], place: &Place<'_, T>| place.write(slice);
    share_with(threads, split_at(&mut keys[start..end], &cuts), written, crew, write);
}

impl<T: Key> Place<'_, T> {
    /// The kept keys that lie inside the place.
    fn inside(&self) -> Range<usize> {
        let start = self.kept.start.clamp(self.at.start, self.at.end);
        start..self.kept.end.clamp(start, self.at.end)
    }

    /// The place and its copies, which leave this one.
    fn take(&mut self) -> Self {
        let Self { kept, at, comes, before, after } = self;
        let (before, after) = (std::mem::take(before), std::mem::take(after));
        Self { kept: kept.clone(), at: at.clone(), comes, before, after }
    }

    /// How many kept keys lie outside.
    fn outside(&self) -> usize {
        let start = self.kept.start.max(self.at.start);
        self.kept.len() - self.kept.end.min(self.at.end).saturating_sub(start)
    }

    /// Copies the kept keys that lie outside.
    fn save(&mut self, keys: &[T]) {
        let inside = self.inside();
        let start = inside.start.clamp(self.kept.start, self.kept.end);
        self.before = keys[self.kept.start..start].to_vec();
        self.after = keys[inside.end.clamp(self.kept.start, self.kept.end)..self.kept.end].to_vec();
    }

    /// Writes the place, `slice`: the kept keys at its front, in order, then
    /// the others inserted.
    fn write(&self, slice: &mut [T]) {
        let inside = self.inside();
        let (head, len) = (self.before.len(), inside.len());
        let from = inside.start - self.at.start;
        if from != head {
            slice.copy_within(from..from + len, head);
        }
        slice[..head].copy_from_slice(&self.before);
        slice[head + len..head + len + self.after.len()].copy_from_slice(&self.after);
        insert_from_end(slice, self.kept.len(), self.comes);
    }
}

#[cfg(test)] mod tests;
