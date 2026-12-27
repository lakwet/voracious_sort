//! 64-bit keys sorted by comparison networks in SIMD registers, up to `MAX` keys: AVX2 on
//! x86-64 (detected at run time, 4 keys per register). Keys are compared as `k ^ flip` (the
//! sign bit for signed keys).
//!
//! The keys are loaded in 8, 16 or 32 registers; each lane is sorted down the registers by
//! a network (minima and maxima of whole registers), then the 4 lanes are merged, two, then
//! four; the keys are then read lane after lane.
//!
//! Idea: the columns of all the registers sorted first, then merged (x86-simd-sort, Intel,
//! 2022).

// Elsewhere than on x86-64 nothing is reached, for now.
#![cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]

/// The largest array sorted here: 32 registers of 4 keys.
pub(crate) const MAX: usize = 128;

/// Whether this CPU runs the networks.
#[inline]
pub(crate) fn available() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        x86_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Sorts `bits` (at most `MAX` keys) compared as `k ^ flip`. Callers check `available()`
/// first.
pub(crate) fn sort(bits: &mut [u64], flip: u64) {
    // A hard check (once per call): the registers hold `MAX` keys and would leave the others.
    assert!(bits.len() <= MAX, "simd64::sort: {} keys", bits.len());
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: the caller checked that AVX2 is available.
        unsafe { avx2::columns(bits, flip) }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = flip;
        unreachable!("no SIMD networks here")
    }
}

#[cfg(target_arch = "x86_64")]
mod avx2 {
    use crate::engines::nets::{net16, net32, net8};
    use std::arch::x86_64::*;

    type V = __m256i;
    /// Keys of a register.
    const LANES: usize = 4;

