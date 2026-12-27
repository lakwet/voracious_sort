//! 64-bit keys with few varying bits, sorted exactly by byte windows: the
//! bits that vary (the OR of the XORs with the first key, one vectorised
//! pass) are covered by at most two windows of 8 bits taken from the top
//! of those bits, skipping the constant ones; the histograms of both
//! windows are counted in one read (two counter chains), then one stable
//! scatter pass per window, lowest first, between the keys and a stack
//! buffer. Digits come from the raw bits with the sign bit flipped for
//! signed keys (`flip`), so no encoding pass. The windows hold every
//! varying bit: no finish.

use std::mem::MaybeUninit;

/// Most varying bits the two windows cover.
pub(crate) const EXACT_MAX: u32 = 16;
/// Longest array sorted (its buffer is on the stack).
pub(crate) const EXACT_KEYS: usize = 1024;

/// Sorts `keys` by `key ^ flip` (`flip`: 0 for u64, `1 << 63` for i64),
/// whose `varying` bits lie in at most two windows of 8 bits; `false` (the
/// keys untouched) otherwise, or beyond `EXACT_KEYS` keys. Up to `EXACT_MAX`
/// varying bits can still need three windows (4 bits at 0, 20 and 40).
pub(crate) fn sort_exact(keys: &mut [u64], flip: u64, varying: u64) -> bool {
    let n = keys.len();
    let Some((shifts, passes)) = windows(varying) else { return false };
    if n > EXACT_KEYS {
        return false;
    }
    let mut buf = [MaybeUninit::<u64>::uninit(); EXACT_KEYS];
    sort_windows(keys, &mut buf[..n], &shifts[..passes], flip);
    true
}

/// The windows of 8 bits covering `varying`, from its top: their shifts and
/// their number (1 or 2), or `None` when it takes none or more than two.
pub(crate) fn windows(varying: u64) -> Option<([u32; 2], usize)> {
    let mut shifts = [0u32; 2];
    let mut passes = 0;
    let mut left = varying;
    while left != 0 {
        if passes == 2 {
            return None;
        }
        let top = 63 - left.leading_zeros();
        let shift = (top + 1).saturating_sub(8);
        shifts[passes] = shift;
        passes += 1;
        left &= !(0xFF << shift);
    }
    if passes == 0 {
        return None;
    }
    Some((shifts, passes))
}

/// The byte of `k ^ flip` at `shift`.
#[inline(always)]
fn byte(k: u64, shift: u32, flip: u64) -> usize { (((k ^ flip) >> shift) & 0xFF) as usize }

/// Histograms of the windows in one read, then one scatter pass per window
/// (the lowest first); the keys end in `keys`.
#[inline(never)]
fn sort_windows(keys: &mut [u64], buf: &mut [MaybeUninit<u64>], shifts: &[u32], flip: u64) {
    let n = keys.len();
    let p = shifts.len();
    let mut a = [[0u32; 256]; 2];
    let mut b = [[0u32; 256]; 2];
    let (pairs, rest) = keys.as_chunks::<2>();
    for pr in pairs {
        for (w, &shift) in shifts.iter().enumerate() {
            // SAFETY: a byte indexes 256 counters.
            unsafe {
                *a.get_unchecked_mut(w).get_unchecked_mut(byte(pr[0], shift, flip)) += 1;
                *b.get_unchecked_mut(w).get_unchecked_mut(byte(pr[1], shift, flip)) += 1;
            }
        }
    }
    for &k in rest {
        for (w, &shift) in shifts.iter().enumerate() {
            a[w][byte(k, shift, flip)] += 1;
        }
    }
    let mut heads = [[0u32; 256]; 2];
    let mut live = [false; 2];
    for w in 0..p {
        let mut sum = 0u32;
        for d in 0..256 {
            let c = a[w][d] + b[w][d];
            live[w] |= c != 0 && c as usize != n;
            heads[w][d] = sum;
            sum += c;
        }
    }
    let kp = keys.as_mut_ptr();
    let bp = buf.as_mut_ptr() as *mut u64;
    let mut in_keys = true;
    for w in (0..p).rev() {
        if !live[w] {
            continue;
        }
        let (src, dst) = if in_keys { (kp as *const u64, bp) } else { (bp as *const u64, kp) };
        // SAFETY: `src` holds the `n` keys, `dst` `n` free slots; the heads
        // are the prefix sums of this window over the same keys.
        unsafe { scatter(src, dst, n, &mut heads[w], shifts[w], flip) };
        in_keys = !in_keys;
    }
    if !in_keys {
        // SAFETY: the buffer holds the `n` sorted keys.
        unsafe { std::ptr::copy_nonoverlapping(bp, kp, n) };
    }
}

/// One stable scatter pass by the byte at `shift`, 4 keys read before their
/// stores.
///
/// # Safety
/// `src` valid for `n` reads, `dst` for `n` writes, disjoint; `heads` the
/// exclusive prefix sums of this byte over the keys of `src`.
#[inline(always)]
unsafe fn scatter(
    src: *const u64,
    dst: *mut u64,
    n: usize,
    heads: &mut [u32; 256],
    shift: u32,
    flip: u64,
) {
    let mut i = 0;
    unsafe {
        while i + 4 <= n {
            let block = [*src.add(i), *src.add(i + 1), *src.add(i + 2), *src.add(i + 3)];
            for k in block {
                let d = byte(k, shift, flip);
                let p = *heads.get_unchecked(d);
                *heads.get_unchecked_mut(d) = p + 1;
                dst.add(p as usize).write(k);
            }
            i += 4;
        }
        while i < n {
            let k = *src.add(i);
            let d = byte(k, shift, flip);
            let p = *heads.get_unchecked(d);
            *heads.get_unchecked_mut(d) = p + 1;
            dst.add(p as usize).write(k);
            i += 1;
        }
    }
}
