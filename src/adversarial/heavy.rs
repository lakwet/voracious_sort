//! Against the heavy and dominant steps (`special/heavy.rs`, the chains'
//! `dominant16` / `dominant_aside`, the 16-bit `tiny_dominant`, the
//! records' `heavy_keys`): values set aside on a sample, then the rest
//! sorted again, level by level.

use super::{mask, spread_position, Rng};

/// Values planted level by level at the detectors' spread positions: each
/// level a new value holds `k` of the first `window` sample positions of
/// the array still to sort (away from its first eighth), so that a
/// detector extracting it as heavy (16 of 64) or dominant (9 of the first
/// 16) finds only those copies and recurses on the rest, again and again.
/// Attacks the recursion of the heavy and dominant steps: a stack overflow
/// at 30 000 u32 (heavy) and 8192 (dominant) before 2.1.11. Keys of 16
/// bits or more: every value is new, and 8 bits hold too few of them (the
/// draw of a new value would never end); 8-bit keys are counted, with no
/// heavy or dominant step.
pub fn planted(
    base: usize,
    top: usize,
    k: usize,
    window: usize,
    width: u32,
    seed: u64,
) -> Vec<u128> {
    assert!(width >= 16, "planted: keys of 16 bits or more");
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut used = std::collections::BTreeSet::new();
    let mut fresh = |r: &mut Rng| loop {
        let v = r.below(m) & m;
        if used.insert(v) {
            break v;
        }
    };
    let mut a: Vec<u128> = (0..base).map(|_| fresh(&mut r)).collect();
    loop {
        let n = a.len() + k;
        if n > top {
            break;
        }
        let mut p: Vec<usize> = (0..window).map(|i| spread_position(i, n)).collect();
        p.sort_unstable();
        p.dedup();
        p.retain(|&x| x >= n / 8);
        if p.len() < k {
            break;
        }
        let step = p.len() / k;
        let chosen: Vec<usize> = (0..k).map(|j| p[j * step]).collect();
        let v = fresh(&mut r);
        let mut b = Vec::with_capacity(n);
        let mut rest = a.iter();
        let mut c = 0;
        for i in 0..n {
            if c < k && chosen[c] == i {
                b.push(v);
                c += 1;
            } else {
                b.push(*rest.next().unwrap());
            }
        }
        a = b;
    }
    a
}

/// Values that truly hold a quarter of the array at every level: each
/// level a new value fills a quarter of the array still to sort (rounded
/// up), among them `k` of the first `window` spread positions, the rest
/// spread evenly. The steps that set a value aside sort the rest again
/// only when the value held a quarter or more: here they always do, so the
/// recursion goes log(n) / log(4 / 3) levels deep (48 at a million keys).
/// Attacks the stack and the time of that bounded recursion.
pub fn heavy_per_level(
    base: usize,
    top: usize,
    k: usize,
    window: usize,
    width: u32,
    seed: u64,
) -> Vec<u128> {
    assert!(width >= 16, "heavy_per_level: keys of 16 bits or more");
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut used = std::collections::BTreeSet::new();
    let mut fresh = |r: &mut Rng| loop {
        let v = r.below(m) & m;
        if used.insert(v) {
            break v;
        }
    };
    let mut a: Vec<u128> = (0..base).map(|_| fresh(&mut r)).collect();
    loop {
        // c copies of the new value: c >= (len + c) / 4.
        let c = a.len().div_ceil(3).max(k);
        let n = a.len() + c;
        if n > top {
            break;
        }
        let mut chosen = vec![false; n];
        let mut p: Vec<usize> = (0..window).map(|i| spread_position(i, n)).collect();
        p.sort_unstable();
        p.dedup();
        for &x in p.iter().take(k) {
            chosen[x] = true;
        }
        let mut placed = chosen.iter().filter(|&&x| x).count();
        let mut i = 0;
        while placed < c {
            // In u64: `i * n` overflows a 32-bit usize.
            let at = ((i as u64 * n as u64 / c as u64) as usize + r.next() as usize % 2) % n;
            if !chosen[at] {
                chosen[at] = true;
                placed += 1;
            }
            i += 1;
        }
        let v = fresh(&mut r);
        let mut rest = a.iter();
        a = (0..n).map(|i| if chosen[i] { v } else { *rest.next().unwrap() }).collect();
    }
    a
}

/// A key dominant in the sample only: 8 keys drawn at random, and one of
/// them written on two thirds of the first 256 positions of the detectors'
/// spread sample (rare elsewhere: an eighth of the records). The few-keys
/// count of the small records then leaves the array to the heavy step
/// (`few_keys(dominant_aside)`), which finds the key at an eighth of the
/// records: the array must come out sorted whichever step takes it.
pub fn dominant_sample(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 4096 || width < 8 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut values = std::collections::BTreeSet::new();
    while values.len() < 8 {
        values.insert(r.below(m) & m);
    }
    let values: Vec<u128> = values.into_iter().collect();
    let mut a: Vec<u128> = (0..n).map(|_| values[r.next() as usize % 8]).collect();
    for i in 0..256 {
        if i % 3 != 2 {
            a[super::spread_position(i, n)] = values[0];
        }
    }
    vec![("dominant in the sample", a)]
}

/// Against the 32-bit chain's dominant-value step (`DOM_ASIDE`): one value
/// at the 8 probes `i * n / 8` and at the first 16 positions of the spread
/// sample (golden-ratio positions), every other key random and distinct
/// from it: the value looks dominant but holds a few keys only (the
/// set-aside pass saves nothing; the array must come out sorted).
pub fn dominant_probes(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = (0..n).map(|_| (r.next() as u128 | 1) & m | 1).collect();
    if n == 0 {
        return a;
    }
    for i in 0..8 {
        a[i * n / 8] = 0;
    }
    for i in 0..16u64 {
        let at = ((((i.wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 32) * n as u64) >> 32) as usize;
        a[at.min(n - 1)] = 0;
    }
    a
}
