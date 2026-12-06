//! 64-bit keys whose range fits a narrower type, sorted by that type's chain:
//! read once for the bounds and the bits equal in every key, narrowed in
//! place to `(key - min) >> tz` on 16 or 32 bits, sorted, widened back
//! (the same as the 128-bit keys narrowed to 64 or 32 bits, `wide128`).
//! Keys are read through `enc` (the order-preserving encoding: identity for
//! u64, the sign bit flipped for i64) and written back through its inverse.

use super::devour_sort;
use super::DevourSort;

thread_local! {
    /// Set while the 32-bit chain sorts 64-bit keys narrowed here: the
    /// reduced-buffer LSD of that chain is left out for them (the 64-bit
    /// benchmark of 2.1.5 was measured without it; to be measured with it).
    static NARROWED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the keys being sorted are 64-bit keys narrowed to 32 bits.
#[inline]
pub(crate) fn narrowed() -> bool { NARROWED.with(|f| f.get()) }

/// Marks the keys as narrowed while it lives (reset on unwind too).
struct Narrowing;

impl Narrowing {
    fn start() -> Self {
        NARROWED.with(|f| f.set(true));
        Narrowing
    }
}

impl Drop for Narrowing {
    fn drop(&mut self) { NARROWED.with(|f| f.set(false)); }
}

/// A type narrower than 64 bits.
trait Narrow: Copy + DevourSort {
    fn from64(v: u64) -> Self;
    fn to64(self) -> u64;
}

impl Narrow for u16 {
    #[inline(always)]
    fn from64(v: u64) -> Self { v as u16 }
    #[inline(always)]
    fn to64(self) -> u64 { self as u64 }
}

impl Narrow for u32 {
    #[inline(always)]
    fn from64(v: u64) -> Self { v as u32 }
    #[inline(always)]
    fn to64(self) -> u64 { self as u64 }
}

/// The bounds and the bits that differ from the first key, in one read
/// (encoded).
#[inline]
pub(crate) fn bounds(bits: &[u64], enc: impl Fn(u64) -> u64) -> (u64, u64, u64) {
    let first = enc(bits[0]);
    let (mut lo, mut hi, mut diff) = (u64::MAX, 0u64, 0u64);
    for &k in bits {
        let e = enc(k);
        lo = lo.min(e);
        hi = hi.max(e);
        diff |= e ^ first;
    }
    (lo, hi, diff)
}

/// Narrowed and sorted when the span fits 32 bits (`lo`, `hi`, `diff` from
/// `bounds`); returns whether the keys were sorted.
pub(crate) fn narrow_known(
    bits: &mut [u64],
    (lo, hi, diff): (u64, u64, u64),
    enc: impl Fn(u64) -> u64,
    dec: impl Fn(u64) -> u64,
) -> bool {
    if diff == 0 {
        return true;
    }
    // Low bits equal in every key are equal in `key - min` too: zeros.
    let tz = diff.trailing_zeros();
    let span = (hi - lo) >> tz;
    if span <= u16::MAX as u64 {
        narrow_to::<u16>(bits, lo, tz, &enc, &dec);
    } else if span <= u32::MAX as u64 {
        narrow_to::<u32>(bits, lo, tz, &enc, &dec);
    } else {
        return false;
    }
    true
}

/// `narrow_known` after its own read of the bounds.
#[cfg(feature = "ab")]
pub(crate) fn narrow(
    bits: &mut [u64],
    enc: impl Fn(u64) -> u64 + Copy,
    dec: impl Fn(u64) -> u64,
) -> bool {
    narrow_known(bits, bounds(bits, enc), enc, dec)
}

/// The keys narrowed in place to `(key - lo) >> tz` as `U`, sorted by the
/// chain of `U`, widened back from the end.
fn narrow_to<U: Narrow>(
    bits: &mut [u64],
    lo: u64,
    tz: u32,
    enc: &impl Fn(u64) -> u64,
    dec: &impl Fn(u64) -> u64,
) {
    let n = bits.len();
    let wide = bits.as_mut_ptr();
    let small = wide as *mut U;
    // SAFETY: the narrow key `i` is written at bytes [i s, i s + s) with
    // s <= 4, at or below the start (8 i) of the wide key `i`, read first:
    // only keys already read are overwritten. The narrow slice covers the
    // first `n s` bytes of the array, borrowed exclusively; u16 and u32 are
    // aligned within the u64 array.
    unsafe {
        for i in 0..n {
            let k = wide.add(i).read();
            small.add(i).write(U::from64((enc(k) - lo) >> tz));
        }
        let mark = Narrowing::start();
        devour_sort(std::slice::from_raw_parts_mut(small, n));
        drop(mark);
        // Widened from the end: the wide key `i` covers bytes [8 i, 8 i + 8),
        // above the narrow keys still to read (indices < i), except for
        // i = 0, read before it is written.
        for i in (0..n).rev() {
            let v = small.add(i).read();
            wide.add(i).write(dec(lo + (v.to64() << tz)));
        }
    }
}

#[cfg(feature = "ab")]
/// Widest span (bits) the reduced-buffer LSD takes: 4 passes of 10 bits
/// leave 30 bits to store, a u32.
pub(crate) const REDUCED_BITS: u32 = 40;

#[cfg(feature = "ab")]
/// Reduced-buffer LSD (idea of Axelle Piot) of keys whose span, after the
/// bits equal in every key, holds at most `REDUCED_BITS` bits: 4 passes of
/// `ceil(w / 4)` bits; each intermediate array stores the key without the
/// digit of the pass that wrote it, on 32 bits (the bucket tells that
/// digit; the next pass reads bucket by bucket and puts it back). The
/// intermediates alternate between a u32 buffer and the keys' own array,
/// viewed as u32 once its keys are read; the last pass writes whole keys.
/// Returns false (nothing done) when the span is wider.
pub(crate) fn reduced_lsd(
    bits: &mut [u64],
    (lo, hi, diff): (u64, u64, u64),
    enc: impl Fn(u64) -> u64,
    dec: impl Fn(u64) -> u64,
) -> bool {
    if diff == 0 {
        return true;
    }
    let tz = diff.trailing_zeros();
    let span = (hi - lo) >> tz;
    let w = 64 - span.leading_zeros();
    if w > REDUCED_BITS {
        return false;
    }
    let b = w.div_ceil(4).max(1);
    let m = (1u64 << b) - 1;
    let nb = 1usize << b;
    let n = bits.len();
    let x_of = |k: u64| (enc(k) - lo) >> tz;
    // The histograms of the 4 digits in one read.
    let mut h = vec![0u32; 4 * nb];
    for &k in bits.iter() {
        let x = x_of(k);
        for p in 0..4 {
            // SAFETY: masked digit.
            unsafe { *h.get_unchecked_mut(p * nb + ((x >> (p as u32 * b)) & m) as usize) += 1 };
        }
    }
    // Bucket starts per pass (nb + 1 each).
    let mut o = vec![0usize; (nb + 1) * 4];
    for p in 0..4 {
        let mut s = 0usize;
        for d in 0..nb {
            o[p * (nb + 1) + d] = s;
            s += h[p * nb + d] as usize;
        }
        o[p * (nb + 1) + nb] = s;
    }
    let mut buf: Vec<std::mem::MaybeUninit<u32>> = Vec::with_capacity(n);
    // SAFETY: MaybeUninit slots need no initialisation; each is written by
    // pass 0 or 2 before pass 1 or 3 reads it.
    unsafe { buf.set_len(n) };
    let bp = buf.as_mut_ptr() as *mut u32;
    let kp = bits.as_mut_ptr();
    let kv = kp as *mut u32;
    // SAFETY (all passes): indices are bucket offsets of n keys; the keys'
    // array is read as u64 only in pass 0, viewed as u32 (its first 4n
    // bytes) in passes 1-2 once every key is read, and written as u64 only
    // in pass 3, after pass 2 read its u32 view.
    unsafe {
        // Pass 0: keys -> buf, the key without digit 0.
        let mut at: Vec<usize> = o[..nb].to_vec();
        for i in 0..n {
            let x = x_of(*kp.add(i));
            let d = (x & m) as usize;
            let a = at.get_unchecked_mut(d);
            *bp.add(*a) = (x >> b) as u32;
            *a += 1;
        }
        // Passes 1 and 2: bucket by bucket on the previous digit.
        for (p, src, dst) in [(1u32, bp, kv), (2u32, kv, bp)] {
            let sh = p * b;
            let psh = sh - b;
            let plow = (1u64 << psh) - 1;
            let low = (1u64 << sh) - 1;
            let po = &o[(p as usize - 1) * (nb + 1)..p as usize * (nb + 1)];
            let mut at: Vec<usize> = o[p as usize * (nb + 1)..p as usize * (nb + 1) + nb].to_vec();
            for j in 0..nb {
                let jj = (j as u64) << psh;
                for i in po[j]..po[j + 1] {
                    let v = *src.add(i) as u64;
                    let x = ((v >> psh) << sh) | jj | (v & plow);
                    let d = ((x >> sh) & m) as usize;
                    let a = at.get_unchecked_mut(d);
                    *dst.add(*a) = (((x >> (sh + b)) << sh) | (x & low)) as u32;
                    *a += 1;
                }
            }
        }
        // Pass 3: buf -> keys, whole keys.
        let sh = 3 * b;
        let psh = 2 * b;
        let plow = (1u64 << psh) - 1;
        let po = &o[2 * (nb + 1)..3 * (nb + 1)];
        let mut at: Vec<usize> = o[3 * (nb + 1)..3 * (nb + 1) + nb].to_vec();
        for j in 0..nb {
            let jj = (j as u64) << psh;
            for i in po[j]..po[j + 1] {
                let v = *bp.add(i) as u64;
                let x = ((v >> psh) << sh) | jj | (v & plow);
                let d = (x >> sh) as usize;
                let a = at.get_unchecked_mut(d);
                *kp.add(*a) = dec(lo + (x << tz));
                *a += 1;
            }
        }
    }
    true
}

#[cfg(feature = "ab")]
/// Widest span (bits) of `exact_lsd`: two digits of 11 bits.
pub(crate) const EXACT_BITS: u32 = 22;

#[cfg(feature = "ab")]
/// LSD on exactly the bits that vary (idea of blazing-radix: digits chosen
/// from the varying bits): `(key - lo) >> tz` on at most `EXACT_BITS` bits,
/// one pass up to 11 bits, else two balanced digits, both histograms in one
/// read; no finish (the digits cover the key). Returns false (nothing done)
/// when the span is wider.
pub(crate) fn exact_lsd(
    bits: &mut [u64],
    (lo, hi, diff): (u64, u64, u64),
    enc: impl Fn(u64) -> u64,
) -> bool {
    if diff == 0 {
        return true;
    }
    let tz = diff.trailing_zeros();
    let span = (hi - lo) >> tz;
    let w = 64 - span.leading_zeros();
    if w > EXACT_BITS {
        return false;
    }
    let n = bits.len();
    let x_of = |k: u64| (enc(k) - lo) >> tz;
    let mut buf: Vec<std::mem::MaybeUninit<u64>> = Vec::with_capacity(n);
    // SAFETY: MaybeUninit slots need no initialisation; each is written by
    // the first pass before the second (or the copy back) reads it.
    unsafe { buf.set_len(n) };
    let bp = buf.as_mut_ptr() as *mut u64;
    let kp = bits.as_mut_ptr();
    if w <= 11 {
        let mut c = [0u32; 2048];
        for &k in bits.iter() {
            // SAFETY: x < 2^w <= 2^11.
            unsafe { *c.get_unchecked_mut(x_of(k) as usize) += 1 };
        }
        prefix(&mut c[..1 << w]);
        // SAFETY: indices are bucket offsets of n keys.
        unsafe {
            for i in 0..n {
                let k = *kp.add(i);
                let at = c.get_unchecked_mut(x_of(k) as usize);
                *bp.add(*at as usize) = k;
                *at += 1;
            }
            std::ptr::copy_nonoverlapping(bp, kp, n);
        }
        return true;
    }
    let w0 = w / 2;
    let m0 = (1u64 << w0) - 1;
    let (mut c0, mut c1) = ([0u32; 2048], [0u32; 2048]);
    for &k in bits.iter() {
        let x = x_of(k);
        // SAFETY: both digits are below 2^11.
        unsafe {
            *c0.get_unchecked_mut((x & m0) as usize) += 1;
            *c1.get_unchecked_mut((x >> w0) as usize) += 1;
        }
    }
    prefix(&mut c0[..1 << w0]);
    prefix(&mut c1[..1 << (w - w0)]);
    // SAFETY (both passes): digits below 2^11; indices are bucket offsets of
    // n keys.
    unsafe {
        for i in 0..n {
            let k = *kp.add(i);
            let at = c0.get_unchecked_mut((x_of(k) & m0) as usize);
            *bp.add(*at as usize) = k;
            *at += 1;
        }
        for i in 0..n {
            let k = *bp.add(i);
            let at = c1.get_unchecked_mut((x_of(k) >> w0) as usize);
            *kp.add(*at as usize) = k;
            *at += 1;
        }
    }
    true
}

#[cfg(feature = "ab")]
/// Counts to bucket starts, in place.
#[inline(always)]
fn prefix(c: &mut [u32]) {
    let mut s = 0;
    for x in c.iter_mut() {
        let v = *x;
        *x = s;
        s += v;
    }
}
