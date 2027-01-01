//! The float steps of the f64 chain, right after its order steps (as the
//! f32 chain's): keys of both signs nearly ordered in the floats' order
//! flipped (`ordered_flip`), signed zeros set aside, integer-valued keys and grids
//! (`detect64`), the split by sign, the flip of the negatives (ARM with 4
//! KiB pages). Each leaves the keys in the float order when it sorts them.

use super::{
    as_f64, as_i64, as_u64, flip_step, is_top, ordered_flip, sort_bits, sorted_in_float_order,
    split,
};
use crate::detectors::special::floats::detect64;
use crate::pipelines::devour::chain64::cf64;
use crate::pipelines::ravenous::f64_bits;

/// Up to this many keys the signed zeros are set aside: all those of the light chain, over which
/// the heavy values are looked for. 5000 keys, half of them zeros: 0.31 of the time (i5-4690K),
/// 0.36 (Core Ultra 185H, Apple M2).
const ZEROS_ASIDE_MAX: usize = cf64::LIGHT_MAX;

/// Signed zeros among the 64 sample keys from which they are set aside (one
/// in 8, as f32).
const SAMPLE_ZEROS: usize = 8;

/// The float steps; true when one of them sorted the keys. On the whole
/// slice of raw bits only: a part the chain sorts again keeps the i64 order. The flip of
/// the negatives serves the chain's own engine of large arrays: only if it follows (`own`).
pub(super) fn float_steps(a: &mut [i64], own: bool) -> bool {
    if !is_top(a) {
        return false;
    }
    let u = as_u64(a);
    let sorted = ordered_flip(as_i64(u))
        || zeros_aside(u)
        || integers(u)
        || split::sort(u)
        || (own && flip_step(as_i64(u)));
    if sorted {
        sorted_in_float_order();
    }
    sorted
}

/// Integer-valued keys and power-of-two grids spanning at most 256 values
/// (`detect64`: verified before anything is written), then the signed zeros
/// in their order.
fn integers(u: &mut [u64]) -> bool {
    let f = as_f64(u);
    if !detect64(f) {
        return false;
    }
    trace!("float_detect");
    f64_bits::order_signed_zeros(f);
    true
}

/// Keys whose 64-key spread sample holds at least `SAMPLE_ZEROS` signed
/// zeros, of both signs: one pass counts the zeros and compacts the other
/// keys, those are sorted, then the zeros written between the negatives and
/// the positives (-0.0 then +0.0). NaNs stay with the keys. A sample wrong
/// about the zeros costs that pass only. Zeros of one sign are one value,
/// which the chain's few-values and heavy steps take (set aside, Sparse 90 %
/// 1000-3000 keys 1.08-1.18x slower on the Snapdragon X); the two signs of
/// zero sit at both ends of the raw bits read as i64, which only a float
/// step brings together (Zeros +- 500-3000: 1.44-3.0x faster).
pub(super) fn zeros_aside(u: &mut [u64]) -> bool {
    let n = u.len();
    if !(64..=ZEROS_ASIDE_MAX).contains(&n) {
        return false;
    }
    let step = n / 64;
    let is_zero = |k: u64| k << 1 == 0;
    let (mut neg, mut pos) = (0usize, 0usize);
    for i in 0..64 {
        let k = u[i * step];
        neg += (k == 1 << 63) as usize;
        pos += (k == 0) as usize;
    }
    if neg + pos < SAMPLE_ZEROS || neg == 0 || pos == 0 {
        return false;
    }
    trace!("zeros_aside");
    let (mut neg_zeros, mut pos_zeros) = (0usize, 0usize);
    let mut r = 0;
    for j in 0..n {
        let k = u[j];
        if is_zero(k) {
            neg_zeros += (k >> 63) as usize;
            pos_zeros += 1 - (k >> 63) as usize;
        } else {
            u[r] = k;
            r += 1;
        }
    }
    sort_bits(&mut u[..r]);
    // The positives (after the negatives) moved right, the zeros written.
    let negs = u[..r].partition_point(|&k| k >> 63 == 1);
    u.copy_within(negs..r, negs + neg_zeros + pos_zeros);
    u[negs..negs + neg_zeros].fill(1 << 63);
    u[negs + neg_zeros..negs + neg_zeros + pos_zeros].fill(0);
    true
}
