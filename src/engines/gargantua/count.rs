//! The count of the most significant digit in the `Authors` workflow: one
//! read-only pass over the chains of the last split pass, before the
//! placement pass.

use super::digits::{Hist, Key, BUCKETS};
use super::scatter::Piece;
use super::slots::Slots;

/// Interleaved histograms of `count4`: one per key of a group of four, so
/// that four consecutive keys never update the same counter (a run of equal
/// keys would otherwise chain each load of a counter to the store before).
const HISTS: usize = 4;

/// Counters from one histogram's start to the next one's: a bucket each
/// plus one counter (8 bytes). Without it the 2 KiB histograms would start
/// 4 KiB apart two by two, and counters 4 KiB apart look alike to the
/// store-to-load disambiguation of many cores (it compares the low 12 bits
/// of the addresses).
const STRIDE: usize = BUCKETS + 1;

/// The `HISTS` histograms of `count4`.
pub(super) type Hists = [usize; HISTS * STRIDE];

/// The first two histograms of `h`, each with its spare counter.
pub(super) fn two_lanes(h: &mut Hists) -> (&mut [usize; STRIDE], &mut [usize; STRIDE]) {
    let (a, b) = h.split_at_mut(STRIDE);
    let whole = "gargantua: STRIDE counters each";
    (a.first_chunk_mut().expect(whole), b.first_chunk_mut().expect(whole))
}

/// The histogram of the digit at `shift` over the pieces `chains`, with
/// `count4` if `four`, else `count1`.
pub(super) fn count_chains<T: Key>(
    chains: &[Piece<'_>],
    shift: u32,
    slots: &Slots<'_, T>,
    four: bool,
) -> Hist {
    let k = slots.slot_keys();
    let mut one = [0usize; BUCKETS];
    let mut lanes = [0usize; HISTS * STRIDE];
    for &(chain, count) in chains {
        for (i, &s) in chain.iter().enumerate() {
            // SAFETY: slot s holds the chain's keys from i K on (min(K,
            // rest) of them); nothing writes a slot during this read.
            let keys = unsafe { slots.input(s, (count - i * k).min(k)) };
            if four {
                count4(keys, shift, &mut lanes);
            } else {
                count1(keys, shift, &mut one);
            }
        }
    }
    if four {
        fold(&lanes)
    } else {
        one
    }
}

/// Adds the digits at `shift` of `keys` to `h`, one counter per key.
#[inline(never)]
pub(super) fn count1<T: Key>(keys: &[T], shift: u32, h: &mut Hist) {
    for &x in keys {
        h[x.digit(shift)] += 1;
    }
}

/// Adds the digits at `shift` of `keys` to the interleaved histograms: key
/// i of each group of four to histogram i, the last keys to histogram 0.
#[inline(never)]
pub(super) fn count4<T: Key>(keys: &[T], shift: u32, h: &mut Hists) {
    let (fours, rest) = keys.as_chunks::<HISTS>();
    for &[a, b, c, d] in fours {
        h[a.digit(shift)] += 1;
        h[STRIDE + b.digit(shift)] += 1;
        h[2 * STRIDE + c.digit(shift)] += 1;
        h[3 * STRIDE + d.digit(shift)] += 1;
    }
    for &x in rest {
        h[x.digit(shift)] += 1;
    }
}

/// The sum of the interleaved histograms.
pub(super) fn fold(h: &Hists) -> Hist {
    let mut out = [0usize; BUCKETS];
    for lane in h.as_chunks::<STRIDE>().0 {
        for (o, &c) in out.iter_mut().zip(lane) {
            *o += c;
        }
    }
    out
}
