//! Already sorted arrays: sorted, reversed or constant ones found in one
//! scan, then the repair of nearly
//! sorted ones. What a failed scan learned is passed on.

use super::near_sorted::repair_ascending_from_with;
use crate::detectors::verge::{explore_forward_asc, explore_forward_desc};

/// From this size the direction of a descending-ended array is first
/// checked on spread pairs (below, a direct scan costs less).
const PROBE_MIN: usize = 2048;
/// Most spread pairs against a direction for a nearly sorted array.
const AGAINST_MAX: usize = 8;

/// Directions of 32 spread adjacent pairs (the others are equal).
#[derive(Clone, Copy)]
pub(crate) struct Probes {
    pub(crate) ascending: usize,
    pub(crate) descending: usize,
}

impl Probes {
    /// Equal pairs among the 32.
    #[inline]
    pub(crate) fn equal(self) -> usize { 32 - self.ascending - self.descending }
}

/// What the presorted check learned about an unsorted array.
#[derive(Clone, Copy, Default)]
pub(crate) struct Unsorted {
    /// Length of the prefix known to be ascending (0: unknown).
    pub(crate) ascending_prefix: usize,
    /// The spread pairs, when compared.
    pub(crate) probes: Option<Probes>,
}

/// Compares the 32 spread adjacent pairs (at least 64 keys).
#[inline]
pub(crate) fn probe_pairs<T: PartialOrd>(arr: &[T]) -> Probes {
    let step = (arr.len() - 1) / 32;
    let (mut ascending, mut descending) = (0, 0);
    for k in 0..32 {
        let i = k * step;
        if arr[i] < arr[i + 1] {
            ascending += 1;
        } else if arr[i] > arr[i + 1] {
            descending += 1;
        }
    }
    Probes { ascending, descending }
}

/// Sorts `arr` if it is constant, ascending or descending (reversed): one
/// scan in the direction its ends suggest. Spread probes are avoided before
/// long ascending scans (read just before, they slow it down from ~1M keys);
/// a descending array is reversed first, then scanned ascending, so that a
/// failed scan still leaves a known ascending prefix.
#[inline]
pub(crate) fn presorted<T: Copy + PartialOrd>(arr: &mut [T]) -> Result<(), Unsorted> {
    let n = arr.len();
    let (first, last) = (arr[0], arr[n - 1]);
    if first == last && first == arr[n / 2] && all_equal(arr, first) {
        return Ok(());
    }
    if first <= last {
        return scan_ascending(arr, None);
    }
    if n < PROBE_MIN {
        if explore_forward_desc(arr, 0) == n {
            arr.reverse();
            return Ok(());
        }
        return Err(Unsorted::default());
    }
    let probes = probe_pairs(arr);
    if probes.ascending > 0 {
        return Err(Unsorted { ascending_prefix: 0, probes: Some(probes) });
    }
    arr.reverse();
    let reversed = Probes { ascending: probes.descending, descending: probes.ascending };
    scan_ascending(arr, Some(reversed))
}

/// `presorted` whose ordered scans compare `B` pairs per block; with
/// `FUSED`, a descending-ended array is reversed and checked in the same
/// pass (`simd_or_split`) instead of scanned and reversed in two passes.
/// Same results as `presorted` (state of the array, prefix, probes).
#[inline]
pub(crate) fn presorted_by<const B: usize, const FUSED: bool, T: Copy + PartialOrd + 'static>(
    arr: &mut [T],
) -> Result<(), Unsorted> {
    use crate::detectors::verge::scan::{explore_forward_asc_by, explore_forward_desc_by};
    let scan_asc = |arr: &[T], from: usize, probes| {
        let prefix = explore_forward_asc_by::<B, T>(arr, from);
        if prefix == arr.len() {
            Ok(())
        } else {
            Err(Unsorted { ascending_prefix: prefix, probes })
        }
    };
    let n = arr.len();
    let (first, last) = (arr[0], arr[n - 1]);
    if first == last && first == arr[n / 2] && all_equal(arr, first) {
        return Ok(());
    }
    if first <= last {
        return scan_asc(arr, 0, None);
    }
    if n < PROBE_MIN {
        if FUSED {
            return match simd_or_split::<B, T>(arr) {
                Ok(()) => Ok(()),
                Err(i) => {
                    // Undo the exchanged ends: the array as it was.
                    for k in 0..i {
                        arr.swap(k, n - 1 - k);
                    }
                    Err(Unsorted::default())
                },
            };
        }
        if explore_forward_desc_by::<B, T>(arr, 0) == n {
            arr.reverse();
            return Ok(());
        }
        return Err(Unsorted::default());
    }
    let probes = probe_pairs(arr);
    if probes.ascending > 0 {
        return Err(Unsorted { ascending_prefix: 0, probes: Some(probes) });
    }
    let reversed = Probes { ascending: probes.descending, descending: probes.ascending };
    if FUSED {
        return match simd_or_split::<B, T>(arr) {
            Ok(()) => Ok(()),
            Err(i) => {
                // Finish the reversal; the first i + 1 keys are known ascending.
                arr[i..n - i].reverse();
                scan_asc(arr, i, Some(reversed))
            },
        };
    }
    arr.reverse();
    scan_asc(arr, 0, Some(reversed))
}

