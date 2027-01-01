//! x86: the 64-bit block merge streams on AVX2, eight keys per step in two
//! 256-bit registers (`V = (__m256i, __m256i)`), keeping the carried high
//! block in descending order so each step avoids reversing it and resolves the
//! final two bitonic stages with two cross-lane swaps per half.

use std::arch::x86_64::*;

type E = u64;
/// Eight keys in two 256-bit registers, held in signed order (`vpcmpgtq` is
/// signed): the key of `Lane::key` with the sign bit flipped.
type V = (__m256i, __m256i);
const W: usize = 8;

#[inline(always)]
unsafe fn neg_mask(v: __m256i) -> __m256i { _mm256_cmpgt_epi64(_mm256_setzero_si256(), v) }

/// Bits to the signed-order key (its own inverse for all modes `M`).
#[inline(always)]
unsafe fn to_key<const M: u8>(v: __m256i) -> __m256i {
    match M {
        0 => _mm256_xor_si256(v, _mm256_set1_epi64x(i64::MIN)),
        1 => v,
        // Negative floats: every bit but the sign flipped.
        _ => _mm256_xor_si256(v, _mm256_and_si256(neg_mask(v), _mm256_set1_epi64x(i64::MAX))),
    }
}

#[inline(always)]
unsafe fn ld<const M: u8>(p: *const u64) -> V {
    let p = p as *const __m256i;
    (to_key::<M>(_mm256_loadu_si256(p)), to_key::<M>(_mm256_loadu_si256(p.add(1))))
}

#[inline(always)]
unsafe fn st<const M: u8>(p: *mut u64, v: V) {
    let p = p as *mut __m256i;
    _mm256_storeu_si256(p, to_key::<M>(v.0));
    _mm256_storeu_si256(p.add(1), to_key::<M>(v.1));
}

#[inline(always)]
fn pick(c: bool, a: *const u64, b: *const u64) -> *const u64 {
    std::hint::select_unpredictable(c, a, b)
}

/// Lane-wise signed 64-bit compare-exchange: returns `(min(a, b), max(a, b))`.
#[inline(always)]
unsafe fn cx(a: __m256i, b: __m256i) -> (__m256i, __m256i) {
    let gt = _mm256_cmpgt_epi64(a, b);
    (_mm256_blendv_epi8(a, b, gt), _mm256_blendv_epi8(b, a, gt))
}

/// Final two bitonic stages (distance 2, then distance 1) on a 4-lane bitonic
/// vector, producing ascending order (`DESC == false`) or descending order
/// (`DESC == true`) using the same two lane-mask constants.
#[inline(always)]
unsafe fn sort4<const DESC: bool>(x: __m256i) -> __m256i {
    let m2 = _mm256_setr_epi64x(0, 0, -1, -1);
    let m1 = _mm256_setr_epi64x(0, -1, 0, -1);
    let sw2 = _mm256_permute2x128_si256::<0x01>(x, x);
    let gt2 = _mm256_xor_si256(_mm256_cmpgt_epi64(x, sw2), m2);
    let y = if DESC { _mm256_blendv_epi8(sw2, x, gt2) } else { _mm256_blendv_epi8(x, sw2, gt2) };
    let sw1 = _mm256_shuffle_epi32::<0x4E>(y);
    let gt1 = _mm256_xor_si256(_mm256_cmpgt_epi64(y, sw1), m1);
    if DESC {
        _mm256_blendv_epi8(sw1, y, gt1)
    } else {
        _mm256_blendv_epi8(y, sw1, gt1)
    }
}

/// Reverse an 8-key block `(v0, v1)` into descending order.
#[inline(always)]
unsafe fn rev8(v: V) -> V {
    (_mm256_permute4x64_epi64::<0x1B>(v.1), _mm256_permute4x64_epi64::<0x1B>(v.0))
}

/// Bitonic merge of ascending `a` (8 keys) and descending `b_rev` (8 keys):
/// returns `(lo_asc, hi_desc)`.
#[inline(always)]
unsafe fn net_rev(a: V, b_rev: V) -> (V, V) {
    // Distance 8.
    let (l0, h0) = cx(a.0, b_rev.0);
    let (l1, h1) = cx(a.1, b_rev.1);
    // Distance 4.
    let (l_lo, l_hi) = cx(l0, l1);
    let (h_lo, h_hi) = cx(h0, h1);
    // Distance 2 and distance 1 on each 4-key quarter.
    ((sort4::<false>(l_lo), sort4::<false>(l_hi)), (sort4::<true>(h_hi), sort4::<true>(h_lo)))
}

struct Stream {
    pa: *const E,
    ea: *const E,
    pb: *const E,
    eb: *const E,
    pd: *mut E,
    hi_rev: V,
}

#[inline(always)]
unsafe fn step_val<const M: u8>(
    pa: &mut *const E,
    pb: &mut *const E,
    pd: &mut *mut E,
    hi_rev: &mut V,
) {
    let take_a = super::Lane::key::<M>(**pa) <= super::Lane::key::<M>(**pb);
    let p = pick(take_a, *pa, *pb);
    *pa = pick(take_a, pa.add(W), *pa);
    *pb = pick(take_a, *pb, pb.add(W));
    let (lo, h_rev) = net_rev(ld::<M>(p), *hi_rev);
    st::<M>(*pd, lo);
    *pd = pd.add(W);
    *hi_rev = h_rev;
}

#[inline(always)]
unsafe fn safe(s: &Stream) -> usize {
    (s.ea.offset_from(s.pa) as usize).min(s.eb.offset_from(s.pb) as usize) / W
}

