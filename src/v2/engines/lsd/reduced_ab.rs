//! Dev only (feature `ab`): the reduced-buffer LSD for u32 keys of a short
//! span (Axelle Piot's idea, the kernel of the paper's campaign): two passes
//! over `key - min`, the low digit then the high one; the out-of-place buffer
//! keeps only the high digit (u8 for a span within 2^16, 8 + 8 bits; u16 for a
//! span within 2^24, 12 + 12 bits), the low digit being the bucket; the second
//! pass reads the buffer bucket by bucket and rebuilds each key. `REDUCE =
//! false`: the same kernel with a full u32 buffer (the control).

use std::mem::MaybeUninit;

/// Min and max of the keys (one vectorised pass).
#[inline]
fn bounds(keys: &[u32]) -> (u32, u32) {
    keys.iter().fold((u32::MAX, 0), |(lo, hi), &k| (lo.min(k), hi.max(k)))
}

/// Exclusive prefix sums of a histogram, `h.len() + 1` offsets.
#[inline]
fn offsets(h: &[u32]) -> Vec<usize> {
    let mut o = Vec::with_capacity(h.len() + 1);
    let mut s = 0usize;
    o.push(0);
    for &c in h {
        s += c as usize;
        o.push(s);
    }
    o
}

macro_rules! lsd2 {
    ($name:ident, $s:ty, $b1:expr, $b2:expr) => {
        /// Two passes of `$b1` then `$b2` bits over `key - min` (span within
        /// `2^($b1 + $b2)`); `REDUCE`: buffer of `$s` holding the high digit.
        fn $name<const REDUCE: bool>(keys: &mut [u32], min: u32) {
            const W1: usize = 1 << $b1;
            const W2: usize = 1 << $b2;
            let (m1, m2) = ((W1 - 1) as u32, (W2 - 1) as u32);
            let n = keys.len();
            // Both histograms in one read, 4 lanes of counters.
            let mut h1 = vec![0u32; 4 * W1];
            let mut h2 = vec![0u32; 4 * W2];
            let (quads, tail) = keys.as_chunks::<4>();
            for q in quads {
                for (l, &k) in q.iter().enumerate() {
                    let x = k.wrapping_sub(min);
                    // SAFETY: masked digits, lane l of 4.
                    unsafe {
                        *h1.get_unchecked_mut(l * W1 + (x & m1) as usize) += 1;
                        *h2.get_unchecked_mut(l * W2 + ((x >> $b1) & m2) as usize) += 1;
                    }
                }
            }
            for &k in tail {
                let x = k.wrapping_sub(min);
                h1[(x & m1) as usize] += 1;
                h2[((x >> $b1) & m2) as usize] += 1;
            }
            for l in 1..4 {
                for d in 0..W1 {
                    h1[d] += h1[l * W1 + d];
                }
                for d in 0..W2 {
                    h2[d] += h2[l * W2 + d];
                }
            }
            let o1 = offsets(&h1[..W1]);
            let mut at1 = o1[..W1].to_vec();
            let mut at2 = offsets(&h2[..W2])[..W2].to_vec();
            if REDUCE {
                let mut buf: Vec<MaybeUninit<$s>> = Vec::with_capacity(n);
                // SAFETY: every slot is written by pass 1 before pass 2 reads it.
                unsafe { buf.set_len(n) };
                let bp = buf.as_mut_ptr() as *mut $s;
                for &k in keys.iter() {
                    let x = k.wrapping_sub(min);
                    // SAFETY: bucket offsets of n keys.
                    unsafe {
                        let i = at1.get_unchecked_mut((x & m1) as usize);
                        *bp.add(*i) = (x >> $b1) as $s;
                        *i += 1;
                    }
                }
                for j in 0..W1 {
                    let low = (j as u32).wrapping_add(min);
                    for i in o1[j]..o1[j + 1] {
                        // SAFETY: slot i written by pass 1; bucket offsets of n.
                        unsafe {
                            let h = *bp.add(i) as u32;
                            let a = at2.get_unchecked_mut(h as usize);
                            *keys.get_unchecked_mut(*a) = (h << $b1).wrapping_add(low);
                            *a += 1;
                        }
                    }
                }
            } else {
                let mut buf: Vec<MaybeUninit<u32>> = Vec::with_capacity(n);
                // SAFETY: as above.
                unsafe { buf.set_len(n) };
                let bp = buf.as_mut_ptr() as *mut u32;
                for &k in keys.iter() {
                    let x = k.wrapping_sub(min);
                    // SAFETY: bucket offsets of n keys.
                    unsafe {
                        let i = at1.get_unchecked_mut((x & m1) as usize);
                        *bp.add(*i) = x;
                        *i += 1;
                    }
                }
                for i in 0..n {
                    // SAFETY: slot i written by pass 1; bucket offsets of n.
                    unsafe {
                        let x = *bp.add(i);
                        let a = at2.get_unchecked_mut((x >> $b1) as usize);
                        *keys.get_unchecked_mut(*a) = x.wrapping_add(min);
                        *a += 1;
                    }
                }
            }
        }
    };
}

