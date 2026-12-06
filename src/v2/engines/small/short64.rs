//! Dev only (feature `ab`): a short radix sort for 64-bit keys (a few
//! hundred to a few thousand keys). One pass ORs the XORs of the keys with
//! the first one (the varying bits, vectorised); up to `P` byte windows are
//! taken from the top of those bits, skipping the constant ones, until they
//! cover log2(n) + `EXTRA` varying bits; their histograms are counted in one
//! read (two counter chains), then one stable scatter pass per window, least
//! significant first, between the keys and a buffer. When varying bits
//! remain below the windows, the groups of keys equal on the windows are
//! sorted by a network (most are single keys or pairs). Digits are taken
//! from the raw bits, the sign bit flipped for signed keys (`flip`), so no
//! encoding pass.

#![allow(clippy::needless_range_loop)]

use std::mem::MaybeUninit;

/// Varying bits sorted beyond log2(n).
const EXTRA: u32 = 4;
/// Byte windows at most.
const P: usize = 3;
/// Keys sorted with a stack buffer.
const STACK_KEYS: usize = 2048;

pub(crate) use super::windows64::EXACT_MAX;

/// The bits that vary among the keys (one vectorised pass).
#[inline]
pub(crate) fn varying_bits(keys: &[u64]) -> u64 {
    let first = keys[0];
    keys.iter().fold(0u64, |v, &k| v | (k ^ first))
}

/// Keys with at most `EXACT_MAX` varying bits sorted exactly by their byte
/// windows (no finish); others by `other`.
pub(crate) fn exact_or(keys: &mut [u64], flip: u64, other: impl FnOnce(&mut [u64])) {
    if keys.len() < 2 {
        return;
    }
    let varying = varying_bits(keys);
    if varying == 0 {
        return;
    }
    if varying.count_ones() <= EXACT_MAX && keys.len() <= super::windows64::EXACT_KEYS {
        super::windows64::sort_exact(keys, flip, varying);
    } else {
        other(keys);
    }
}

/// Sorts the keys by `key ^ flip` (`flip`: 0 for u64, `1 << 63` for i64).
pub(crate) fn short_radix64(keys: &mut [u64], flip: u64) {
    if keys.len() < 2 {
        return;
    }
    let varying = varying_bits(keys);
    if varying != 0 {
        short_radix64_known(keys, flip, varying);
    }
}

/// `short_radix64` with the varying bits already known (not 0).
pub(crate) fn short_radix64_known(keys: &mut [u64], flip: u64, varying: u64) {
    let log_n = usize::BITS - keys.len().leading_zeros();
    sort_by_windows(keys, flip, varying, log_n + EXTRA, None);
}

/// Up to `P` byte windows from the top of `varying` until they cover `want`
/// varying bits (all of them when `want` is 64 and they fit), sorted; the
/// groups left equal on the windows finished.
fn sort_by_windows(
    keys: &mut [u64],
    flip: u64,
    varying: u64,
    want: u32,
    large: Option<&dyn Fn(&mut [u64])>,
) {
    let n = keys.len();
    let mut shifts = [0u32; P];
    let mut passes = 0;
    let mut left = varying;
    let mut covered = 0u64;
    while passes < P && left != 0 && covered.count_ones() < want {
        let top = 63 - left.leading_zeros();
        let shift = (top + 1).saturating_sub(8);
        shifts[passes] = shift;
        passes += 1;
        covered |= varying & (0xFF << shift);
        left &= !(0xFF << shift);
    }
    if n <= STACK_KEYS {
        let mut buf = [MaybeUninit::<u64>::uninit(); STACK_KEYS];
        sort_windows(keys, &mut buf[..n], &shifts[..passes], flip);
    } else {
        let mut buf: Vec<MaybeUninit<u64>> = Vec::with_capacity(n);
        // SAFETY: `MaybeUninit` needs no initialization.
        unsafe { buf.set_len(n) };
        sort_windows(keys, &mut buf, &shifts[..passes], flip);
    }
    if left != 0 {
        finish(keys, covered, flip, large);
    }
}

