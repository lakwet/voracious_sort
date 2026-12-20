//! f64: the whole decision chain of this type. The raw bits read as i64
//! are in the floats' total order for the non-negative keys and backwards
//! for the negative ones (sign bit set): the i64 chain sorts them, then the
//! negative block is reversed. No encoding pass, and the NaNs need no step of
//! their own (their bits place them as `total_cmp` does).
//!
//! 1. at most `NETWORK_MAX` keys: a sorting network on the encoded keys;
//! 2. ends of different signs: the floats' order checked (an ordered array
//!    crossing zero, which the i64 chain sees unordered);
//! 3. a head not ordered as i64: the float detectors (`detect64`: constant,
//!    integer range, power-of-two grid);
//! 4. the i64 chain on the raw bits (its rollercoaster with the float digit
//!    width, `chain64::cf64`), the negative block reversed.
//!
//! Cold, against the f64 chain it replaces (encoded keys, NaNs set aside,
//! the float detectors and the radix path), 500-1M keys, 59 shapes: Ryzen 9
//! 3950X 298 cells faster, 40 slower (two rounds), Core Ultra 9 185H 299 /
//! 26, Apple M2 285 / 45 (one round); the slower ones are few values at
//! 500-3000 (Few 16 1.5-2.4x) and short sawtooths. Against blazing-radix on
//! the keys encoded to u64 (both passes timed): 336 / 10 / 8, 336 / 7 / 11,
//! 332 / 14 / 8 cells won / tied / lost (the replaced chain: 266-282 won,
//! 59-81 lost).

use crate::v2::detectors::special::floats::detect64;
use crate::v2::detectors::special::{spread, SAMPLE};
use crate::v2::detectors::verge::scan::{explore_forward_asc, explore_forward_desc};
use crate::v2::engines::small::{network_sort, NETWORK_MAX};
use crate::v2::pipelines::ravenous::f64_bits;

/// Sorts `arr` in the total order (`total_cmp`): a sorting network up to
/// `NETWORK_MAX` keys, else the steps of the module comment.
pub(crate) fn sort(arr: &mut [f64]) {
    if arr.len() <= NETWORK_MAX {
        trace!("network");
        network_sort(f64_bits::bits(arr), f64_bits::encode, f64_bits::decode);
    } else {
        sort_large(arr);
    }
}

/// Arrays beyond the network, NaNs included.
#[inline(never)]
fn sort_large(arr: &mut [f64]) {
    let bits = f64_bits::bits(arr);
    let n = bits.len();
    // An array ordered in the floats' order with ends of one sign holds that
    // sign only: its raw bits are ordered as i64 and the i64 chain's own
    // checks take it. Only an ordered array crossing zero has ends of
    // different signs (a necessary condition, not a guess on the shape).
    if (bits[0] ^ bits[n - 1]) >> 63 == 1 {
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
            FloatOrder::Unsorted => {},
        }
    }
    // The float detectors read a sample and may count the whole array: not
    // on a head already ordered as i64 (sorted shapes, which the i64 chain's
    // checks take while keeping their work).
    if !head_ordered(bits) && detect64(arr) {
        f64_bits::order_signed_zeros(arr);
        return;
    }
    trace!("raw_i64");
    raw_i64_chain(arr);
}

/// Keys read at the head by `head_ordered`: one block of the run scans
/// (`verge`: 32 pairs).
const ORDER_HEAD: usize = 33;

/// The first `ORDER_HEAD` raw bits ordered as i64, either way.
fn head_ordered(bits: &[u64]) -> bool {
    let head = &bits[..bits.len().min(ORDER_HEAD)];
    let le = |a: u64, b: u64| (a as i64) <= (b as i64);
    head.windows(2).all(|w| le(w[0], w[1])) || head.windows(2).all(|w| le(w[1], w[0]))
}

/// The order of an array of floats, read on their bits.
#[derive(Debug, PartialEq, Eq)]
enum FloatOrder {
    Ascending,
    Descending,
    Unsorted,
}

/// The floats' order of `bits` (whose first and last keys have different
/// signs), read on the raw bits as i64 without encoding a key: the negatives
/// are ordered backwards there. Ascending across zero is a run descending as
/// i64 (the negatives) followed by a run ascending as i64 that starts at the
/// first non-negative key; descending across zero is a run descending as i64
/// (the non-negatives, then the first negative: the bottom) followed by a
/// run ascending as i64 (the other negatives). Two run scans of `verge` on
/// integers (vectorized compares), stopped at the first break.
fn float_order(bits: &[u64]) -> FloatOrder {
    // SAFETY: u64 and i64 have the same size and alignment, every bit
    // pattern is valid for both, and the borrow is shared.
    let s = unsafe { std::slice::from_raw_parts(bits.as_ptr().cast::<i64>(), bits.len()) };
    let n = s.len();
    let e = explore_forward_desc(s, 0);
    if s[0] < 0 {
        // Ascending: the negatives (one run descending as i64), then the
        // non-negatives ascending as i64 from the run's end.
        if e < n && s[e] >= 0 && explore_forward_asc(s, e) == n {
            return FloatOrder::Ascending;
        }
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
/// matching end). On ARM (`flip_pays`), from the chain's rollercoaster size,
/// spread keys of both signs (`flip_worth`) are flipped first (`flip_negatives`) and back after:
/// no reversal then. Cold, flipped against raw, Snapdragon X, both signs
/// (Normale, Unif +-, Small, F16 / BF16, Inf subn, NaN 5 %): 600k-3M
/// 1.36-1.65x faster, 10M 1.2-1.3x; F32 up 1.15-1.29x.
fn raw_i64_chain(arr: &mut [f64]) {
    use crate::v2::pipelines::devour::chain64::cf64;
    let bits = f64_bits::bits(arr);
    // SAFETY: u64 and i64 have the same size and alignment, every bit
    // pattern is valid for both, and the borrow is exclusive.
    let s = unsafe { std::slice::from_raw_parts_mut(bits.as_mut_ptr().cast::<i64>(), bits.len()) };
    if s.len() >= cf64::roller_from() && flip_pays() && flip_worth(s) {
        trace!("flip_negatives");
        flip_negatives(s);
        cf64::sort(s);
        flip_negatives(s);
        return;
    }
    cf64::sort(s);
    let neg = s.partition_point(|&x| x < 0);
    s[..neg].reverse();
}

/// Whether the flip runs: on ARM only. Cold, flipped against raw at 300k-3M
/// keys, both x86 cores lose (Ryzen 9 3950X 10 / 13 / 17 cells 1.04-1.16x
/// slower, Core Ultra 9 185H 9 / 10 / 15 cells 1.04-1.17x, none faster):
/// their 18-bit rollercoaster digit already splits the two signs, and the
/// flip adds two passes.
fn flip_pays() -> bool {
    cfg!(target_arch = "aarch64")
}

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
fn flip_negatives(s: &mut [i64]) {
    for x in s.iter_mut() {
        *x ^= ((*x >> 63) as u64 >> 1) as i64;
    }
}

#[cfg(test)] mod tests;
