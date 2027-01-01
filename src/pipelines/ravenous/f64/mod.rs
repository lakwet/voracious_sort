//! f64: the 64-bit chain on the raw bits read as i64 (`chain64::cf64`), with
//! the float profile (`profile`), then the negative block reversed (the
//! layout of the f32 chain). The raw bits read as i64 are in the floats'
//! total order for the non-negative keys and backwards for the negative ones
//! (sign bit set): the i64 chain sorts them, then the negative block is
//! reversed. No encoding pass, and the NaNs need no step of their own (their
//! bits place them as `total_cmp` does).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network on the encoded keys;
//! 2. a negative key at an end: the floats' order checked (an ordered array
//!    crossing zero, which the i64 chain sees unordered, or of negatives
//!    only, which it would reverse twice); a first key negative: a prefix of
//!    half the array or more ascending in the floats' order, its tail sorted
//!    then merged in that order (`order::tail_first`);
//! 3. the chain's order steps, then the float steps (`hook`): keys of both
//!    signs nearly ordered in the floats' order (`order::ordered_across`),
//!    flipped, sorted by the chain without its float steps, flipped back;
//!    signed zeros of both signs set aside, integer-valued keys and grids (`detect64`),
//!    the split by sign (`split`), on ARM with 4 KiB pages the negatives
//!    flipped next to the positives;
//! 4. the chain (its rollercoaster with the float digit width), the
//!    negative block reversed unless a float step sorted the keys.
//!
//! The raw chain (2.1.13), cold, against the f64 chain it replaced (encoded keys, NaNs set aside,
//! the float detectors and the radix path), 500-1M keys, 59 shapes: Ryzen 9
//! 3950X 298 cells faster, 40 slower (two rounds), Core Ultra 9 185H 299 /
//! 26, Apple M2 285 / 45 (one round); the slower ones are few values at
//! 500-3000 (Few 16 1.5-2.4x) and short sawtooths. Against blazing-radix on
//! the keys encoded to u64 (both passes timed): 336 / 10 / 8, 336 / 7 / 11,
//! 332 / 14 / 8 cells won / tied / lost (the replaced chain: 266-282 won,
//! 59-81 lost).

use crate::detectors::special::{spread, SAMPLE};
use crate::detectors::verge::scan::{explore_forward_asc, explore_forward_desc};
use crate::engines::merge::merge_tail;
use crate::engines::small::{network_sort, NETWORK_MAX};
use crate::pipelines::devour::chain64::cf64;
use crate::pipelines::ravenous::f64_bits;
use crate::pipelines::ravenous::order::{
    as_total64, ordered_across, sample_at, tail_first, ORDER_SAMPLE,
};
use std::cell::Cell;

mod hook;
pub(crate) mod profile;
mod split;

/// Sorts `arr` in the total order (`total_cmp`).
pub(crate) fn sort(arr: &mut [f64]) { sort_bits(f64_bits::bits(arr)) }

/// f64 raw bits sorted in the total order: a sorting network up to
/// `NETWORK_MAX` keys, else the steps of the module comment.
pub(super) fn sort_bits(bits: &mut [u64]) {
    if bits.len() <= NETWORK_MAX {
        trace!("network");
        network_sort(bits, f64_bits::encode, f64_bits::decode);
    } else {
        sort_large(bits);
    }
}

/// Sorts `arr` as `sort`, with `engine` (a sort in the total order) in place of the chain's
/// own engines: what the detectors leave in disorder is sorted by it, runs merged up to
/// `crowd_levels` (the flag: f32's, of no effect here).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort_with(arr: &mut [f64], _: bool, engine: &dyn Fn(&mut [u64])) {
    let bits = f64_bits::bits(arr);
    if bits.len() <= NETWORK_MAX {
        return sort_bits(bits);
    }
    // The chain works in the i64 order: the negatives backwards.
    let backwards = |piece: &mut [i64]| {
        engine(as_u64(piece));
        negatives_reversed(piece);
    };
    let levels = crate::pipelines::devour::crowd_levels(true);
    large_by(bits, |s| cf64::sort_merging(s, levels, &backwards))
}

