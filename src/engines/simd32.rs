//! 32-bit keys sorted by comparison networks in SIMD registers, up to `SIMD_MAX` keys: AVX2
//! on x86-64 (detected at run time, 8 keys per register), NEON on AArch64 (always there, 4
//! keys per register). Keys are compared as unsigned after an XOR (`flip`: the sign bit for
//! signed keys); the lanes past the keys of an incomplete register hold `u32::MAX`.
//!
//! Two forms:
//! - by blocks (`sort_or_range`, the NEON `sort`, the AVX2 `sort` past 256 keys): the lane
//!   columns of each group of 8 registers (4 on NEON) sorted by a small network, the group
//!   transposed, then bitonic merges of 2, 4, 8, 16 registers; blocks merged pairwise
//!   through buffers, a register at a time;
//! - on columns (`columns`: the AVX2 `sort` up to 256 keys; on NEON for the dev builds
//!   only, for now): all the registers loaded at once (8, 16 or 32), each lane sorted down
//!   them by one network, the lanes then merged with each other, one transpose at the end.
//!
//! Idea: networks on the register columns, a transpose, then bitonic merges (Chhugani et
//! al., VLDB 2008); the columns of all the registers sorted first, then merged
//! (x86-simd-sort, Intel, 2022).

/// Largest array of the hooks below the sort_unstable size and in
/// `short32`.
pub(crate) const SIMD_MAX: usize = 512;
/// Largest array sorted here (the buffers).
const BUF: usize = 4096;

/// The largest array the networks on columns sort: 32 registers.
#[cfg(any(test, feature = "ab", all(feature = "voracious_multithread", target_arch = "x86_64")))]
pub(crate) const COLUMNS_MAX: usize = if cfg!(target_arch = "aarch64") { 128 } else { 256 };

/// The keys of the largest networks on columns of the AVX2 sort: 32 registers of 8.
#[cfg(target_arch = "x86_64")]
const WIDEST: usize = 32 * 8;
/// The fewest keys worth them, past what 16 registers hold: three quarters of `WIDEST`;
/// fewer go by blocks.
#[cfg(target_arch = "x86_64")]
const WIDEST_FROM: usize = WIDEST / 4 * 3;

/// `bits` (`COLUMNS_MAX` keys at most) sorted by the networks on columns; false, nothing
/// done, where they do not exist (no AVX2, no NEON).
#[cfg(any(test, feature = "ab"))]
pub(crate) fn sort_columns(bits: &mut [u32], flip: u32) -> bool {
    assert!(bits.len() <= COLUMNS_MAX, "simd32::sort_columns: {} keys", bits.len());
    #[cfg(target_arch = "x86_64")]
    if available() {
        // SAFETY: AVX2 was detected.
        unsafe { avx2::columns(bits, flip) };
        return true;
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is part of AArch64.
        unsafe { neon::columns(bits, flip) };
        true
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        let _ = flip;
        false
    }
}

/// The largest array the AVX-512 networks on columns sort: 32 registers of 16 keys.
#[cfg(any(test, feature = "ab", all(feature = "voracious_multithread", target_arch = "x86_64")))]
pub(crate) const WIDE_MAX: usize = 512;

/// `bits` (`WIDE_MAX` keys at most) sorted by the AVX-512 networks on columns; false, nothing
/// done, without AVX-512.
#[cfg(any(test, feature = "ab", all(feature = "voracious_multithread", target_arch = "x86_64")))]
pub(crate) fn sort_columns_wide(bits: &mut [u32], flip: u32) -> bool {
    assert!(bits.len() <= WIDE_MAX, "simd32::sort_columns_wide: {} keys", bits.len());
    #[cfg(target_arch = "x86_64")]
    if x86_detected!("avx512f") {
        // SAFETY: AVX-512F was detected.
        unsafe { avx512::columns(bits, flip) };
        return true;
    }
    let _ = flip;
    false
}

/// Dev only (feature `ab`), trial: the NEON `sort_or_range` sorts by the networks on
/// columns (8 registers up to 32 keys, 16 up to 64, 32 up to 128).
#[cfg(feature = "ab")]
pub(crate) static TRIAL_COLUMNS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the trial `TRIAL_COLUMNS` is on (1; 2: the 32-bit integer chain also sends its
/// arrays of 128 keys or fewer there, before its merge sort and its order steps).
#[cfg(feature = "ab")]
#[inline]
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
fn trial_columns() -> bool { TRIAL_COLUMNS.load(std::sync::atomic::Ordering::Relaxed) != 0 }

/// The compare-exchanges of a network: the two registers of each.
#[cfg(test)]
pub(crate) type Pairs = Vec<(u8, u8)>;

/// The network written for `n` registers and the one computed for them; nothing where they
/// do not exist (other targets).
#[cfg(test)]
pub(crate) fn column_networks(n: usize) -> Option<(Pairs, Pairs)> {
    #[cfg(target_arch = "x86_64")]
    {
        Some(avx2::networks(n))
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = n;
        None
    }
}

/// Whether this CPU runs the AVX2 networks.
#[inline]
pub(crate) fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        x86_detected!("avx2")
    }
    #[cfg(target_arch = "aarch64")]
    {
        true
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        false
    }
}

/// Up to 128 keys on NEON (`SIMD_MAX` with AVX2): loaded into registers,
/// their range checked there (min / max of the registers, the padding lanes
/// left out: exact); below `narrow` values, nothing written and
/// `Some((lo, hi))` (encoded keys) returned for a count; else sorted in place
/// and `None`. Callers check `available()`; never called on an empty array
/// (its range would wrap).
pub(crate) fn sort_or_range(bits: &mut [u32], flip: u32, narrow: usize) -> Option<(u32, u32)> {
    // A hard check (once per call): the NEON form holds 128 keys in its
    // registers and would leave the others out; an empty array has no range.
    let max = if cfg!(target_arch = "aarch64") { 128 } else { SIMD_MAX };
    assert!(!bits.is_empty() && bits.len() <= max, "simd32::sort_or_range: {} keys", bits.len());
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: the caller checked that AVX2 is available.
        unsafe { avx2::sort_or_range(bits, flip, narrow) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is part of AArch64.
        unsafe { neon::sort_or_range(bits, flip, narrow) }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let _ = (flip, narrow);
        unreachable!("no SIMD networks here")
    }
}

