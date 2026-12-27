//! Trial (`Config::by_word`): a rollercoaster on one thread for keys of several words
//! (arrays of words, 128-bit integers), which the crate's single-thread sorts take
//! slowly or not at all. The keys are split in place on the byte under the highest
//! bit in which they differ (`light::swap_by`); a bucket still over the cache is split
//! again on the bits under it; a bucket in cache is sorted on the bits left by the
//! passes of the gathered buckets (`gather::sort_pieces`), through a copy. The words
//! after the first that varies are read only by the keys that share it.

use super::digits::{Key, BUCKETS};
use super::dlsd;
use super::gather::{sort_pieces, Below};
use super::known::{Scratch, STAGE_BYTES};
use super::light::{count_by, swap_by};
use crate::engines::small::MERGE_MAX;

/// The keys from which the split pays: its buckets then hold more keys than the small
/// sorts take (`MERGE_MAX`); under it they would each go to the sort of small arrays,
/// which sorts the whole faster (pairs of words, Core Ultra 185H, one thread: the
/// standard sort ahead up to 15 000 keys, the split from 20 000).
pub(super) const ROLL_MIN: usize = BUCKETS * MERGE_MAX;

/// The bytes of the largest bucket sorted in cache with a copy of it: both in the L2.
fn leaf_bytes() -> usize { crate::cache::l2_bytes() / 2 }

/// The bit from which `keys`, equal from bit `below` up, are all equal: that above the
/// highest one in which the smallest and the largest differ; 0 when they are all the
/// same. Read 64 bits at a time from the top: the lower words only when the upper ones
/// are equal.
pub(super) fn shared_from<T: Key>(keys: &[T], mut below: u32) -> u32 {
    while below > 0 {
        let base = below.saturating_sub(u64::BITS);
        let bounds = |(lo, hi): (u64, u64), k: &T| {
            let bits = k.high(base);
            (lo.min(bits), hi.max(bits))
        };
        let (lo, hi) = keys.iter().fold((u64::MAX, 0), bounds);
        if lo < hi {
            return base + u64::BITS - (lo ^ hi).leading_zeros();
        }
        below = base;
    }
    0
}

/// Sorts `keys` on the calling thread; `small` sorts those under `ROLL_MIN` and the
/// buckets that the passes in cache leave to it.
pub(super) fn sort<T: Key>(keys: &mut [T], small: Small<T>) { sort_from(keys, small, ROLL_MIN); }

/// `sort`, the split taken from `min` keys on (the tests: on small arrays).
pub(super) fn sort_from<T: Key>(keys: &mut [T], small: Small<T>, min: usize) {
    whole(keys, Roll { small, under: None, min });
}

/// `sort`, the arrays and buckets under `ROLL_MIN` by `under` (which itself leaves the
/// smallest to `small`).
pub(super) fn sort_with<T: Key>(keys: &mut [T], small: Small<T>, under: Under<T>) {
    whole(keys, Roll { small, under: Some(under), min: ROLL_MIN });
}

/// The bytes of the L1 data cache; the smallest of the CPUs aimed at when the system
/// does not tell.
fn l1_bytes() -> usize { crate::cache::l1_bytes().unwrap_or(STAGE_BYTES) }

/// Sorts `keys` on the calling thread by the diverting LSD (`dlsd`): whole up to
/// `ROLL_MIN` keys (in the L2 with their buffer); a larger array is first split in place
/// on the bits under the highest in which its keys differ, into as many buckets as give
/// pieces that fit half the L1 on even keys, their passes' buffer the other half
/// (`BUCKETS` at most: the pieces of a larger array are over the L1, in the L2; a bucket
/// over `ROLL_MIN` keys is split again). One buffer, of the largest piece, serves them
/// all: no buffer of the array's size, whose fresh pages cost a third of the passes or
/// more from some 10 000 keys of 16 bytes (Snapdragon X).
pub(super) fn sort_fine<T: Key>(keys: &mut [T], small: Small<T>) {
    fine(keys, 8 * T::BYTES as u32, small, &mut dlsd::Scratch::new(), false);
}

