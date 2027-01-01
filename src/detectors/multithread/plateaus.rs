//! Arrays made of long plateaus, the same key many times in a row (a column of
//! few values in a table sorted by another one): the plateaus are listed,
//! their list sorted, and the array written again from it. One read and one
//! write of the array, whatever the order of the plateaus.
//!
//! A few probes tell whether to look for them; the search stops once the
//! plateaus prove too short (`LEAST`), nothing written yet.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::share::{each_part, share_with, split_at, PARTS_PER_THREAD};
use crate::detectors::records::spread;

/// Keys per plateau at least, on average: the list then holds a fourth of a
/// byte per key at most, and its sort, one thread's, stays under the
/// passes it replaces.
const LEAST: usize = 64;

/// Plateaus a part may hold beyond its share: their lengths vary (one key in
/// 200 alone, the others equal: 100 on average, but 1 for half of them), and
/// a part of short ones is still given up after a few hundred keys.
const TRIED: usize = 32;

/// Places read before the search, `BLOCK` keys each. Half of them inside a
/// plateau: three in four are when plateaus hold `LEAST` keys, none on random
/// keys.
const PROBES: usize = 16;

/// Keys compared at once.
const BLOCK: usize = 16;

/// A plateau: its key, how many times.
type Plateau<T> = (T, usize);

/// Sorts `keys` if they are made of long plateaus, and says so; else leaves
/// them as they were.
pub(crate) fn settled<T: Key>(keys: &mut [T], crew: &Crew) -> bool {
    if !probed(keys) {
        return false;
    }
    let Some(mut plateaus) = find(keys, crew) else { return false };
    if !plateaus.is_sorted_by_key(|&(key, _)| key) {
        plateaus.sort_unstable_by_key(|&(key, _)| key);
        write(keys, &plateaus, crew);
    }
    true
}

/// Whether half of the probes fall inside a plateau.
pub(crate) fn probed<T: Key>(keys: &[T]) -> bool {
    let Some(last) = keys.len().checked_sub(LEAST * TRIED) else { return false };
    let flat = |i: &usize| {
        let at = spread(*i, PROBES, last);
        all_are(&keys[at..at + BLOCK], keys[at])
    };
    (0..PROBES).filter(flat).count() >= PROBES / 2
}

/// Whether every one of `keys` is `key`, without a branch per key.
#[inline(always)]
fn all_are<T: Key>(keys: &[T], key: T) -> bool { keys.iter().fold(true, |ok, &k| ok & (k == key)) }

/// The plateaus of `keys`, in order (one that spans two parts of the search
/// makes two); `None` when they are too short.
pub(crate) fn find<T: Key>(keys: &[T], crew: &Crew) -> Option<Vec<Plateau<T>>> {
    let short = AtomicBool::new(false);
    let found = Mutex::new(Vec::new());
    each_part(keys, crew, |r| {
        if short.load(Relaxed) {
            return;
        }
        match plateaus_of(&keys[r.clone()]) {
            Some(part) => found.lock().expect("gargantua: lock").push((r.start, part)),
            None => short.store(true, Relaxed),
        }
    });
    if short.into_inner() {
        return None;
    }
    let mut found = found.into_inner().expect("gargantua: lock");
    found.sort_unstable_by_key(|(at, _)| *at);
    Some(found.into_iter().flat_map(|(_, part)| part).collect())
}

/// The plateaus of a part; `None` as soon as they are `TRIED` more than one per
/// `LEAST` keys read.
fn plateaus_of<T: Key>(keys: &[T]) -> Option<Vec<Plateau<T>>> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at < keys.len() {
        let len = plateau(&keys[at..]);
        out.push((keys[at], len));
        at += len;
        if out.len() > at / LEAST + TRIED {
            return None;
        }
    }
    Some(out)
}

/// The keys equal to the first one that follow it, itself among them.
fn plateau<T: Key>(keys: &[T]) -> usize {
    let key = keys[0];
    let blocks = keys.as_chunks::<BLOCK>().0;
    let blocks = blocks.iter().take_while(|b| all_are(&b[..], key)).count() * BLOCK;
    blocks + keys[blocks..].iter().take_while(|&&k| k == key).count()
}

/// Writes `plateaus`, which hold as many keys, one after the other in `keys`.
fn write<T: Key>(keys: &mut [T], plateaus: &[Plateau<T>], crew: &Crew) {
    let mut end = 0;
    let ends: Vec<usize> = plateaus
        .iter()
        .map(|&(_, len)| {
            end += len;
            end
        })
        .collect();
    assert_eq!(end, keys.len(), "gargantua: plateaus");
    let part = keys.len().div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let cuts: Vec<usize> = (part..keys.len()).step_by(part).collect();
    let starts = std::iter::once(0).chain(cuts.iter().copied()).collect();
    let threads = crew.light(size_of_val(keys));
    share_with(threads, split_at(keys, &cuts), starts, crew, |keys, &start| {
        let mut at = 0;
        let mut next = ends.partition_point(|&end| end <= start);
        while at < keys.len() {
            let to = keys.len().min(ends[next] - start);
            keys[at..to].fill(plateaus[next].0);
            (at, next) = (to, next + 1);
        }
    });
}
