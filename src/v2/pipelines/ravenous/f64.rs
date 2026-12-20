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
//! 4. the i64 chain on the raw bits, the negative block reversed.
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
/// matching end).
fn raw_i64_chain(arr: &mut [f64]) {
    let bits = f64_bits::bits(arr);
    // SAFETY: u64 and i64 have the same size and alignment, every bit
    // pattern is valid for both, and the borrow is exclusive.
    let s = unsafe { std::slice::from_raw_parts_mut(bits.as_mut_ptr().cast::<i64>(), bits.len()) };
    crate::v2::pipelines::devour::devour_sort(s);
    let neg = s.partition_point(|&x| x < 0);
    s[..neg].reverse();
}

#[cfg(test)] mod tests;