/// ARM: from this many bytes the SIMD reverse-check (2 keys of 64 bits per
/// NEON register) beats the scan then the reversal (Surface cold Desc 300k-
/// 10M 0.60-0.81, 100k 0.78-0.98; in cache 1.1-1.35x slower). Measured
/// experimentally on the Surface only (1/24 of its L2: no cache bound
/// seen); the M2 (L1 128 KiB, L2 16 MiB) to measure before a formula.
const FUSED_ARM_BYTES: usize = 512 << 10;

/// Whether a descending-ended array of `n` 64-bit keys is reversed and
/// checked in one pass (`presorted_by`, fused). x86 with AVX2: always (cold
/// Desc 500-10M: Ryzen 0.52-0.72, Haswell 0.60-0.87); without AVX2 (the
/// scalar split form): beyond half the largest cache; ARM: beyond
/// `FUSED_ARM_BYTES`.
#[inline]
pub(crate) fn fused_desc_64(n: usize) -> bool {
    let bytes = n * 8;
    if cfg!(target_arch = "aarch64") {
        bytes > FUSED_ARM_BYTES
    } else {
        avx2() || bytes > crate::cache::largest_bytes() / 2
    }
}

/// AVX2 on this CPU (cached by the standard library).
#[inline]
fn avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        x86_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// The SIMD reverse-check available here: ARM (NEON) or x86 with AVX2
/// (else its scalar fallback, slower than a scan then a reversal in cache).
#[inline]
pub(crate) fn simd_desc() -> bool { cfg!(target_arch = "aarch64") || avx2() }

/// `arr` reversed when it is non-increasing, checked in the same pass
/// (SIMD where `simd_desc`); else left as it was.
pub(crate) fn reversed_if_desc<T: Copy + PartialOrd + 'static>(arr: &mut [T]) -> bool {
    let n = arr.len();
    match simd_or_split::<32, T>(arr) {
        Ok(()) => true,
        Err(i) => {
            for k in 0..i {
                arr.swap(k, n - 1 - k);
            }
            false
        },
    }
}

/// 16-bit keys: the SIMD reverse-check only on x86 with AVX2 (16 keys per
/// register; cold Sorted desc 1k-5k: Ryzen 0.36-0.81, Haswell 0.42-0.73),
/// not on ARM (8 per NEON register: 1.07-2.5x slower than the scan then
/// the reversal).
#[inline]
pub(crate) fn simd_desc16() -> bool { cfg!(not(target_arch = "aarch64")) && avx2() }

/// The bits `arr` (16-bit keys, order `x ^ flip`) reversed when
/// non-increasing, checked in the same pass in SIMD; `None` without SIMD.
pub(crate) fn reversed_if_desc16(arr: &mut [u16], flip: u16) -> Option<bool> {
    let n = arr.len();
    match simd_rev::reverse_checked_u16(arr, flip)? {
        Ok(()) => Some(true),
        Err(i) => {
            for k in 0..i {
                arr.swap(k, n - 1 - k);
            }
            Some(false)
        },
    }
}