/// The negative keys, first in `s`, reversed.
fn negatives_reversed(s: &mut [i64]) {
    let neg = s.partition_point(|&x| x < 0);
    s[..neg].reverse();
}

/// Arrays beyond the network, NaNs included.
#[inline(never)]
fn sort_large(bits: &mut [u64]) { large_by(bits, cf64::sort) }

/// `sort_large` with `chain` (a sort in the i64 order) in the place of `cf64`'s.
#[inline(always)]
fn large_by(bits: &mut [u64], chain: impl Fn(&mut [i64])) {
    let n = bits.len();
    // An array ordered in the floats' order with non-negative ends holds
    // non-negative keys only: its raw bits are ordered as i64 and the i64
    // chain's own checks take it. Only an ordered array crossing zero or of
    // negatives only has a negative end (a necessary condition, not a guess
    // on the shape).
    if (bits[0] | bits[n - 1]) >> 63 == 1 {
        match float_order(bits) {
            FloatOrder::Ascending => {
                trace!("presorted");
                return;
            },
            FloatOrder::Descending => {
                trace!("reversed");
                bits.reverse();
                return;
            },
            FloatOrder::Prefix(p) if tail_first(n, p) => {
                trace!("float_tail_first");
                sort_tail_first(bits, p);
                return;
            },
            FloatOrder::Prefix(_) | FloatOrder::Unsorted => {},
        }
    }
    trace!("raw_i64");
    raw_i64_chain(bits, chain);
}

/// A prefix `bits[..p]` ascending in the floats' order, of half the array
/// or more (`order::tail_first`): the tail sorted (`sort_bits`; kept when
/// ascending already), then merged in the floats' order (`merge_tail`). A
/// descending tail (a pipe organ) merged without its reversal
/// (`merge_asc_desc`) was slower: Snapdragon X, f32 Organ +- 10k-30k, 1.13
/// against 0.80 ns per key.
fn sort_tail_first(bits: &mut [u64], p: usize) {
    let tail = &mut bits[p..];
    // `float_order` reads a slice with a negative key at an end only.
    let order = if (tail[0] | tail[tail.len() - 1]) >> 63 == 1 {
        float_order(tail)
    } else {
        FloatOrder::Unsorted
    };
    if order != FloatOrder::Ascending {
        sort_bits(tail);
    }
    merge_tail(as_total64(bits), p);
}

/// Beyond `cf64::LIGHT_MAX` keys, a negative key at an end (an order
/// across zero starts or ends there; arrays of positives leave at once),
/// keys of both signs nearly ordered in the floats' order
/// (`ordered_across_zero`): flipped, sorted by the chain without its float
/// steps, flipped back (`sort_flipped`). False (keys unchanged) otherwise.
/// The bound: the sample costs up to 0.2 us (cold, Ryzen 9 3950X, 64 cache
/// lines and two disorders), 3-4 % of a 1000-key sort (1000 and 3000 keys
/// lost 33 cells against the chain without it), under 1 % beyond the light
/// chain's range (30 us and more); below it, the chain already beats the
/// rivals on these shapes.
fn ordered_flip(s: &mut [i64]) -> bool {
    let n = s.len();
    if n <= cf64::LIGHT_MAX || (s[0] | s[n - 1]) >= 0 || !ordered_across_zero(as_u64(s)) {
        return false;
    }
    trace!("flip_ordered");
    sort_flipped(s);
    true
}

/// Keys of both signs nearly ordered in the floats' order, read on
/// `ORDER_SAMPLE` keys in index order (`order::ordered_across`).
fn ordered_across_zero(bits: &[u64]) -> bool {
    let n = bits.len();
    let raw: [i64; ORDER_SAMPLE] = std::array::from_fn(|i| bits[sample_at(i, n)] as i64);
    let float = raw.map(|x| x ^ ((x >> 63) as u64 >> 1) as i64);
    ordered_across(&raw, &float)
}

/// The order of an array of floats, read on their bits.
#[derive(Debug, PartialEq, Eq)]
enum FloatOrder {
    Ascending,
    Descending,
    /// Not sorted; this many first keys ascending in the floats' order
    /// (first key negative).
    Prefix(usize),
    Unsorted,
}