#[inline(always)]
unsafe fn finish<const M: u8>(s: &Stream) {
    let mut kept = [0u64; W];
    st::<M>(kept.as_mut_ptr(), rev8(s.hi_rev));
    let ra = std::slice::from_raw_parts(s.pa, s.ea.offset_from(s.pa) as usize);
    let rb = std::slice::from_raw_parts(s.pb, s.eb.offset_from(s.pb) as usize);
    let dst = std::slice::from_raw_parts_mut(s.pd, W + ra.len() + rb.len());
    let (short, long) = if ra.len() <= rb.len() { (ra, rb) } else { (rb, ra) };
    if short.len() <= W {
        let mut small = [0u64; 2 * W];
        let small = &mut small[..W + short.len()];
        super::scalar::<E, M>(&kept, short, small);
        super::scalar::<E, M>(small, long, dst);
    } else {
        let mut tmp = vec![0u64; W + short.len()];
        super::scalar::<E, M>(&kept, short, &mut tmp);
        super::scalar::<E, M>(&tmp, long, dst);
    }
}

#[inline(always)]
unsafe fn start<const M: u8>(a: &[E], b: &[E], d: *mut E) -> Stream {
    let (lo, hi_rev) = net_rev(ld::<M>(a.as_ptr()), rev8(ld::<M>(b.as_ptr())));
    st::<M>(d, lo);
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    Stream {
        pa: pa.add(W),
        ea: pa.add(a.len()),
        pb: pb.add(W),
        eb: pb.add(b.len()),
        pd: d.add(W),
        hi_rev,
    }
}

#[inline(always)]
unsafe fn run_all<const M: u8>(streams: &mut [Stream]) {
    loop {
        let m = streams.iter().map(|s| safe(s)).min().unwrap_or(0);
        if m == 0 {
            break;
        }
        match streams {
            [s0, s1] => {
                // Keep active stream pointers and carried blocks in local
                // registers so stores through `pd` do not force reloads from
                // the `Stream` stack array.
                let (mut a0, mut b0, mut d0, mut h0) = (s0.pa, s0.pb, s0.pd, s0.hi_rev);
                let (mut a1, mut b1, mut d1, mut h1) = (s1.pa, s1.pb, s1.pd, s1.hi_rev);
                for _ in 0..m {
                    step_val::<M>(&mut a0, &mut b0, &mut d0, &mut h0);
                    step_val::<M>(&mut a1, &mut b1, &mut d1, &mut h1);
                }
                (s0.pa, s0.pb, s0.pd, s0.hi_rev) = (a0, b0, d0, h0);
                (s1.pa, s1.pb, s1.pd, s1.hi_rev) = (a1, b1, d1, h1);
            },
            _ => {
                for s in streams.iter_mut() {
                    let (mut a0, mut b0, mut d0, mut h0) = (s.pa, s.pb, s.pd, s.hi_rev);
                    for _ in 0..m {
                        step_val::<M>(&mut a0, &mut b0, &mut d0, &mut h0);
                    }
                    (s.pa, s.pb, s.pd, s.hi_rev) = (a0, b0, d0, h0);
                }
            },
        }
    }
    for s in streams.iter_mut() {
        loop {
            let m = safe(s);
            if m == 0 {
                break;
            }
            let (mut a0, mut b0, mut d0, mut h0) = (s.pa, s.pb, s.pd, s.hi_rev);
            for _ in 0..m {
                step_val::<M>(&mut a0, &mut b0, &mut d0, &mut h0);
            }
            (s.pa, s.pb, s.pd, s.hi_rev) = (a0, b0, d0, h0);
        }
        finish::<M>(s);
    }
}

/// As `merge_split` of `mod.rs`, eight 64-bit keys per step across up to two
/// register-resident streams.
///
/// # Safety
/// AVX2 is present, `a.len() >= 8`, `b.len() >= 8`,
/// `dst.len() == a.len() + b.len()`.
#[target_feature(enable = "avx2")]
#[allow(clippy::needless_range_loop)] // p is the split number (d = p * n / k), not just an index
pub(super) unsafe fn merge_split<const M: u8>(a: &[E], b: &[E], dst: &mut [E], k: usize) {
    let n = a.len() + b.len();
    // Two streams keep all 6 pointers, the loop counter, both 2-register high
    // blocks, and the SIMD constants in registers without spilling.
    let k = if k >= 2 { 2 } else { 1 };
    let mut cut = [(0usize, 0usize); 3];
    for p in 1..k {
        let d = p * n / k;
        let i = super::corank::<E, M>(a, b, d);
        cut[p] = (i, d - i);
    }
    cut[k] = (a.len(), b.len());
    let mut streams: [std::mem::MaybeUninit<Stream>; 2] =
        [const { std::mem::MaybeUninit::uninit() }; 2];
    // One raw pointer for every stream and scalar part: a reborrow of `dst`
    // (`as_mut_ptr`, `&mut dst[..]`) between them invalidated the earlier
    // streams' pointers under Stacked Borrows (UB, found by Miri).
    let d = dst.as_mut_ptr();
    let mut count = 0;
    for p in 0..k {
        let (sa, sb) = cut[p];
        let (ea, eb) = cut[p + 1];
        let (pa, pb) = (&a[sa..ea], &b[sb..eb]);
        let d0 = sa + sb;
        if pa.len() >= W && pb.len() >= W {
            streams[count].write(start::<M>(pa, pb, d.add(d0)));
            count += 1;
        } else {
            super::scalar::<E, M>(
                pa,
                pb,
                std::slice::from_raw_parts_mut(d.add(d0), pa.len() + pb.len()),
            );
        }
    }
    // SAFETY: the first `count` streams are written (`Stream` has no drop).
    let streams = std::slice::from_raw_parts_mut(streams.as_mut_ptr() as *mut Stream, count);
    run_all::<M>(streams);
}