/// Sorts `bits` (at most `BUF` keys; the chains call it up to `SIMD_MAX`)
/// compared as `k ^ flip`. Callers check `available()` first.
pub(crate) fn sort(bits: &mut [u32], flip: u32) {
    // A hard check (once per call): the stack buffers hold `BUF` keys.
    assert!(bits.len() <= BUF, "simd32::sort: {} keys", bits.len());
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: the caller checked that AVX2 is available.
        unsafe { avx2::sort(bits, flip) }
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is part of AArch64.
        unsafe { neon::sort(bits, flip) }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let _ = flip;
        unreachable!("no SIMD networks here")
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use super::BUF;
    use crate::engines::nets::{net16, net32, net8};
    use std::arch::x86_64::*;

    type V = __m256i;

    #[target_feature(enable = "avx2")]
    #[inline]
    fn rev(v: V) -> V { _mm256_permutevar8x32_epi32(v, _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0)) }

    /// A bitonic register sorted ascending: compare-exchange at lane
    /// distances 4, 2, 1.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn clean(v: V) -> V {
        let x = _mm256_permute2x128_si256(v, v, 1);
        let v = _mm256_blend_epi32(_mm256_min_epu32(v, x), _mm256_max_epu32(v, x), 0b1111_0000);
        let x = _mm256_shuffle_epi32(v, 0b01_00_11_10);
        let v = _mm256_blend_epi32(_mm256_min_epu32(v, x), _mm256_max_epu32(v, x), 0b1100_1100);
        let x = _mm256_shuffle_epi32(v, 0b10_11_00_01);
        _mm256_blend_epi32(_mm256_min_epu32(v, x), _mm256_max_epu32(v, x), 0b1010_1010)
    }

    /// Two ascending runs of `N / 2` registers (the halves of `r`) merged
    /// into one: the second half reversed (the whole is bitonic), the
    /// half-cleaners at register distances N/2 .. 1, then each register.
    /// `N` is a constant: the loops unroll, `r` stays in registers.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn merge<const N: usize>(mut r: [V; N]) -> [V; N] {
        let h = N / 2;
        for i in 0..h / 2 {
            let (a, b) = (r[h + i], r[N - 1 - i]);
            r[h + i] = rev(b);
            r[N - 1 - i] = rev(a);
        }
        if h % 2 == 1 {
            r[h + h / 2] = rev(r[h + h / 2]);
        }
        let mut d = h;
        while d > 0 {
            for i in 0..N {
                if i & d == 0 {
                    let (a, b) = (r[i], r[i + d]);
                    r[i] = _mm256_min_epu32(a, b);
                    r[i + d] = _mm256_max_epu32(a, b);
                }
            }
            d /= 2;
        }
        for v in r.iter_mut() {
            *v = clean(*v);
        }
        r
    }

    /// Merges every group of `N` registers of `r` (runs of `N / 2`).
    #[target_feature(enable = "avx2")]
    #[inline]
    fn level<const R: usize, const N: usize>(r: &mut [V; R]) {
        for g in 0..R / N {
            let q: [V; N] = std::array::from_fn(|i| r[g * N + i]);
            let q = merge::<N>(q);
            for i in 0..N {
                r[g * N + i] = q[i];
            }
        }
    }

    /// 8 x 8 transpose of 32-bit lanes.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn transpose(r: &mut [V; 8]) {
        let t0 = _mm256_unpacklo_epi32(r[0], r[1]);
        let t1 = _mm256_unpackhi_epi32(r[0], r[1]);
        let t2 = _mm256_unpacklo_epi32(r[2], r[3]);
        let t3 = _mm256_unpackhi_epi32(r[2], r[3]);
        let t4 = _mm256_unpacklo_epi32(r[4], r[5]);
        let t5 = _mm256_unpackhi_epi32(r[4], r[5]);
        let t6 = _mm256_unpacklo_epi32(r[6], r[7]);
        let t7 = _mm256_unpackhi_epi32(r[6], r[7]);
        let u0 = _mm256_unpacklo_epi64(t0, t2);
        let u1 = _mm256_unpackhi_epi64(t0, t2);
        let u2 = _mm256_unpacklo_epi64(t1, t3);
        let u3 = _mm256_unpackhi_epi64(t1, t3);
        let u4 = _mm256_unpacklo_epi64(t4, t6);
        let u5 = _mm256_unpackhi_epi64(t4, t6);
        let u6 = _mm256_unpacklo_epi64(t5, t7);
        let u7 = _mm256_unpackhi_epi64(t5, t7);
        r[0] = _mm256_permute2x128_si256(u0, u4, 0x20);
        r[1] = _mm256_permute2x128_si256(u1, u5, 0x20);
        r[2] = _mm256_permute2x128_si256(u2, u6, 0x20);
        r[3] = _mm256_permute2x128_si256(u3, u7, 0x20);
        r[4] = _mm256_permute2x128_si256(u0, u4, 0x31);
        r[5] = _mm256_permute2x128_si256(u1, u5, 0x31);
        r[6] = _mm256_permute2x128_si256(u2, u6, 0x31);
        r[7] = _mm256_permute2x128_si256(u3, u7, 0x31);
    }

    /// Sorts `R` registers (8 or 16): the lane columns of each group of 8
    /// sorted by Batcher's 8-input network (19 comparators), transposed,
    /// then merged.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn sort_regs<const R: usize>(r: &mut [V; R]) {
        for g in 0..R / 8 {
            let mut q: [V; 8] = std::array::from_fn(|i| r[8 * g + i]);
            macro_rules! c {
                ($($a:literal $b:literal),*) => {$(
                    let (x, y) = (q[$a], q[$b]);
                    q[$a] = _mm256_min_epu32(x, y);
                    q[$b] = _mm256_max_epu32(x, y);
                )*};
            }
            c!(0 1, 2 3, 4 5, 6 7, 0 2, 1 3, 4 6, 5 7, 1 2, 5 6,
               0 4, 1 5, 2 6, 3 7, 2 4, 3 5, 1 2, 3 4, 5 6);
            transpose(&mut q);
            for i in 0..8 {
                r[8 * g + i] = q[i];
            }
        }
        level::<R, 2>(r);
        level::<R, 4>(r);
        level::<R, 8>(r);
        if R == 16 {
            level::<R, 16>(r);
        }
    }

    /// The keys `k ^ flip` of up to 8 values at `p` (`m` of them), the
    /// lanes past them `u32::MAX`. Only the `m` values are read: callers
    /// pass a padded register's address by `wrapping_add` (it may lie past
    /// the end of the keys, where `add` would be undefined behaviour).
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const u32, m: usize, f: V) -> V {
        if m >= 8 {
            return _mm256_xor_si256(unsafe { _mm256_loadu_si256(p as *const V) }, f);
        }
        let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
        let mask = _mm256_cmpgt_epi32(_mm256_set1_epi32(m as i32), lanes);
        // A masked load reads only the lanes of the mask.
        let x = unsafe { _mm256_maskload_epi32(p as *const i32, mask) };
        _mm256_or_si256(_mm256_xor_si256(x, f), _mm256_andnot_si256(mask, _mm256_set1_epi32(-1)))
    }

    /// The first `m` lanes of `v ^ flip` written to `p` (a short tail
    /// through a copy on the stack: no masked store, which delays the
    /// loads that read it soon after).
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn store(p: *mut u32, m: usize, v: V, f: V) {
        let v = _mm256_xor_si256(v, f);
        if m >= 8 {
            unsafe { _mm256_storeu_si256(p as *mut V, v) };
            return;
        }
        let mut t = [0u32; 8];
        unsafe {
            _mm256_storeu_si256(t.as_mut_ptr() as *mut V, v);
            std::ptr::copy_nonoverlapping(t.as_ptr(), p, m);
        }
    }

    /// The `n` keys at `p` (at most `8 * R`) sorted in `R` registers, with the range check of
    /// `sort_or_range`.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn direct_or_range<const R: usize>(
        p: *mut u32,
        n: usize,
        f: V,
        narrow: usize,
    ) -> Option<(u32, u32)> {
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(8 * i), n.saturating_sub(8 * i), f)
        });
        let mut mn = r[0];
        let mut mx = _mm256_setzero_si256();
        for (i, &v) in r.iter().enumerate() {
            if 8 * i < n {
                mn = _mm256_min_epu32(mn, v);
                // Padding lanes (the maximum) left out of the max: the
                // lanes of a short last register read as its first key.
                let v = if n - 8 * i >= 8 {
                    r[i]
                } else {
                    let lanes = _mm256_setr_epi32(0, 1, 2, 3, 4, 5, 6, 7);
                    let real = _mm256_cmpgt_epi32(_mm256_set1_epi32((n - 8 * i) as i32), lanes);
                    _mm256_blendv_epi8(
                        _mm256_permutevar8x32_epi32(r[i], _mm256_setzero_si256()),
                        r[i],
                        real,
                    )
                };
                mx = _mm256_max_epu32(mx, v);
            }
        }
        let hmin = |v: V| {
            let v = _mm256_min_epu32(v, _mm256_permute2x128_si256(v, v, 1));
            let v = _mm256_min_epu32(v, _mm256_shuffle_epi32(v, 0b01_00_11_10));
            let v = _mm256_min_epu32(v, _mm256_shuffle_epi32(v, 0b10_11_00_01));
            _mm256_cvtsi256_si32(v) as u32
        };
        let hmax = |v: V| {
            let v = _mm256_max_epu32(v, _mm256_permute2x128_si256(v, v, 1));
            let v = _mm256_max_epu32(v, _mm256_shuffle_epi32(v, 0b01_00_11_10));
            let v = _mm256_max_epu32(v, _mm256_shuffle_epi32(v, 0b10_11_00_01));
            _mm256_cvtsi256_si32(v) as u32
        };
        let (lo, hi) = (hmin(mn), hmax(mx));
        if ((hi - lo) as usize) < narrow {
            return Some((lo, hi));
        }
        sort_regs::<R>(&mut r);
        for (i, &v) in r.iter().enumerate() {
            if 8 * i < n {
                unsafe { store(p.add(8 * i), n - 8 * i, v, f) };
            }
        }
        None
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn sort_or_range(
        bits: &mut [u32],
        flip: u32,
        narrow: usize,
    ) -> Option<(u32, u32)> {
        let n = bits.len();
        let f = _mm256_set1_epi32(flip as i32);
        let p = bits.as_mut_ptr();
        if n <= 64 {
            return unsafe { direct_or_range::<8>(p, n, f, narrow) };
        }
        if n <= 128 {
            return unsafe { direct_or_range::<16>(p, n, f, narrow) };
        }
        // Beyond 128 keys: one vector min / max pass first.
        let (mut mn, mut mx) = (_mm256_set1_epi32(-1), _mm256_setzero_si256());
        let mut i = 0;
        while i + 8 <= n {
            let v = _mm256_xor_si256(unsafe { _mm256_loadu_si256(p.add(i) as *const V) }, f);
            mn = _mm256_min_epu32(mn, v);
            mx = _mm256_max_epu32(mx, v);
            i += 8;
        }
        let mut lanes_mn = [0u32; 8];
        let mut lanes_mx = [0u32; 8];
        unsafe {
            _mm256_storeu_si256(lanes_mn.as_mut_ptr() as *mut V, mn);
            _mm256_storeu_si256(lanes_mx.as_mut_ptr() as *mut V, mx);
        }
        let (mut lo, mut hi) = (*lanes_mn.iter().min().unwrap(), *lanes_mx.iter().max().unwrap());
        for &k in &bits[i..] {
            let e = k ^ flip;
            lo = lo.min(e);
            hi = hi.max(e);
        }
        if ((hi - lo) as usize) < narrow {
            return Some((lo, hi));
        }
        unsafe { sort(bits, flip) };
        None
    }

    /// Merges the runs `a` and `b` (lengths non-zero multiples of 8) into
    /// `out`: `hi` holds the 8 largest keys loaded so far, each step merges
    /// it with the next 8 keys of the run with the smaller head and writes
    /// the lower 8.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn merge_runs(a: &[u32], b: &[u32], out: *mut u32) {
        let ld = |s: &[u32], i: usize| unsafe { _mm256_loadu_si256(s.as_ptr().add(i) as *const V) };
        let (mut i, mut j, mut o) = (8, 8, 0);
        let mut lo = ld(a, 0);
        let mut hi = ld(b, 0);
        loop {
            let q = merge::<2>([lo, hi]);
            hi = q[1];
            unsafe { _mm256_storeu_si256(out.add(o) as *mut V, q[0]) };
            o += 8;
            let take_a = if i < a.len() {
                j == b.len() || a[i] <= b[j]
            } else if j < b.len() {
                false
            } else {
                break;
            };
            if take_a {
                lo = ld(a, i);
                i += 8;
            } else {
                lo = ld(b, j);
                j += 8;
            }
        }
        unsafe { _mm256_storeu_si256(out.add(o) as *mut V, hi) };
    }

    /// The compare-exchanges listed by `$m`: the smaller register of each pair first.
    macro_rules! exchange {
        ($r:ident: $($a:literal $b:literal,)*) => {{
            $(
                let (x, y) = ($r[$a], $r[$b]);
                $r[$a] = _mm256_min_epu32(x, y);
                $r[$b] = _mm256_max_epu32(x, y);
            )*
        }};
    }

    /// The pairs of the written networks, to compare with `exchanges`.
    #[cfg(test)]
    macro_rules! listed {
        ($r:ident: $($a:literal $b:literal,)*) => {
            vec![$(($a as u8, $b as u8),)*]
        };
    }

    /// The network written for `n` registers (`net8`, `net16`, `net32`) and the one
    /// `exchanges` computes.
    #[cfg(test)]
    pub(super) fn networks(n: usize) -> (super::Pairs, super::Pairs) {
        let (list, len) = exchanges(n);
        let written = match n {
            8 => net8!(listed, n),
            16 => net16!(listed, n),
            _ => net32!(listed, n),
        };
        (written, list[..len].to_vec())
    }

    /// Compare-exchanges of a sorting network on `n` inputs (a power of two, 32 at most):
    /// Batcher's merge exchange, layer after layer; how many they are. The written networks
    /// come from it.
    #[cfg(test)]
    const fn exchanges(n: usize) -> ([(u8, u8); 192], usize) {
        let (mut list, mut len) = ([(0u8, 0u8); 192], 0);
        let mut p = 1;
        while p < n {
            let mut k = p;
            while k >= 1 {
                let mut j = k % p;
                while j + k < n {
                    let mut i = 0;
                    while i < k && i + j + k < n {
                        if (i + j) / (2 * p) == (i + j + k) / (2 * p) {
                            list[len] = ((i + j) as u8, (i + j + k) as u8);
                            len += 1;
                        }
                        i += 1;
                    }
                    j += 2 * k;
                }
                k /= 2;
            }
            p *= 2;
        }
        (list, len)
    }

    /// The lanes of `v` reversed within each group of `2 * W` lanes (`W` = 1, 2 or 4).
    #[target_feature(enable = "avx2")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        match W {
            1 => _mm256_shuffle_epi32(v, 0b10_11_00_01),
            2 => _mm256_shuffle_epi32(v, 0b00_01_10_11),
            _ => rev(v),
        }
    }

    /// In each group of `2 * W` lanes: the first `W` lanes of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        match W {
            1 => _mm256_blend_epi32(low, high, 0b1010_1010),
            2 => _mm256_blend_epi32(low, high, 0b1100_1100),
            _ => _mm256_blend_epi32(low, high, 0b1111_0000),
        }
    }

    /// The lanes of `v` exchanged with those `K` lanes away (`K` = 1 or 2), in pairs.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn swapped<const K: usize>(v: V) -> V {
        if K == 1 {
            _mm256_shuffle_epi32(v, 0b10_11_00_01)
        } else {
            _mm256_shuffle_epi32(v, 0b01_00_11_10)
        }
    }

    /// The registers of `r` hold sorted runs down the lanes, each run `W` lanes side by
    /// side (lane after lane); every two neighbour runs are merged into one of `2 * W`
    /// lanes. A bitonic merge: the second run is read backwards against the first one (the
    /// smaller key of each pair to the first run), then each half is cleaned: lanes `K`
    /// apart inside each register, then registers `d` apart, which costs a minimum and a
    /// maximum of whole registers.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn merge_lanes<const R: usize, const W: usize>(r: &mut [V; R]) {
        // By groups of 4 and 8 registers, each a short straight line: one loop over all the
        // registers is left as a loop over memory from 32 registers on.
        let (low, high) = r.split_at_mut(R / 2);
        let (low, high) = (low.as_chunks_mut::<4>().0, high.as_chunks_mut::<4>().0);
        for (a, b) in low.iter_mut().zip(high.iter_mut().rev()) {
            fold::<W>(a, b);
        }
        let groups = r.as_chunks_mut::<8>().0;
        for g in groups.iter_mut() {
            within::<W>(g);
        }
        let mut d = groups.len() / 2;
        while d > 0 {
            for i in (0..groups.len()).filter(|i| i & d == 0) {
                let (x, y) = groups.split_at_mut(i + d);
                order(&mut x[i], &mut y[0]);
            }
            d /= 2;
        }
        for g in groups.iter_mut() {
            let (x, y) = g.as_chunks_mut::<4>().0.split_at_mut(1);
            order(&mut x[0], &mut y[0]);
            for h in g.as_chunks_mut::<4>().0 {
                let (x, y) = h.as_chunks_mut::<2>().0.split_at_mut(1);
                order(&mut x[0], &mut y[0]);
                for q in h.as_chunks_mut::<2>().0 {
                    let (x, y) = q.as_chunks_mut::<1>().0.split_at_mut(1);
                    order(&mut x[0], &mut y[0]);
                }
            }
        }
    }

    /// First step of `merge_lanes`: register `i` of `a` against register `3 - i` of `b` read
    /// backwards, the smaller key of each pair to `a`'s run.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn fold<const W: usize>(a: &mut [V; 4], b: &mut [V; 4]) {
        for i in 0..4 {
            let (x, y) = (a[i], mirror::<W>(b[3 - i]));
            let (mn, mx) = (_mm256_min_epu32(x, y), _mm256_max_epu32(x, y));
            a[i] = halves::<W>(mn, mx);
            b[3 - i] = mirror::<W>(halves::<W>(mx, mn));
        }
    }

    /// Second step of `merge_lanes`: inside each register, lanes `W / 2` apart, then `W / 4`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn within<const W: usize>(g: &mut [V; 8]) {
        let mut k = W / 2;
        while k > 0 {
            for v in g.iter_mut() {
                let x = if k == 1 { swapped::<1>(*v) } else { swapped::<2>(*v) };
                let (mn, mx) = (_mm256_min_epu32(*v, x), _mm256_max_epu32(*v, x));
                *v = if k == 1 { halves::<1>(mn, mx) } else { halves::<2>(mn, mx) };
            }
            k /= 2;
        }
    }

    /// Lane by lane, the smaller key of `a[i]` and `b[i]` to `a`, the larger to `b`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn order<const N: usize>(a: &mut [V; N], b: &mut [V; N]) {
        for i in 0..N {
            let (x, y) = (a[i], b[i]);
            a[i] = _mm256_min_epu32(x, y);
            b[i] = _mm256_max_epu32(x, y);
        }
    }

    /// Sorts the `n` keys at `p` (at most `8 * R`; `R` = 8, 16 or 32) in `R` registers: each
    /// lane sorted down the registers by a network on `R` inputs (minima and maxima of whole
    /// registers, no key moved inside one), then the 8 lanes merged, two, four, eight; the
    /// keys then read lane after lane.
    ///
    /// Idea: the columns of all the registers sorted first, then merged (x86-simd-sort,
    /// Intel, 2022).
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn sort_columns<const R: usize>(p: *mut u32, n: usize, f: V) {
        const { assert!(R == 8 || R == 16 || R == 32) };
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(8 * i), n.saturating_sub(8 * i), f)
        });
        match R {
            8 => net8!(exchange, r),
            16 => net16!(exchange, r),
            _ => net32!(exchange, r),
        }
        merge_lanes::<R, 1>(&mut r);
        merge_lanes::<R, 2>(&mut r);
        merge_lanes::<R, 4>(&mut r);
        for g in 0..R / 8 {
            let mut q: [V; 8] = std::array::from_fn(|i| r[8 * g + i]);
            transpose(&mut q);
            // Lane `j` of these 8 registers: the keys from `j * R + 8 * g` on.
            for (j, &v) in q.iter().enumerate() {
                let at = j * R + 8 * g;
                if at < n {
                    unsafe { store(p.add(at), n - at, v, f) };
                }
            }
        }
    }

    /// `bits` (256 keys at most) sorted by `sort_columns`, in the fewest registers.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn columns(bits: &mut [u32], flip: u32) {
        let (n, p, f) = (bits.len(), bits.as_mut_ptr(), _mm256_set1_epi32(flip as i32));
        // SAFETY: `n` keys at `p`, no more than the registers hold.
        unsafe {
            match n {
                0..=64 => sort_columns::<8>(p, n, f),
                65..=128 => sort_columns::<16>(p, n, f),
                _ => sort_columns::<32>(p, n, f),
            }
        }
    }

    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn sort(bits: &mut [u32], flip: u32) {
        let n = bits.len();
        // Up to 256 keys: the networks on columns, against the form by blocks (one block up
        // to 128 keys, two blocks of 128 merged through a buffer beyond): 64 keys x0.6 of
        // the time, 128 keys x0.85, 256 keys x0.65 (Core Ultra 185H, cold). The 32 registers
        // cost the same however full: from three quarters of their keys only (the public
        // sort, 32 registers against the blocks: 129 keys x1.10 to x1.24, 160 keys x1.04 to
        // x1.15, 192 keys x1.00 to x1.07, 224 keys x0.76 to x0.84, 256 keys x0.72 to x0.80;
        // Haswell and Zen 2).
        if n <= super::WIDEST / 2 || n > super::WIDEST_FROM && n <= super::WIDEST {
            return unsafe { columns(bits, flip) };
        }
        let f = _mm256_set1_epi32(flip as i32);
        let p = bits.as_mut_ptr();
        // Blocks of 128 keys sorted into a buffer (padded with the
        // maximum), then merged pairwise, ping-pong between two buffers.
        let mut xb = std::mem::MaybeUninit::<[u32; BUF]>::uninit();
        let mut yb = std::mem::MaybeUninit::<[u32; BUF]>::uninit();
        let (mut px, mut py) = (xb.as_mut_ptr() as *mut u32, yb.as_mut_ptr() as *mut u32);
        // SAFETY: each block writes its slots of the source (the last one
        // 64 when the rest fits: less padding); each merge level writes all
        // `padded` slots of its destination.
        unsafe {
            let mut b = 0;
            while b < n {
                if n - b <= 64 {
                    let mut r: [V; 8] = std::array::from_fn(|i| {
                        load(p.wrapping_add(b + 8 * i), n.saturating_sub(b + 8 * i), f)
                    });
                    sort_regs::<8>(&mut r);
                    for (i, &v) in r.iter().enumerate() {
                        _mm256_storeu_si256(px.add(b + 8 * i) as *mut V, v);
                    }
                    b += 64;
                } else {
                    let mut r: [V; 16] = std::array::from_fn(|i| {
                        load(p.wrapping_add(b + 8 * i), n.saturating_sub(b + 8 * i), f)
                    });
                    sort_regs::<16>(&mut r);
                    for (i, &v) in r.iter().enumerate() {
                        _mm256_storeu_si256(px.add(b + 8 * i) as *mut V, v);
                    }
                    b += 128;
                }
            }
            // The last run merged only up to the multiple of 8 above its
            // keys, its padding (the maximum) sorted to its end (cold Ryzen
            // against the best rival, 150-450 keys: 6-27 more cells won).
            let padded = n.next_multiple_of(8);
            let mut w = 128;
            while w < padded {
                let src = std::slice::from_raw_parts(px, padded);
                let mut s = 0;
                while s < padded {
                    let mid = (s + w).min(padded);
                    let end = (s + 2 * w).min(padded);
                    if mid == end {
                        std::ptr::copy_nonoverlapping(px.add(s), py.add(s), end - s);
                    } else {
                        merge_runs(&src[s..mid], &src[mid..end], py.add(s));
                    }
                    s = end;
                }
                std::mem::swap(&mut px, &mut py);
                w *= 2;
            }
            for i in (0..n).step_by(8) {
                let v = _mm256_loadu_si256(px.add(i) as *const V);
                store(p.add(i), n - i, v, f);
            }
        }
    }
}

