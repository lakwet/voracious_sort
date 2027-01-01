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

/// Marks the keys as narrowed while it lives; the mark found at its start
/// is put back when it ends (on unwind too), so that a nested one does not
/// clear the outer one's.
pub(crate) struct Narrowing(bool);

impl Narrowing {
    pub(crate) fn start() -> Self { Narrowing(NARROWED.with(|f| f.replace(true))) }
}

impl Drop for Narrowing {
    fn drop(&mut self) { NARROWED.with(|f| f.set(self.0)); }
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
