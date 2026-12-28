//! The float steps of the f32 chain, right after its order steps: keys of
//! both signs nearly ordered in the floats' order flipped (`ordered_flip`),
//! signed zeros set aside, integer-valued keys, the split by sign. Each leaves the
//! keys in the float order when it sorts them.

use super::{as_u32, integers, is_top, ordered_flip, sort_bits, sorted_in_float_order, split};

/// Below this many keys the signed zeros are set aside (from 4096 the
/// chain's heavy path does better: Zeros +- 10k 1.09, Sparse 90 % 1.31).
const ZEROS_ASIDE_MAX: usize = 4096;

/// Signed zeros among the 64 sample keys from which they are set aside (one
/// in 8).
const SAMPLE_ZEROS: usize = 8;

/// The float steps; true when one of them sorted the keys. On the whole
/// slice only: a part the chain sorts again keeps the i32 order. The steps that sort on
/// this thread serve the chain's own engines: only if they follow (`own`).
pub(super) fn float_steps(a: &mut [i32], own: bool) -> bool {
    if !is_top(a) {
        return false;
    }
    let u = as_u32(a);
    let sorted =
        ordered_flip(u) || (own && (zeros_aside(u) || integers::sort(u) || split::sort(u)));
    if sorted {
        sorted_in_float_order();
    }
    sorted
}

/// Keys whose 64-key spread sample holds at least `SAMPLE_ZEROS` signed
/// zeros: one pass counts the zeros and compacts the other keys, those are
/// sorted, then the zeros written between the negatives and the positives
/// (-0.0 then +0.0). Zeros +- 1k: 0.41 of the time. NaNs stay with the keys
/// (set aside too, 5 % of them cost 1.23 times). A sample wrong about the
/// zeros costs that pass only.
pub(super) fn zeros_aside(u: &mut [u32]) -> bool {
    let n = u.len();
    if !(64..ZEROS_ASIDE_MAX).contains(&n) {
        return false;
    }
    let step = n / 64;
    let is_zero = |k: u32| k << 1 == 0;
    if (0..64).filter(|&i| is_zero(u[i * step])).count() < SAMPLE_ZEROS {
        return false;
    }
    let (mut neg_zeros, mut pos_zeros) = (0usize, 0usize);
    let mut r = 0;
    for j in 0..n {
        let k = u[j];
        if is_zero(k) {
            neg_zeros += (k >> 31) as usize;
            pos_zeros += 1 - (k >> 31) as usize;
        } else {
            u[r] = k;
            r += 1;
        }
    }
    sort_bits(&mut u[..r]);
    // The positives (after the negatives) moved right, the zeros written.
    let negs = u[..r].partition_point(|&k| total_order_negative(k));
    u.copy_within(negs..r, negs + neg_zeros + pos_zeros);
    u[negs..negs + neg_zeros].fill(0x8000_0000);
    u[negs + neg_zeros..negs + neg_zeros + pos_zeros].fill(0);
    true
}

/// A key before -0.0 in the total order: a negative float or a negative NaN.
#[inline(always)]
fn total_order_negative(k: u32) -> bool { k >> 31 == 1 }