/// The floats' order of `bits` (whose first or last key is negative), read
/// on the raw bits as i64 without encoding a key: the negatives are ordered
/// backwards there. Ascending is a run descending as i64 (the negatives)
/// covering the array (negatives only) or followed by a run ascending as i64
/// that starts at the first non-negative key; descending across zero is a run descending as i64
/// (the non-negatives, then the first negative: the bottom) followed by a
/// run ascending as i64 (the other negatives). Not sorted with a first key
/// negative: the length of the prefix ascending in the floats' order (the
/// same two scans). Two run scans of `verge` on integers (vectorized
/// compares), stopped at the first break.
fn float_order(bits: &[u64]) -> FloatOrder {
    // SAFETY: u64 and i64 have the same size and alignment, every bit
    // pattern is valid for both, and the borrow is shared.
    let s = unsafe { std::slice::from_raw_parts(bits.as_ptr().cast::<i64>(), bits.len()) };
    let n = s.len();
    let e = explore_forward_desc(s, 0);
    if s[0] < 0 {
        // Ascending: the negatives (one run descending as i64), then the
        // non-negatives ascending as i64 from the run's end.
        let p = if e < n && s[e] >= 0 { explore_forward_asc(s, e) } else { e };
        return if p == n { FloatOrder::Ascending } else { FloatOrder::Prefix(p) };
    } else {
        // Descending: the non-negatives (descending as i64), then the
        // negatives ascending as i64 from the first one (keys equal to it may
        // close the descending run).
        let b = s[..e].partition_point(|&x| x >= 0);
        if b < n && explore_forward_asc(s, b) == n {
            return FloatOrder::Descending;
        }
    }
    FloatOrder::Unsorted
}

/// The raw bits read as i64 sorted by the i64 chain (non-negatives in
/// order, negatives backwards), then the negative block reversed: the total
/// order (-0.0, i64::MIN, ends the negatives; the NaNs of each sign at the
/// matching end), unless the float steps of the chain's hook (`hook`, the
/// flip among them: `flip_step`) sorted them in the float order already.
#[inline(always)]
fn raw_i64_chain(bits: &mut [u64], chain: impl Fn(&mut [i64])) {
    let s = as_i64(bits);
    let scope = Scope::enter(Some(s));
    chain(s);
    let float_order = FLOAT_ORDER.with(|f| f.get());
    drop(scope);
    if !float_order {
        negatives_reversed(s);
    }
}

/// From the chain's rollercoaster size, on ARM with 4 KiB pages
/// (`flip_pays`), keys of both signs spread enough (`flip_worth`): flipped
/// (`flip_negatives`), sorted by the chain without its float steps (the keys
/// are no longer raw bits), flipped back: the float order. False (keys
/// unchanged) otherwise.
fn flip_step(s: &mut [i64]) -> bool {
    if s.len() < cf64::roller_from() || !flip_pays() || !flip_worth(s) {
        return false;
    }
    trace!("flip_negatives");
    sort_flipped(s);
    true
}

/// The keys flipped (`flip_negatives`: the floats' total order as i64),
/// sorted by the chain without its float steps (the keys are no longer raw
/// bits), flipped back: the float order.
fn sort_flipped(s: &mut [i64]) {
    let scope = Scope::enter(None);
    flip_negatives(s);
    cf64::sort(s);
    flip_negatives(s);
    drop(scope);
}