/// The networks on columns in AVX-512 registers (16 keys each, 32 real registers): 16
/// registers up to 256 keys, 32 up to 512: those of `vquick`, in the multithread sort.
#[cfg(all(target_arch = "x86_64", any(test, feature = "ab", feature = "voracious_multithread")))]
mod avx512 {
    use crate::engines::nets::{net16, net32};
    use std::arch::x86_64::*;

    type V = __m512i;
    /// Keys of a register.
    const LANES: usize = 16;

    /// The compare-exchanges listed by a written network: the smaller register of each pair
    /// first.
    macro_rules! exchange {
        ($r:ident: $($a:literal $b:literal,)*) => {{
            $(
                let (x, y) = ($r[$a], $r[$b]);
                $r[$a] = _mm512_min_epu32(x, y);
                $r[$b] = _mm512_max_epu32(x, y);
            )*
        }};
    }

    /// For each lane, the lane that mirrors it within its group of `2 * w` lanes.
    const fn mirrored(w: usize) -> [i32; LANES] {
        let (mut to, mut i) = ([0; LANES], 0);
        while i < LANES {
            to[i] = (i / (2 * w) * (2 * w) + (2 * w - 1 - i % (2 * w))) as i32;
            i += 1;
        }
        to
    }

    /// For each lane, the lane `k` away that pairs with it (groups of `2 * k` lanes).
    const fn paired(k: usize) -> [i32; LANES] {
        let (mut to, mut i) = ([0; LANES], 0);
        while i < LANES {
            to[i] = (i ^ k) as i32;
            i += 1;
        }
        to
    }