    /// Lane by lane, the smaller key of `x` and `y`, then the larger (signed keys). AVX2
    /// has no minimum of 64-bit lanes: the keys are exchanged where the compare says so.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn sorted(x: V, y: V) -> (V, V) {
        let exchange = _mm256_and_si256(_mm256_xor_si256(x, y), _mm256_cmpgt_epi64(x, y));
        (_mm256_xor_si256(x, exchange), _mm256_xor_si256(y, exchange))
    }

    /// The keys `k ^ f` of up to 4 values at `p` (`m` of them), the lanes past them
    /// `i64::MAX`. Only the `m` values are read: callers pass a padded register's address by
    /// `wrapping_add` (it may lie past the end of the keys).
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const u64, m: usize, f: V) -> V {
        if m >= LANES {
            return _mm256_xor_si256(unsafe { _mm256_loadu_si256(p as *const V) }, f);
        }
        let mask = _mm256_cmpgt_epi64(_mm256_set1_epi64x(m as i64), _mm256_setr_epi64x(0, 1, 2, 3));
        // A masked load reads only the lanes of the mask.
        let x = _mm256_xor_si256(unsafe { _mm256_maskload_epi64(p as *const i64, mask) }, f);
        _mm256_blendv_epi8(_mm256_set1_epi64x(i64::MAX), x, mask)
    }

    /// The first `m` lanes of `v ^ f` written to `p` (a short tail through a copy on the
    /// stack: no masked store, which delays the loads that read it soon after).
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn store(p: *mut u64, m: usize, v: V, f: V) {
        let v = _mm256_xor_si256(v, f);
        if m >= LANES {
            unsafe { _mm256_storeu_si256(p as *mut V, v) };
            return;
        }
        let mut t = [0u64; LANES];
        unsafe {
            _mm256_storeu_si256(t.as_mut_ptr() as *mut V, v);
            std::ptr::copy_nonoverlapping(t.as_ptr(), p, m);
        }
    }

    /// 4 x 4 transpose of 64-bit lanes.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn transpose(r: &mut [V; 4]) {
        let t0 = _mm256_unpacklo_epi64(r[0], r[1]);
        let t1 = _mm256_unpackhi_epi64(r[0], r[1]);
        let t2 = _mm256_unpacklo_epi64(r[2], r[3]);
        let t3 = _mm256_unpackhi_epi64(r[2], r[3]);
        r[0] = _mm256_permute2x128_si256(t0, t2, 0x20);
        r[1] = _mm256_permute2x128_si256(t1, t3, 0x20);
        r[2] = _mm256_permute2x128_si256(t0, t2, 0x31);
        r[3] = _mm256_permute2x128_si256(t1, t3, 0x31);
    }

    /// The compare-exchanges listed by a written network: the smaller register of each pair
    /// first.
    macro_rules! exchange {
        ($r:ident: $($a:literal $b:literal,)*) => {{
            $(
                ($r[$a], $r[$b]) = sorted($r[$a], $r[$b]);
            )*
        }};
    }

    /// The lanes of `v` reversed within each group of `2 * W` lanes (`W` = 1 or 2).
    #[target_feature(enable = "avx2")]
    #[inline]
    fn mirror<const W: usize>(v: V) -> V {
        if W == 1 {
            _mm256_permute4x64_epi64(v, 0b10_11_00_01)
        } else {
            _mm256_permute4x64_epi64(v, 0b00_01_10_11)
        }
    }

    /// In each group of `2 * W` lanes: the first `W` lanes of `low`, the last `W` of `high`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn halves<const W: usize>(low: V, high: V) -> V {
        if W == 1 {
            _mm256_blend_epi32(low, high, 0b1100_1100)
        } else {
            _mm256_blend_epi32(low, high, 0b1111_0000)
        }
    }

    /// The registers of `r` hold sorted runs down the lanes, each run `W` lanes side by
    /// side (lane after lane); every two neighbour runs are merged into one of `2 * W`
    /// lanes. A bitonic merge: the second run is read backwards against the first one (the
    /// smaller key of each pair to the first run), then each half is cleaned: lanes apart
    /// inside each register, then registers `d` apart. By groups of 4 and 8 registers, each
    /// a short straight line (one loop over 32 registers is left as a loop over memory).
    #[target_feature(enable = "avx2")]
    #[inline]
    fn merge_lanes<const R: usize, const W: usize>(r: &mut [V; R]) {
        let (low, high) = r.split_at_mut(R / 2);
        let (low, high) = (low.as_chunks_mut::<4>().0, high.as_chunks_mut::<4>().0);
        for (a, b) in low.iter_mut().zip(high.iter_mut().rev()) {
            fold::<W>(a, b);
        }
        let groups = r.as_chunks_mut::<8>().0;
        if W == 2 {
            for g in groups.iter_mut() {
                within(g);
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

    /// First step of `merge_lanes`: register `i` of `a` against register `3 - i` of `b` read
    /// backwards, the smaller key of each pair to `a`'s run.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn fold<const W: usize>(a: &mut [V; 4], b: &mut [V; 4]) {
        for i in 0..4 {
            let (mn, mx) = sorted(a[i], mirror::<W>(b[3 - i]));
            a[i] = halves::<W>(mn, mx);
            b[3 - i] = mirror::<W>(halves::<W>(mx, mn));
        }
    }

    /// Second step of `merge_lanes` for runs of two lanes: inside each register, the
    /// neighbour lanes.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn within(g: &mut [V; 8]) {
        for v in g.iter_mut() {
            let (mn, mx) = sorted(*v, mirror::<1>(*v));
            *v = halves::<1>(mn, mx);
        }
    }

    /// Lane by lane, the smaller key of `a[i]` and `b[i]` to `a`, the larger to `b`.
    #[target_feature(enable = "avx2")]
    #[inline]
    fn order<const N: usize>(a: &mut [V; N], b: &mut [V; N]) {
        for i in 0..N {
            (a[i], b[i]) = sorted(a[i], b[i]);
        }
    }

    /// Sorts the `n` keys at `p` (at most `4 * R`; `R` = 8, 16 or 32) in `R` registers.
    #[target_feature(enable = "avx2")]
    #[inline(never)]
    unsafe fn sort_columns<const R: usize>(p: *mut u64, n: usize, f: V) {
        const { assert!(R == 8 || R == 16 || R == 32) };
        let mut r: [V; R] = std::array::from_fn(|i| unsafe {
            load(p.wrapping_add(LANES * i), n.saturating_sub(LANES * i), f)
        });
        match R {
            8 => net8!(exchange, r),
            16 => net16!(exchange, r),
            _ => net32!(exchange, r),
        }
        merge_lanes::<R, 1>(&mut r);
        merge_lanes::<R, 2>(&mut r);
        for g in 0..R / LANES {
            let mut q: [V; LANES] = std::array::from_fn(|i| r[LANES * g + i]);
            transpose(&mut q);
            // Lane `j` of these 4 registers: the keys from `j * R + 4 * g` on.
            for (j, &v) in q.iter().enumerate() {
                let at = j * R + LANES * g;
                if at < n {
                    unsafe { store(p.add(at), n - at, v, f) };
                }
            }
        }
    }

    /// `bits` (`MAX` keys at most) sorted by `sort_columns`, in the fewest registers.
    #[target_feature(enable = "avx2")]
    pub(super) unsafe fn columns(bits: &mut [u64], flip: u64) {
        // Signed compares: the keys' order as that of signed integers.
        let f = _mm256_set1_epi64x((flip ^ (1 << 63)) as i64);
        let (n, p) = (bits.len(), bits.as_mut_ptr());
        // SAFETY: `n` keys at `p`, no more than the registers hold.
        unsafe {
            match n {
                0..=32 => sort_columns::<8>(p, n, f),
                33..=64 => sort_columns::<16>(p, n, f),
                _ => sort_columns::<32>(p, n, f),
            }
        }
    }
}

#[cfg(test)] mod tests;
