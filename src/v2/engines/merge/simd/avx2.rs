//! x86: the 32-bit block merge streams on AVX2, eight keys per step instead
//! of four (half the dependent steps). A copy of the stream code of `mod.rs`
//! with the block width `W`.

use std::arch::x86_64::*;

type E = u32;
type V = __m256i;
const W: usize = 8;

/// The AVX2 merge on: AVX2 present.
pub(super) fn on() -> bool {
    static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *P.get_or_init(|| x86_detected!("avx2"))
}

/// `Lane::key` on eight lanes.
#[inline(always)]
unsafe fn to_key<const M: u8>(v: V) -> V {
    let sign = _mm256_set1_epi32(i32::MIN);
    match M {
        0 => v,
        1 => _mm256_xor_si256(v, sign),
        _ => _mm256_xor_si256(v, _mm256_or_si256(_mm256_srai_epi32::<31>(v), sign)),
    }
}

/// Inverse of `to_key`.
#[inline(always)]
unsafe fn from_key<const M: u8>(v: V) -> V {
    let sign = _mm256_set1_epi32(i32::MIN);
    match M {
        0 => v,
        1 => _mm256_xor_si256(v, sign),
        _ => _mm256_xor_si256(
            v,
            _mm256_or_si256(
                _mm256_srai_epi32::<31>(_mm256_xor_si256(v, _mm256_set1_epi32(-1))),
                sign,
            ),
        ),
    }
}

#[inline(always)]
unsafe fn ld<const M: u8>(p: *const u32) -> V { to_key::<M>(_mm256_loadu_si256(p as *const V)) }

#[inline(always)]
unsafe fn st<const M: u8>(p: *mut u32, v: V) { _mm256_storeu_si256(p as *mut V, from_key::<M>(v)) }

#[inline(always)]
fn pick(c: bool, a: *const u32, b: *const u32) -> *const u32 {
    std::hint::select_unpredictable(c, a, b)
}

/// Bitonic merge of two sorted blocks of eight: the eight smallest and the
/// eight largest, each sorted. After the first stage, each 128-bit lane
/// holds the SSE network's situation (distance 2, then 1).
#[inline(always)]
unsafe fn net(a: V, b: V) -> (V, V) {
    let rev = _mm256_setr_epi32(7, 6, 5, 4, 3, 2, 1, 0);
    let b = _mm256_permutevar8x32_epi32(b, rev);
    let l = _mm256_min_epu32(a, b);
    let h = _mm256_max_epu32(a, b);
    // Distance 4: (l0..3 | h0..3) against (l4..7 | h4..7).
    let x = _mm256_permute2x128_si256::<0x20>(l, h);
    let y = _mm256_permute2x128_si256::<0x31>(l, h);
    let lo = _mm256_min_epu32(x, y);
    let hi = _mm256_max_epu32(x, y);
    // Distance 2, per 128-bit lane.
    let x = _mm256_unpacklo_epi64(lo, hi);
    let y = _mm256_unpackhi_epi64(lo, hi);
    let m = _mm256_min_epu32(x, y);
    let n = _mm256_max_epu32(x, y);
    // Distance 1, per 128-bit lane.
    let x = _mm256_blend_epi32::<0xAA>(m, _mm256_slli_si256::<4>(n));
    let y = _mm256_blend_epi32::<0xAA>(_mm256_srli_si256::<4>(m), n);
    let mn = _mm256_min_epu32(x, y);
    let mx = _mm256_max_epu32(x, y);
    let r0 = _mm256_unpacklo_epi32(mn, mx);
    let r1 = _mm256_unpackhi_epi32(mn, mx);
    (_mm256_permute2x128_si256::<0x20>(r0, r1), _mm256_permute2x128_si256::<0x31>(r0, r1))
}

struct Stream {
    pa: *const E,
    ea: *const E,
    pb: *const E,
    eb: *const E,
    pd: *mut E,
    hi: V,
}

