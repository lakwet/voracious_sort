//! The split by sign (Axelle's idea, from the f32 chain): keys of both signs
//! whose sides are each narrow (their constant low bits dropped) but span
//! much more together (the raw bits of both signs cover the whole 64-bit
//! range): each sign sorted by the u64 chain, the negatives then reversed.

use super::as_i64;
use crate::v2::pipelines::devour::devour_sort;

/// Keys from which the split is tried (the f32 chain's bound: below, the
/// sample and the pass cost more than they save).
const MIN_KEYS: usize = 1 << 16;

/// Bits of a side's span (constant low bits dropped) at most for the split:
/// f32's 16 (the passes a side needs depend on its bits, not on the key's
/// width). Cold, 1 round, against no split: F16 / BF16 upcasts of both signs
/// 100k-3M 1.9-2.7x faster (Ryzen 9 3950X), 2.3-4.2x (Snapdragon X); up to
/// 32 bits the F32 upcasts join and lose (1.04-1.24x on the Ryzen); up to 48
/// Bimodal gains there (1.13-1.23x) but the F32 upcasts still lose.
const SIDE_BITS: u32 = 16;

/// Bits of the whole span at or below which the split does not pay (f32's
/// 16: the chain sorts so narrow keys in two byte passes anyway).
const WHOLE_NARROW: u32 = 16;

/// Sorts the keys by sign when a 64-key spread sample shows narrow sides,
/// the exact statistics read during the partition (no bet: when they say
/// no, the partitioned keys are sorted whole); false when the sample says
/// no (keys unchanged).
pub(super) fn sort(b: &mut [u64]) -> bool {
    if b.len() < MIN_KEYS {
        return false;
    }
    let step = b.len() / 64;
    if !sign_stats((0..64).map(|i| b[i * step])).narrow_sides() {
        return false;
    }
    trace!("split_sign");
    // The partition changes the order the chain's steps learnt: the keys are
    // sorted here whatever the exact statistics say.
    let st = partition(b);
    if st.narrow_sides() {
        let (n, p) = b.split_at_mut(st.neg);
        devour_sort(n);
        n.reverse();
        devour_sort(p);
    } else {
        let s = as_i64(b);
        devour_sort(s);
        let neg = s.partition_point(|&x| x < 0);
        s[..neg].reverse();
    }
    true
}

/// Per sign (0 positive, 1 negative) the smallest and largest raw key, the
/// OR and AND of the keys; the negatives' count.
pub(super) struct SignStats {
    neg: usize,
    lo: [u64; 2],
    hi: [u64; 2],
    or: [u64; 2],
    and: [u64; 2],
}

impl SignStats {
    /// Both signs present, each side's span (constant low bits dropped) at
    /// most `SIDE_BITS` and narrower than the whole, the whole wider than
    /// `WHOLE_NARROW`.
    pub(super) fn narrow_sides(&self) -> bool {
        if self.neg == 0 || self.hi[0] < self.lo[0] || self.hi[1] < self.lo[1] {
            return false;
        }
        let bits = |span: u64, varying: u64| {
            let tz = varying.trailing_zeros().min(63);
            64 - (span >> tz).leading_zeros()
        };
        let side = |s: usize| bits(self.hi[s] - self.lo[s], self.or[s] ^ self.and[s]);
        // The whole in the i64 order: from the most negative raw key (as
        // i64) to the largest positive.
        let whole_span = (self.hi[0] as i64).wrapping_sub(self.lo[1] as i64) as u64;
        let whole = bits(whole_span, (self.or[0] | self.or[1]) ^ (self.and[0] & self.and[1]));
        let s = side(0).max(side(1));
        s <= SIDE_BITS && s < whole && whole > WHOLE_NARROW
    }
}

/// Folds `k` into both signs' statistics, masked to a neutral value on the
/// other sign: branchless and in registers (as the f32 split).
macro_rules! fold_sign {
    ($k:expr, $lo0:ident, $hi0:ident, $or0:ident, $and0:ident,
     $lo1:ident, $hi1:ident, $or1:ident, $and1:ident) => {{
        let n = (($k as i64) >> 63) as u64;
        let p = !n;
        $lo0 = $lo0.min($k | n);
        $hi0 = $hi0.max($k & p);
        $or0 |= $k & p;
        $and0 &= $k | n;
        $lo1 = $lo1.min($k | p);
        $hi1 = $hi1.max($k & n);
        $or1 |= $k & n;
        $and1 &= $k | p;
        n
    }};
}

/// `SignStats` of a sample.
pub(super) fn sign_stats(keys: impl Iterator<Item = u64>) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u64::MAX, 0u64, 0u64, u64::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u64::MAX, 0u64, 0u64, u64::MAX);
    let mut neg = 0usize;
    for k in keys {
        let n = fold_sign!(k, lo0, hi0, or0, and0, lo1, hi1, or1, and1);
        neg += (n & 1) as usize;
    }
    SignStats { neg, lo: [lo0, lo1], hi: [hi0, hi1], or: [or0, or1], and: [and0, and1] }
}

/// The negatives moved to the front (branchless: always swap, advance on a
/// negative key) and the exact `SignStats` read in the same pass.
fn partition(b: &mut [u64]) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u64::MAX, 0u64, 0u64, u64::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u64::MAX, 0u64, 0u64, u64::MAX);
    let mut i = 0;
    for j in 0..b.len() {
        let k = b[j];
        let n = fold_sign!(k, lo0, hi0, or0, and0, lo1, hi1, or1, and1);
        b[j] = b[i];
        b[i] = k;
        i += (n & 1) as usize;
    }
    SignStats { neg: i, lo: [lo0, lo1], hi: [hi0, hi1], or: [or0, or1], and: [and0, and1] }
}
