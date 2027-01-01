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
//!    zero, or sorted negatives (`across_zero`: the chain's order steps, in
//!    the i32 order, see a descent then a rise there, or a reversed array it
//!    would reverse twice); a first key negative: a prefix of half the array
//!    or more ascending in the floats' order, its tail sorted then merged in
//!    that order (`order::tail_first`);
//! 2. the chain's order steps, then the float steps (`hook`): keys of both
//!    signs nearly ordered in the floats' order (`order::ordered_across`),
//!    flipped, sorted by the chain without its float steps, flipped back;
//!    signed zeros set aside, integer-valued keys sorted as integers (`integers`), the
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

use crate::detectors::verge::scan::{explore_forward_asc, explore_forward_desc};
use crate::engines::merge::merge_tail;
use crate::pipelines::devour::chain32::cf32;
use crate::pipelines::ravenous::f32_bits;
use crate::pipelines::ravenous::order::{
    as_total32, ordered_across, sample_at, tail_first, ORDER_SAMPLE,
};
use std::cell::Cell;

thread_local! {
    /// Set by the float steps when they sorted the keys in the float order
    /// already (nothing to reverse).
    static FLOAT_ORDER: Cell<bool> = const { Cell::new(false) };
    /// The slice `sort_bits` handed to the chain (address, length): the float
    /// steps run on it only. A sub-slice the chain sorts again (the keys left
    /// beside a heavy value) must come back in the i32 order its caller works
    /// in: a float order there put a negative heavy value before every other
    /// key (2.1.9: 20 000 keys, 60 % of -3.0 and integers from -1000 to 1000).
    static TOP: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Sorts `arr` in the total order (`total_cmp`).
pub(crate) fn sort(arr: &mut [f32]) { sort_bits(f32_bits::bits(arr)) }

/// f32 raw bits sorted in the total order.
pub(super) fn sort_bits(b: &mut [u32]) {
    if crate::engines::tiny::block32(b, f32_bits::encode, f32_bits::decode) {
        trace!("tiny");
    } else {
        sort_by(b, cf32::sort)
    }
}

/// Sorts `arr` as `sort`, with `engine` (a sort in the total order) in place of the chain's
/// own engines: what the detectors leave in disorder is sorted by it. `quick`: it is one
/// before which fewer of them pay (`cf32::sort_before_crowd`).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort_with(arr: &mut [f32], quick: bool, engine: &dyn Fn(&mut [u32])) {
    use crate::pipelines::devour::crowd_levels;
    // The chain works in the i32 order: the negatives backwards.
    let backwards = |piece: &mut [i32]| {
        engine(as_u32(piece));
        negatives_reversed(piece);
    };
    sort_by(f32_bits::bits(arr), |s| match quick {
        true => cf32::sort_before_crowd(s, crowd_levels(true), &backwards),
        false => cf32::sort_merging(s, crowd_levels(true), &backwards),
    })
}

/// The negative keys, first in `s`, reversed.
fn negatives_reversed(s: &mut [i32]) {
    let neg = s.partition_point(|&x| x < 0);
    s[..neg].reverse();
}

/// `sort_bits` with `chain` (a sort in the i32 order) in the place of `cf32`'s.
#[inline(always)]
fn sort_by(b: &mut [u32], chain: impl Fn(&mut [i32])) {
    if all_equal(b) {
        trace!("f32_equal");
        return;
    }
    if across_zero(b) {
        return;
    }
    let s = as_i32(b);
    let scope = Scope::enter(s);
    chain(s);
    let float_order = FLOAT_ORDER.with(|f| f.get());
    drop(scope);
    if !float_order {
        negatives_reversed(s);
    }
}

/// The thread's `TOP` and `FLOAT_ORDER` for one `sort_bits`, the caller's
/// restored when it ends (normally or by a panic): a nested `sort_bits` (the
/// keys `zeros_aside` keeps) leaves the outer state as it found it.
struct Scope((usize, usize), bool);

impl Scope {
    fn enter(s: &[i32]) -> Self { Self::with_top((s.as_ptr() as usize, s.len())) }

    /// No slice of raw bits: the float steps do not run (flipped keys).
    fn enter_flipped() -> Self { Self::with_top((0, 0)) }

    fn with_top(top: (usize, usize)) -> Self {
        Scope(TOP.with(|t| t.replace(top)), FLOAT_ORDER.with(|f| f.replace(false)))
    }
}

/// Beyond `cf32::LIGHT_MAX` keys, a negative key at an end (an order
/// across zero starts or ends there; arrays of positives leave at once),
/// keys of both signs nearly ordered in the floats' order
/// (`ordered_across_zero`): flipped, sorted by the chain without its float
/// steps, flipped back (`sort_flipped`). False (keys unchanged) otherwise.
/// The bound: the sample costs up to 0.12 us (cold, Ryzen 9 3950X), 2-3 %
/// of a 1000-key sort, under 1 % beyond the light chain's range; below it,
/// the chain already beats the rivals on these shapes.
fn ordered_flip(b: &mut [u32]) -> bool {
    let n = b.len();
    if n <= cf32::LIGHT_MAX || (b[0] | b[n - 1]) >> 31 == 0 || !ordered_across_zero(b) {
        return false;
    }
    trace!("f32_flip_ordered");
    sort_flipped(as_i32(b));
    true
}

