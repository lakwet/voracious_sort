//! Against the bounds and ranges guessed from a sample, a probe or the
//! first key (`special/range.rs`: window, domain, wrapped, shifted and
//! offset counts; the short arrays' bounds; the DLSD prefix; the reduced
//! and big LSD gates): keys that fit the guess everywhere but where the
//! guess does not look.

use super::{mask, spread_position, Rng};

/// Where a far key is put: the first, the last, the middle, the one before
/// the last (a sample reading the ends misses it), and one off every spread
/// position.
pub(super) fn far_positions(n: usize, r: &mut Rng) -> Vec<usize> {
    let mut p = vec![0, n - 1, n / 2, n.saturating_sub(2)];
    let mut off = r.below(n as u128) as usize;
    for i in 0..64 {
        if spread_position(i, n) == off {
            off = (off + 1) % n;
        }
    }
    p.push(off);
    p
}

/// Keys in a narrow range and 1 to 3 keys half the domain away from it
/// (above it, or below it once the distance wraps), at the start, the end,
/// the middle or a position no sample reads. Attacks the bounds computed
/// from the first key or a sample, and the wrapping distances: the short
/// 32-bit arrays of 2.1.9-2.1.10 lost such a key and wrote out of their
/// tables.
pub fn far_keys(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let top = 1u128 << (width - 1);
    let mut out = Vec::new();
    for (name, span_bits) in [("far narrow", 8u32), ("far wide", width.saturating_sub(3).min(30))] {
        let span = 1u128 << span_bits.min(width - 3);
        let base = r.below(m) & m;
        let narrow: Vec<u128> = (0..n).map(|_| base.wrapping_add(r.below(span)) & m).collect();
        for (k, at) in far_positions(n, &mut r).into_iter().enumerate() {
            let mut a = narrow.clone();
            let far = match k % 3 {
                0 => base.wrapping_add(top + r.below(span)),
                1 => base.wrapping_sub(top + r.below(span)),
                _ => m,
            };
            a[at] = far & m;
            out.push((name, a));
        }
    }
    out
}

/// The top 3 bits as flags over low random bits (a sentinel MIN among
/// small values, bit flags): the varying bits split into two groups far
/// apart. Attacks the digit placement of the prefixes and windows (one of
/// the rivals panicked on it in 64 bits).
pub fn top_flags(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let mut r = Rng(seed | 1);
    let low = mask(width.min(16) - 1);
    let mut out = Vec::new();
    for flags in [1u128, 2, 3, 7] {
        let a = (0..n)
            .map(|_| ((r.below(flags + 1) & flags) << (width - 3)) | (r.next() as u128 & low))
            .collect();
        out.push(("top flags", a));
    }
    // One sentinel at the top bit among small values.
    let mut a: Vec<u128> = (0..n).map(|_| r.next() as u128 & 0x3FF & mask(width)).collect();
    if n > 0 {
        let at = r.below(n as u128) as usize;
        a[at] = 1 << (width - 1);
    }
    out.push(("sentinel", a));
    out
}

/// The extreme values of the width, at random places: the bounds of a
/// signed or float encoding, where a range or a counter overflows.
pub fn edges(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let top = 1u128 << (width - 1);
    let values = [0, 1, m, m - 1, top, top - 1];
    vec![("edges", (0..n).map(|_| values[r.below(6) as usize]).collect())]
}

/// Keys in a narrow range across the end of the domain (`MAX - span / 2`
/// to `span / 2`: a range that wraps), plus one far key off the sample.
/// Attacks the wrapped count (`wrapped_count`, the rotated write-back of
/// `window_count_split`).
pub fn wrapped_narrow(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let span = 1u128 << (width - 3).min(16);
    let base = m - span / 2 + 1;
    let mut a: Vec<u128> = (0..n).map(|_| base.wrapping_add(r.below(span)) & m).collect();
    let at = far_positions(n, &mut r)[4];
    a[at] = (base.wrapping_add(m / 2)) & m;
    vec![("wrapped narrow", a)]
}

/// Keys only near both ends of the domain (below 2^(width / 3) and above
/// MAX - 2^(width / 3)), then the same with one key in the middle at a
/// position no sample reads. Attacks the offset sort (`offset_sort`: keys
/// at both ends rotated into one range).
pub fn both_ends(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let span = 1u128 << (width / 3).max(2);
    let a: Vec<u128> =
        (0..n).map(|_| if r.next() & 1 == 0 { r.below(span) } else { m - r.below(span) }).collect();
    let mut b = a.clone();
    let at = far_positions(n, &mut r)[4];
    b[at] = m / 2;
    vec![("both ends", a), ("both ends and middle", b)]
}

