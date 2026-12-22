//! Against the few-values detectors (`special/few.rs`,
//! the 128-bit `few`, the records' `few_keys` / `few_keys_wide`): a sample
//! that shows few values, then more past the limit; values whose hashes
//! collide in the counting table; few values whose spread sample is all
//! distinct; few values with four of them seen once by the sample.

use super::{mask, Rng};

/// The multiplier of the few-values tables' hash (`v * G >> (64 - bits)`).
pub const HASH_G: u64 = 0x9E37_79B9_7F4A_7C15;

/// One value for half the keys, 255 rare values for the rest, and a 257th
/// value at `n - 2`: the sample shows few values, the count reaches its
/// limit of 256 at the end. Attacks the late give-up of the count (a full
/// pass for nothing; nothing must be written).
pub fn skewed_few(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 512 || width < 16 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut values = std::collections::BTreeSet::new();
    while values.len() < 257 {
        values.insert(r.below(m) & m);
    }
    let values: Vec<u128> = values.into_iter().collect();
    let mut a: Vec<u128> = (0..n)
        .map(|_| if r.next() & 1 == 0 { values[0] } else { values[1 + r.next() as usize % 255] })
        .collect();
    a[n - 2] = values[256];
    vec![("skewed few", a)]
}

/// `d` distinct values of `width` bits (32 or 64) whose hash in a table of
/// `2^bits` slots is the same slot: every lookup of the counting table
/// probes past all the others. 64 bits: `t * G^-1` for `t` sharing its top
/// `bits` bits; 32 bits: random values filtered by their hash.
pub fn hash_collide(d: usize, width: u32, bits: u32, seed: u64) -> Vec<u128> {
    assert!(width == 32 || width == 64, "hash_collide: 32 or 64 bits");
    let mut r = Rng(seed | 1);
    let slot = r.next() >> (64 - bits);
    if width == 64 {
        // The inverse of G modulo 2^64 (Newton: each step doubles the bits).
        let mut inv: u64 = HASH_G;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(HASH_G.wrapping_mul(inv)));
        }
        return (0..d as u64)
            .map(|i| ((slot << (64 - bits)) | i).wrapping_mul(inv) as u128)
            .collect();
    }
    let mut out = std::collections::BTreeSet::new();
    while out.len() < d {
        let v = r.next() as u32 as u64;
        if v.wrapping_mul(HASH_G) >> (64 - bits) == slot {
            out.insert(v as u128);
        }
    }
    out.into_iter().collect()
}

/// `n` keys drawn from `values` at random (equal neighbours rare: the wide
/// records table skips the lookup of a repeated key).
pub fn draw(values: &[u128], n: usize, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    (0..n).map(|_| values[r.next() as usize % values.len()]).collect()
}

/// The values a `distinct_sample` array draws from.
pub const DISTINCT_SAMPLE_VALUES: usize = 100;

/// Few values (`DISTINCT_SAMPLE_VALUES`, drawn at random) with 64 distinct
/// ones planted at the 64 positions of the detectors' spread sample
/// (`spread_position`): the sample says "many values" on an array a count
/// would sort (the stop of `few` on a sample all distinct: the array must
/// still come out sorted, by another path). The second array repeats one
/// value among those positions: the sample no longer stops `few`.
pub fn distinct_sample(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 4096 || width < 8 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut values = std::collections::BTreeSet::new();
    while values.len() < DISTINCT_SAMPLE_VALUES {
        values.insert(r.below(m) & m);
    }
    let values: Vec<u128> = values.into_iter().collect();
    let mut all: Vec<u128> = (0..n).map(|_| values[r.next() as usize % values.len()]).collect();
    for i in 0..64 {
        all[super::spread_position(i, n)] = values[i];
    }
    let mut one_repeat = all.clone();
    one_repeat[super::spread_position(63, n)] = values[0];
    vec![("few, sample distinct", all), ("few, sample one repeat", one_repeat)]
}