#[inline(always)]
unsafe fn step<const M: u8>(s: &mut Stream) {
    let take_a = super::Lane::key::<M>(*s.pa) <= super::Lane::key::<M>(*s.pb);
    let p = pick(take_a, s.pa, s.pb);
    s.pa = s.pa.add(take_a as usize * W);
    s.pb = s.pb.add(!take_a as usize * W);
    let (lo, h) = net(ld::<M>(p), s.hi);
    st::<M>(s.pd, lo);
    s.pd = s.pd.add(W);
    s.hi = h;
}

#[inline(always)]
unsafe fn safe(s: &Stream) -> usize {
    (s.ea.offset_from(s.pa) as usize).min(s.eb.offset_from(s.pb) as usize) / W
}

#[inline(always)]
unsafe fn finish<const M: u8>(s: &Stream) {
    let mut kept = [0u32; W];
    st::<M>(kept.as_mut_ptr(), s.hi);
    let ra = std::slice::from_raw_parts(s.pa, s.ea.offset_from(s.pa) as usize);
    let rb = std::slice::from_raw_parts(s.pb, s.eb.offset_from(s.pb) as usize);
    let dst = std::slice::from_raw_parts_mut(s.pd, W + ra.len() + rb.len());
    let (short, long) = if ra.len() <= rb.len() { (ra, rb) } else { (rb, ra) };
    if short.len() <= W {
        let mut small = [0u32; 2 * W];
        let small = &mut small[..W + short.len()];
        super::scalar::<E, M>(&kept, short, small);
        super::scalar::<E, M>(small, long, dst);
    } else {
        let mut tmp = vec![0u32; W + short.len()];
        super::scalar::<E, M>(&kept, short, &mut tmp);
        super::scalar::<E, M>(&tmp, long, dst);
    }
}

#[inline(always)]
unsafe fn start<const M: u8>(a: &[E], b: &[E], d: *mut E) -> Stream {
    let (lo, hi) = net(ld::<M>(a.as_ptr()), ld::<M>(b.as_ptr()));
    st::<M>(d, lo);
    let (pa, pb) = (a.as_ptr(), b.as_ptr());
    Stream {
        pa: pa.add(W),
        ea: pa.add(a.len()),
        pb: pb.add(W),
        eb: pb.add(b.len()),
        pd: d.add(W),
        hi,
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
            [s0, s1, s2, s3] => {
                for _ in 0..m {
                    step::<M>(s0);
                    step::<M>(s1);
                    step::<M>(s2);
                    step::<M>(s3);
                }
            },
            [s0, s1] => {
                for _ in 0..m {
                    step::<M>(s0);
                    step::<M>(s1);
                }
            },
            _ => {
                for s in streams.iter_mut() {
                    for _ in 0..m {
                        step::<M>(s);
                    }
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
            for _ in 0..m {
                step::<M>(s);
            }
        }
        finish::<M>(s);
    }
}

/// As `merge_split` of `mod.rs`, eight keys per step.
///
/// # Safety
/// AVX2 is present, `a.len() >= 8`, `b.len() >= 8`,
/// `dst.len() == a.len() + b.len()`.
#[target_feature(enable = "avx2")]
#[allow(clippy::needless_range_loop)] // p is the split number (d = p * n / k), not just an index
pub(super) unsafe fn merge_split<const M: u8>(a: &[E], b: &[E], dst: &mut [E], k: usize) {
    let n = a.len() + b.len();
    let k = if k >= 4 {
        4
    } else if k >= 2 {
        2
    } else {
        1
    };
    let mut cut = [(0usize, 0usize); 5];
    for p in 1..k {
        let d = p * n / k;
        let i = super::corank::<E, M>(a, b, d);
        cut[p] = (i, d - i);
    }
    cut[k] = (a.len(), b.len());
    let mut streams: [std::mem::MaybeUninit<Stream>; 4] =
        [const { std::mem::MaybeUninit::uninit() }; 4];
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
    let streams = std::slice::from_raw_parts_mut(streams.as_mut_ptr() as *mut Stream, count);
    run_all::<M>(streams);
}
