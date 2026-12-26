//! The last pass: each key goes to its final position (the buckets'
//! offsets, from `Space::first`); output slice j (positions j K to j K + K) lives in the slot
//! popped on its first write.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

#[cfg(any(test, feature = "ab"))]
use super::digits::{offsets, Hist, Key};
use super::scatter::Target;
#[cfg(any(test, feature = "ab"))]
use super::scatter::{read_chains, Piece, Scatter};
use super::slots::{Slots, NONE};

/// The slot holding each output slice (`NONE` until touched).
#[cfg(any(test, feature = "ab"))]
pub(super) struct Places {
    pub(super) out: Vec<u32>,
}

#[cfg(any(test, feature = "ab"))]
impl<T: Copy> Target<T> for Places {
    /// `start` is a position of the sorted output.
    #[inline]
    fn write(&mut self, slots: &mut Slots<'_, T>, _d: usize, start: usize, keys: &[T]) {
        let j = start >> slots.k_log();
        if self.out[j] == NONE {
            self.out[j] = slots.pop();
        }
        slots.write(self.out[j], start & (slots.slot_keys() - 1), keys);
    }

    /// As `write`, the destination only.
    #[inline]
    fn dest(&mut self, slots: &mut Slots<'_, T>, _d: usize, start: usize) -> Option<*mut T> {
        let j = start >> slots.k_log();
        if self.out[j] == NONE {
            self.out[j] = slots.pop();
        }
        Some(slots.key_ptr(self.out[j], start & (slots.slot_keys() - 1)))
    }
}

/// The output slices' slots of a multithread sort, shared by the threads:
/// a slice holding positions of two threads' ranges or more is given its
/// slot before the pass (`mt::shared_slices`); any other slice is touched by
/// one thread only, which pops its slot on first write. So an entry is
/// written by one thread at most during the pass (no ordering needed beyond
/// the barriers around it).
pub(super) struct SharedPlaces<'o> {
    pub(super) out: &'o [AtomicU32],
}

impl<T: Copy> Target<T> for SharedPlaces<'_> {
    /// `start` is a position of the sorted output, within this thread's
    /// range of bucket `_d`.
    #[inline]
    fn write(&mut self, slots: &mut Slots<'_, T>, _d: usize, start: usize, keys: &[T]) {
        let j = start >> slots.k_log();
        let mut s = self.out[j].load(Relaxed);
        if s == NONE {
            s = slots.pop();
            self.out[j].store(s, Relaxed);
        }
        slots.write(s, start & (slots.slot_keys() - 1), keys);
    }

    /// As `write`, the destination only.
    #[inline]
    fn dest(&mut self, slots: &mut Slots<'_, T>, _d: usize, start: usize) -> Option<*mut T> {
        let j = start >> slots.k_log();
        let mut s = self.out[j].load(Relaxed);
        if s == NONE {
            s = slots.pop();
            self.out[j].store(s, Relaxed);
        }
        Some(slots.key_ptr(s, start & (slots.slot_keys() - 1)))
    }
}

/// The last pass on the digit at `shift` (`hist` its histogram): reads the
/// pieces `input` in order; returns the slot of each output slice.
#[cfg(any(test, feature = "ab"))]
pub(super) fn place_pass<T: Key>(
    input: &[Piece<'_>],
    shift: u32,
    hist: &Hist,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
) -> Vec<u32> {
    let mut places = Places { out: vec![NONE; slots.out_slots()] };
    sc.start(&offsets(hist).map(|p| slots.first() + p));
    read_chains(input, shift, sc, slots, &mut places);
    sc.drain(slots, &mut places);
    places.out
}
