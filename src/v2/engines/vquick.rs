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

/// Pieces up to this many keys are sorted by the networks: their own limit in the chains;
/// with 64, 128 or 256 the sort is slower at every size (Core Ultra 185H: x1.03 to x1.3).
const NETWORK: usize = simd32::SIMD_MAX;

/// Keys of the buffer on the stack through which small pieces are partitioned (64 KiB).
const ROOM: usize = 16384;

/// The largest piece partitioned through the buffer, and the largest one left to one
/// network then: with 4096 and 128 the sort takes x0.89 of its time with the networks from
/// 512 keys (Core Ultra 185H, cold, 500 keys to 10M); 1024 and blocks of 64 are slower.
const TOP: usize = 4096;
const BLOCK: usize = 128;

/// Trial switches (feature `ab`): `VQ_TOP`, the largest piece partitioned through the
/// buffer instead of `TOP` (0: none, the networks from `NETWORK` keys); `VQ_BLOCK`, the
/// largest piece left to one network then, instead of `BLOCK`.
fn trial(name: &str, default: usize) -> usize {
    #[cfg(feature = "ab")]
    {
        std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
    }
    #[cfg(not(feature = "ab"))]
    {
        let _ = name;
        default
    }
}

/// Partitions of a piece before the fallback: twice what even splits take for any length,
/// so that keys chosen against the pivots cost n log n at most.
const DEPTH: u32 = 2 * usize::BITS;