/// 8 values drawn at random and 4 more, each planted once among the
/// positions of the detectors' spread sample (and nowhere else): the sample
/// shows 8 repeated values and 4 seen once, which the few-values rule
/// reads as heavy hitters over a tail met all along the array
/// (`special::few_hopeless`), on an array of 12 values a count would sort.
/// From 30 000 keys the count is refused for nothing: the array must come
/// out sorted by another path.
pub fn singletons_alone(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 4096 || width < 8 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut values = std::collections::BTreeSet::new();
    while values.len() < 12 {
        values.insert(r.below(m) & m);
    }
    let values: Vec<u128> = values.into_iter().collect();
    let mut a: Vec<u128> = (0..n).map(|_| values[r.next() as usize % 8]).collect();
    for (j, &i) in [5usize, 17, 29, 41].iter().enumerate() {
        a[super::spread_position(i, n)] = values[8 + j];
    }
    vec![("few, 4 singletons", a)]
}

/// Against the few-values count of 4 values (`few4_k`, x86 gate: at most 4
/// values in the sample, each seen twice): 4 values everywhere and a fifth
/// as the very last key, so the sample sees 4 and the count meets the fifth
/// at its last key (its keys set aside, or the count refused untouched).
pub fn few4_late(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let values: [u128; 4] = std::array::from_fn(|_| (r.next() as u128) & m);
    let mut a: Vec<u128> = (0..n).map(|_| values[r.next() as usize % 4]).collect();
    if let Some(last) = a.last_mut() {
        let mut v = (r.next() as u128) & m;
        while values.contains(&v) {
            v = v.wrapping_add(1) & m;
        }
        *last = v;
    }
    a
}

/// The DLSD's prefix sample of `n` keys (`engines/dlsd`: n / 256 keys, at
/// least 16).
pub fn dlsd_sample_size(n: usize) -> usize { (n / 256).max(16).min(n) }

/// Distinct keys, with 4 values repeated over the positions of the DLSD's
/// prefix sample (`dlsd_sample_size`, `spread_position`): the sample shows
/// many repeats on an array of distinct keys. Attacks the decline of the
/// separate small sort for repeated keys (f64 profile, `repeats_declined`):
/// the declined array must still come out sorted (the standard sort, or the
/// few-values detectors giving up and the engine).
pub fn engine_sample_repeats(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let m = mask(width);
    if n < 64 || width < 16 || n as u128 + 4 > m {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    // i * G + c modulo 2^width (G odd): distinct for i < 2^width; the 4
    // planted values are the next 4, found nowhere else.
    let c = r.next() as u128;
    let key = |i: usize| (i as u128).wrapping_mul(HASH_G as u128).wrapping_add(c) & m;
    let mut a: Vec<u128> = (0..n).map(key).collect();
    let planted = [key(n), key(n + 1), key(n + 2), key(n + 3)];
    for i in 0..dlsd_sample_size(n) {
        a[super::spread_position(i, n)] = planted[i % 4];
    }
    vec![("engine sample repeats", a)]
}

/// Against a search for long plateaus (`engines::gargantua::plateaus`: 16
/// probes of 16 keys, at `i * (n - 2048) / 16`, then a list given up when the
/// plateaus are short): plateaus of 100 keys, but short ones after the first
/// `long` keys, or the plateaus at the probes alone. 2048 keys and more.
pub fn plateau_probes(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    assert!(n >= 2048, "plateau_probes: 2048 keys or more");
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut key = || ((r.next() as u128) << 64 | r.next() as u128) & m;
    let late: Vec<u128> = {
        let mut a = Vec::with_capacity(n);
        while a.len() < n {
            let len = if a.len() < n - n / 10 { 100 } else { 2 };
            let k = key();
            a.resize(n.min(a.len() + len), k);
        }
        a
    };
    let mut probes: Vec<u128> = (0..n).map(|_| key()).collect();
    for i in 0..16 {
        let at = i * (n - 2048) / 16;
        let k = probes[at];
        probes[at..at + 16].fill(k);
    }
    vec![("plateaus short at the end", late), ("plateaus at the probes", probes)]
}