/// Nearly all the keys in one bucket of their top byte, one in 100 at the bottom of the domain,
/// and so again on each byte of the upper half of the key. Attacks the groups of buckets of the
/// multithread sort (`light::groups_of`): the few low keys share the large bucket's group, which
/// is then all the array, split again with nothing gained.
pub fn low_outliers(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let mut key = || {
        let (mut key, mut left) = (0u128, width);
        while left > width / 2 {
            if r.next().is_multiple_of(100) {
                return key;
            }
            left -= 8.min(left);
            key |= 0x17 << left;
        }
        key | (r.next() as u128 & ((1 << left) - 1))
    };
    (0..n).map(|_| key()).collect()
}

/// Keys that are multiples of 2^k (the low bits equal), then the same with
/// one odd key at a position no sample reads. Attacks the shifted count
/// (`shifted_count`: counts `key >> tz` when the sample's low bits agree).
pub fn aligned_plus_odd(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let k = (width / 4).max(2);
    let high = mask(width - k);
    let a: Vec<u128> = (0..n).map(|_| (r.below(high) & high.min(0xFFFF)) << k).collect();
    let mut b = a.clone();
    let at = far_positions(n, &mut r)[4];
    b[at] = (b[at] | 1) & m;
    vec![("aligned", a), ("aligned plus odd", b)]
}

/// Keys spanning 2^20 values from a random base, and 1 to 3 keys half the
/// domain away where a sample of the 256 points `i * (n / 256)` never
/// reads: in the tail past `255 * (n / 256)`, and between two sample
/// points. Attacks the gates that read a regular sample of the big arrays
/// (`big_to_dlsd`, `reduced_lsd`, `narrow_big`). Sized by the caller (they
/// fire from 50 000 to 2^22 keys).
pub fn unsampled_tail_far(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 512 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let span = 1u128 << 20.min(width - 3);
    let base = r.below(m) & m;
    let a: Vec<u128> = (0..n).map(|_| base.wrapping_add(r.below(span)) & m).collect();
    let far = base.wrapping_add(m / 2) & m;
    let step = n / 256;
    let mut out = Vec::new();
    for count in 1..=3usize {
        let mut b = a.clone();
        for j in 0..count {
            // The tail never sampled, then the middle of a step.
            let at = if j == 0 {
                n - 1 - (r.next() as usize % (n - 255 * step))
            } else {
                (r.next() as usize % 255) * step + step / 2
            };
            b[at] = far;
        }
        out.push(("far unsampled tail", b));
    }
    out
}

/// A window of 256 values held by 48 of the 64 spread positions (`dense`
/// partitions on it), random keys everywhere else. Attacks the dense
/// three-way partition (a partition that gains nothing).
pub fn dense_plant(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 128 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let base = r.below(m) & m;
    let mut a: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    for i in 0..48 {
        a[spread_position(i, n)] = base.wrapping_add(r.below(256)) & m;
    }
    vec![("dense plant", a)]
}

/// Keys within `n / 4` values of each other (a range the count paths take),
/// but the 16 keys at `i * (n - 1) / 15` spread over the whole domain.
/// Attacks the 64-bit chain's `detectors_skipped` (16 such keys spanning n
/// values or more skip the detectors).
pub fn span_probes(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 16 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let base = r.below(m) & m;
    let span = (n as u128 / 4).max(1);
    let mut a: Vec<u128> = (0..n).map(|_| base.wrapping_add(r.below(span)) & m).collect();
    for i in 0..16 {
        a[i * (n - 1) / 15] = r.below(m) & m;
    }
    vec![("span probes", a)]
}

/// Keys of one sign (top bit clear), few distinct values, except at the 64
/// spread positions: distinct keys with the top bit set. Attacks the f64
/// flip's gate (`flip_worth`: both signs and half the sample distinct) and
/// any sign test read on the spread sample.
pub fn signs_at_spread(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 128 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let top = 1u128 << (width - 1);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(16)).collect();
    for i in 0..64 {
        if i % 2 == 0 {
            a[spread_position(i, n)] = (top | r.below(top)) & m;
        }
    }
    vec![("signs at spread", a)]
}

/// 1000 values where a sample of 256 keys reads (`spread_position`), one key in
/// 40 anywhere in the domain elsewhere: from the start, then only in the last
/// half. Attacks a count of the values that a sample spans: most of the array is
/// read before the others prove too many.
pub fn out_of_window(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 1024 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut made = |from: usize| -> Vec<u128> {
        let mut a: Vec<u128> = (0..n)
            .map(|i| if i >= from && r.below(40) == 0 { r.below(m) } else { r.below(1000) })
            .collect();
        (0..256).for_each(|i| a[spread_position(i, n)] = r.below(1000));
        a
    };
    vec![("out of window", made(0)), ("out of window late", made(n / 2))]
}

/// Values below 600 where a sample of 256 keys reads (`spread_position`), below 1000
/// elsewhere. Attacks a count of the values that a sample spans: too narrow a
/// window, on an array whose own span is as easily counted.
pub fn narrow_sampled(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let mut a: Vec<u128> = (0..n).map(|_| r.below(1000) & mask(width)).collect();
    (0..256.min(n)).for_each(|i| a[spread_position(i, n)] %= 600);
    a
}