/// Whether this CPU runs the engine.
#[inline]
pub(crate) fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // The count of a mask's bits is one instruction with POPCNT (every CPU with AVX2 has
        // it, but it is a feature of its own: asked too).
        x86_detected!("avx2") && x86_detected!("popcnt") && simd32::available()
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
        let mut room = std::mem::MaybeUninit::<[u32; ROOM]>::uninit();
        // SAFETY: AVX2 and POPCNT were detected; `room` holds `ROOM` keys.
        return unsafe { avx2::quick(keys, flip, DEPTH, room.as_mut_ptr().cast()) };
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
    use super::{fallback, pivot, simd32, trial, NETWORK, ROOM, SPLIT};
    use std::arch::x86_64::*;

    /// Keys of a register.
    const LANES: usize = 8;
    /// Registers read at once on one side: their loads and compares do not wait for one
    /// another.
    const ROUND: usize = 4;
    /// Keys of a round.
    const U: usize = ROUND * LANES;

    /// Sorts `keys`; `depth` partitions left before the fallback.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT (`available`).
    #[target_feature(enable = "avx2,popcnt")]
    pub(super) unsafe fn quick(mut keys: &mut [u32], flip: u32, mut depth: u32, room: *mut u32) {
        static TOP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        static BLOCK: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let top = (*TOP.get_or_init(|| trial("VQ_TOP", super::TOP))).min(ROOM);
        let block = (*BLOCK.get_or_init(|| trial("VQ_BLOCK", super::BLOCK))).clamp(16, 512);
        loop {
            if keys.len() <= top {
                // SAFETY: AVX2 and POPCNT (contract); `room` holds `ROOM` keys or more.
                return unsafe { small(keys, flip, depth, room, block) };
            }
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
            unsafe { quick(short, flip, depth, room) };
            keys = long;
        }
    }

    /// `quick` for a piece of at most `ROOM` keys: partitioned through `room`, down to
    /// pieces of `block` keys or fewer, each sorted by one network.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `room` holds `ROOM` keys or more, `keys` no more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn small(mut keys: &mut [u32], flip: u32, mut depth: u32, room: *mut u32, block: usize) {
        loop {
            if keys.len() <= block {
                return if keys.len() > 1 { simd32::sort(keys, flip) };
            }
            if depth == 0 {
                return fallback(keys, flip);
            }
            depth -= 1;
            let p = pivot(keys, flip);
            // SAFETY (both calls): the contract.
            let under = unsafe { through(keys, p, flip, false, room) };
            if under == 0 {
                let equal = unsafe { through(keys, p, flip, true, room) };
                keys = &mut keys[equal..];
                continue;
            }
            let (first, last) = keys.split_at_mut(under);
            let (short, long) =
                if first.len() <= last.len() { (first, last) } else { (last, first) };
            // SAFETY: the contract.
            unsafe { small(short, flip, depth, room, block) };
            keys = long;
        }
    }

    /// `partition` of a small piece, through `room`: its keys read in sequence, each
    /// register's first keys written forwards from the start of `room` and its last ones
    /// backwards from the end, then all copied back. No choice of a side, nothing kept
    /// aside: only the counts go from a register to the next.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `room` holds as many keys as `keys` or more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn through(keys: &mut [u32], pivot: u32, flip: u32, equal: bool, room: *mut u32)
    -> usize {
        let n = keys.len();
        let bias = flip ^ (1 << 31);
        let (mut small, mut large) = (0, n);
        // SAFETY: the stores are of `LANES` keys between `small` and `large`, inside the `n`
        // places of `room`: the keys left to place are a multiple of `LANES` once the odd
        // ones are placed, so the room left is the same store twice (one register left) or
        // two apart.
        unsafe {
            let odd = n % LANES;
            let (ordered_pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &keys[..odd] {
                if ordered(k) < ordered_pivot || equal && ordered(k) == ordered_pivot {
                    *room.add(small) = k;
                    small += 1;
                } else {
                    large -= 1;
                    *room.add(large) = k;
                }
            }
            let bias_v = _mm256_set1_epi32(bias as i32);
            let pivot_v = _mm256_set1_epi32((pivot ^ bias) as i32);
            let at = keys.as_ptr();
            let mut i = odd;
            while i < n {
                let v = _mm256_loadu_si256(at.add(i).cast());
                let mask = first(v, bias_v, pivot_v, equal);
                let lanes = _mm256_cvtepu8_epi32(_mm_loadl_epi64(SPLIT[mask].as_ptr().cast()));
                let split = _mm256_permutevar8x32_epi32(v, lanes);
                let count = mask.count_ones() as usize;
                _mm256_storeu_si256(room.add(small).cast(), split);
                small += count;
                _mm256_storeu_si256(room.add(large - LANES).cast(), split);
                large -= LANES - count;
                i += LANES;
            }
            debug_assert_eq!(small, large);
            std::ptr::copy_nonoverlapping(room, keys.as_mut_ptr(), n);
        }
        small
    }

    /// The lanes of the keys of `v` that go first: under the pivot, or equal to it too.
    #[target_feature(enable = "avx2,popcnt")]
    #[inline]
    fn first(v: __m256i, bias: __m256i, pivot: __m256i, equal: bool) -> usize {
        let key = _mm256_xor_si256(v, bias);
        let over = if equal { _mm256_cmpgt_epi32(key, pivot) } else {
            // Not under the pivot: over it or equal.
            _mm256_xor_si256(_mm256_cmpgt_epi32(pivot, key), _mm256_set1_epi32(-1))
        };
        !(_mm256_movemask_ps(_mm256_castsi256_ps(over)) as usize) & 0xFF
    }

    /// Moves the keys under `pivot` (or equal to it too, with `equal`) to the start of
    /// `keys`, the others after them; returns how many they are.
    ///
    /// # Safety
    /// The CPU has AVX2 and POPCNT; `keys` holds four rounds or more.
    #[target_feature(enable = "avx2,popcnt")]
    unsafe fn partition(keys: &mut [u32], pivot: u32, flip: u32, equal: bool) -> usize {
        let n = keys.len();
        assert!(n >= 4 * U, "vquick: {} keys", n);
        // Signed compares: the keys' order as that of signed integers.
        let bias = flip ^ (1 << 31);
        let at = keys.as_mut_ptr();
        // SAFETY: every load and store below is of `LANES` keys inside `keys`: `left` and
        // `right` stay within 0..=n, as far apart as what is read; the stores go to the room
        // freed by the keys already read (see the loops).
        unsafe {
            let bias_v = _mm256_set1_epi32(bias as i32);
            let pivot_v = _mm256_set1_epi32((pivot ^ bias) as i32);
            // A register's keys split: the first ones written at the start, the last ones at
            // the end; what the two stores write beside them is free room.
            let put = |v: __m256i, small: &mut usize, large: &mut usize| {
                let mask = first(v, bias_v, pivot_v, equal);
                let lanes = _mm256_cvtepu8_epi32(_mm_loadl_epi64(SPLIT[mask].as_ptr().cast()));
                let split = _mm256_permutevar8x32_epi32(v, lanes);
                let count = mask.count_ones() as usize;
                _mm256_storeu_si256(at.add(*small).cast(), split);
                *small += count;
                _mm256_storeu_si256(at.add(*large - LANES).cast(), split);
                *large -= LANES - count;
            };
            let load = |i: usize| _mm256_loadu_si256(at.add(i).cast());
            // `2 * ROUND` registers of each end are kept aside: their places are the first
            // free room, four rounds, and stay that much before every read.
            let aside: [__m256i; 4 * ROUND] = std::array::from_fn(|i| {
                load(if i < 2 * ROUND { i * LANES } else { n - (4 * ROUND - i) * LANES })
            });
            let (mut left, mut right) = (2 * U, n - 2 * U);
            let (mut small, mut large) = (0, n);
            // A round is read on a side whose other side keeps a round of room or more: no
            // store then reaches keys not read yet, whatever the registers' shares. That
            // side is chosen one round ahead, from the room as it is before the round in
            // hand is written (two rounds of room on the other side: one is left whatever
            // these keys are), and without a branch: a choice that follows the keys is
            // mistaken half of the time (a branch per round: 2.5 cycles per register), and
            // an address that waited for the last counts would chain the rounds (measured).
            let mut from_left = 1;
            while right - left >= U {
                let from = [right - U, left][from_left];
                left += U * from_left;
                right -= U * (1 - from_left);
                let round: [__m256i; ROUND] = std::array::from_fn(|i| load(from + i * LANES));
                from_left = usize::from(large - right >= 2 * U);
                round.iter().for_each(|&v| put(v, &mut small, &mut large));
            }
            // Under a round left: by registers, on the left while the right keeps one's room.
            while right - left >= LANES {
                let v = if large - right >= LANES {
                    left += LANES;
                    load(left - LANES)
                } else {
                    right -= LANES;
                    load(right)
                };
                put(v, &mut small, &mut large);
            }
            // Left: the registers aside and the keys between `left` and `right`, as many as
            // the free places from `small` to `large`. The keys between are taken out first:
            // their places are free room too. A register aside is split as the others while
            // the room holds two registers or more (its two stores then cannot reach each
            // other's keys); the last one and the keys between go one by one.
            let mut rest = [0u32; 3 * LANES];
            let between = right - left;
            std::ptr::copy_nonoverlapping(at.add(left), rest.as_mut_ptr(), between);
            let mut pending = between;
            for &v in &aside {
                if large - small >= 2 * LANES {
                    put(v, &mut small, &mut large);
                } else {
                    _mm256_storeu_si256(rest.as_mut_ptr().add(pending).cast(), v);
                    pending += LANES;
                }
            }
            debug_assert_eq!(large - small, pending);
            let (pivot, ordered) = (pivot ^ flip, |k: u32| k ^ flip);
            for &k in &rest[..pending] {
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