thread_local! {
    /// Set by the float steps when they sorted the keys in the float order
    /// already (nothing to reverse).
    static FLOAT_ORDER: Cell<bool> = const { Cell::new(false) };
    /// The slice `raw_i64_chain` handed to the chain (address, length): the
    /// float steps run on it only, as raw bits. A sub-slice the chain sorts
    /// again must come back in the i64 order its caller works in (the f32
    /// lesson of 2.1.9: a heavy value's other keys); flipped keys are not
    /// raw bits (no float steps then).
    static TOP: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// The thread's `TOP` and `FLOAT_ORDER` for one `raw_i64_chain`, the
/// caller's restored when it ends (normally or by a panic): a nested sort
/// (the keys `zeros_aside` keeps) leaves the outer state as it found it.
struct Scope((usize, usize), bool);

impl Scope {
    fn enter(top: Option<&[i64]>) -> Self {
        let t = top.map_or((0, 0), |s| (s.as_ptr() as usize, s.len()));
        Scope(TOP.with(|c| c.replace(t)), FLOAT_ORDER.with(|f| f.replace(false)))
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

/// Whether `a` is the whole slice `raw_i64_chain` handed to the chain as
/// raw bits (not a part the chain sorts again, not flipped keys).
fn is_top(a: &[i64]) -> bool {
    !a.is_empty() && TOP.with(|t| t.get()) == (a.as_ptr() as usize, a.len())
}

/// The raw bits as i64 (the chain's key type).
#[inline(always)]
fn as_i64(b: &mut [u64]) -> &mut [i64] {
    // SAFETY: u64 and i64 have the same size and alignment, every bit
    // pattern is valid for both; the slice reborrows `b` exclusively.
    unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<i64>(), b.len()) }
}

/// The i64 keys as their raw bits.
#[inline(always)]
fn as_u64(a: &mut [i64]) -> &mut [u64] {
    // SAFETY: as `as_i64`.
    unsafe { std::slice::from_raw_parts_mut(a.as_mut_ptr().cast::<u64>(), a.len()) }
}

/// The raw bits as the floats they are.
#[inline(always)]
fn as_f64(b: &mut [u64]) -> &mut [f64] {
    // SAFETY: u64 and f64 have the same size and alignment, every bit
    // pattern is a valid f64; the slice reborrows `b` exclusively.
    unsafe { std::slice::from_raw_parts_mut(b.as_mut_ptr().cast::<f64>(), b.len()) }
}

/// Whether the flip runs: on ARM with 4 KiB pages only. Cold, flipped
/// against raw, Snapdragon X, both signs (Normale, Unif +-, Small, F16 /
/// BF16, Inf subn, NaN 5 %): 600k-3M 1.36-1.65x faster, 10M 1.2-1.3x; F32
/// up 1.15-1.29x. Cold, flipped
/// against raw at 300k-3M keys, the x86 cores lose (Ryzen 9 3950X 10 / 13 /
/// 17 cells 1.04-1.16x slower, Core Ultra 9 185H 9 / 10 / 15 cells
/// 1.04-1.17x, none faster): their 18-bit rollercoaster digit already splits
/// the two signs, and the flip adds two passes; so does the Apple M2 (16 KiB
/// pages: 1M / 3M 8 / 13 cells faster without it, none slower), against
/// 1.14-1.61x faster on 28 cells on the Snapdragon X.
fn flip_pays() -> bool { cfg!(target_arch = "aarch64") && !crate::cache::large_pages() }

/// Whether the flip pays, read on the shared spread sample (`SAMPLE` keys):
/// both signs in it (else the gap, if any, holds few keys), and at least
/// half of it distinct (repeated values go to the chain's few-values and
/// heavy steps, not to the radix engine whose top digit the flip serves:
/// the flip would only cost its two passes there). A wrong guess costs time
/// only: both paths sort. Cold, 600k-3M keys, Snapdragon X, against a scan
/// of every sign bit: one-sign arrays 1.03-1.06x faster (the scan was a
/// pass), Few 16 / Sparse 90 % / Zeros +- 1.1-1.65x faster (not flipped),
/// both-sign spread arrays the same.
fn flip_worth(s: &[i64]) -> bool {
    let mut sample = spread(s);
    if !(sample.iter().any(|&x| x < 0) && sample.iter().any(|&x| x >= 0)) {
        return false;
    }
    sample.sort_unstable();
    let distinct = 1 + sample.windows(2).filter(|w| w[0] != w[1]).count();
    distinct * 2 >= SAMPLE
}

/// The bits under the sign flipped on the negative keys (its own inverse).
/// As i64 the keys are then in the floats' total order, the negatives
/// right below the non-negatives: the span of an array of both signs is
/// that of its magnitudes, not the whole 64-bit range, which the raw bits
/// cover (negatives in the lower half, the others in the upper half) so
/// that a rollercoaster's top digit falls on the empty middle.
pub(crate) fn flip_negatives(s: &mut [i64]) {
    for x in s.iter_mut() {
        *x ^= ((*x >> 63) as u64 >> 1) as i64;
    }
}

#[cfg(test)] mod tests;
