//! A quicksort whose partition works on whole SIMD registers: 32-bit keys, AVX2 (8 keys
//! per register). For arrays between the SIMD networks (`simd32`) and the sizes where a
//! radix sort costs less; unstable, in place, no buffer.
//!
//! One step: a pivot from a sample; each register is compared with it at once, a table
//! gives the permutation that puts its smaller keys first and the others last, and the
//! register is written at both ends of the free room. No branch on a key. Pieces of at
//! most `NETWORK` keys go to the networks.
//!
//! Idea: the partition by registers with a compress (Bramas, 2017; Blacher et al., vqsort,
//! 2022; x86-simd-sort, Intel, 2022); the two-ended in-place writes as in these.

// Elsewhere than on x86-64 only the fallback is reached, for now.
#![cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]

use super::simd32;

/// Pieces up to this many keys are sorted by the networks (their own limit in the chains).
const NETWORK: usize = simd32::SIMD_MAX;

/// Partitions of a piece before the fallback: twice what even splits take for any length,
/// so that keys chosen against the pivots cost n log n at most.
const DEPTH: u32 = 2 * usize::BITS;

/// Whether this CPU runs the engine.
#[inline]
pub(crate) fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        x86_detected!("avx2") && simd32::available()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Sorts `keys` compared as `k ^ flip` (0: unsigned keys, the sign bit: signed ones).
/// Without AVX2: the standard unstable sort.
pub(crate) fn sort(keys: &mut [u32], flip: u32) {
    #[cfg(target_arch = "x86_64")]
    if available() {
        // SAFETY: AVX2 was detected.
        return unsafe { avx2::quick(keys, flip, DEPTH) };
    }
    fallback(keys, flip);
}

/// The standard sort in the keys' order.
fn fallback(keys: &mut [u32], flip: u32) { keys.sort_unstable_by_key(|k| k ^ flip) }

/// The median of three keys in the order of `k ^ flip`.
fn median(a: u32, b: u32, c: u32, flip: u32) -> u32 {
    let (x, y, z) = (a ^ flip, b ^ flip, c ^ flip);
    (x.max(y).min(x.min(y).max(z))) ^ flip
}

/// A pivot: the median of the medians of three triples spread over `keys` (9 or more).
fn pivot(keys: &[u32], flip: u32) -> u32 {
    let step = keys.len() / 9;
    let at = |i: usize| keys[i * step + step / 2];
    let of = |i: usize| median(at(i), at(i + 1), at(i + 2), flip);
    median(of(0), of(3), of(6), flip)
}

/// For each mask of a register's keys under the pivot: the lanes of these keys, then the
/// lanes of the others.
#[cfg(target_arch = "x86_64")]
static SPLIT: [[u8; 8]; 256] = split_table();

