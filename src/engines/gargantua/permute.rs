//! Records moved to their places with no room as large as they are, by the digits of their
//! destinations: these are the places 0 to n, each once, so the parts of a digit are equal
//! and their bounds known without a count. One pass of swaps deals the records into 256
//! parts; a part that fits in the cache with its destinations is then settled there, each
//! swap bringing a record home, the parts shared between the threads.

use std::sync::Mutex;

use super::crew::Crew;
use super::digits::BUCKETS;
use super::records::{Each, Packed};
use super::share::{each_range, share_with, split_at};

/// The place of every record: `packed[j]` holds over `bits` bits the index of the record
/// that goes to place `j`, every index once.
pub(super) fn destinations<P: Packed>(packed: &[P], bits: u32, crew: &Crew) -> Vec<usize> {
    let n = packed.len();
    let mut dest = vec![0; n];
    let to = Each(dest.as_mut_ptr());
    each_range(n, crew, |at| {
        for j in at {
            let i = packed[j].index(bits);
            if i >= n {
                std::process::abort();
            }
            // SAFETY: `i` is below the length of `dest`; the indexes are a permutation, so no
            // other thread writes this place.
            unsafe { to.at(i).write(j) };
        }
    });
    dest
}

/// The records of a part settled in cache: that part and its destinations fit in the L2,
/// 256 records at least (a part of the last digit).
fn settled_len<T>() -> usize {
    (crate::cache::l2_bytes() / (size_of::<T>() + size_of::<usize>())).max(BUCKETS)
}

/// Brings every record of `arr` to its place: record `i` goes to `dest[i] - base`, the
/// places of `arr` each once.
pub(super) fn settle<T>(arr: &mut [T], dest: &mut [usize], base: usize) {
    for i in 0..arr.len() {
        while dest[i] - base != i {
            let to = dest[i] - base;
            // Two records for one place: not the destinations of a permutation.
            assert!(dest[to] != dest[i], "gargantua: records");
            arr.swap(i, to);
            dest.swap(i, to);
        }
    }
}

/// The digit of the parts of `n` records: its shift.
fn shift_of(n: usize) -> u32 { (usize::BITS - (n - 1).leading_zeros()).saturating_sub(8) }

/// Deals the records of `arr` into the parts of `1 << shift` places their destinations
/// (`dest`, from `base` on) fall in, by swaps, each part filled from its start.
pub(super) fn deal<T>(arr: &mut [T], dest: &mut [usize], base: usize, shift: u32) {
    let n = arr.len();
    let mut heads: [usize; BUCKETS] = std::array::from_fn(|b| (b << shift).min(n));
    for b in 0..BUCKETS {
        let end = ((b + 1) << shift).min(n);
        while heads[b] < end {
            let i = heads[b];
            let to = (dest[i] - base) >> shift;
            heads[to] += 1;
            if to != b {
                arr.swap(i, heads[to] - 1);
                dest.swap(i, heads[to] - 1);
            }
        }
    }
}

/// Moves every record of `arr` to its place, `dest[i]` for record `i` (the places of `arr`,
/// each once; used up), on the threads of `crew`.
pub(super) fn place_dealt<T: Send>(arr: &mut [T], dest: &mut [usize], crew: &Crew) {
    assert!(dest.len() == arr.len(), "gargantua: records");
    let Some(shift) = dealt(arr, dest, 0) else { return };
    let (cuts, bases) = parts(arr.len(), shift);
    let dests = split_at(dest, &cuts).into_iter().zip(bases).map(|(d, b)| (Mutex::new(d), b));
    share_with(
        crew.threads(),
        split_at(arr, &cuts),
        dests.collect(),
        crew,
        |records, (dest, b)| place_part(records, &mut dest.lock().expect("gargantua: lock"), *b),
    );
}

/// The ends of the parts of `1 << shift` places of `n` records (but the last), and the
/// first place of each part.
fn parts(n: usize, shift: u32) -> (Vec<usize>, Vec<usize>) {
    let at = |b: usize| (b << shift).min(n);
    ((1..BUCKETS).map(at).collect(), (0..BUCKETS).map(at).collect())
}

/// Settles `arr` if it is small enough; else deals it and says the shift of its parts.
fn dealt<T>(arr: &mut [T], dest: &mut [usize], base: usize) -> Option<u32> {
    if arr.len() <= settled_len::<T>() {
        settle(arr, dest, base);
        return None;
    }
    let shift = shift_of(arr.len());
    deal(arr, dest, base, shift);
    Some(shift)
}

/// `place_dealt` for a part whose places start at `base`, on the calling thread.
fn place_part<T>(arr: &mut [T], dest: &mut [usize], base: usize) {
    let Some(shift) = dealt(arr, dest, base) else { return };
    let (cuts, bases) = parts(arr.len(), shift);
    let dests = split_at(dest, &cuts).into_iter().zip(bases);
    for (records, (dest, b)) in split_at(arr, &cuts).into_iter().zip(dests) {
        place_part(records, dest, base + b);
    }
}