lsd2!(lsd_8_8, u8, 8, 8);
lsd2!(lsd_9_8, u16, 9, 8);
lsd2!(lsd_9_9, u16, 9, 9);
lsd2!(lsd_10_9, u16, 10, 9);
lsd2!(lsd_10_10, u16, 10, 10);
lsd2!(lsd_11_10, u16, 11, 10);
lsd2!(lsd_11_11, u16, 11, 11);
lsd2!(lsd_12_11, u16, 12, 11);
lsd2!(lsd_12_12, u16, 12, 12);

/// Sorts `keys` when their span fits 24 bits (true), else does nothing
/// (false). `reduce`: the narrow buffer, else the full-buffer control.
pub(crate) fn sort_short_span(keys: &mut [u32], reduce: bool) -> bool {
    let (min, max) = bounds(keys);
    let span = max - min;
    match (span >> 16 == 0, span >> 24 == 0, reduce) {
        (true, _, true) => lsd_8_8::<true>(keys, min),
        (true, _, false) => lsd_8_8::<false>(keys, min),
        (false, true, true) => lsd_12_12::<true>(keys, min),
        (false, true, false) => lsd_12_12::<false>(keys, min),
        _ => return false,
    }
    true
}

/// Sorts keys already known to lie in `min..=min + span`, `span` within 2^24:
/// 8 + 8 bits through a u8 buffer up to 2^16, else 12 + 12 through u16.
pub(crate) fn sort_known(keys: &mut [u32], min: u32, span: u32) {
    if span >> 16 == 0 {
        lsd_8_8::<true>(keys, min);
    } else {
        lsd_12_12::<true>(keys, min);
    }
}

/// Counting-sort scatter of `src` into `dst` on the 8 bits at `shift`
/// (both of one bucket, in cache); `write(i, v)` stores value `v` at `i`.
#[inline(always)]
fn scatter8_u16(src: &[u16], shift: u32, mut write: impl FnMut(usize, u16)) {
    let mut h = [0u32; 256];
    for &v in src {
        h[((v >> shift) & 0xff) as usize] += 1;
    }
    let mut at = [0usize; 256];
    let mut s = 0usize;
    for d in 0..256 {
        at[d] = s;
        s += h[d] as usize;
    }
    for &v in src {
        let d = ((v >> shift) & 0xff) as usize;
        write(at[d], v);
        at[d] += 1;
    }
}

/// Keys of a span of 17 to 24 bits: one MSD pass on the top `bits - 16`
/// bits (at most 256 buckets) into a u16 buffer holding the low 16 bits,
/// then each bucket (in cache) sorted by 8 + 8 bits, the last pass
/// rebuilding the keys in place. Fewer write streams out of cache than 12 +
/// 12 (4096 per pass on uniform 24-bit keys).
pub(crate) fn sort_known_msd(keys: &mut [u32], min: u32, span: u32) {
    let bits = u32::BITS - span.leading_zeros();
    if bits <= 16 {
        lsd_8_8::<true>(keys, min);
        return;
    }
    let tops = 1usize << (bits - 16);
    let n = keys.len();
    let mut h = vec![0u32; tops];
    for &k in keys.iter() {
        h[(k.wrapping_sub(min) >> 16) as usize] += 1;
    }
    let o = offsets(&h);
    let mut at = o[..tops].to_vec();
    let mut buf = vec![0u16; n];
    for &k in keys.iter() {
        let x = k.wrapping_sub(min);
        let t = (x >> 16) as usize;
        // SAFETY: t < tops (span within 2^bits); bucket offsets of n keys.
        unsafe {
            let i = at.get_unchecked_mut(t);
            *buf.get_unchecked_mut(*i) = x as u16;
            *i += 1;
        }
    }
    let mut tmp: Vec<u16> = Vec::new();
    for t in 0..tops {
        let (a, b) = (o[t], o[t + 1]);
        if a == b {
            continue;
        }
        tmp.clear();
        tmp.resize(b - a, 0);
        scatter8_u16(&buf[a..b], 0, |i, v| tmp[i] = v);
        let high = ((t as u32) << 16).wrapping_add(min);
        let out = &mut keys[a..b];
        scatter8_u16(&tmp, 8, |i, v| out[i] = high.wrapping_add(v as u32));
    }
}

/// As `sort_known`, the two digits balanced on the span's bits (17 bits: 9 +
/// 8, ..., 24 bits: 12 + 12) instead of a fixed 12 + 12 (a 2^17 span then
/// walked 4096 mostly empty buckets per pass).
pub(crate) fn sort_known_balanced(keys: &mut [u32], min: u32, span: u32) {
    match u32::BITS - span.leading_zeros() {
        0..=16 => lsd_8_8::<true>(keys, min),
        17 => lsd_9_8::<true>(keys, min),
        18 => lsd_9_9::<true>(keys, min),
        19 => lsd_10_9::<true>(keys, min),
        20 => lsd_10_10::<true>(keys, min),
        21 => lsd_11_10::<true>(keys, min),
        22 => lsd_11_11::<true>(keys, min),
        23 => lsd_12_11::<true>(keys, min),
        _ => lsd_12_12::<true>(keys, min),
    }
}
