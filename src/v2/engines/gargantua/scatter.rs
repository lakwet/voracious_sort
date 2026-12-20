//! The scatter shared by every pass: keys go to their bucket's
//! write-combining buffer, a full buffer goes to the pass's target (the
//! buckets' chains, or the output slots of the last pass).
//!
//! A bucket's buffer holds the keys of one run of W positions aligned on W
//! (positions within the bucket for a split pass, in the sorted output for
//! the last pass): a flush writes positions [start, end) with start the
//! run's start or the bucket's first position, so with W dividing K a flush
//! never crosses a slot.

use super::digits::{Hist, Key, BUCKETS};
use super::slots::Slots;

/// Where a pass writes its flushes.
pub(super) trait Target<T> {
    /// Writes `keys`, the positions from `start` of bucket `d`.
    fn write(&mut self, slots: &mut Slots<'_, T>, d: usize, start: usize, keys: &[T]);
}

/// The write-combining buffers and the buckets' write positions.
pub(super) struct Scatter<T> {
    /// W keys per bucket.
    buf: Vec<T>,
    /// Each bucket's next position.
    pub(super) pos: Hist,
    /// Each bucket's first position.
    off: Hist,
    /// log2 of W.
    w_log: u32,
}

impl<T: Key> Scatter<T> {
    /// Buffers of 2^`w_log` keys per bucket.
    pub(super) fn new(w_log: u32) -> Self {
        let buf = vec![T::default(); BUCKETS << w_log];
        Self { buf, pos: [0; BUCKETS], off: [0; BUCKETS], w_log }
    }

    /// Starts a pass whose buckets begin at `off`.
    pub(super) fn start(&mut self, off: &Hist) {
        self.off = *off;
        self.pos = *off;
    }

    /// Flushes the buffers holding keys at the end of a pass.
    pub(super) fn drain<G: Target<T>>(&self, slots: &mut Slots<'_, T>, tg: &mut G) {
        let mask = (1 << self.w_log) - 1;
        for d in 0..BUCKETS {
            let end = self.pos[d];
            if end > self.off[d] && end & mask != 0 {
                emit(&self.buf, self.off[d], d, end, self.w_log, slots, tg);
            }
        }
    }
}

/// Writes bucket `d`'s buffered run ending at position `end` (exclusive).
#[inline(never)]
pub(super) fn emit<T: Copy, G: Target<T>>(
    buf: &[T],
    off: usize,
    d: usize,
    end: usize,
    w_log: u32,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let run = (end - 1) & !((1 << w_log) - 1);
    let start = run.max(off);
    let base = d << w_log;
    tg.write(slots, d, start, &buf[base + start - run..base + end - run]);
}

/// The per-key loop: each key of `input` to its bucket's buffer at digit
/// `shift`, a buffer flushed when it reaches a W boundary.
#[inline(never)]
pub(super) fn scatter<T: Key, G: Target<T>>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { buf, pos, off, w_log } = sc;
    let (w_log, mask) = (*w_log, (1usize << *w_log) - 1);
    for &k in input {
        let d = k.digit(shift);
        let p = pos[d];
        buf[(d << w_log) + (p & mask)] = k;
        pos[d] = p + 1;
        if (p + 1) & mask == 0 {
            emit(buf, off[d], d, p + 1, w_log, slots, tg);
        }
    }
}

/// Reads the chains of the previous pass in order (bucket by bucket, each
/// chain's slots in order; `counts` the keys of each chain) through
/// `scatter`, each slot freed once read.
pub(super) fn read_chains<T: Key, G: Target<T>>(
    chains: &[Vec<u32>],
    counts: &[usize],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let k = slots.slot_keys();
    for (chain, &count) in chains.iter().zip(counts) {
        debug_assert_eq!(chain.len(), count.div_ceil(k));
        for (i, &s) in chain.iter().enumerate() {
            let len = (count - i * k).min(k);
            // SAFETY: slot s holds `len` keys of the previous pass; it goes on
            // the free stack only after this scatter, and no target writes a
            // slot it did not pop, so nothing writes it while `input` lives.
            let input = unsafe { slots.input(s, len) };
            scatter(input, shift, sc, slots, tg);
            slots.push(s);
        }
    }
}