/// Keys of both signs nearly ordered in the floats' order, read on
/// `ORDER_SAMPLE` keys in index order (`order::ordered_across`).
fn ordered_across_zero(b: &[u32]) -> bool {
    let n = b.len();
    let raw: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| b[sample_at(i, n)] as i32);
    let float = raw.map(flip_key);
    ordered_across(&raw, &float)
}

/// A key's bits under the sign flipped when it is negative (its own
/// inverse): as i32, the floats' total order.
#[inline(always)]
fn flip_key(x: i32) -> i32 { x ^ ((x >> 31) as u32 >> 1) as i32 }

/// The keys flipped (`flip_key`), sorted by the chain without its float
/// steps (the keys are no longer raw bits), flipped back: the float order.
fn sort_flipped(s: &mut [i32]) {
    let scope = Scope::enter_flipped();
    s.iter_mut().for_each(|x| *x = flip_key(*x));
    cf32::sort(s);
    s.iter_mut().for_each(|x| *x = flip_key(*x));
    drop(scope);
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

/// Keys of both signs at the ends, sorted in the float order (first key negative) or reversed
/// (first key positive; then reversed here), or negatives only sorted in the float order: in the
/// i32 order the negatives run the other way, so the chain's order steps see neither. A first key
/// negative and a prefix of half the array or more in the float order (`order::tail_first`): the
/// tail sorted, then merged in that order. Pairs compared in blocks of 64, one exit per block:
/// random keys leave at the first block.
pub(super) fn across_zero(b: &mut [u32]) -> bool {
    let n = b.len();
    if n < 2 {
        return false;
    }
    if b[0] >> 31 == 1 {
        let p = float_prefix(b);
        if p == n {
            trace!("f32_across_zero");
            return true;
        }
        if !tail_first(n, p) {
            return false;
        }
        trace!("f32_tail_first");
        sort_tail_first(b, p);
        return true;
    }
    if b[n - 1] >> 31 == 0 || float_run::<false>(b) < n {
        return false;
    }
    b.reverse();
    trace!("f32_across_zero");
    true
}

/// A prefix `b[..p]` ascending in the floats' order, of half the array
/// or more (`order::tail_first`): the tail sorted (`sort_bits`; kept when
/// ascending already), then merged in the floats' order (`merge_tail`). A
/// descending tail (a pipe organ) merged without its reversal
/// (`merge_asc_desc`) was slower: Snapdragon X, f32 Organ +- 10k-30k, 1.13
/// against 0.80 ns per key.
fn sort_tail_first(b: &mut [u32], p: usize) {
    let t = b.len() - p;
    if float_run::<true>(&b[p..]) < t {
        sort_bits(&mut b[p..]);
    }
    merge_tail(as_total32(b), p);
}

/// The prefix of `b` (first key negative) ascending in the floats' order:
/// the negatives descending as i32, then the non-negatives ascending as i32
/// from the first of them; two vectorised run scans of `verge` stopped at
/// the first break (as `f64::float_order`; the block scan of `float_run`
/// encodes every key: Ryzen 9 3950X, 100k-1M keys sorted but one, 0.24-0.26
/// ns per key against 0.20 for the chain).
fn float_prefix(b: &[u32]) -> usize {
    // SAFETY: u32 and i32 have the same size and alignment, every bit
    // pattern is valid for both, and the borrow is shared.
    let s = unsafe { std::slice::from_raw_parts(b.as_ptr().cast::<i32>(), b.len()) };
    let n = s.len();
    let e = explore_forward_desc(s, 0);
    if e < n && s[e] >= 0 {
        explore_forward_asc(s, e)
    } else {
        e
    }
}

/// The length of the prefix of `b` in the float order (`UP`) or its
/// reverse: blocks of 64 keys, their order keys computed once, the 63 pairs
/// inside and the one to the next block compared without an exit (so it
/// vectorises), an exit per block; then the pairs of the block that broke
/// (or of the last keys) one by one (`run_end`).
#[inline(always)]
fn float_run<const UP: bool>(b: &[u32]) -> usize {
    let pair = |x: u32, y: u32| if UP { x <= y } else { x >= y };
    let (blocks, _) = b.as_chunks::<64>();
    let mut prev = total_order_key(b[0]);
    for (i, block) in blocks.iter().enumerate() {
        let k: [u32; 64] = std::array::from_fn(|j| total_order_key(block[j]));
        let mut all = pair(prev, k[0]);
        for j in 0..63 {
            all &= pair(k[j], k[j + 1]);
        }
        if !all {
            return run_end::<UP>(b, i * 64);
        }
        prev = k[63];
    }
    run_end::<UP>(b, blocks.len() * 64)
}

/// The end of the run of `b` in the float order (`UP`) or its reverse, the
/// keys before `from` known in that order: the first key out of order from
/// `from` on, one pair at a time; `b.len()` when none.
fn run_end<const UP: bool>(b: &[u32], from: usize) -> usize {
    let pair = |x: u32, y: u32| if UP { x <= y } else { x >= y };
    (from.max(1)..b.len())
        .find(|&j| !pair(total_order_key(b[j - 1]), total_order_key(b[j])))
        .unwrap_or(b.len())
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
