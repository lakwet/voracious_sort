//! Rank sort of tiny arrays of one-byte keys (8-bit types).
//!
//! The final position of a key is its rank: the number of keys smaller than
//! it, plus the equal keys at a smaller index (so that equal keys get
//! distinct ranks). The ranks of 16 keys are counted at once: one vector
//! register holds a block of 16 keys, every key of the array is broadcast
//! and compared with the block, and the compare masks are summed lane by
//! lane. Then each key is written at its rank: n²/16 compares without a
//! branch, against a sorting network's compare-exchanges or the byte
//! counting sort's fixed cost (a 256-entry table to clear, sum and walk).
//!
//! The kernel uses explicit vector code (NEON, SSE2: both in the baseline of
//! their architecture), not loops left to the compiler: written as plain
//! lane loops, the compiler vectorised along the keys instead of the lanes
//! (a horizontal sum per lane), and turned the `||` / `&&` of the in-block
//! order into branches (10-36 ns per key on the Surface, by the data).
#![cfg_attr(not(feature = "ab"), allow(dead_code))] // a trial until measured

use std::convert::TryInto;

/// Keys per block: one 128-bit register of bytes (NEON, SSE2).
const LANES: usize = 16;
/// Largest length: a rank must fit in a byte.
pub(crate) const RANK_MAX: usize = 1 << u8::BITS;

/// Lane numbers, for the order of equal keys inside a block.
const LANE: [u8; LANES] = {
    let mut lane = [0u8; LANES];
    let mut l = 0;
    while l < LANES {
        lane[l] = l as u8;
        l += 1;
    }
    lane
};

/// Sorts at most `RANK_MAX` keys in place, in the unsigned order of the keys
/// XOR `flip` (0: u8; the sign bit: i8). With `guard`, ascending and
/// descending keys first.
pub(crate) fn rank_sort(keys: &mut [u8], flip: u8, guard: bool) {
    // Dev only (`AB_RANK8K`): the order guard read straight from the keys.
    #[cfg(feature = "ab")]
    let on_keys = crate::v2::pipelines::devour::AB_RANK8K.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(feature = "ab"))]
    let on_keys = false;
    rank_sort_with(keys, flip, guard, on_keys);
}

/// `rank_sort`; `on_keys`: the order guard on the keys themselves (from 17
/// keys), before the padded copy.
pub(crate) fn rank_sort_with(keys: &mut [u8], flip: u8, guard: bool, on_keys: bool) {
    // Dev only (`AB_RANK8A`): the same code compiled with AVX2 (its byte
    // broadcast is one instruction, SSE2's a chain of shuffles).
    #[cfg(all(feature = "ab", target_arch = "x86_64", not(target_feature = "avx2")))]
    if crate::v2::pipelines::devour::AB_RANK8A.load(std::sync::atomic::Ordering::Relaxed)
        && std::arch::is_x86_feature_detected!("avx2")
    {
        // SAFETY: the CPU has AVX2 (detected at run time).
        return unsafe { rank_sort_avx2(keys, flip, guard, on_keys) };
    }
    rank_sort_body(keys, flip, guard, on_keys);
}

/// Dev only: `rank_sort` compiled with AVX2.
#[cfg(all(feature = "ab", target_arch = "x86_64", not(target_feature = "avx2")))]
#[target_feature(enable = "avx2")]
unsafe fn rank_sort_avx2(keys: &mut [u8], flip: u8, guard: bool, on_keys: bool) {
    rank_sort_body(keys, flip, guard, on_keys);
}

