//! A split pass (every digit but the last): each bucket grows a chain of
//! full slots, the last one partial.

#[cfg(any(test, feature = "ab"))] use super::digits::BUCKETS;
use super::digits::{boxed, Key};
use super::scatter::{read_chains, Piece, Scatter, Target};
use super::slots::Slots;

/// Each bucket's chain of slots (reused from pass to pass).
pub(super) struct Chains {
    pub(super) lists: Vec<Vec<u32>>,
}

impl Chains {
    /// Empty chains, one per bucket.
    #[cfg(any(test, feature = "ab"))]
    pub(super) fn new() -> Self { Self { lists: vec![Vec::new(); BUCKETS] } }

    /// Empties the chains, one for each of `buckets`, keeping their capacity.
    pub(super) fn reset(&mut self, buckets: usize) {
        self.lists.resize_with(buckets, Vec::new);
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

    /// As `write`, the destination only (a slot pushed at a slot start).
    #[inline]
    fn dest(&mut self, slots: &mut Slots<'_, T>, d: usize, start: usize) -> Option<*mut T> {
        let at = start & (slots.slot_keys() - 1);
        let chain = &mut self.lists[d];
        if at == 0 {
            chain.push(slots.pop());
        }
        let s = *chain.last().expect("gargantua: a run past a slot start");
        Some(slots.key_ptr(s, at))
    }
}

/// One split pass on the digit at `shift`: reads the lists of pieces of
/// `input` in order, leaves the buckets in `out`.
pub(super) fn split_pass<'c, T: Key, const B: usize>(
    input: impl IntoIterator<Item = Vec<Piece<'c>>>,
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    out: &mut Chains,
) {
    out.reset(B);
    sc.start(&boxed(0));
    for pieces in input {
        read_chains(&pieces, shift, sc, slots, out);
    }
    sc.drain(slots, out);
}