/// Floats of `width` bits (their raw bits) with 3000 magnitudes a power of two apart, and both
/// zeros, where a sample of 256 keys reads (`spread_position`); elsewhere the same; or one key in
/// 200, or in 20, between two of these, or far under them. Attacks a count of the values a
/// sample shows, without the low bits that are 0 in it nor the magnitudes under its own.
pub fn float_grid(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let mut r = Rng(seed | 1);
    let step = 1u128 << (if width == 32 { 12 } else { 40 });
    let mut made = |rare: u128, far: &dyn Fn(u128) -> u128| -> Vec<u128> {
        let mut key = |sampled: bool| {
            let on = (200_000 + r.below(3000)) * step;
            let far = match r.below(rare) {
                0 if !sampled => far(on),
                _ if r.below(500) == 0 => 0,
                _ => on,
            };
            r.below(2) << (width - 1) | far
        };
        let mut a: Vec<u128> = (0..n).map(|_| key(false)).collect();
        (0..256.min(n)).for_each(|i| a[spread_position(i, n)] = key(true));
        a
    };
    let (off, small) = (|far: u128| far + 1, |far: u128| (far / step % 3000 + 1) * step);
    vec![
        ("float grid", made(1 << 40, &off)),
        ("float grid, few between", made(200, &off)),
        ("float grid, between", made(20, &off)),
        ("float grid, few small", made(200, &small)),
        ("float grid, small", made(20, &small)),
    ]
}

/// Exponents of one step down of `float_exponents_nested`.
const EXPONENT_GROUP: u128 = 16;

/// Floats of `width` bits (32 or 64, their raw bits) whose exponents nest: from the largest
/// finite one, 49 keys in 50 are 16 exponents lower, and so on down to the smallest; of one
/// sign, of both, or with 256 values per exponent only (the keys of an exponent share their
/// high mantissa bits); then with the keys where a sample of 256 reads (`spread_position`)
/// under all the others, or over them (infinities, NaN, the largest exponent). Attacks a
/// digit of the floats' magnitude whose window comes from a sample: the keys out of the
/// window share one of its values, and are split again on a sample of their own, level
/// after level.
pub fn float_exponents_nested(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let (exponents, mantissa) = if width == 32 { (8, 23) } else { (11, 52) };
    let top = (1u128 << exponents) - 2;
    let mut r = Rng(seed | 1);
    let mut made = |signs: bool, low: u32, sampled: &dyn Fn(&mut Rng, usize) -> Option<u128>| {
        let key = |r: &mut Rng| {
            let mut exponent = top;
            while exponent > EXPONENT_GROUP && r.below(50) != 0 {
                exponent -= EXPONENT_GROUP;
            }
            let exponent = exponent.saturating_sub(r.below(EXPONENT_GROUP)).max(1);
            let sign = if signs { r.below(2) } else { 0 };
            sign << (width - 1) | exponent << mantissa | r.below(1 << low)
        };
        let mut a: Vec<u128> = (0..n).map(|_| key(&mut r)).collect();
        for i in 0..256.min(n) {
            if let Some(k) = sampled(&mut r, i) {
                a[spread_position(i, n)] = k;
            }
        }
        a
    };
    let under = |r: &mut Rng, _: usize| Some(1 << mantissa | r.below(1 << mantissa));
    let over = |r: &mut Rng, i: usize| Some((top + (i % 2) as u128) << mantissa | r.below(2));
    vec![
        ("exponents nested", made(false, mantissa, &|_, _| None)),
        ("exponents nested, both signs", made(true, mantissa, &|_, _| None)),
        ("exponents nested, few values each", made(true, 8, &|_, _| None)),
        ("exponents nested, sample under", made(false, mantissa, &under)),
        ("exponents nested, sample over", made(false, mantissa, &over)),
    ]
}

/// Keys over every order of magnitude where a sample of 256 keys reads
/// (`spread_position`), all of one magnitude elsewhere, then the reverse. Attacks a
/// split on the magnitude chosen on that sample: most keys stay in a few
/// buckets of it, or of the split it was left for.
pub fn magnitude_sampled(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 1024 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let any = |r: &mut Rng| (mask(width) >> r.below(width as u128)) & r.below(mask(width));
    let one = |r: &mut Rng| 1 << (width - 1) | r.below(1 << (width - 1));
    let mut made = |spread: bool| -> Vec<u128> {
        let mut key = |sampled: bool| if sampled == spread { any(&mut r) } else { one(&mut r) };
        let mut a: Vec<u128> = (0..n).map(|_| key(false)).collect();
        (0..256).for_each(|i| a[spread_position(i, n)] = key(true));
        a
    };
    vec![("magnitudes in the sample", made(true)), ("magnitudes out of it", made(false))]
}