#[inline(always)]
fn rank_sort_body(keys: &mut [u8], flip: u8, guard: bool, on_keys: bool) {
    let n = keys.len();
    debug_assert!(n <= RANK_MAX);
    if n < 2 {
        return;
    }
    // On the keys: no padded copy filled for an ordered input, and loads of
    // keys stored long before (the copy's loads follow its own stores).
    let on_keys = guard && on_keys && n > LANES;
    if on_keys {
        if monotone_keys::<Simd>(keys, flip, false) {
            return;
        }
        if monotone_keys::<Simd>(keys, flip, true) {
            keys.reverse();
            return;
        }
    }
    // Padded with the largest key: never smaller than a real key, and equal
    // to one only at a larger index; one block more for the order scan's
    // shifted loads.
    let mut flat = [u8::MAX; RANK_MAX + LANES];
    for (f, &k) in flat.iter_mut().zip(keys.iter()) {
        *f = k ^ flip;
    }
    if guard && !on_keys {
        if monotone::<Simd>(&flat, n, false) {
            return;
        }
        if monotone::<Simd>(&flat, n, true) {
            keys.reverse();
            return;
        }
    }
    let mut rank = [0u8; RANK_MAX];
    for start in (0..n).step_by(LANES) {
        block_ranks::<Simd>(&flat, n, start, &mut rank);
    }
    let mut out = [0u8; RANK_MAX];
    for (&k, &r) in flat[..n].iter().zip(rank.iter()) {
        out[r as usize] = k;
    }
    for (k, &o) in keys.iter_mut().zip(out.iter()) {
        *k = o ^ flip;
    }
}

/// Whether no neighbour pair of `flat[..n]` goes against the order (up
/// when `down`, else down): 16 pairs per compare, the pairs past the end
/// masked off, and an exit at the first block that has one (random keys:
/// the first block).
#[inline(always)]
fn monotone<V: Bytes16>(flat: &[u8; RANK_MAX + LANES], n: usize, down: bool) -> bool {
    let lane = V::load(&LANE);
    for start in (0..n - 1).step_by(LANES) {
        // The next keys by a shift of two block loads: a load at `start + 1`
        // would straddle the stores that just filled `flat` (no forwarding
        // from two stores: a stall of the order of the whole scan).
        let a = V::load(flat[start..start + LANES].try_into().unwrap());
        let next = V::load(flat[start + LANES..start + 2 * LANES].try_into().unwrap());
        let b = a.next(next);
        let pairs = (n - 1 - start).min(u8::MAX as usize) as u8;
        let against = if down { b.gt(a) } else { a.gt(b) };
        if V::any(against.and(V::splat(pairs).gt(lane))) {
            return false;
        }
    }
    true
}

/// Dev only (`AB_RANK8K`): `monotone` on the keys (more than 16): pairs
/// `(k[i], k[i + 1])` 16 at a time by two overlapping loads, the last block
/// moved back to end at the last pair (some pairs read twice).
#[inline(always)]
fn monotone_keys<V: Bytes16>(keys: &[u8], flip: u8, down: bool) -> bool {
    let n = keys.len();
    debug_assert!(n > LANES);
    let f = V::count(flip);
    let last = n - 1 - LANES;
    let mut start = 0;
    loop {
        let s = start.min(last);
        let a = V::load(keys[s..s + LANES].try_into().unwrap()).xor(f);
        let b = V::load(keys[s + 1..s + 1 + LANES].try_into().unwrap()).xor(f);
        if V::any(if down { b.gt(a) } else { a.gt(b) }) {
            return false;
        }
        if s == last {
            return true;
        }
        start += LANES;
    }
}

/// The ranks of the block `flat[start..start + 16]` into `rank`.
#[inline(always)]
fn block_ranks<V: Bytes16>(
    flat: &[u8; RANK_MAX + LANES],
    n: usize,
    start: usize,
    rank: &mut [u8; RANK_MAX],
) {
    let end = (start + LANES).min(n);
    let block: &[u8; LANES] = flat[start..start + LANES].try_into().unwrap();
    let y = V::load(block);
    // Keys before the block (smaller index): smaller or equal, that is all
    // of them but the greater ones.
    let greater = count::<V>(&flat[..start], |x| x.gt(y));
    // Keys after the block: smaller ones only.
    let smaller = count::<V>(&flat[end..n], |x| y.gt(x));
    // Keys inside the block: smaller, or equal at a smaller lane.
    let lane = V::load(&LANE);
    let mut inside = V::count(0);
    for (j, &x) in block.iter().enumerate() {
        let x = V::splat(x);
        let tie = x.eq(y).and(lane.gt(V::splat(j as u8)));
        inside = inside.sub(y.gt(x).or(tie));
    }
    let r = V::count(start as u8).sub(greater).add(smaller).add(inside);
    r.store((&mut rank[start..start + LANES]).try_into().unwrap());
}

