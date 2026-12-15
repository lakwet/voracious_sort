//! Adversarial generators: inputs built to break an assumption of the sort
//! (a sample that misses a key, a distance that wraps, a guess that recurses,
//! a size on a threshold), for the tests only: the unit tests of the library
//! (`#[cfg(test)]`), the end-to-end tests (`tests/correctness`), the random
//! tests (`tests/fuzzy.rs`) and the Miri runs. Never in the benchmarks: they
//! measure ordinary inputs (`src/generators`, shared with `bench-vora`), and
//! these would only measure the defences.
//!
//! Every generator returns raw keys of `width` bits (8 to 128), in a `u128`:
//! a test casts them to its key type (`as u32`, `as i64`...), so that one
//! generator serves every type of that width. Each one says the assumption
//! it attacks and which bug of the past it would have caught.
//!
//! No dependency (a splitmix generator of its own): the same keys under Miri,
//! in the library's unit tests and in the integration tests.

#![allow(dead_code)]

/// splitmix64: one seed gives the whole array.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Below `n` (0 when `n` is 0).
    pub fn below(&mut self, n: u128) -> u128 {
        if n == 0 {
            return 0;
        }
        ((self.next() as u128) << 64 | self.next() as u128) % n
    }
}

/// The keys of `width` bits (8 to 128).
pub fn mask(width: u32) -> u128 {
    if width >= 128 {
        u128::MAX
    } else {
        (1u128 << width) - 1
    }
}

/// Sizes next to the limits of the code: every size up to 70, then each
/// limit minus one, itself and plus one (the short arrays' bounds and
/// radix, the SIMD networks and merges, the sample sizes, the DLSD and the
/// LSD bounds, the 16-bit counters), up to `max`.
pub fn sizes(max: usize) -> Vec<usize> {
    const LIMITS: [usize; 22] = [
        96,
        128,
        256,
        400,
        512,
        600,
        1000,
        1024,
        1100,
        2048,
        3000,
        4096,
        5504,
        8192,
        16_384,
        32_768,
        65_536,
        131_072,
        262_144,
        524_288,
        1 << 20,
        1 << 22,
    ];
    let mut s: Vec<usize> = (0..=70).collect();
    for l in LIMITS {
        s.extend([l - 1, l, l + 1]);
    }
    s.retain(|&n| n <= max);
    s.sort_unstable();
    s.dedup();
    s
}

/// The position `i` of the detectors' spread sample of an array of `n`
/// keys (`special::spread`: frac(i x golden ratio) x n).
pub fn spread_position(i: usize, n: usize) -> usize {
    ((((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize
}

/// Where a far key is put: the first, the last, the middle, the one before
/// the last (a sample reading the ends misses it), and one off every spread
/// position.
fn far_positions(n: usize, r: &mut Rng) -> Vec<usize> {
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

/// Shapes that one key or one block breaks: sorted but the last key (the
/// smallest), reversed but one key, all equal but one key at the end, two
/// values alternating by blocks of 4 / 16, few values plus one key past the
/// sample, runs broken at one key. Attacks the order checks, the run
/// detection and the few-values tests (a guess confirmed on a sample).
pub fn one_breaks(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 2 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut sorted: Vec<u128> = (0..n).map(|_| r.below(m) & m).collect();
    sorted.sort_unstable();
    let mut out = Vec::new();
    let mut a = sorted.clone();
    a[n - 1] = 0;
    out.push(("sorted but last", a));
    let mut a: Vec<u128> = sorted.iter().rev().copied().collect();
    a.swap((n - 1) / 2, (n - 1) / 2 + 1);
    out.push(("reversed but one", a));
    let v = r.below(m) & m;
    let mut a = vec![v; n];
    a[n - 1] = v ^ 1;
    out.push(("equal but last", a));
    for block in [4usize, 16] {
        let (x, y) = (r.below(m) & m, r.below(m) & m);
        out.push((
            "alternating blocks",
            (0..n).map(|i| if (i / block) % 2 == 0 { x } else { y }).collect(),
        ));
    }
    for few in [2u128, 4, 16, 255, 256, 257] {
        let mut a: Vec<u128> = (0..n).map(|_| r.below(few.min(m))).collect();
        a[n - 2] = m;
        out.push(("few plus one", a));
    }
    let run = 37.min(n);
    let mut a: Vec<u128> = (0..n).map(|i| (i / run) as u128 & m).collect();
    a[n / 2] = m;
    out.push(("runs broken", a));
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

/// Every standalone adversarial shape at `n` keys of `width` bits.
pub fn cases(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let mut out = far_keys(n, width, seed);
    out.extend(top_flags(n, width, seed ^ 1));
    out.extend(one_breaks(n, width, seed ^ 2));
    out.extend(edges(n, width, seed ^ 3));
    out
}

/// Adversarial versions of any array (from any generator): one key half
/// the domain away at the end, at the start, at a position no sample
/// reads, and the smallest key moved to the end. Applied to every ordinary
/// generator by the end-to-end tests.
pub fn adversarialize(base: &[u128], width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let n = base.len();
    if n == 0 {
        return Vec::new();
    }
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let top = 1u128 << (width - 1);
    let mut out = Vec::new();
    for (name, at) in
        [("far last", n - 1), ("far first", 0), ("far unsampled", far_positions(n, &mut r)[4])]
    {
        let mut a = base.to_vec();
        a[at] = base[n / 2].wrapping_add(top) & m;
        out.push((name, a));
    }
    let mut a = base.to_vec();
    let lo = (0..n).min_by_key(|&i| a[i]).unwrap();
    a.swap(lo, n - 1);
    out.push(("min last", a));
    out
}

#[cfg(test)] mod tests;
