//! Records (structs) sorted by a key on several threads, stably: each record's key, less the
//! smallest one, packed over its index in one integer; these integers sorted as keys; then the
//! records moved to their places. Equal keys keep their order (their indexes tell them apart).
//!
//! The key function is called twice per record, before any record moves: whatever it returns,
//! the indexes packed are those of all the records, each once, so every record is moved once;
//! a key that changes between the calls only changes the order. A panic of the key function
//! leaves the records as they were.

use std::mem::MaybeUninit;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::{self, Crew};
use super::digits::Key;
use super::share::each_range;
use super::{sort_mt_cfg, Config};

/// A key over an index in one integer.
pub(super) trait Packed: Key {
    #[cfg(test)]
    const BITS: u32;
    /// `key`, its high bits lost if it is too wide, over the `bits` bits of `index`.
    fn pack(key: u128, bits: u32, index: usize) -> Self;
    /// The index under the key.
    fn index(self, bits: u32) -> usize;
}

macro_rules! packed {
    ($($t:ty),*) => {$(
        impl Packed for $t {
            #[cfg(test)]
            const BITS: u32 = <$t>::BITS;
            #[inline(always)]
            fn pack(key: u128, bits: u32, index: usize) -> Self { (key << bits) as $t | index as $t }
            #[inline(always)]
            fn index(self, bits: u32) -> usize { (self & !(<$t>::MAX << bits)) as usize }
        }
    )*};
}
packed!(u64, u128);

/// Elements that several threads read or write, each element by one thread at a time.
pub(super) struct Each<T>(pub(super) *mut T);

// SAFETY: the users of `at` give each thread its own elements (`each_range`'s ranges are
// disjoint), and the elements may go to another thread (`T: Send`).
unsafe impl<T: Send> Sync for Each<T> {}

impl<T> Each<T> {
    /// The element `i`.
    #[inline(always)]
    pub(super) fn at(&self, i: usize) -> *mut T { self.0.wrapping_add(i) }
}

/// What one read of a range of the records says of their keys.
struct Seen {
    at: Range<usize>,
    /// The first and the last key, the smallest and the largest.
    ends: (u128, u128),
    span: (u128, u128),
    ordered: bool,
}

/// The keys of the range `at` (not empty) of `arr`.
fn seen<T, E: Fn(&T) -> u128>(arr: &[T], at: Range<usize>, enc: &E) -> Seen {
    let first = enc(&arr[at.start]);
    let (mut last, mut span, mut ordered) = (first, (first, first), true);
    for record in &arr[at.start + 1..at.end] {
        let key = enc(record);
        ordered &= last <= key;
        span = (span.0.min(key), span.1.max(key));
        last = key;
    }
    Seen { at, ends: (first, last), span, ordered }
}

/// The smallest and the largest key of `arr` (2 records or more); `None` if the keys are in
/// order.
fn disorder<T: Sync, E: Fn(&T) -> u128 + Sync>(
    arr: &[T],
    enc: &E,
    crew: &Crew,
) -> Option<(u128, u128)> {
    let all = Mutex::new(Vec::new());
    each_range(arr.len(), crew, |at| {
        let part = seen(arr, at, enc);
        all.lock().expect("gargantua: lock").push(part);
    });
    let mut all = all.into_inner().expect("gargantua: lock");
    all.sort_unstable_by_key(|part| part.at.start);
    let across = all.windows(2).all(|pair| pair[0].ends.1 <= pair[1].ends.0);
    let span = all.iter().fold((u128::MAX, 0), |(lo, hi), p| (lo.min(p.span.0), hi.max(p.span.1)));
    (!across || all.iter().any(|part| !part.ordered)).then_some(span)
}

/// Each record's key less `lo`, over its index on `bits` bits.
fn pack<P: Packed, T: Sync, E: Fn(&T) -> u128 + Sync>(
    arr: &[T],
    enc: &E,
    lo: u128,
    bits: u32,
    crew: &Crew,
) -> Vec<P> {
    let mut packed = vec![P::default(); arr.len()];
    let to = Each(packed.as_mut_ptr());
    each_range(arr.len(), crew, |at| {
        for i in at {
            // SAFETY: `i` is below the length of `packed`, in this thread's range.
            unsafe { to.at(i).write(P::pack(enc(&arr[i]).wrapping_sub(lo), bits, i)) };
        }
    });
    packed
}

