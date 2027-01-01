//! The split by sign: keys of both signs whose sides are each
//! narrow (their constant low bits dropped) but span about 2^32 together
//! (F16 / BF16 upcasts, Bimodal) sorted side by side: each sign by the u32
//! chain, the negatives then reversed. F16 upcasts 1M-10M 0.31-0.36 of the
//! time, Bimodal 3M 0.68.

use super::as_i32;
use crate::pipelines::devour::devour_sort;

/// Keys from which the split is tried (below, the sample and the pass cost
/// more than they save).
const MIN_KEYS: usize = 1 << 16;

/// Bits of a side's span (constant low bits dropped) at most for the split.
const SIDE_BITS: u32 = 16;

/// Bits of the whole span at or below which the split does not pay (BF16
/// upcasts, grids: 0.6-0.7 ns per key at 1M sorted whole, the split 1.0).
const WHOLE_NARROW: u32 = 16;

/// Sorts the keys by sign when a 64-key spread sample shows narrow sides,
/// the exact statistics read during the partition (no bet: when they say
/// no, the partitioned keys are sorted whole); false when the sample says
/// no (keys unchanged).
pub(super) fn sort(b: &mut [u32]) -> bool {
    if b.len() < MIN_KEYS {
        return false;
    }
    let step = b.len() / 64;
    if !sign_stats((0..64).map(|i| b[i * step])).narrow_sides() {
        return false;
    }
    // The partition changes the order the chain's steps learnt: the keys are
    // sorted here whatever the exact statistics say.
    let st = partition(b);
    if st.narrow_sides() {
        let (n, p) = b.split_at_mut(st.neg);
        devour_sort(n);
        n.reverse();
        devour_sort(p);
    } else {
        let s = as_i32(b);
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
    lo: [u32; 2],
    hi: [u32; 2],
    or: [u32; 2],
    and: [u32; 2],
}

impl SignStats {
    /// Both signs present, each side's span (constant low bits dropped) at
    /// most `SIDE_BITS` and narrower than the whole, the whole wider than
    /// `WHOLE_NARROW`.
    pub(super) fn narrow_sides(&self) -> bool {
        if self.neg == 0 || self.hi[0] < self.lo[0] || self.hi[1] < self.lo[1] {
            return false;
        }
        let bits = |span: u32, varying: u32| {
            let tz = varying.trailing_zeros().min(31);
            32 - (span >> tz).leading_zeros()
        };
        let side = |s: usize| bits(self.hi[s] - self.lo[s], self.or[s] ^ self.and[s]);
        // The whole in the i32 order: from the most negative raw key (as
        // i32) to the largest positive.
        let whole_span = (self.hi[0] as i32).wrapping_sub(self.lo[1] as i32) as u32;
        let whole = bits(whole_span, (self.or[0] | self.or[1]) ^ (self.and[0] & self.and[1]));
        let s = side(0).max(side(1));
        s <= SIDE_BITS && s < whole && whole > WHOLE_NARROW
    }
}

/// Folds `k` into both signs' statistics, masked to a neutral value on the
/// other sign: branchless and in registers (an array indexed by the sign made
/// a store-to-load chain per key: 2 ns per key).
macro_rules! fold_sign {
    (
        $k:expr, $lo0:ident, $hi0:ident, $or0:ident, $and0:ident,
        $lo1:ident, $hi1:ident, $or1:ident, $and1:ident
    ) => {{
        let n = (($k as i32) >> 31) as u32;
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
pub(super) fn sign_stats(keys: impl Iterator<Item = u32>) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let mut neg = 0usize;
    for k in keys {
        let n = fold_sign!(k, lo0, hi0, or0, and0, lo1, hi1, or1, and1);
        neg += (n & 1) as usize;
    }
    SignStats { neg, lo: [lo0, lo1], hi: [hi0, hi1], or: [or0, or1], and: [and0, and1] }
}

/// The negatives moved to the front (branchless: always swap, advance on a
/// negative key; the sign of mixed keys is unpredictable, a branch cost 2 ns
/// per key) and the exact `SignStats` read in the same pass.
fn partition(b: &mut [u32]) -> SignStats {
    let (mut lo0, mut hi0, mut or0, mut and0) = (u32::MAX, 0u32, 0u32, u32::MAX);
    let (mut lo1, mut hi1, mut or1, mut and1) = (u32::MAX, 0u32, 0u32, u32::MAX);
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
