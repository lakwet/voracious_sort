//! Rank sort of tiny arrays of one-byte keys (8-bit types).
//!
//! The final position of a key is its rank: the number of keys smaller than
//! it, plus the equal keys at a smaller index (so that equal keys get
//! distinct ranks). The ranks of 16 keys are counted at once: every key is
//! compared with a block of 16 keys held in one vector register (the lane
//! loops below are written for the compiler to vectorise: NEON, SSE2), then
//! each key is written at its rank. n²/16 compares without a branch: on
//! tiny arrays, less than a sorting network's compare-exchanges or the byte
//! counting sort's fixed cost (a 256-entry table to clear, sum and walk).
#![cfg_attr(not(feature = "ab"), allow(dead_code))] // a trial until measured

/// Keys per block: one 128-bit register of bytes (NEON, SSE2).
const LANES: usize = 16;
/// Largest length: a rank must fit in a byte.
pub(crate) const RANK_MAX: usize = 1 << u8::BITS;

/// Sorts at most `RANK_MAX` keys in place, in the unsigned order of the keys
/// XOR `flip` (0: u8; the sign bit: i8).
pub(crate) fn rank_sort(keys: &mut [u8], flip: u8) {
    let n = keys.len();
    debug_assert!(n <= RANK_MAX);
    if n < 2 {
        return;
    }
    let mut flat = [u8::MAX; RANK_MAX];
    for (f, &k) in flat.iter_mut().zip(keys.iter()) {
        *f = k ^ flip;
    }
    let mut rank = [0u8; RANK_MAX];
    for (b, r) in rank.chunks_exact_mut(LANES).take(n.div_ceil(LANES)).enumerate() {
        let start = b * LANES;
        let mut block = [0u8; LANES];
        block.copy_from_slice(&flat[start..start + LANES]);
        r.copy_from_slice(&block_ranks(&flat[..n], start, &block));
    }
    let mut out = [0u8; RANK_MAX];
    for (&k, &r) in flat[..n].iter().zip(rank[..n].iter()) {
        out[r as usize] = k;
    }
    for (k, &o) in keys.iter_mut().zip(out.iter()) {
        *k = o ^ flip;
    }
}

/// Ranks of the 16 keys `block` = `keys[start..start + 16]` (padded with the
/// largest key past the end; their ranks are not used).
#[inline(always)]
fn block_ranks(keys: &[u8], start: usize, block: &[u8; LANES]) -> [u8; LANES] {
    let end = (start + LANES).min(keys.len());
    // Keys before the block (smaller index): smaller or equal ones first.
    let mut r = count(&keys[..start], block, |x, y| x <= y);
    // Keys after the block: smaller ones only.
    let after = count(&keys[end..], block, |x, y| x < y);
    add(&mut r, &after);
    // Keys inside the block: smaller, or equal at a smaller lane.
    for (j, &x) in keys[start..end].iter().enumerate() {
        for (l, (r, &y)) in r.iter_mut().zip(block.iter()).enumerate() {
            *r = r.wrapping_add((x < y || (x == y && j < l)) as u8);
        }
    }
    r
}

/// For each lane, how many keys `x` of `keys` satisfy `before(x, lane key)`;
/// two accumulators, so consecutive keys do not wait on the same add.
#[inline(always)]
fn count(keys: &[u8], block: &[u8; LANES], before: impl Fn(u8, u8) -> bool) -> [u8; LANES] {
    let (mut r0, mut r1) = ([0u8; LANES], [0u8; LANES]);
    let mut pairs = keys.chunks_exact(2);
    for p in &mut pairs {
        for l in 0..LANES {
            r0[l] = r0[l].wrapping_add(before(p[0], block[l]) as u8);
            r1[l] = r1[l].wrapping_add(before(p[1], block[l]) as u8);
        }
    }
    for &x in pairs.remainder() {
        for l in 0..LANES {
            r0[l] = r0[l].wrapping_add(before(x, block[l]) as u8);
        }
    }
    add(&mut r0, &r1);
    r0
}

#[inline(always)]
fn add(r: &mut [u8; LANES], other: &[u8; LANES]) {
    for (r, &o) in r.iter_mut().zip(other.iter()) {
        *r = r.wrapping_add(o);
    }
}