/// For each lane, how many keys of `keys` set the lane of `mask(key)`; two
/// accumulators, so consecutive keys do not wait on the same subtract.
#[inline(always)]
fn count<V: Bytes16>(keys: &[u8], mask: impl Fn(V) -> V) -> V {
    let (mut c0, mut c1) = (V::count(0), V::count(0));
    let mut pairs = keys.chunks_exact(2);
    for p in &mut pairs {
        c0 = c0.sub(mask(V::splat(p[0])));
        c1 = c1.sub(mask(V::splat(p[1])));
    }
    if let [x] = pairs.remainder() {
        c0 = c0.sub(mask(V::splat(*x)));
    }
    c0.add(c1)
}

/// 16 bytes in a vector register, compared in the unsigned order of the
/// keys. A mask lane is all ones (-1: subtracting it adds 1) or zero.
trait Bytes16: Copy {
    fn load(keys: &[u8; LANES]) -> Self;
    /// A key in every lane.
    fn splat(key: u8) -> Self;
    /// A count (or zero) in every lane, as is: `splat` maps a key to the
    /// order of `gt`, which may change its bits (SSE2).
    fn count(c: u8) -> Self;
    fn gt(self, other: Self) -> Self;
    fn eq(self, other: Self) -> Self;
    fn and(self, other: Self) -> Self;
    fn or(self, other: Self) -> Self;
    /// Bits XOR (with a `count`: the keys' codec flip).
    fn xor(self, other: Self) -> Self;
    fn add(self, other: Self) -> Self;
    fn sub(self, other: Self) -> Self;
    fn store(self, out: &mut [u8; LANES]);
    /// Whether some lane is not zero.
    fn any(v: Self) -> bool;
    /// Lanes 1-15 of `self`, then lane 0 of `next`.
    fn next(self, next: Self) -> Self;
}

#[cfg(target_arch = "aarch64")]
type Simd = neon::Bytes;
#[cfg(target_arch = "x86_64")]
type Simd = sse2::Bytes;
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
type Simd = scalar::Bytes;

/// NEON: unsigned byte compares.
#[cfg(target_arch = "aarch64")]
mod neon {
    use super::{Bytes16, LANES};
    use std::arch::aarch64::*;

    #[derive(Clone, Copy)]
    pub(super) struct Bytes(uint8x16_t);