/// The fused reverse-check: in explicit SIMD for 64- and 32-bit keys
/// (NEON on aarch64, AVX2 when detected on x86), else `reverse_checked_split`.
/// Same results.
#[inline(always)]
fn simd_or_split<const B: usize, T: Copy + PartialOrd + 'static>(
    arr: &mut [T],
) -> Result<(), usize> {
    use std::any::TypeId;
    let t = TypeId::of::<T>();
    if t == TypeId::of::<u64>() {
        // SAFETY: T is u64.
        let a = unsafe { &mut *(arr as *mut [T] as *mut [u64]) };
        if let Some(r) = simd_rev::reverse_checked_u64(a, false) {
            return r;
        }
    } else if t == TypeId::of::<i64>() {
        // SAFETY: T is i64, read as u64 with the sign compare.
        let a = unsafe { &mut *(arr as *mut [T] as *mut [u64]) };
        if let Some(r) = simd_rev::reverse_checked_u64(a, true) {
            return r;
        }
    } else if t == TypeId::of::<u32>() || t == TypeId::of::<i32>() {
        // SAFETY: T is u32 or i32 (read as u32, the sign compare for i32).
        let a = unsafe { &mut *(arr as *mut [T] as *mut [u32]) };
        if let Some(r) = simd_rev::reverse_checked_u32(a, t == TypeId::of::<i32>()) {
            return r;
        }
    }
    reverse_checked_split::<B, T>(arr)
}

