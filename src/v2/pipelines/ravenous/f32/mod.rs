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
//! 1. all keys equal: nothing to do (`all_equal`); sorted or reversed across
//!    zero (`across_zero`: the chain's order steps, in the i32 order, see a
//!    descent then a rise there);
//! 2. the chain's order steps, then the float steps (`hook`): signed zeros
//!    set aside, integer-valued keys sorted as integers (`integers`), the
//!    split by sign (`split`);
//! 3. the chain, with the float choices of `profile`: the byte LSD for
//!    signed keys of few exponents (`lsd_gate`), the nearly sorted repair
//!    without holes, ARM: the rollercoaster from 2^21 keys.

mod hook;
mod integers;
mod lsd_gate;
pub(crate) mod profile;
mod split;
#[cfg(test)] mod tests;

use crate::v2::pipelines::devour::chain32::cf32;
use crate::v2::pipelines::ravenous::f32_bits;
use std::cell::Cell;

thread_local! {
    /// Set by the float steps when they sorted the keys in the float order
    /// already (nothing to reverse).
    static FLOAT_ORDER: Cell<bool> = const { Cell::new(false) };
    /// The slice `sort_bits` handed to the chain (address, length): the float
    /// steps run on it only. A sub-slice the chain sorts again (the keys left
    /// beside a heavy value) must come back in the i32 order its caller works
    /// in: a float order there put a negative heavy
    /// value before every other key (2.1.9: 20 000 keys, 60 % of -3.0 and
    /// integers from -1000 to 1000).
    static TOP: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Sorts `arr` in the total order (`total_cmp`).
pub(crate) fn sort(arr: &mut [f32]) { sort_bits(f32_bits::bits(arr)) }

/// f32 raw bits sorted in the total order.
pub(super) fn sort_bits(b: &mut [u32]) {
    if all_equal(b) {
        trace!("f32_equal");
        return;
    }
    if across_zero(b) {
        return;
    }
    let s = as_i32(b);
    let scope = Scope::enter(s);
    cf32::sort(s);
    let float_order = FLOAT_ORDER.with(|f| f.get());
    drop(scope);
    if !float_order {
        let neg = s.partition_point(|&x| x < 0);
        s[..neg].reverse();
    }
}

/// The thread's `TOP` and `FLOAT_ORDER` for one `sort_bits`, the caller's
/// restored when it ends (normally or by a panic): a nested `sort_bits` (the
/// keys `zeros_aside` keeps) leaves the outer state as it found it.
struct Scope((usize, usize), bool);

impl Scope {
    fn enter(s: &[i32]) -> Self {
        let top = TOP.with(|t| t.replace((s.as_ptr() as usize, s.len())));
        Scope(top, FLOAT_ORDER.with(|f| f.replace(false)))
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        TOP.with(|t| t.set(self.0));
        FLOAT_ORDER.with(|f| f.set(self.1));
    }
}

/// The float steps sorted the keys in the float order.
fn sorted_in_float_order() { FLOAT_ORDER.with(|f| f.set(true)); }

/// Whether `a` is the whole slice `sort_bits` is sorting (not a part the
/// chain sorts again).
fn is_top(a: &[i32]) -> bool { TOP.with(|t| t.get()) == (a.as_ptr() as usize, a.len()) }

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

/// Keys of both signs at the ends, sorted in the float order (first key
/// negative) or reversed (first key positive; then reversed here): in the
/// i32 order the negatives run the other way, so the chain's order steps
/// see neither (1k: the DLSD, 4.5 ns per key against 0.1 sorted; 10k-1M
/// reversed: the runs merge, 0.95-1.17). Pairs compared in blocks of 64,
/// one exit per block: random keys leave at the first block.
pub(super) fn across_zero(b: &mut [u32]) -> bool {
    let n = b.len();
    if n < 2 || (b[0] ^ b[n - 1]) >> 31 == 0 {
        return false;
    }
    let up = b[0] >> 31 == 1;
    if !(if up { float_ordered::<true>(b) } else { float_ordered::<false>(b) }) {
        return false;
    }
    if !up {
        b.reverse();
    }
    trace!("f32_across_zero");
    true
}

/// Neighbours in the float order (`UP`) or its reverse: blocks of 64 keys,
/// their order keys computed once, the 63 pairs inside and the one to the
/// next block compared without an exit (so it vectorises), an exit per
/// block.
#[inline(always)]
fn float_ordered<const UP: bool>(b: &[u32]) -> bool {
    let pair = |x: u32, y: u32| if UP { x <= y } else { x >= y };
    let (blocks, rest) = b.as_chunks::<64>();
    let mut prev = total_order_key(b[0]);
    for block in blocks {
        let k: [u32; 64] = std::array::from_fn(|j| total_order_key(block[j]));
        let mut all = pair(prev, k[0]);
        for j in 0..63 {
            all &= pair(k[j], k[j + 1]);
        }
        if !all {
            return false;
        }
        prev = k[63];
    }
    rest.iter().all(|&x| {
        let k = total_order_key(x);
        let ok = pair(prev, k);
        prev = k;
        ok
    })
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