/// The record whose index is under `packed[j]` moved to place `j`, for every `j`: `packed`
/// holds every index of `arr` once.
fn place<P: Packed, T: Send>(arr: &mut [T], packed: &[P], bits: u32, crew: &Crew) {
    let n = arr.len();
    assert!(packed.len() == n, "gargantua: records");
    let moved = AtomicBool::new(false);
    each_range(n, crew, |mut at| {
        if at.any(|j| packed[j].index(bits) != j) {
            moved.store(true, Relaxed);
        }
    });
    if !moved.load(Relaxed) {
        return;
    }
    let mut room: Vec<MaybeUninit<T>> = Vec::with_capacity(n);
    let (records, out) = (Each(arr.as_mut_ptr()), Each(room.as_mut_ptr().cast::<T>()));
    // SAFETY: every record is read once (the indexes are a permutation, checked below `n`)
    // into the room of `n` records, then the room is copied back over `arr`: each record moved
    // there and back, none dropped or left twice; nothing here can panic in between but the
    // index check, which runs before its record is read (then the process aborts: records
    // would be left twice).
    unsafe {
        each_range(n, crew, |at| {
            for j in at {
                let i = packed[j].index(bits);
                if i >= n {
                    std::process::abort();
                }
                out.at(j).write(records.at(i).read());
            }
        });
        each_range(n, crew, |at| {
            std::ptr::copy_nonoverlapping(out.at(at.start), records.at(at.start), at.len());
        });
    }
}

/// As `place`, with no room for the records: the cycles of the permutation followed one
/// after the other on the calling thread, one record held at a time. `packed` is used up:
/// each index becomes its own place once its record is there.
#[cfg(any(test, feature = "ab"))]
pub(super) fn place_along<P: Packed, T>(arr: &mut [T], packed: &mut [P], bits: u32) {
    let n = arr.len();
    assert!(packed.len() == n, "gargantua: records");
    let records = arr.as_mut_ptr();
    let mut moves = 0;
    for start in 0..n {
        let mut from = packed[start].index(bits);
        if from == start {
            continue;
        }
        // SAFETY: `start`, and every `from` checked below `n`, are places of `arr`. The
        // record of `start` is held; each place of its cycle then takes the record its
        // index names, read once (the place it leaves is the next one written), and the
        // last one takes the held record: every record moved once, none dropped or left
        // twice. Nothing here can panic; indexes that are not a permutation (a place
        // out of the records, more moves than records) abort the process: records would
        // be left twice.
        unsafe {
            let held = records.add(start).read();
            let mut to = start;
            while from != start {
                moves += 1;
                if from >= n || moves > n {
                    std::process::abort();
                }
                records.add(to).write(records.add(from).read());
                packed[to] = P::pack(0, bits, to);
                to = from;
                from = packed[to].index(bits);
            }
            records.add(to).write(held);
            packed[to] = P::pack(0, bits, to);
        }
    }
}

/// How the records are moved once their keys are sorted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Move {
    /// Through a room as large as the records, on the threads.
    Room,
    /// With no room, along the cycles of the permutation, on the calling thread (a trial:
    /// dev builds only).
    #[cfg(any(test, feature = "ab"))]
    Along,
    /// With no room but each record's place (8 bytes per record), by the digits of the
    /// places, on the threads (`permute`).
    Dealt,
}

/// Packs, sorts and places with integers of type `P`, the records moved as `how` says.
fn sort_packed<P: Packed, T: Send + Sync, E: Fn(&T) -> u128 + Sync>(
    arr: &mut [T],
    enc: &E,
    lo: u128,
    bits: u32,
    t: usize,
    cfg: Config,
    how: Move,
) {
    let mut packed: Vec<P> = crew::team(t, cfg.pool, |crew| pack(arr, enc, lo, bits, crew));
    sort_mt_cfg(&mut packed, t, cfg, true);
    match how {
        Move::Room => crew::team(t, cfg.pool, |crew| place(arr, &packed, bits, crew)),
        #[cfg(any(test, feature = "ab"))]
        Move::Along => place_along(arr, &mut packed, bits),
        Move::Dealt => crew::team(t, cfg.pool, |crew| {
            let mut dest = super::permute::destinations(&packed, bits, crew);
            drop(packed);
            super::permute::place_dealt(arr, &mut dest, crew)
        }),
    }
}

/// Sorts `arr` by the keys `enc` gives (integers in the keys' order), stably, on `t` threads
/// (0: one per physical core), variant `cfg`. False, nothing moved, when a key's distance to
/// the smallest one and an index do not fit in 128 bits together. Besides the packed keys
/// (8 or 16 bytes per record), what `how` takes.
pub(crate) fn sort_by_key_cfg<T: Send + Sync, E: Fn(&T) -> u128 + Sync>(
    arr: &mut [T],
    enc: &E,
    t: usize,
    cfg: Config,
    how: Move,
) -> bool {
    let n = arr.len();
    if n < 2 || size_of::<T>() == 0 {
        return true;
    }
    let t = if t == 0 { crew::default_threads(cfg.pool) } else { t };
    let found = crew::team(t, cfg.pool, |crew| disorder(arr, enc, crew));
    let Some((lo, hi)) = found else { return true };
    let bits = usize::BITS - (n - 1).leading_zeros();
    match u128::BITS - (hi - lo).leading_zeros() + bits {
        0..=64 => sort_packed::<u64, T, E>(arr, enc, lo, bits, t, cfg, how),
        65..=128 => sort_packed::<u128, T, E>(arr, enc, lo, bits, t, cfg, how),
        _ => return false,
    }
    true
}