/// The SIMD reverse-check of 64-bit keys: blocks of 8 keys at both ends,
/// each checked non-increasing with the key beyond it, then exchanged
/// reversed; the middle by the scalar loop. `None`: no SIMD path here
/// (targets other than aarch64 and x86-64: the arguments and the scalar
/// middles unused there).
#[cfg_attr(
    not(any(target_arch = "aarch64", target_arch = "x86_64")),
    allow(unused_variables, dead_code)
)]
mod simd_rev {
    /// `signed`: the keys are i64 bits.
    pub(super) fn reverse_checked_u64(a: &mut [u64], signed: bool) -> Option<Result<(), usize>> {
        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: NEON is always there on aarch64.
            return Some(unsafe { neon(a, signed) });
        }
        #[cfg(target_arch = "x86_64")]
        {
            if x86_detected!("avx2") {
                // SAFETY: AVX2 detected.
                return Some(unsafe { avx2(a, signed) });
            }
        }
        #[allow(unreachable_code)]
        None
    }

    /// The middle (under 16 keys) checked and reversed; `Err(i)` as the
    /// vector loop.
    fn middle(a: &mut [u64], i: usize, j: usize, signed: bool) -> Result<(), usize> {
        let ge = |x: u64, y: u64| if signed { x as i64 >= y as i64 } else { x >= y };
        for k in i..j.saturating_sub(1) {
            if !ge(a[k], a[k + 1]) {
                return Err(i);
            }
        }
        a[i..j].reverse();
        Ok(())
    }

    /// The same for 32-bit keys (`signed`: i32 bits): blocks of 16 keys.
    pub(super) fn reverse_checked_u32(a: &mut [u32], signed: bool) -> Option<Result<(), usize>> {
        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: NEON is always there on aarch64.
            return Some(unsafe { neon32(a, signed) });
        }
        #[cfg(target_arch = "x86_64")]
        {
            if x86_detected!("avx2") {
                // SAFETY: AVX2 detected.
                return Some(unsafe { avx2_32(a, signed) });
            }
        }
        #[allow(unreachable_code)]
        None
    }

    /// `middle` for 32-bit keys.
    fn middle32(a: &mut [u32], i: usize, j: usize, signed: bool) -> Result<(), usize> {
        let ge = |x: u32, y: u32| if signed { x as i32 >= y as i32 } else { x >= y };
        for k in i..j.saturating_sub(1) {
            if !ge(a[k], a[k + 1]) {
                return Err(i);
            }
        }
        a[i..j].reverse();
        Ok(())
    }

    #[cfg(target_arch = "aarch64")]
    #[target_feature(enable = "neon")]
    unsafe fn neon32(a: &mut [u32], signed: bool) -> Result<(), usize> {
        use std::arch::aarch64::*;
        let n = a.len();
        let p = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        macro_rules! ge {
            ($x:expr, $y:expr) => {
                if signed {
                    vcgeq_s32(vreinterpretq_s32_u32($x), vreinterpretq_s32_u32($y))
                } else {
                    vcgeq_u32($x, $y)
                }
            };
        }
        // The 4 lanes reversed: pairs swapped, then the halves.
        macro_rules! rev {
            ($v:expr) => {{
                let r = vrev64q_u32($v);
                vextq_u32(r, r, 2)
            }};
        }
        while j - i > 2 * 16 {
            // SAFETY: i + 17 <= j - 16 and j <= n: every access is inside
            // a[i..j], front block i..i+17, back block j-17..j.
            unsafe {
                let f = [
                    vld1q_u32(p.add(i)),
                    vld1q_u32(p.add(i + 4)),
                    vld1q_u32(p.add(i + 8)),
                    vld1q_u32(p.add(i + 12)),
                ];
                let fn_ = [
                    vld1q_u32(p.add(i + 1)),
                    vld1q_u32(p.add(i + 5)),
                    vld1q_u32(p.add(i + 9)),
                    vld1q_u32(p.add(i + 13)),
                ];
                let b = [
                    vld1q_u32(p.add(j - 16)),
                    vld1q_u32(p.add(j - 12)),
                    vld1q_u32(p.add(j - 8)),
                    vld1q_u32(p.add(j - 4)),
                ];
                let bp = [
                    vld1q_u32(p.add(j - 17)),
                    vld1q_u32(p.add(j - 13)),
                    vld1q_u32(p.add(j - 9)),
                    vld1q_u32(p.add(j - 5)),
                ];
                let mut ok = vandq_u32(ge!(f[0], fn_[0]), ge!(bp[0], b[0]));
                for k in 1..4 {
                    ok = vandq_u32(ok, vandq_u32(ge!(f[k], fn_[k]), ge!(bp[k], b[k])));
                }
                if vminvq_u32(ok) != u32::MAX {
                    return Err(i);
                }
                for k in 0..4 {
                    vst1q_u32(p.add(i + 4 * k), rev!(b[3 - k]));
                    vst1q_u32(p.add(j - 4 - 4 * k), rev!(f[k]));
                }
            }
            i += 16;
            j -= 16;
        }
        middle32(a, i, j, signed)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn avx2_32(a: &mut [u32], signed: bool) -> Result<(), usize> {
        use std::arch::x86_64::*;
        let n = a.len();
        let base = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        let flip = if signed { _mm256_setzero_si256() } else { _mm256_set1_epi32(i32::MIN) };
        let order = _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0);
        macro_rules! gt {
            ($y:expr, $x:expr) => {
                _mm256_cmpgt_epi32(_mm256_xor_si256($y, flip), _mm256_xor_si256($x, flip))
            };
        }
        macro_rules! rev {
            ($v:expr) => {
                _mm256_permutevar8x32_epi32($v, order)
            };
        }
        macro_rules! ld {
            ($k:expr) => {
                _mm256_loadu_si256(base.add($k) as *const __m256i)
            };
        }
        while j - i > 2 * 16 {
            // SAFETY: i + 17 <= j - 16 and j <= n: every access is inside
            // a[i..j], front block i..i+17, back block j-17..j.
            unsafe {
                let (f0, f1) = (ld!(i), ld!(i + 8));
                let (n0, n1) = (ld!(i + 1), ld!(i + 9));
                let (b0, b1) = (ld!(j - 16), ld!(j - 8));
                let (q0, q1) = (ld!(j - 17), ld!(j - 9));
                let bad = _mm256_or_si256(
                    _mm256_or_si256(gt!(n0, f0), gt!(n1, f1)),
                    _mm256_or_si256(gt!(b0, q0), gt!(b1, q1)),
                );
                if _mm256_testz_si256(bad, bad) == 0 {
                    return Err(i);
                }
                _mm256_storeu_si256(base.add(i) as *mut __m256i, rev!(b1));
                _mm256_storeu_si256(base.add(i + 8) as *mut __m256i, rev!(b0));
                _mm256_storeu_si256(base.add(j - 8) as *mut __m256i, rev!(f0));
                _mm256_storeu_si256(base.add(j - 16) as *mut __m256i, rev!(f1));
            }
            i += 16;
            j -= 16;
        }
        middle32(a, i, j, signed)
    }

    /// The same for 16-bit keys stored as bits, their order `x ^ flip`
    /// (0: u16, 0x8000: i16): blocks of 32 keys.
    pub(super) fn reverse_checked_u16(a: &mut [u16], flip: u16) -> Option<Result<(), usize>> {
        #[cfg(target_arch = "aarch64")]
        {
            // SAFETY: NEON is always there on aarch64.
            return Some(unsafe { neon16(a, flip) });
        }
        #[cfg(target_arch = "x86_64")]
        {
            if x86_detected!("avx2") {
                // SAFETY: AVX2 detected.
                return Some(unsafe { avx2_16(a, flip) });
            }
        }
        #[allow(unreachable_code)]
        None
    }

    /// `middle` for 16-bit keys.
    fn middle16(a: &mut [u16], i: usize, j: usize, flip: u16) -> Result<(), usize> {
        for k in i..j.saturating_sub(1) {
            if (a[k] ^ flip) < (a[k + 1] ^ flip) {
                return Err(i);
            }
        }
        a[i..j].reverse();
        Ok(())
    }

    #[cfg(target_arch = "aarch64")]
    #[target_feature(enable = "neon")]
    unsafe fn neon16(a: &mut [u16], flip: u16) -> Result<(), usize> {
        use std::arch::aarch64::*;
        let n = a.len();
        let p = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        let fl = vdupq_n_u16(flip);
        macro_rules! ge {
            ($x:expr, $y:expr) => {
                vcgeq_u16(veorq_u16($x, fl), veorq_u16($y, fl))
            };
        }
        // The 8 lanes reversed: within the 64-bit halves, then the halves.
        macro_rules! rev {
            ($v:expr) => {{
                let r = vrev64q_u16($v);
                vextq_u16(r, r, 4)
            }};
        }
        while j - i > 2 * 32 {
            // SAFETY: i + 33 <= j - 32 and j <= n: every access is inside
            // a[i..j], front block i..i+33, back block j-33..j.
            unsafe {
                let f = [
                    vld1q_u16(p.add(i)),
                    vld1q_u16(p.add(i + 8)),
                    vld1q_u16(p.add(i + 16)),
                    vld1q_u16(p.add(i + 24)),
                ];
                let fn_ = [
                    vld1q_u16(p.add(i + 1)),
                    vld1q_u16(p.add(i + 9)),
                    vld1q_u16(p.add(i + 17)),
                    vld1q_u16(p.add(i + 25)),
                ];
                let b = [
                    vld1q_u16(p.add(j - 32)),
                    vld1q_u16(p.add(j - 24)),
                    vld1q_u16(p.add(j - 16)),
                    vld1q_u16(p.add(j - 8)),
                ];
                let bp = [
                    vld1q_u16(p.add(j - 33)),
                    vld1q_u16(p.add(j - 25)),
                    vld1q_u16(p.add(j - 17)),
                    vld1q_u16(p.add(j - 9)),
                ];
                let mut ok = vandq_u16(ge!(f[0], fn_[0]), ge!(bp[0], b[0]));
                for k in 1..4 {
                    ok = vandq_u16(ok, vandq_u16(ge!(f[k], fn_[k]), ge!(bp[k], b[k])));
                }
                if vminvq_u16(ok) != u16::MAX {
                    return Err(i);
                }
                for k in 0..4 {
                    vst1q_u16(p.add(i + 8 * k), rev!(b[3 - k]));
                    vst1q_u16(p.add(j - 8 - 8 * k), rev!(f[k]));
                }
            }
            i += 32;
            j -= 32;
        }
        middle16(a, i, j, flip)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn avx2_16(a: &mut [u16], flip: u16) -> Result<(), usize> {
        use std::arch::x86_64::*;
        let n = a.len();
        let base = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        // The signed compare on keys whose order bit is flipped once more.
        let fl = _mm256_set1_epi16((flip ^ 0x8000) as i16);
        // Bytes of the 8 words of each 128-bit lane reversed.
        let shuf = _mm256_setr_epi8(
            14, 15, 12, 13, 10, 11, 8, 9, 6, 7, 4, 5, 2, 3, 0, 1, 14, 15, 12, 13, 10, 11, 8, 9, 6,
            7, 4, 5, 2, 3, 0, 1,
        );
        macro_rules! gt {
            ($y:expr, $x:expr) => {
                _mm256_cmpgt_epi16(_mm256_xor_si256($y, fl), _mm256_xor_si256($x, fl))
            };
        }
        macro_rules! rev {
            ($v:expr) => {
                _mm256_permute4x64_epi64(_mm256_shuffle_epi8($v, shuf), 0x4E)
            };
        }
        macro_rules! ld {
            ($k:expr) => {
                _mm256_loadu_si256(base.add($k) as *const __m256i)
            };
        }
        while j - i > 2 * 32 {
            // SAFETY: i + 33 <= j - 32 and j <= n: every access is inside
            // a[i..j], front block i..i+33, back block j-33..j.
            unsafe {
                let (f0, f1) = (ld!(i), ld!(i + 16));
                let (n0, n1) = (ld!(i + 1), ld!(i + 17));
                let (b0, b1) = (ld!(j - 32), ld!(j - 16));
                let (q0, q1) = (ld!(j - 33), ld!(j - 17));
                let bad = _mm256_or_si256(
                    _mm256_or_si256(gt!(n0, f0), gt!(n1, f1)),
                    _mm256_or_si256(gt!(b0, q0), gt!(b1, q1)),
                );
                if _mm256_testz_si256(bad, bad) == 0 {
                    return Err(i);
                }
                _mm256_storeu_si256(base.add(i) as *mut __m256i, rev!(b1));
                _mm256_storeu_si256(base.add(i + 16) as *mut __m256i, rev!(b0));
                _mm256_storeu_si256(base.add(j - 16) as *mut __m256i, rev!(f0));
                _mm256_storeu_si256(base.add(j - 32) as *mut __m256i, rev!(f1));
            }
            i += 32;
            j -= 32;
        }
        middle16(a, i, j, flip)
    }

    #[cfg(target_arch = "aarch64")]
    #[target_feature(enable = "neon")]
    unsafe fn neon(a: &mut [u64], signed: bool) -> Result<(), usize> {
        use std::arch::aarch64::*;
        let n = a.len();
        let p = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        // x >= y on 2 lanes: all-ones when true; the 2 lanes swapped.
        macro_rules! ge {
            ($x:expr, $y:expr) => {
                if signed {
                    vcgeq_s64(vreinterpretq_s64_u64($x), vreinterpretq_s64_u64($y))
                } else {
                    vcgeq_u64($x, $y)
                }
            };
        }
        macro_rules! rev {
            ($v:expr) => {
                vextq_u64($v, $v, 1)
            };
        }
        while j - i > 2 * 8 {
            // SAFETY: i + 9 <= j - 8 and j <= n: every load and store is
            // inside a[i..j], front block i..i+9, back block j-9..j.
            unsafe {
                let f = [
                    vld1q_u64(p.add(i)),
                    vld1q_u64(p.add(i + 2)),
                    vld1q_u64(p.add(i + 4)),
                    vld1q_u64(p.add(i + 6)),
                ];
                let fn_ = [
                    vld1q_u64(p.add(i + 1)),
                    vld1q_u64(p.add(i + 3)),
                    vld1q_u64(p.add(i + 5)),
                    vld1q_u64(p.add(i + 7)),
                ];
                let b = [
                    vld1q_u64(p.add(j - 8)),
                    vld1q_u64(p.add(j - 6)),
                    vld1q_u64(p.add(j - 4)),
                    vld1q_u64(p.add(j - 2)),
                ];
                let bp = [
                    vld1q_u64(p.add(j - 9)),
                    vld1q_u64(p.add(j - 7)),
                    vld1q_u64(p.add(j - 5)),
                    vld1q_u64(p.add(j - 3)),
                ];
                let mut ok = vandq_u64(ge!(f[0], fn_[0]), ge!(bp[0], b[0]));
                for k in 1..4 {
                    ok = vandq_u64(ok, vandq_u64(ge!(f[k], fn_[k]), ge!(bp[k], b[k])));
                }
                if vgetq_lane_u64(ok, 0) & vgetq_lane_u64(ok, 1) != u64::MAX {
                    return Err(i);
                }
                for k in 0..4 {
                    vst1q_u64(p.add(i + 2 * k), rev!(b[3 - k]));
                    vst1q_u64(p.add(j - 2 - 2 * k), rev!(f[k]));
                }
            }
            i += 8;
            j -= 8;
        }
        middle(a, i, j, signed)
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    unsafe fn avx2(a: &mut [u64], signed: bool) -> Result<(), usize> {
        use std::arch::x86_64::*;
        let n = a.len();
        let base = a.as_mut_ptr();
        let (mut i, mut j) = (0usize, n);
        let flip = if signed { _mm256_setzero_si256() } else { _mm256_set1_epi64x(i64::MIN) };
        // y > x (the pair breaks the order): all-ones lanes; the 4 lanes
        // reversed; an unaligned load of 4 keys from k.
        macro_rules! gt {
            ($y:expr, $x:expr) => {
                _mm256_cmpgt_epi64(_mm256_xor_si256($y, flip), _mm256_xor_si256($x, flip))
            };
        }
        macro_rules! rev {
            ($v:expr) => {
                _mm256_permute4x64_epi64($v, 0x1B)
            };
        }
        macro_rules! ld {
            ($k:expr) => {
                _mm256_loadu_si256(base.add($k) as *const __m256i)
            };
        }
        while j - i > 2 * 8 {
            // SAFETY: i + 9 <= j - 8 and j <= n: every load and store is
            // inside a[i..j], front block i..i+9, back block j-9..j.
            unsafe {
                let (f0, f1) = (ld!(i), ld!(i + 4));
                let (n0, n1) = (ld!(i + 1), ld!(i + 5));
                let (b0, b1) = (ld!(j - 8), ld!(j - 4));
                let (q0, q1) = (ld!(j - 9), ld!(j - 5));
                let bad = _mm256_or_si256(
                    _mm256_or_si256(gt!(n0, f0), gt!(n1, f1)),
                    _mm256_or_si256(gt!(b0, q0), gt!(b1, q1)),
                );
                if _mm256_testz_si256(bad, bad) == 0 {
                    return Err(i);
                }
                _mm256_storeu_si256(base.add(i) as *mut __m256i, rev!(b1));
                _mm256_storeu_si256(base.add(i + 4) as *mut __m256i, rev!(b0));
                _mm256_storeu_si256(base.add(j - 4) as *mut __m256i, rev!(f0));
                _mm256_storeu_si256(base.add(j - 8) as *mut __m256i, rev!(f1));
            }
            i += 8;
            j -= 8;
        }
        middle(a, i, j, signed)
    }
}

/// Reverses `arr` if it is non-increasing, checking in the same pass: blocks
/// of `B` keys at both ends checked (with the pair beyond each block), then
/// exchanged reversed; the middle (under 2 B keys) checked, then reversed.
/// `Err(i)`: not non-increasing; the first and last `i` keys were exchanged
/// (reversed), `arr[i..n - i]` is untouched, and the original last `i + 1`
/// keys are non-increasing. On the two halves of `arr` (`split_at_mut`, so
/// the compiler knows they never overlap) with the blocks as fixed-size
/// arrays: no bound check, no temporary copy, the exchange written as
/// `[T]::reverse` writes it (vectorised).
#[inline]
fn reverse_checked_split<const B: usize, T: Copy + PartialOrd>(arr: &mut [T]) -> Result<(), usize> {
    use std::convert::TryInto;
    let n = arr.len();
    let mid = n / 2;
    let (lo, hi) = arr.split_at_mut(mid);
    let h = hi.len();
    let mut i = 0;
    // Front block lo[i..i + B] and its next key lo[i + B]; back block
    // hi[h - i - B..h - i] and its previous key hi[h - i - B - 1].
    while i + B < mid {
        let good = {
            let fx: &[T; B] = lo[i..i + B].try_into().unwrap();
            let fy: &[T; B] = lo[i + 1..i + B + 1].try_into().unwrap();
            let bx: &[T; B] = hi[h - i - B - 1..h - i - 1].try_into().unwrap();
            let by: &[T; B] = hi[h - i - B..h - i].try_into().unwrap();
            let mut good = true;
            for k in 0..B {
                good &= fx[k] >= fy[k];
                good &= bx[k] >= by[k];
            }
            good
        };
        if !good {
            return Err(i);
        }
        let f: &mut [T; B] = (&mut lo[i..i + B]).try_into().unwrap();
        let b: &mut [T; B] = (&mut hi[h - i - B..h - i]).try_into().unwrap();
        for k in 0..B {
            std::mem::swap(&mut f[k], &mut b[B - 1 - k]);
        }
        i += B;
    }
    let j = n - i;
    for k in i..j.saturating_sub(1) {
        if arr[k] < arr[k + 1] {
            return Err(i);
        }
    }
    arr[i..j].reverse();
    Ok(())
}

#[inline(always)]
/// One ascending scan (spread probes first when given): `Ok` when sorted,
/// else the ascending prefix found.
fn scan_ascending<T: PartialOrd>(arr: &[T], probes: Option<Probes>) -> Result<(), Unsorted> {
    let prefix = explore_forward_asc(arr, 0);
    if prefix == arr.len() {
        Ok(())
    } else {
        Err(Unsorted { ascending_prefix: prefix, probes })
    }
}

/// Whether every key equals `first`: blocks of 64 compared without early
/// exit inside a block (vectorized), an exit between blocks.
#[inline]
fn all_equal<T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    #[cfg(target_arch = "x86_64")]
    if arr.len() > EQUAL_LONG && avx2() {
        // SAFETY: the CPU has AVX2.
        return unsafe { all_equal_avx2(arr, first) };
    }
    equal_by::<64, T>(arr, first)
}