    /// The lanes of the second half of each group of `2 * w` lanes, as a mask.
    const fn upper(w: usize) -> u16 {
        let (mut mask, mut i) = (0u16, 0);
        while i < LANES {
            if i % (2 * w) >= w {
                mask |= 1 << i;
            }
            i += 1;
        }
        mask
    }

    /// The lanes of `v` moved as `to` says (lane `i` takes lane `to[i]`).
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn moved(v: V, to: &[i32; LANES]) -> V {
        // SAFETY: `to` holds a register.
        _mm512_permutexvar_epi32(unsafe { _mm512_loadu_si512(to.as_ptr().cast()) }, v)
    }

    /// The lanes of `v` reversed within each group of `2 * W` lanes.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V { moved(v, const { &mirrored(W) }) }

    /// In each group of `2 * W` lanes: the first `W` lanes of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        _mm512_mask_mov_epi32(low, const { upper(W) }, high)
    }

    /// As the AVX2 form: the runs of `W` lanes merged two by two into runs of `2 * W`.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn merge_lanes<const R: usize, const W: usize>(r: &mut [V; R]) {
        let (low, high) = r.split_at_mut(R / 2);
        let (low, high) = (low.as_chunks_mut::<4>().0, high.as_chunks_mut::<4>().0);
        for (a, b) in low.iter_mut().zip(high.iter_mut().rev()) {
            fold::<W>(a, b);
        }
        let groups = r.as_chunks_mut::<8>().0;
        for g in groups.iter_mut() {
            within::<W>(g);
        }
        let mut d = groups.len() / 2;
        while d > 0 {
            for i in (0..groups.len()).filter(|i| i & d == 0) {
                let (x, y) = groups.split_at_mut(i + d);
                order(&mut x[i], &mut y[0]);
            }
            d /= 2;
        }
        for g in groups.iter_mut() {
            let (x, y) = g.as_chunks_mut::<4>().0.split_at_mut(1);
            order(&mut x[0], &mut y[0]);
            for h in g.as_chunks_mut::<4>().0 {
                let (x, y) = h.as_chunks_mut::<2>().0.split_at_mut(1);
                order(&mut x[0], &mut y[0]);
                for q in h.as_chunks_mut::<2>().0 {
                    let (x, y) = q.as_chunks_mut::<1>().0.split_at_mut(1);
                    order(&mut x[0], &mut y[0]);
                }
            }
        }
    }

    /// First step of `merge_lanes`: register `i` of `a` against register `3 - i` of `b` read
    /// backwards, the smaller key of each pair to `a`'s run.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn fold<const W: usize>(a: &mut [V; 4], b: &mut [V; 4]) {
        for i in 0..4 {
            let (x, y) = (a[i], mirror::<W>(b[3 - i]));
            let (mn, mx) = (_mm512_min_epu32(x, y), _mm512_max_epu32(x, y));
            a[i] = halves::<W>(mn, mx);
            b[3 - i] = mirror::<W>(halves::<W>(mx, mn));
        }
    }

    /// Second step of `merge_lanes`: inside each register, lanes `W / 2` apart, then
    /// `W / 4`, down to neighbours.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn within<const W: usize>(g: &mut [V; 8]) {
        const PAIRED: [[i32; LANES]; 3] = [paired(1), paired(2), paired(4)];
        const UPPER: [u16; 3] = [upper(1), upper(2), upper(4)];
        let mut k = W / 2;
        while k > 0 {
            let at = k.trailing_zeros() as usize;
            for v in g.iter_mut() {
                let x = moved(*v, &PAIRED[at]);
                let (mn, mx) = (_mm512_min_epu32(*v, x), _mm512_max_epu32(*v, x));
                *v = _mm512_mask_mov_epi32(mn, UPPER[at], mx);
            }
            k /= 2;
        }
    }

    /// Lane by lane, the smaller key of `a[i]` and `b[i]` to `a`, the larger to `b`.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn order<const N: usize>(a: &mut [V; N], b: &mut [V; N]) {
        for i in 0..N {
            let (x, y) = (a[i], b[i]);
            a[i] = _mm512_min_epu32(x, y);
            b[i] = _mm512_max_epu32(x, y);
        }
    }

    /// 16 x 16 transpose of 32-bit lanes.
    #[target_feature(enable = "avx512f")]
    #[inline]
    fn transpose(r: &mut [V; LANES]) {
        let mut t = *r;
        for i in 0..8 {
            t[2 * i] = _mm512_unpacklo_epi32(r[2 * i], r[2 * i + 1]);
            t[2 * i + 1] = _mm512_unpackhi_epi32(r[2 * i], r[2 * i + 1]);
        }
        // `u[4 * j + c]`: in each quarter `q` of the register, column `4 * q + c` of the
        // rows `4 * j` to `4 * j + 3`.
        let mut u = t;
        for j in 0..4 {
            u[4 * j] = _mm512_unpacklo_epi64(t[4 * j], t[4 * j + 2]);
            u[4 * j + 1] = _mm512_unpackhi_epi64(t[4 * j], t[4 * j + 2]);
            u[4 * j + 2] = _mm512_unpacklo_epi64(t[4 * j + 1], t[4 * j + 3]);
            u[4 * j + 3] = _mm512_unpackhi_epi64(t[4 * j + 1], t[4 * j + 3]);
        }
        for c in 0..4 {
            // The quarters 0 and 2 of two registers, then their quarters 1 and 3.
            let first = _mm512_shuffle_i32x4(u[c], u[4 + c], 0x88);
            let first_odd = _mm512_shuffle_i32x4(u[c], u[4 + c], 0xDD);
            let last = _mm512_shuffle_i32x4(u[8 + c], u[12 + c], 0x88);
            let last_odd = _mm512_shuffle_i32x4(u[8 + c], u[12 + c], 0xDD);
            r[c] = _mm512_shuffle_i32x4(first, last, 0x88);
            r[8 + c] = _mm512_shuffle_i32x4(first, last, 0xDD);
            r[4 + c] = _mm512_shuffle_i32x4(first_odd, last_odd, 0x88);
            r[12 + c] = _mm512_shuffle_i32x4(first_odd, last_odd, 0xDD);
        }
    }

    /// The lanes of the first `m` keys of a register.
    #[inline]
    fn first(m: usize) -> u16 {
        if m >= LANES {
            u16::MAX
        } else {
            (1 << m) - 1
        }
    }

    /// Sorts the `n` keys at `p` (at most `16 * R`; `R` = 16 or 32) in `R` registers: each
    /// lane sorted down the registers by a network on `R` inputs, then the 16 lanes merged,
    /// two, four, eight, sixteen; the keys then read lane after lane. Incomplete registers
    /// are read and written under a mask, their other lanes the largest key.
    ///
    /// Idea: the columns of all the registers sorted first, then merged (x86-simd-sort,
    /// Intel, 2022).
    #[target_feature(enable = "avx512f")]
    #[inline(never)]
    unsafe fn sort_columns<const R: usize>(p: *mut u32, n: usize, f: V) {
        const { assert!(R == 16 || R == 32) };
        let most = _mm512_set1_epi32(-1);
        let mut r: [V; R] = std::array::from_fn(|i| {
            let mask = first(n.saturating_sub(LANES * i));
            // SAFETY: a masked load reads only the lanes of the mask, inside the `n` keys.
            let keys = unsafe { _mm512_maskz_loadu_epi32(mask, p.wrapping_add(LANES * i).cast()) };
            _mm512_mask_xor_epi32(most, mask, keys, f)
        });
        if R == 16 {
            net16!(exchange, r)
        } else {
            net32!(exchange, r)
        }
        merge_lanes::<R, 1>(&mut r);
        merge_lanes::<R, 2>(&mut r);
        merge_lanes::<R, 4>(&mut r);
        merge_lanes::<R, 8>(&mut r);
        for g in 0..R / LANES {
            let mut q: [V; LANES] = std::array::from_fn(|i| r[LANES * g + i]);
            transpose(&mut q);
            // Lane `j` of these 16 registers: the keys from `j * R + 16 * g` on.
            for (j, &v) in q.iter().enumerate() {
                let at = j * R + LANES * g;
                if at < n {
                    let v = _mm512_xor_si512(v, f);
                    // SAFETY: a masked store writes only the lanes of the mask, inside `n`.
                    unsafe { _mm512_mask_storeu_epi32(p.add(at).cast(), first(n - at), v) };
                }
            }
        }
    }

    /// `bits` (512 keys at most) sorted by `sort_columns`, in the fewest registers.
    #[target_feature(enable = "avx512f")]
    pub(super) unsafe fn columns(bits: &mut [u32], flip: u32) {
        let (n, p, f) = (bits.len(), bits.as_mut_ptr(), _mm512_set1_epi32(flip as i32));
        // SAFETY: `n` keys at `p`, no more than the registers hold.
        unsafe {
            if n <= 16 * LANES {
                sort_columns::<16>(p, n, f)
            } else {
                sort_columns::<32>(p, n, f)
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use super::BUF;
    #[cfg(any(test, feature = "ab"))] use crate::engines::nets::{net16, net32, net8};
    use std::arch::aarch64::*;

    type V = uint32x4_t;

    // SAFETY (all intrinsics of this module): NEON is part of AArch64.

    #[inline(always)]
    fn rev(v: V) -> V {
        unsafe {
            let x = vrev64q_u32(v);
            vextq_u32(x, x, 2)
        }
    }

    /// A bitonic register sorted ascending: lane distances 2, 1.
    #[inline(always)]
    fn clean(v: V) -> V {
        unsafe {
            let x = vextq_u32(v, v, 2);
            let (l, h) = (vminq_u32(v, x), vmaxq_u32(v, x));
            let v = vcombine_u32(vget_low_u32(l), vget_high_u32(h));
            let x = vrev64q_u32(v);
            let (l, h) = (vminq_u32(v, x), vmaxq_u32(v, x));
            vtrn1q_u32(l, h)
        }
    }

    /// Two ascending runs of `N / 2` registers (the halves of `r`) merged
    /// into one (`N` constant: unrolled, kept in registers).
    #[inline(always)]
    fn merge<const N: usize>(mut r: [V; N]) -> [V; N] {
        let h = N / 2;
        for i in 0..h / 2 {
            let (a, b) = (r[h + i], r[N - 1 - i]);
            r[h + i] = rev(b);
            r[N - 1 - i] = rev(a);
        }
        if h % 2 == 1 {
            r[h + h / 2] = rev(r[h + h / 2]);
        }
        let mut d = h;
        while d > 0 {
            for i in 0..N {
                if i & d == 0 {
                    let (a, b) = (r[i], r[i + d]);
                    unsafe {
                        r[i] = vminq_u32(a, b);
                        r[i + d] = vmaxq_u32(a, b);
                    }
                }
            }
            d /= 2;
        }
        for v in r.iter_mut() {
            *v = clean(*v);
        }
        r
    }

    /// Merges every group of `N` registers of `r` (runs of `N / 2`).
    #[inline(always)]
    fn level<const R: usize, const N: usize>(r: &mut [V; R]) {
        for g in 0..R / N {
            let q: [V; N] = std::array::from_fn(|i| r[g * N + i]);
            let q = merge::<N>(q);
            for i in 0..N {
                r[g * N + i] = q[i];
            }
        }
    }

    /// 4 x 4 transpose.
    #[inline(always)]
    fn transpose(r: &mut [V; 4]) {
        unsafe {
            let t0 = vtrn1q_u32(r[0], r[1]);
            let t1 = vtrn2q_u32(r[0], r[1]);
            let t2 = vtrn1q_u32(r[2], r[3]);
            let t3 = vtrn2q_u32(r[2], r[3]);
            let q = |a: V| vreinterpretq_u64_u32(a);
            r[0] = vreinterpretq_u32_u64(vtrn1q_u64(q(t0), q(t2)));
            r[1] = vreinterpretq_u32_u64(vtrn1q_u64(q(t1), q(t3)));
            r[2] = vreinterpretq_u32_u64(vtrn2q_u64(q(t0), q(t2)));
            r[3] = vreinterpretq_u32_u64(vtrn2q_u64(q(t1), q(t3)));
        }
    }

    /// Sorts `R` registers (16 or 32): the lane columns of each group of 4
    /// sorted (5 comparators), transposed, then merged.
    #[inline(always)]
    fn sort_regs<const R: usize>(r: &mut [V; R]) {
        for g in 0..R / 4 {
            let mut q: [V; 4] = std::array::from_fn(|i| r[4 * g + i]);
            for &(a, b) in [(0, 1), (2, 3), (0, 2), (1, 3), (1, 2)].iter() {
                let (x, y) = (q[a], q[b]);
                unsafe {
                    q[a] = vminq_u32(x, y);
                    q[b] = vmaxq_u32(x, y);
                }
            }
            transpose(&mut q);
            for i in 0..4 {
                r[4 * g + i] = q[i];
            }
        }
        level::<R, 2>(r);
        level::<R, 4>(r);
        level::<R, 8>(r);
        level::<R, 16>(r);
        if R == 32 {
            level::<R, 32>(r);
        }
    }

    /// The keys `k ^ flip` of up to 4 values at `p` (`m` of them), the
    /// lanes past them `u32::MAX`. Only the `m` values are read: callers
    /// pass a padded register's address by `wrapping_add` (it may lie past
    /// the end of the keys, where `add` would be undefined behaviour).
    #[inline(always)]
    unsafe fn load(p: *const u32, m: usize, f: V) -> V {
        unsafe {
            if m >= 4 {
                return veorq_u32(vld1q_u32(p), f);
            }
            let mut t = [u32::MAX; 4];
            for (i, ti) in t.iter_mut().take(m).enumerate() {
                *ti = p.add(i).read() ^ vgetq_lane_u32(f, 0);
            }
            vld1q_u32(t.as_ptr())
        }
    }

    /// The first `m` lanes of `v ^ flip` written to `p`.
    #[inline(always)]
    unsafe fn store(p: *mut u32, m: usize, v: V, f: V) {
        unsafe {
            let v = veorq_u32(v, f);
            if m >= 4 {
                vst1q_u32(p, v);
                return;
            }
            let mut t = [0u32; 4];
            vst1q_u32(t.as_mut_ptr(), v);
            std::ptr::copy_nonoverlapping(t.as_ptr(), p, m);
        }
    }

    /// The compare-exchanges listed by a written network: the smaller register of each pair
    /// first.
    #[cfg(any(test, feature = "ab"))]
    macro_rules! exchange {
        ($r:ident: $($a:literal $b:literal,)*) => {{
            $(
                ($r[$a], $r[$b]) = sorted($r[$a], $r[$b]);
            )*
        }};
    }

    /// Lane by lane, the smaller key of `x` and `y`, then the larger.
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    fn sorted(x: V, y: V) -> (V, V) { unsafe { (vminq_u32(x, y), vmaxq_u32(x, y)) } }

    /// The lanes of `v` reversed within each group of `2 * W` lanes (`W` = 1 or 2).
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    fn mirror<const W: usize>(v: V) -> V {
        if W == 1 {
            unsafe { vrev64q_u32(v) }
        } else {
            rev(v)
        }
    }

    /// In each group of `2 * W` lanes: the first `W` lanes of `low`, the last `W` of `high`.
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    fn halves<const W: usize>(low: V, high: V) -> V {
        unsafe {
            if W == 1 {
                // The odd lanes of `high` over the even lanes of `low`.
                let odd = vreinterpretq_u32_u64(vdupq_n_u64(0xFFFF_FFFF_0000_0000));
                vbslq_u32(odd, high, low)
            } else {
                vcombine_u32(vget_low_u32(low), vget_high_u32(high))
            }
        }
    }

    /// The registers of `r` hold sorted runs down the lanes, each run `W` lanes side by
    /// side; every two neighbour runs are merged into one of `2 * W` lanes (as the AVX2
    /// form: a bitonic merge, by groups of 4 and 8 registers).
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    fn merge_lanes<const R: usize, const W: usize>(r: &mut [V; R]) {
        let (low, high) = r.split_at_mut(R / 2);
        let (low, high) = (low.as_chunks_mut::<4>().0, high.as_chunks_mut::<4>().0);
        for (a, b) in low.iter_mut().zip(high.iter_mut().rev()) {
            for i in 0..4 {
                let (mn, mx) = sorted(a[i], mirror::<W>(b[3 - i]));
                a[i] = halves::<W>(mn, mx);
                b[3 - i] = mirror::<W>(halves::<W>(mx, mn));
            }
        }
        let groups = r.as_chunks_mut::<8>().0;
        if W == 2 {
            // Inside each register, the neighbour lanes.
            for v in groups.iter_mut().flatten() {
                let (mn, mx) = sorted(*v, mirror::<1>(*v));
                *v = halves::<1>(mn, mx);
            }
        }
        let mut d = groups.len() / 2;
        while d > 0 {
            for i in (0..groups.len()).filter(|i| i & d == 0) {
                let (x, y) = groups.split_at_mut(i + d);
                order(&mut x[i], &mut y[0]);
            }
            d /= 2;
        }
        for g in groups.iter_mut() {
            let (x, y) = g.as_chunks_mut::<4>().0.split_at_mut(1);
            order(&mut x[0], &mut y[0]);
            for h in g.as_chunks_mut::<4>().0 {
                let (x, y) = h.as_chunks_mut::<2>().0.split_at_mut(1);
                order(&mut x[0], &mut y[0]);
                for q in h.as_chunks_mut::<2>().0 {
                    let (x, y) = q.as_chunks_mut::<1>().0.split_at_mut(1);
                    order(&mut x[0], &mut y[0]);
                }
            }
        }
    }

    /// Lane by lane, the smaller key of `a[i]` and `b[i]` to `a`, the larger to `b`.
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    fn order<const N: usize>(a: &mut [V; N], b: &mut [V; N]) {
        for i in 0..N {
            (a[i], b[i]) = sorted(a[i], b[i]);
        }
    }

    /// Sorts the `n` keys at `p` (at most `4 * R`; `R` = 8, 16 or 32) in `R` registers: each
    /// lane sorted down the registers by a network on `R` inputs, then the 4 lanes merged,
    /// two, then four; the keys then read lane after lane.
    ///
    /// Idea: the columns of all the registers sorted first, then merged (x86-simd-sort,
    /// Intel, 2022).
    #[cfg(any(test, feature = "ab"))]
    #[inline(never)]
    unsafe fn sort_columns<const R: usize>(p: *mut u32, n: usize, f: V) {
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(4 * i), n.saturating_sub(4 * i), f)
        });
        // SAFETY: `n` keys at `p`, loaded in the `R` registers.
        unsafe { sorted_columns(&mut r, p, n, f) };
    }

    /// `sort_columns` from the registers already loaded: sorted, then written at `p`.
    #[cfg(any(test, feature = "ab"))]
    #[inline(always)]
    unsafe fn sorted_columns<const R: usize>(r: &mut [V; R], p: *mut u32, n: usize, f: V) {
        const { assert!(R == 8 || R == 16 || R == 32) };
        match R {
            8 => net8!(exchange, r),
            16 => net16!(exchange, r),
            _ => net32!(exchange, r),
        }
        merge_lanes::<R, 1>(r);
        merge_lanes::<R, 2>(r);
        for g in 0..R / 4 {
            let mut q: [V; 4] = std::array::from_fn(|i| r[4 * g + i]);
            transpose(&mut q);
            // Lane `j` of these 4 registers: the keys from `j * R + 4 * g` on.
            for (j, &v) in q.iter().enumerate() {
                let at = j * R + 4 * g;
                if at < n {
                    unsafe { store(p.add(at), n - at, v, f) };
                }
            }
        }
    }

    /// `bits` (128 keys at most) sorted by `sort_columns`, in the fewest registers.
    #[cfg(any(test, feature = "ab"))]
    pub(super) unsafe fn columns(bits: &mut [u32], flip: u32) {
        let (n, p, f) = (bits.len(), bits.as_mut_ptr(), unsafe { vdupq_n_u32(flip) });
        // SAFETY: `n` keys at `p`, no more than the registers hold.
        unsafe {
            match n {
                0..=32 => sort_columns::<8>(p, n, f),
                33..=64 => sort_columns::<16>(p, n, f),
                _ => sort_columns::<32>(p, n, f),
            }
        }
    }

    /// Sorts the `n` keys at `p` (at most `4 * R`) in `R` registers.
    #[inline(always)]
    unsafe fn sort_direct<const R: usize>(p: *mut u32, n: usize, f: V) {
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(4 * i), n.saturating_sub(4 * i), f)
        });
        sort_regs::<R>(&mut r);
        for (i, &v) in r.iter().enumerate() {
            if 4 * i < n {
                unsafe { store(p.add(4 * i), n - 4 * i, v, f) };
            }
        }
    }

    /// The `n` keys at `p` (at most `8 * R`) sorted in `R` registers, with the range check of
    /// `sort_or_range`.
    #[inline(always)]
    unsafe fn direct_or_range<const R: usize>(
        p: *mut u32,
        n: usize,
        f: V,
        narrow: usize,
    ) -> Option<(u32, u32)> {
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(4 * i), n.saturating_sub(4 * i), f)
        });
        let (mut lo, mut hi) = (u32::MAX, 0u32);
        unsafe {
            for (i, &v) in r.iter().enumerate() {
                if 4 * i < n {
                    lo = lo.min(vminvq_u32(v));
                    if n - 4 * i >= 4 {
                        hi = hi.max(vmaxvq_u32(r[i]));
                    } else {
                        for j in 4 * i..n {
                            hi = hi.max(p.add(j).read() ^ vgetq_lane_u32(f, 0));
                        }
                    }
                }
            }
        }
        if ((hi - lo) as usize) < narrow {
            return Some((lo, hi));
        }
        #[cfg(feature = "ab")]
        if super::trial_columns() {
            // SAFETY: `n` keys at `p`, loaded in the `R` registers.
            unsafe { sorted_columns(&mut r, p, n, f) };
            return None;
        }
        sort_regs::<R>(&mut r);
        for (i, &v) in r.iter().enumerate() {
            if 4 * i < n {
                unsafe { store(p.add(4 * i), n - 4 * i, v, f) };
            }
        }
        None
    }

    pub(super) unsafe fn sort_or_range(
        bits: &mut [u32],
        flip: u32,
        narrow: usize,
    ) -> Option<(u32, u32)> {
        let n = bits.len();
        let f = unsafe { vdupq_n_u32(flip) };
        let p = bits.as_mut_ptr();
        #[cfg(feature = "ab")]
        if n <= 32 && super::trial_columns() {
            return unsafe { direct_or_range::<8>(p, n, f, narrow) };
        }
        if n <= 64 {
            unsafe { direct_or_range::<16>(p, n, f, narrow) }
        } else {
            unsafe { direct_or_range::<32>(p, n, f, narrow) }
        }
    }

    /// Merges the runs `a` and `b` (lengths non-zero multiples of 8) into
    /// `out`, 8 keys (two registers) per step.
    #[inline(always)]
    unsafe fn merge_runs(a: &[u32], b: &[u32], out: *mut u32) {
        let ld = |s: &[u32], i: usize| unsafe {
            [vld1q_u32(s.as_ptr().add(i)), vld1q_u32(s.as_ptr().add(i + 4))]
        };
        let (mut i, mut j, mut o) = (8, 8, 0);
        let mut lo = ld(a, 0);
        let mut hi = ld(b, 0);
        loop {
            let q = merge::<4>([lo[0], lo[1], hi[0], hi[1]]);
            hi = [q[2], q[3]];
            unsafe {
                vst1q_u32(out.add(o), q[0]);
                vst1q_u32(out.add(o + 4), q[1]);
            }
            o += 8;
            let take_a = if i < a.len() {
                j == b.len() || a[i] <= b[j]
            } else if j < b.len() {
                false
            } else {
                break;
            };
            if take_a {
                lo = ld(a, i);
                i += 8;
            } else {
                lo = ld(b, j);
                j += 8;
            }
        }
        unsafe {
            vst1q_u32(out.add(o), hi[0]);
            vst1q_u32(out.add(o + 4), hi[1]);
        }
    }

    pub(super) unsafe fn sort(bits: &mut [u32], flip: u32) {
        let n = bits.len();
        let f = unsafe { vdupq_n_u32(flip) };
        let p = bits.as_mut_ptr();
        if n <= 64 {
            unsafe { sort_direct::<16>(p, n, f) };
            return;
        }
        if n <= 128 {
            unsafe { sort_direct::<32>(p, n, f) };
            return;
        }
        let mut xb = std::mem::MaybeUninit::<[u32; BUF]>::uninit();
        let mut yb = std::mem::MaybeUninit::<[u32; BUF]>::uninit();
        let (mut px, mut py) = (xb.as_mut_ptr() as *mut u32, yb.as_mut_ptr() as *mut u32);
        // SAFETY: as the AVX2 version.
        unsafe {
            let mut b = 0;
            while b < n {
                if n - b <= 64 {
                    let mut r: [V; 16] = std::array::from_fn(|i| {
                        load(p.wrapping_add(b + 4 * i), n.saturating_sub(b + 4 * i), f)
                    });
                    sort_regs::<16>(&mut r);
                    for (i, &v) in r.iter().enumerate() {
                        vst1q_u32(px.add(b + 4 * i), v);
                    }
                    b += 64;
                } else {
                    let mut r: [V; 32] = std::array::from_fn(|i| {
                        load(p.wrapping_add(b + 4 * i), n.saturating_sub(b + 4 * i), f)
                    });
                    sort_regs::<32>(&mut r);
                    for (i, &v) in r.iter().enumerate() {
                        vst1q_u32(px.add(b + 4 * i), v);
                    }
                    b += 128;
                }
            }
            let padded = b;
            let mut w = 128;
            while w < padded {
                let src = std::slice::from_raw_parts(px, padded);
                let mut s = 0;
                while s < padded {
                    let mid = (s + w).min(padded);
                    let end = (s + 2 * w).min(padded);
                    if mid == end {
                        std::ptr::copy_nonoverlapping(px.add(s), py.add(s), end - s);
                    } else {
                        merge_runs(&src[s..mid], &src[mid..end], py.add(s));
                    }
                    s = end;
                }
                std::mem::swap(&mut px, &mut py);
                w *= 2;
            }
            for i in (0..n).step_by(4) {
                let v = vld1q_u32(px.add(i));
                store(p.add(i), n - i, v, f);
            }
        }
    }
}

#[cfg(test)] mod tests;
