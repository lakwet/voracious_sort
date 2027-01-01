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

mod bounds;
mod counts;
mod dlsd;
mod few;
mod heavy;
mod order;
mod pivot;
mod runs;
mod samples;
mod text;
mod words;

pub use bounds::*;
pub use counts::*;
pub use dlsd::*;
pub use few::*;
pub use heavy::*;
pub use order::*;
pub use pivot::*;
pub use runs::*;
pub use samples::*;
pub use text::*;
pub use words::*;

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
    const LIMITS: [usize; 27] = [
        80,
        96,
        128,
        150,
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
        24_576,
        32_768,
        50_000,
        65_536,
        131_072,
        262_144,
        327_680,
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
/// Every standalone adversarial shape at `n` keys of `width` bits.
pub fn cases(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    let mut out = far_keys(n, width, seed);
    out.extend(top_flags(n, width, seed ^ 1));
    out.extend(one_breaks(n, width, seed ^ 2));
    out.extend(edges(n, width, seed ^ 3));
    out.extend(wrapped_narrow(n, width, seed ^ 4));
    out.extend(both_ends(n, width, seed ^ 5));
    out.extend(aligned_plus_odd(n, width, seed ^ 6));
    out.extend(desc_broken_at_block(n, width, seed ^ 7));
    out.extend(late_give_up(n, width, seed ^ 8));
    out.extend(probe_plants(n, width, seed ^ 9));
    out.extend(skewed_few(n, width, seed ^ 10));
    out.extend(dense_plant(n, width, seed ^ 11));
    out.extend(distinct_sample(n, width, seed ^ 12));
    out.extend(singletons_alone(n, width, seed ^ 13));
    out.extend(dominant_sample(n, width, seed ^ 14));
    if width >= 16 {
        out.push(("magnitude late", magnitude_late(n, width, seed ^ 15)));
    }
    out.push(("few4 late", few4_late(n, width, seed ^ 16)));
    out.push(("dominant probes", dominant_probes(n, width, seed ^ 20)));
    out.extend(span_probes(n, width, seed ^ 21));
    out.extend(signs_at_spread(n, width, seed ^ 22));
    out.extend(balanced_probes(n, width, seed ^ 23));
    out.extend(engine_sample_repeats(n, width, seed ^ 24));
    out.extend(float_order_plant(n, width, seed ^ 25));
    out.extend(float_half_prefix(n, width, seed ^ 26));
    out.push(("pivots smallest", pivots_smallest(n, width)));
    out.push(("low outliers", low_outliers(n, width, seed ^ 27)));
    out.extend(counted_traps(n, width, seed ^ 28));
    // The places close up at each of its turns: quadratic, a second for a million keys and more.
    if n <= 1 << 17 {
        out.extend(sixteen_liars(n, width, seed ^ 29));
    }
    if width >= 64 {
        out.push(("gap filled", gap_filled(n, width, seed ^ 17)));
        out.push(("straddle gap 5", straddle_gap(n, width, 5, seed ^ 18)));
        out.push(("straddle gap 8", straddle_gap(n, width, 8, seed ^ 19)));
    }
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
    for (name, at) in [
        ("far last", n - 1),
        ("far first", 0),
        ("far unsampled", bounds::far_positions(n, &mut r)[4]),
    ] {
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