/// The fewest keys that the AVX2 form of `all_equal` is called for (32 bits, Ryzen 9 3950X: 1000
/// keys 1.14 of the time, 2000 1.02, 5000 0.72, and no less beyond).
#[cfg(target_arch = "x86_64")]
const EQUAL_LONG: usize = 3000;

/// `all_equal` compiled for AVX2, blocks of 128 (Ryzen 9 3950X, `u32`: 0.4 of the time in the L1
/// and the L2, 0.9 over the caches).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline(never)]
unsafe fn all_equal_avx2<T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    equal_by::<128, T>(arr, first)
}

/// `all_equal` by blocks of `B`.
#[inline(always)]
fn equal_by<const B: usize, T: Copy + PartialEq>(arr: &[T], first: T) -> bool {
    let (blocks, rest) = arr.as_chunks::<B>();
    for block in blocks {
        if !block.iter().fold(true, |all, &v| all & (v == first)) {
            return false;
        }
    }
    rest.iter().all(|&v| v == first)
}

/// Repairs `arr` if nearly sorted in either direction (a few misplaced
/// elements), as seen on the 32 spread pairs; returns whether it is now
/// sorted, and the number of equal pairs (read by the plateaus detector).
/// Below 64 keys: no repair.
pub(crate) fn repair_nearly_sorted<T: Copy + PartialOrd>(
    arr: &mut [T],
    known: Unsorted,
) -> (bool, usize) {
    repair_nearly_sorted_with::<T, false>(arr, known)
}

