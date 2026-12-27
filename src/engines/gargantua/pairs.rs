//! Neighbours put in order without a branch: what is left to do, most of the
//! time, on keys sorted on a prefix that tells most of them apart (`finish`).
//! Every pair (0, 1), (2, 3)... then every pair (1, 2), (3, 4)... by a
//! minimum and a maximum, in one read of the keys. Two keys alone with their
//! prefix are then in order; the insertion sort that follows meets only the
//! larger groups, not one branch missed for each pair.

use super::digits::Key;

/// Puts the even pairs of `keys` in order, then the odd ones; nothing where
/// the insertion sort alone is as fast (`Key::settle_blocks`).
pub(super) fn settle<T: Key>(keys: &mut [T]) {
    let done = T::settle_blocks(keys);
    if done > 0 {
        order_pairs(&mut keys[done..]);
        order_pairs(&mut keys[done - 1..]);
    }
}

/// The pairs (0, 1), (2, 3)... of `keys`, one by one.
fn order_pairs<T: Key>(keys: &mut [T]) {
    for pair in keys.as_chunks_mut::<2>().0 {
        *pair = [pair[0].min(pair[1]), pair[0].max(pair[1])];
    }
}

/// Keys of a vector, of a block (two vectors: the even keys, the odd ones; by
/// plain loads and shuffles, not the interleaved loads, unknown to Miri).
#[cfg(target_arch = "aarch64")]
const LANES: usize = 4;
#[cfg(target_arch = "aarch64")]
const BLOCK: usize = 2 * LANES;

/// `Key::settle_blocks` of the 32-bit keys `$t`, by the intrinsics of their order.
macro_rules! blocks {
    ($name:ident, $t:ty, $vld1q:ident, $vuzp1q:ident, $vuzp2q:ident, $vminq:ident, $vmaxq:ident,
     $vextq:ident, $vst1q:ident, $vzip1q:ident, $vzip2q:ident, $vgetq_lane:ident) => {
        /// The even then the odd pairs of the longest start of `keys` made of whole
        /// blocks (but the odd pair across its end), and its length.
        #[cfg(target_arch = "aarch64")]
        #[inline(never)]
        pub(super) fn $name(keys: &mut [$t]) -> usize {
            use core::arch::aarch64::*;
            let blocks = keys.as_chunks_mut::<BLOCK>().0;
            let end = blocks.len() * BLOCK;
            if end == 0 {
                return 0;
            }
            let p = keys.as_mut_ptr();
            // SAFETY: NEON is part of Rust's AArch64 targets. Every load is of a
            // whole block under `end`; a store of `BLOCK` keys starts one key after a
            // block's start and another block follows it; the last keys are written
            // from the end of the last block back to its second key.
            unsafe {
                let ordered = move |at: usize| {
                    let (a, b) = ($vld1q(p.add(at)), $vld1q(p.add(at + LANES)));
                    let (even, odd) = ($vuzp1q(a, b), $vuzp2q(a, b));
                    ($vminq(even, odd), $vmaxq(even, odd))
                };
                let (mut low, mut high) = ordered(0);
                // Key 0 is in no odd pair.
                *p = $vgetq_lane::<0>(low);
                let mut at = 0;
                while at + BLOCK < end {
                    let (next_low, next_high) = ordered(at + BLOCK);
                    // Each pair's upper key against the next pair's lower one.
                    let after = $vextq::<1>(low, next_low);
                    let (a, b) = ($vminq(high, after), $vmaxq(high, after));
                    $vst1q(p.add(at + 1), $vzip1q(a, b));
                    $vst1q(p.add(at + 1 + LANES), $vzip2q(a, b));
                    (low, high) = (next_low, next_high);
                    at += BLOCK;
                }
                // The last block, its last key left for the pair across the end.
                let (mut lows, mut highs) = ([0; LANES], [0; LANES]);
                $vst1q(lows.as_mut_ptr(), low);
                $vst1q(highs.as_mut_ptr(), high);
                for i in 1..LANES {
                    *p.add(at + 2 * i - 1) = highs[i - 1].min(lows[i]);
                    *p.add(at + 2 * i) = highs[i - 1].max(lows[i]);
                }
                *p.add(end - 1) = highs[LANES - 1];
            }
            end
        }

        #[cfg(not(target_arch = "aarch64"))]
        pub(super) fn $name(_: &mut [$t]) -> usize { 0 }
    };
}
blocks!(
    blocks_u32,
    u32,
    vld1q_u32,
    vuzp1q_u32,
    vuzp2q_u32,
    vminq_u32,
    vmaxq_u32,
    vextq_u32,
    vst1q_u32,
    vzip1q_u32,
    vzip2q_u32,
    vgetq_lane_u32
);
blocks!(
    blocks_i32,
    i32,
    vld1q_s32,
    vuzp1q_s32,
    vuzp2q_s32,
    vminq_s32,
    vmaxq_s32,
    vextq_s32,
    vst1q_s32,
    vzip1q_s32,
    vzip2q_s32,
    vgetq_lane_s32
);
