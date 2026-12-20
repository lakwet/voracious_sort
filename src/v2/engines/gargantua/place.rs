//! The last pass: each key goes to its final position (the buckets'
//! offsets); output slice j (positions j K to j K + K) lives in the slot
//! popped on its first write.

use super::digits::{offsets, Hist, Key};
use super::scatter::{read_chains, Scatter, Target};
use super::slots::{Slots, NONE};

/// The slot holding each output slice (`NONE` until touched).
pub(super) struct Places {
    pub(super) out: Vec<u32>,
}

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
}

/// The last pass on the digit at `shift` (`hist` its histogram): reads
/// `input`'s chains (`counts` keys each); returns the slot of each output
/// slice.
pub(super) fn place_pass<T: Key>(
    input: &[Vec<u32>],
    counts: &[usize],
    shift: u32,
    hist: &Hist,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
) -> Vec<u32> {
    let mut places = Places { out: vec![NONE; slots.out_slots()] };
    sc.start(&offsets(hist));
    read_chains(input, counts, shift, sc, slots, &mut places);
    sc.drain(slots, &mut places);
    places.out
}