/// `repair_nearly_sorted`, the repair tried only when the probes' unequal
/// pairs show a clear direction (the minority at most a third of the
/// majority): many equal pairs leave few unequal ones, and random keys of
/// few values (Binary) then pass the `AGAINST_MAX` count in either direction
/// (a reversal and a failed repair for nothing: 6 % of Binary's time on the
/// i5-4690K; with this rule Binary 10 000-1M 0.83-0.95 on the Surface,
/// 0.86-0.94 on the i5-4690K). The 64-bit path's (the others keep
/// `repair_nearly_sorted` until measured).
pub(crate) fn repair_nearly_sorted_clear<T: Copy + PartialOrd>(
    arr: &mut [T],
    known: Unsorted,
) -> (bool, usize) {
    let n = arr.len();
    if n < 64 {
        return (false, 0);
    }
    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
    let Probes { ascending, descending } = probes;
    if 3 * ascending.min(descending) > ascending.max(descending) {
        return (false, probes.equal());
    }
    repair_nearly_sorted_with::<T, false>(arr, Unsorted { probes: Some(probes), ..known })
}

/// `repair_nearly_sorted`; `LOCAL`: local noise repaired in place
/// (`near_sorted::repair_ascending_from_with`).
pub(crate) fn repair_nearly_sorted_with<T: Copy + PartialOrd, const LOCAL: bool>(
    arr: &mut [T],
    known: Unsorted,
) -> (bool, usize) {
    let n = arr.len();
    if n < 64 {
        return (false, 0);
    }
    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
    let Probes { ascending, descending } = probes;
    // Equal pairs fit both directions: the unequal pairs decide, or the ends.
    let mostly_descending = ascending <= AGAINST_MAX
        && (descending > ascending || (descending == ascending && arr[0] > arr[n - 1]));
    if mostly_descending {
        arr.reverse();
        return (repair_ascending_from_with::<T, LOCAL>(arr, 0), probes.equal());
    }
    if descending > AGAINST_MAX {
        return (false, probes.equal());
    }
    (repair_ascending_from_with::<T, LOCAL>(arr, known.ascending_prefix), probes.equal())
}

#[cfg(test)] mod tests;
