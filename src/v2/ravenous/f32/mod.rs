//! f32: the 32-bit chain on the raw bits read as i32 (`chain32::cf32`), with
//! the float profile (`profile`), then the negative block reversed.
//!
//! The raw bits of a float, read as i32, are in the float order for the
//! positives and in reverse order for the negatives (the larger the
//! magnitude, the larger the bits): the i32 chain sorts them, the negatives
//! then lead and only their block is reversed (its length found by a binary
//! search). No encoding pass. The total order comes out: -NaN, -inf, ...,
//! -0.0, +0.0, ..., +inf, +NaN.
//!
//! 1. all keys equal: nothing to do (`all_equal`);
//! 2. the chain's order steps, then the float steps (`hook`): signed zeros
//!    set aside, integer-valued keys sorted as integers (`integers`), the
//!    split by sign (`split`);
//! 3. the chain, with the float choices of `profile`: the byte LSD for
//!    signed keys of few exponents (`lsd_gate`), the nearly sorted repair
//!    without holes, ARM: the rollercoaster from 2^21 keys.

#[cfg(feature = "ab")] pub(crate) mod ab_flags;
mod hook;
mod integers;
mod lsd_gate;
pub(crate) mod profile;
mod split;
#[cfg(test)] mod tests;

use crate::v2::devour::chain32::cf32;
use crate::v2::ravenous::f32_bits;
use std::cell::Cell;

thread_local! {
    /// Set by the float steps when they sorted the keys in the float order
    /// already (nothing to reverse).
    static FLOAT_ORDER: Cell<bool> = const { Cell::new(false) };
}

/// Sorts `arr` in the total order (`total_cmp`).
pub(crate) fn sort(arr: &mut [f32]) { sort_bits(f32_bits::bits(arr)) }

/// f32 raw bits sorted in the total order.
pub(super) fn sort_bits(b: &mut [u32]) {
    if all_equal(b) {
        trace!("f32_equal");
        return;
    }
    FLOAT_ORDER.with(|f| f.set(false));
    let s = as_i32(b);
    cf32::sort(s);
    if !FLOAT_ORDER.with(|f| f.get()) {
        let neg = s.partition_point(|&x| x < 0);
        s[..neg].reverse();
    }
}

/// The float steps sorted the keys in the float order.
fn sorted_in_float_order() { FLOAT_ORDER.with(|f| f.set(true)); }

/// Every key equal to the first. ARM: blocks of 64 keys folded (vectorised),
/// one test per 16 blocks, after the last and middle keys (Equal 10k: the
/// check 0.047 ns per key, blazing's whole sort 0.043); x86: blocks of 16
/// with an exit per block (the wide form cost 1.04-1.16 there).
fn all_equal(b: &[u32]) -> bool {
    let Some(&first) = b.first() else { return true };
    if cfg!(target_arch = "aarch64") {
        if b[b.len() - 1] != first || b[b.len() / 2] != first {
            return false;
        }
        let (blocks, rest) = b.as_chunks::<64>();
        for group in blocks.chunks(16) {
            let mut acc = 0u32;
            for block in group {
                acc |= block.iter().fold(0, |a, &k| a | (k ^ first));
            }
            if acc != 0 {
                return false;
            }
        }
        return rest.iter().all(|&k| k == first);
    }
    let (blocks, rest) = b.as_chunks::<16>();
    for block in blocks {
        if block.iter().fold(0, |acc, &k| acc | (k ^ first)) != 0 {
            return false;
        }
    }
    rest.iter().all(|&k| k == first)
}

/// The raw bits as i32 (the chain's key type).
#[inline(always)]
fn as_i32(b: &mut [u32]) -> &mut [i32] {
    // SAFETY: u32 and i32 have the same size and alignment, every bit
    // pattern is valid for both; the slice reborrows `b` exclusively.
    unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i32>(), b.len()) }
}

/// The i32 keys as their raw bits.
#[inline(always)]
fn as_u32(a: &mut [i32]) -> &mut [u32] {
    // SAFETY: as `as_i32`.
    unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr().cast::<u32>(), a.len()) }
}

/// Float total order on raw bits (unsigned order of the result).
#[inline(always)]
fn total_order_key(k: u32) -> u32 { k ^ ((((k as i32) >> 31) as u32) | 0x8000_0000) }

/// Changes of direction along a sample at or below which keys count as
/// ordered (nearly sorted, pipe organ, saw: the chain's runs path); random
/// keys turn on about half of their pairs.
const ORDERED_TURNS: usize = 12;