    // SAFETY (every block below): NEON is in the aarch64 baseline; loads and
    // stores go through references to 16 bytes.
    #[allow(unused_unsafe)]
    impl Bytes16 for Bytes {
        #[inline(always)]
        fn load(keys: &[u8; LANES]) -> Self {
            Self(unsafe { vld1q_u8(keys.as_ptr()) })
        }
        #[inline(always)]
        fn splat(key: u8) -> Self {
            Self(unsafe { vdupq_n_u8(key) })
        }
        #[inline(always)]
        fn count(c: u8) -> Self {
            Self::splat(c)
        }
        #[inline(always)]
        fn gt(self, other: Self) -> Self {
            Self(unsafe { vcgtq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn eq(self, other: Self) -> Self {
            Self(unsafe { vceqq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn and(self, other: Self) -> Self {
            Self(unsafe { vandq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn or(self, other: Self) -> Self {
            Self(unsafe { vorrq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            Self(unsafe { veorq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            Self(unsafe { vaddq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn sub(self, other: Self) -> Self {
            Self(unsafe { vsubq_u8(self.0, other.0) })
        }
        #[inline(always)]
        fn store(self, out: &mut [u8; LANES]) {
            unsafe { vst1q_u8(out.as_mut_ptr(), self.0) }
        }
        #[inline(always)]
        fn any(v: Self) -> bool {
            unsafe { vmaxvq_u8(v.0) != 0 }
        }
        #[inline(always)]
        fn next(self, next: Self) -> Self {
            Self(unsafe { vextq_u8(self.0, next.0, 1) })
        }
    }
}

/// SSE2: its byte compare is signed, so keys and lane numbers are held XOR
/// the sign bit (unsigned order = signed order of the flipped bytes).
#[cfg(target_arch = "x86_64")]
mod sse2 {
    use super::{Bytes16, LANES};
    use std::arch::x86_64::*;

    #[derive(Clone, Copy)]
    pub(super) struct Bytes(__m128i);

    const SIGN: i8 = i8::MIN;

    // SAFETY (every block below): SSE2 is in the x86_64 baseline; loads and
    // stores go through references to 16 bytes (unaligned forms).
    #[allow(unused_unsafe)]
    impl Bytes16 for Bytes {
        #[inline(always)]
        fn load(keys: &[u8; LANES]) -> Self {
            unsafe {
                let v = _mm_loadu_si128(keys.as_ptr().cast());
                Self(_mm_xor_si128(v, _mm_set1_epi8(SIGN)))
            }
        }
        #[inline(always)]
        fn splat(key: u8) -> Self {
            Self(unsafe { _mm_set1_epi8(key as i8 ^ SIGN) })
        }
        #[inline(always)]
        fn count(c: u8) -> Self {
            Self(unsafe { _mm_set1_epi8(c as i8) })
        }
        #[inline(always)]
        fn gt(self, other: Self) -> Self {
            Self(unsafe { _mm_cmpgt_epi8(self.0, other.0) })
        }
        #[inline(always)]
        fn eq(self, other: Self) -> Self {
            Self(unsafe { _mm_cmpeq_epi8(self.0, other.0) })
        }
        #[inline(always)]
        fn and(self, other: Self) -> Self {
            Self(unsafe { _mm_and_si128(self.0, other.0) })
        }
        #[inline(always)]
        fn or(self, other: Self) -> Self {
            Self(unsafe { _mm_or_si128(self.0, other.0) })
        }
        #[inline(always)]
        fn xor(self, other: Self) -> Self {
            Self(unsafe { _mm_xor_si128(self.0, other.0) })
        }
        #[inline(always)]
        fn add(self, other: Self) -> Self {
            Self(unsafe { _mm_add_epi8(self.0, other.0) })
        }
        #[inline(always)]
        fn sub(self, other: Self) -> Self {
            Self(unsafe { _mm_sub_epi8(self.0, other.0) })
        }
        #[inline(always)]
        fn store(self, out: &mut [u8; LANES]) {
            unsafe { _mm_storeu_si128(out.as_mut_ptr().cast(), self.0) }
        }
        #[inline(always)]
        fn any(v: Self) -> bool {
            unsafe { _mm_movemask_epi8(v.0) != 0 }
        }
        #[inline(always)]
        fn next(self, next: Self) -> Self {
            Self(unsafe { _mm_or_si128(_mm_srli_si128(self.0, 1), _mm_slli_si128(next.0, 15)) })
        }
    }
}

/// Other architectures: the same lanes in an array.
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
mod scalar {
    use super::{Bytes16, LANES};

    #[derive(Clone, Copy)]
    pub(super) struct Bytes([u8; LANES]);

    impl Bytes {
        #[inline(always)]
        fn map(self, other: Self, f: impl Fn(u8, u8) -> u8) -> Self {
            Self(core::array::from_fn(|l| f(self.0[l], other.0[l])))
        }
    }

    impl Bytes16 for Bytes {
        fn load(keys: &[u8; LANES]) -> Self {
            Self(*keys)
        }
        fn splat(key: u8) -> Self {
            Self([key; LANES])
        }
        fn count(c: u8) -> Self {
            Self::splat(c)
        }
        fn gt(self, other: Self) -> Self {
            self.map(other, |x, y| if x > y { u8::MAX } else { 0 })
        }
        fn eq(self, other: Self) -> Self {
            self.map(other, |x, y| if x == y { u8::MAX } else { 0 })
        }
        fn and(self, other: Self) -> Self {
            self.map(other, |x, y| x & y)
        }
        fn or(self, other: Self) -> Self {
            self.map(other, |x, y| x | y)
        }
        fn xor(self, other: Self) -> Self {
            self.map(other, |x, y| x ^ y)
        }
        fn add(self, other: Self) -> Self {
            self.map(other, u8::wrapping_add)
        }
        fn sub(self, other: Self) -> Self {
            self.map(other, u8::wrapping_sub)
        }
        fn store(self, out: &mut [u8; LANES]) {
            *out = self.0;
        }
        fn any(v: Self) -> bool {
            v.0 != [0; LANES]
        }
        fn next(self, next: Self) -> Self {
            Self(core::array::from_fn(|l| if l + 1 < LANES { self.0[l + 1] } else { next.0[0] }))
        }
    }
}