/// `sort_fine` on `keys`, equal from bit `below` up; `stuck`: they are a bucket that kept
/// most of the keys of its split. A bucket that again keeps most of such keys goes to
/// `small`: a value that many keys share (or values in a narrow range) would otherwise
/// be split bits after bits, a pass over nearly all the keys each time (Zipf keys, a
/// million pairs: 54 ns per key against 9 by the standard sort).
fn fine<T: Key>(
    keys: &mut [T],
    below: u32,
    small: Small<T>,
    scratch: &mut dlsd::Scratch<T>,
    stuck: bool,
) {
    // A piece and its buffer in the L1; the passes whole while both are in the L2.
    let fit = (l1_bytes() / 2 / size_of::<T>()).max(MERGE_MAX + 1);
    let whole = ROLL_MIN.min(leaf_bytes() / 2 / size_of::<T>()).max(fit);
    if keys.len() <= whole {
        return dlsd::sort_in(keys, below, small, scratch);
    }
    let top = shared_from(keys, below);
    if top == 0 {
        return;
    }
    let n = keys.len();
    let pieces = n.div_ceil(fit).next_power_of_two();
    let bits = pieces.trailing_zeros().min(BUCKETS.trailing_zeros()).min(top);
    let shift = top - bits;
    let place = |k: &T| k.digit(shift) & ((1 << bits) - 1);
    let hist = count_by(keys, place);
    swap_by(keys, place, &hist);
    let mut start = 0;
    for count in hist {
        let bucket = &mut keys[start..start + count];
        start += count;
        // At shift 0 the digit was the keys' last bits: a bucket's keys are equal.
        if shift > 0 && bucket.len() > 1 {
            match (2 * bucket.len() > n, stuck) {
                (true, true) => small(bucket),
                (most, _) => fine(bucket, shift, small, scratch, most),
            }
        }
    }
}

/// A sort of small arrays, and one that is given it for the smallest.
type Small<T> = fn(&mut [T]);
type Under<T> = fn(&mut [T], Small<T>);

/// How `roll` sorts what it does not split: under `min` keys by `under` (given `small`)
/// or by `small` itself; the buckets of the small sorts' size by `small`.
struct Roll<T> {
    small: Small<T>,
    under: Option<Under<T>>,
    min: usize,
}

impl<T> Clone for Roll<T> {
    fn clone(&self) -> Self { *self }
}

impl<T> Copy for Roll<T> {}

/// `how` on a whole array: one under the split's limit goes to its sort at once, before
/// the passes' counters (tens of KiB to zero) are made for nothing.
fn whole<T: Key>(keys: &mut [T], how: Roll<T>) {
    match (keys.len() <= how.min, how.under) {
        (true, Some(under)) => under(keys, how.small),
        (true, None) => (how.small)(keys),
        _ => roll(keys, 8 * T::BYTES as u32, how, &mut Vec::new(), &mut Scratch::new(), false),
    }
}

/// `sort_from` on `keys`, equal from bit `below` up; `stuck` as in `fine`.
fn roll<T: Key>(
    keys: &mut [T],
    below: u32,
    how: Roll<T>,
    copy: &mut Vec<T>,
    scratch: &mut Scratch<T>,
    stuck: bool,
) {
    let Roll { small, under, min } = how;
    let n = keys.len();
    if keys.len() <= min {
        return match under {
            Some(under) => under(keys, small),
            None => small(keys),
        };
    }
    let top = shared_from(keys, below);
    if top == 0 {
        return;
    }
    let shift = top.saturating_sub(BUCKETS.trailing_zeros());
    let place = |k: &T| k.digit(shift);
    let hist = count_by(keys, place);
    swap_by(keys, place, &hist);
    let mut start = 0;
    for count in hist {
        let bucket = &mut keys[start..start + count];
        start += count;
        if shift == 0 || bucket.len() <= 1 {
            // Equal keys: the digit was their last bits.
        } else if bucket.len() <= MERGE_MAX {
            small(bucket);
        } else if size_of_val(bucket) > leaf_bytes() {
            // Over the cache: split again, unless it keeps most keys of a bucket that
            // already did (see `fine`): a value that many keys share.
            match (2 * bucket.len() > n, stuck) {
                (true, true) => small(bucket),
                (most, _) => roll(bucket, shift, how, copy, scratch, most),
            }
        } else {
            copy.clear();
            copy.extend_from_slice(bucket);
            let below = Below { bit: shift, split: false, huge: false, known: true };
            let read = |_, f: &mut dyn FnMut(&[T])| f(copy);
            sort_pieces(read, bucket, below, scratch, &small);
        }
    }
}
