//! A split pass (every digit but the last): each bucket grows a chain of
//! full slots, the last one partial.

use super::digits::{Key, BUCKETS};
use super::scatter::{read_chains, Scatter, Target};
use super::slots::Slots;

/// Each bucket's chain of slots (reused from pass to pass).
pub(super) struct Chains {
    pub(super) lists: Vec<Vec<u32>>,
}

impl Chains {
    /// Empty chains, one per bucket.
    pub(super) fn new() -> Self { Self { lists: vec![Vec::new(); BUCKETS] } }

    /// Empties the chains (one per bucket), keeping their capacity.
    pub(super) fn reset(&mut self) {
        self.lists.resize_with(BUCKETS, Vec::new);
        self.lists.iter_mut().for_each(Vec::clear);
    }
}

impl<T: Copy> Target<T> for Chains {
    /// `start` is a position within bucket `d`: a run starting a slot pops
    /// one for the chain.
    #[inline]
    fn write(&mut self, slots: &mut Slots<'_, T>, d: usize, start: usize, keys: &[T]) {
        let at = start & (slots.slot_keys() - 1);
        let chain = &mut self.lists[d];
        if at == 0 {
            chain.push(slots.pop());
        }
        let s = *chain.last().expect("gargantua: a run past a slot start");
        slots.write(s, at, keys);
    }
}

/// One split pass on the digit at `shift`: reads `input`'s chains (`counts`
/// keys each), leaves the buckets in `out`.
pub(super) fn split_pass<T: Key>(
    input: &[Vec<u32>],
    counts: &[usize],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    out: &mut Chains,
) {
    out.reset();
    sc.start(&[0; BUCKETS]);
    read_chains(input, counts, shift, sc, slots, out);
    sc.drain(slots, out);
}