#[cfg(target_arch = "x86_64")]
const fn split_table() -> [[u8; 8]; 256] {
    let mut table = [[0u8; 8]; 256];
    let mut mask = 0;
    while mask < 256 {
        let (mut at, mut bit) = (0, 0);
        while bit < 16 {
            // First the lanes whose bit is set, then the others.
            let (lane, set) = (bit % 8, bit < 8);
            if (mask >> lane & 1 == 1) == set {
                table[mask][at] = lane as u8;
                at += 1;
            }
            bit += 1;
        }
        mask += 1;
    }
    table
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::{fallback, pivot, simd32, NETWORK, SPLIT};
    use std::arch::x86_64::*;

    /// Keys of a register.
    const LANES: usize = 8;

    /// Sorts `keys`; `depth` partitions left before the fallback.
    ///
    /// # Safety
    /// The CPU has AVX2 (the count of a mask's bits needs no instruction of its own: a
    /// table of a byte's counts would do; the compiler picks).
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn quick(mut keys: &mut [u32], flip: u32, mut depth: u32) {
        loop {
            if keys.len() <= NETWORK {
                return if keys.len() > 1 { simd32::sort(keys, flip) };
            }
            if depth == 0 {
                return fallback(keys, flip);
            }
            depth -= 1;
            let p = pivot(keys, flip);
            // SAFETY (both calls): AVX2 (contract); more than `NETWORK` keys.
            let under = unsafe { partition(keys, p, flip, false) };
            if under == 0 {
                // The pivot is the smallest key: those equal to it are in place.
                let equal = unsafe { partition(keys, p, flip, true) };
                keys = &mut keys[equal..];
                continue;
            }
            let (small, large) = keys.split_at_mut(under);
            // The shorter side by a call, the longer one here: a stack of log n calls.
            let (short, long) =
                if small.len() <= large.len() { (small, large) } else { (large, small) };
            // SAFETY: AVX2 (contract).
            unsafe { quick(short, flip, depth) };
            keys = long;
        }
    }

    /// Moves the keys under `pivot` (or equal to it too, with `equal`) to the start of
    /// `keys`, the others after them; returns how many they are.
    ///
    /// # Safety
    /// The CPU has AVX2; `keys` holds two registers or more.
    #[target_feature(enable = "avx2")]
    unsafe fn partition(keys: &mut [u32], pivot: u32, flip: u32, equal: bool) -> usize {
        let n = keys.len();
        assert!(n >= 2 * LANES, "vquick: {} keys", n);
        // Signed compares: the keys' order as that of signed integers.
        let bias = flip ^ (1 << 31);
        let at = keys.as_mut_ptr();
        // SAFETY: every load and store below is of `LANES` keys inside `keys`: `left` and
        // `right` stay within 0..=n, `LANES` apart or more while a register is read; the
        // stores go to the room freed by the keys already read (see the loop).
        unsafe {
            let bias_v = _mm256_set1_epi32(bias as i32);
            let pivot_v = _mm256_set1_epi32((pivot ^ bias) as i32);
            // The lanes of the keys that go first.
            let first = |v: __m256i| {
                let key = _mm256_xor_si256(v, bias_v);
                let over = if equal { _mm256_cmpgt_epi32(key, pivot_v) } else {
                    // Not under the pivot: over it or equal.
                    _mm256_xor_si256(_mm256_cmpgt_epi32(pivot_v, key), _mm256_set1_epi32(-1))
                };
                !(_mm256_movemask_ps(_mm256_castsi256_ps(over)) as usize) & 0xFF
            };
            // The two end registers are kept aside: their places are the first free room.
            let head = _mm256_loadu_si256(at.cast());
            let tail = _mm256_loadu_si256(at.add(n - LANES).cast());
            let (mut left, mut right) = (LANES, n - LANES);
            let (mut small, mut large) = (0, n);
            while right - left >= LANES {
                // Read on the side with less free room: both sides then have a register's
                // room or more (the free room is two registers before the read, three after),
                // so neither store below reaches keys not read yet.
                let v = if left - small <= large - right {
                    left += LANES;
                    _mm256_loadu_si256(at.add(left - LANES).cast())
                } else {
                    right -= LANES;
                    _mm256_loadu_si256(at.add(right).cast())
                };
                let mask = first(v);
                let lanes = _mm256_cvtepu8_epi32(_mm_loadl_epi64(SPLIT[mask].as_ptr().cast()));
                let split = _mm256_permutevar8x32_epi32(v, lanes);
                let count = mask.count_ones() as usize;
                // Its first keys at the start, its last ones at the end: what the two stores
                // write beside them is free room.
                _mm256_storeu_si256(at.add(small).cast(), split);
                small += count;
                _mm256_storeu_si256(at.add(large - LANES).cast(), split);
                large -= LANES - count;
            }
            // Left: the two registers aside and the keys between `left` and `right`, as many
            // as the free places from `small` to `large`: one by one.
            let mut rest = [0u32; 3 * LANES];
            _mm256_storeu_si256(rest.as_mut_ptr().cast(), head);
            _mm256_storeu_si256(rest.as_mut_ptr().add(LANES).cast(), tail);
            let between = right - left;
            let middle = rest.as_mut_ptr().add(2 * LANES);
            std::ptr::copy_nonoverlapping(at.add(left), middle, between);
            debug_assert_eq!(large - small, 2 * LANES + between);
            let (pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &rest[..2 * LANES + between] {
                if ordered(k) < pivot || equal && ordered(k) == pivot {
                    *at.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *at.add(large) = k;
                }
            }
            debug_assert_eq!(small, large);
            small
        }
    }
}

#[cfg(test)] mod tests;