/// The byte of `k ^ flip` at `shift`.
#[inline(always)]
fn byte(k: u64, shift: u32, flip: u64) -> usize { (((k ^ flip) >> shift) & 0xFF) as usize }

/// Histograms of the windows in one read, then one scatter pass per window
/// (the last window, the lowest, first); the keys end in `keys`.
#[inline(never)]
fn sort_windows(keys: &mut [u64], buf: &mut [MaybeUninit<u64>], shifts: &[u32], flip: u64) {
    let n = keys.len();
    let p = shifts.len();
    let mut a = [[0u32; 256]; P];
    let mut b = [[0u32; 256]; P];
    let (pairs, rest) = keys.as_chunks::<2>();
    for pr in pairs {
        for w in 0..p {
            // SAFETY: a byte indexes 256 counters.
            unsafe {
                *a.get_unchecked_mut(w).get_unchecked_mut(byte(pr[0], shifts[w], flip)) += 1;
                *b.get_unchecked_mut(w).get_unchecked_mut(byte(pr[1], shifts[w], flip)) += 1;
            }
        }
    }
    for &k in rest {
        for w in 0..p {
            a[w][byte(k, shifts[w], flip)] += 1;
        }
    }
    let mut heads = [[0u32; 256]; P];
    let mut live = [false; P];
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
            let (k0, k1, k2, k3) = (*src.add(i), *src.add(i + 1), *src.add(i + 2), *src.add(i + 3));
            for k in [k0, k1, k2, k3] {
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

/// The groups of keys equal on `covered` (sorted on those bits), each sorted
/// by `key ^ flip`; blocks of 16 neighbours all different on `covered` are
/// passed in one test.
#[inline(never)]
fn finish(keys: &mut [u64], covered: u64, flip: u64, large: Option<&dyn Fn(&mut [u64])>) {
    let n = keys.len();
    let mut start = 0;
    let mut i = 1;
    while i < n {
        if i + 16 <= n {
            let mut any = false;
            for j in i..i + 16 {
                any |= (keys[j] ^ keys[j - 1]) & covered == 0;
            }
            if !any {
                sort_group(&mut keys[start..i], flip, large);
                start = i + 15;
                i += 16;
                continue;
            }
        }
        let end = (i + 16).min(n);
        while i < end {
            if (keys[i] ^ keys[i - 1]) & covered != 0 {
                sort_group(&mut keys[start..i], flip, large);
                start = i;
            }
            i += 1;
        }
    }
    sort_group(&mut keys[start..n], flip, large);
}

/// `short_radix64_large` on `(key ^ flip) - min` (`srm`): the windows start
/// at the top of `max - min`, not of the raw varying bits (keys straddling
/// a power of two, or far from zero, vary in high bits that do not separate
/// them: Mult 8 3.9x, Pipe Organ 2.2x with the raw windows), and the OR of
/// the XORs of the shifted keys still skips the constant gaps. One pass
/// gives min, max and that OR; the keys are shifted in place, sorted, and
/// shifted back (two more passes over 8 KiB: cheap, measured not assumed).
pub(crate) fn short_radix64_min(keys: &mut [u64], flip: u64, large: &dyn Fn(&mut [u64])) {
    let n = keys.len();
    if n < 2 {
        return;
    }
    let (mut lo, mut hi) = ([u64::MAX; 4], [0u64; 4]);
    let (quads, rest) = keys.as_chunks::<4>();
    for q in quads {
        for j in 0..4 {
            let e = q[j] ^ flip;
            lo[j] = lo[j].min(e);
            hi[j] = hi[j].max(e);
        }
    }
    for &k in rest {
        let e = k ^ flip;
        lo[0] = lo[0].min(e);
        hi[0] = hi[0].max(e);
    }
    let min = lo.iter().copied().min().unwrap();
    let max = hi.iter().copied().max().unwrap();
    if min == max {
        return;
    }
    // Shift in place: the keys become `(key ^ flip) - min`, sorted unsigned.
    for k in keys.iter_mut() {
        *k = (*k ^ flip).wrapping_sub(min);
    }
    let varying = varying_bits(keys);
    let log_n = usize::BITS - n.leading_zeros();
    // Large groups: `large` on the shifted keys, then shifted back by us.
    sort_by_windows(keys, 0, varying, log_n + EXTRA, Some(large));
    for k in keys.iter_mut() {
        *k = k.wrapping_add(min) ^ flip;
    }
}

/// `short_radix64` whose groups of more than 32 keys equal on the windows go
/// to `large` (the DLSD: its sorted sample sizes a prefix for skewed keys,
/// where two more top windows separate little: Zipf 2x, F64 bits 3x with
/// the recursion) instead of two more windows. Random keys never reach it.
pub(crate) fn short_radix64_large(keys: &mut [u64], flip: u64, large: &dyn Fn(&mut [u64])) {
    if keys.len() < 2 {
        return;
    }
    let varying = varying_bits(keys);
    if varying != 0 {
        let log_n = usize::BITS - keys.len().leading_zeros();
        sort_by_windows(keys, flip, varying, log_n + EXTRA, Some(large));
    }
}

/// `short_radix64` with blazing's kind of finish (`sr2`): groups up to 32
/// keys by their network, up to 64 by the block merge, larger ones one
/// level down.
pub(crate) fn short_radix64_nets(keys: &mut [u64], flip: u64) {
    NETS.with(|c| c.set(true));
    short_radix64(keys, flip);
    NETS.with(|c| c.set(false));
}

thread_local! {
    static NETS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One group of keys equal on the sorted windows.
#[inline(always)]
fn sort_group(g: &mut [u64], flip: u64, large: Option<&dyn Fn(&mut [u64])>) {
    if g.len() > 2 && NETS.with(|c| c.get()) {
        let code = |k: u64| k ^ flip;
        if g.len() <= super::NETWORK_MAX {
            super::network_sort(g, code, code);
        } else if g.len() <= super::MERGE_MAX {
            super::merge_sort(g, code, code);
        } else {
            short_radix64(g, flip);
        }
        return;
    }
    match g.len() {
        0 | 1 => {},
        2 => {
            if (g[0] ^ flip) > (g[1] ^ flip) {
                g.swap(0, 1);
            }
        },
        // A larger group: `large` when the caller gave one, else its own
        // varying bits one level down (bounded by the key width).
        33.. => match large {
            Some(f) => f(g),
            None => short_radix64(g, flip),
        },
        _ => {
            for i in 1..g.len() {
                let v = g[i];
                let mut j = i;
                while j > 0 && (g[j - 1] ^ flip) > (v ^ flip) {
                    g[j] = g[j - 1];
                    j -= 1;
                }
                g[j] = v;
            }
        },
    }
}

/// One MSD pass then sorting networks (F5's idea for small arrays): the top
/// `d` varying bits (d about log2(n) - 4: buckets of about 16 keys) scatter
/// the keys into a buffer, each bucket of at most 32 keys is sorted there by
/// its network (larger ones one level down), then the keys copied back.
/// Sorts by `key ^ flip`.
/// `msd_networks` with buckets of about 2^`T` keys.
pub(crate) fn msd_networks_t<const T: u32>(keys: &mut [u64], flip: u64) {
    let n = keys.len();
    if n <= super::NETWORK_MAX {
        keys.iter_mut().for_each(|k| *k ^= flip);
        super::network_any(keys);
        keys.iter_mut().for_each(|k| *k ^= flip);
        return;
    }
    let varying = varying_bits(keys);
    if varying == 0 {
        return;
    }
    let top = 64 - varying.leading_zeros();
    let log_n = usize::BITS - n.leading_zeros();
    let d = log_n.saturating_sub(T).clamp(1, 11).min(top);
    let shift = top - d;
    let r = 1usize << d;
    keys.iter_mut().for_each(|k| *k ^= flip);
    let mut counts = [0u32; 2048];
    for &k in keys.iter() {
        counts[((k >> shift) as usize) & (r - 1)] += 1;
    }
    let mut heads = [0u32; 2048];
    let mut sum = 0u32;
    for b in 0..r {
        heads[b] = sum;
        sum += counts[b];
    }
    let mut buf: Vec<u64> = Vec::with_capacity(n);
    let bp = buf.as_mut_ptr();
    for &k in keys.iter() {
        let b = ((k >> shift) as usize) & (r - 1);
        // SAFETY: the heads partition 0..n by bucket.
        unsafe { bp.add(heads[b] as usize).write(k) };
        heads[b] += 1;
    }
    // SAFETY: every slot written.
    unsafe { buf.set_len(n) };
    let mut start = 0usize;
    for b in 0..r {
        let len = counts[b] as usize;
        let g = &mut buf[start..start + len];
        if len <= super::NETWORK_MAX {
            if len > 1 {
                super::network_any(g);
            }
        } else {
            // Encoded keys: no flip one level down.
            msd_networks_t::<T>(g, 0);
        }
        start += len;
    }
    for (k, &v) in keys.iter_mut().zip(buf.iter()) {
        *k = v ^ flip;
    }
}

/// `msd_networks_t` without the extra passes (`msnb`): the flip applied on
/// the fly (scatter in, copy out), 4 keys read per round, two counter
/// chains; buckets of about 2^`T` keys; larger buckets by the DLSD's
/// `sort_unstable` fallback one level down (`msd_networks_t`).
pub(crate) fn msd_networks_b<const T: u32>(keys: &mut [u64], flip: u64) {
    let n = keys.len();
    if n <= super::NETWORK_MAX {
        let code = |k: u64| k ^ flip;
        super::network_sort(keys, code, code);
        return;
    }
    let varying = varying_bits(keys);
    if varying == 0 {
        return;
    }
    let top = 64 - varying.leading_zeros();
    let log_n = usize::BITS - n.leading_zeros();
    let d = log_n.saturating_sub(T).clamp(1, 11).min(top);
    let shift = top - d;
    let mask = (1usize << d) - 1;
    let r = mask + 1;
    let digit = |k: u64| (((k ^ flip) >> shift) as usize) & mask;
    let mut c0 = [0u32; 2048];
    let mut c1 = [0u32; 2048];
    let (pairs, rest) = keys.as_chunks::<2>();
    for p in pairs {
        c0[digit(p[0])] += 1;
        c1[digit(p[1])] += 1;
    }
    for &k in rest {
        c0[digit(k)] += 1;
    }
    let mut heads = [0u32; 2048];
    let mut sum = 0u32;
    for b in 0..r {
        heads[b] = sum;
        c0[b] += c1[b];
        sum += c0[b];
    }
    let mut buf: Vec<u64> = Vec::with_capacity(n);
    let bp = buf.as_mut_ptr();
    let (quads, rest) = keys.as_chunks::<4>();
    // SAFETY (writes): the heads partition 0..n by bucket.
    unsafe {
        for q in quads {
            let e = [q[0] ^ flip, q[1] ^ flip, q[2] ^ flip, q[3] ^ flip];
            for &k in &e {
                let b = ((k >> shift) as usize) & mask;
                let h = heads.get_unchecked_mut(b);
                bp.add(*h as usize).write(k);
                *h += 1;
            }
        }
        for &k in rest {
            let k = k ^ flip;
            let b = ((k >> shift) as usize) & mask;
            bp.add(heads[b] as usize).write(k);
            heads[b] += 1;
        }
        buf.set_len(n);
    }
    let mut start = 0usize;
    for b in 0..r {
        let len = c0[b] as usize;
        if len > 1 {
            let g = &mut buf[start..start + len];
            if len <= super::NETWORK_MAX {
                super::network_any(g);
            } else {
                msd_networks_b::<T>(g, 0);
            }
        }
        start += len;
    }
    for (k, &v) in keys.iter_mut().zip(buf.iter()) {
        *k = v ^ flip;
    }
}
