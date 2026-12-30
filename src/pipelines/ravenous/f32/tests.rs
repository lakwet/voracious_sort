//! Unit tests of `v2/pipelines/ravenous/f32` (a child module: sees its private items).
//! Each float step and gate is called directly, on ordinary and adversarial
//! inputs, at every size limit of the code: a step that answers true leaves
//! the keys sorted (float order, or i32 order for the LSD gate, whose
//! negatives the chain reverses after), one that answers false leaves them
//! untouched; the values never change. Each branch is checked to be reached
//! by the case built for it.

use super::*;
use crate::testing::*;

/// Sizes around every limit of the f32 steps: the 64-key samples, the LSD
/// gate (257, the stack buffer 1024, 2^18), the signed zeros (4096), the
/// integer path (2^14, grids up to 2^17 on ARM), the split (2^16).
const STEP_SIZES: &[usize] = &[
    63, 64, 65, 127, 128, 256, 257, 1000, 1023, 1024, 1025, 4095, 4096, 4097, 16_383, 16_384,
    16_385, 65_535, 65_536, 65_537, 131_071, 131_072, 131_073, 262_144, 262_145,
];

/// Sizes of the whole sort: the steps' limits, plus the chain's own routing
/// points (network 32, merge 64, short32 600, light chain 8192, the
/// rollercoaster from 2^21 on ARM).
const SORT_SIZES: &[usize] = &[
    0,
    1,
    2,
    31,
    32,
    33,
    63,
    64,
    65,
    600,
    601,
    1024,
    1025,
    4096,
    8192,
    8193,
    16_384,
    65_536,
    131_072,
    262_145,
    1 << 21,
];

fn bits_of(v: impl Iterator<Item = f32>) -> Vec<u32> { v.map(f32::to_bits).collect() }

/// A float in [-1, 1) from the generator.
fn unit(r: &mut Rng) -> f32 { (r.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0 }

/// A float in [-1, 1) that is not a zero.
fn nonzero(r: &mut Rng) -> f32 {
    let x = unit(r);
    if x == 0.0 {
        0.5
    } else {
        x
    }
}

/// Raw bits of both signs with 10-bit mantissas over a few exponents (f16
/// upcasts), never a zero (an exact 0.0 widens the positive side).
fn narrow_key(r: &mut Rng) -> u32 { (nonzero(r) * 8.0).to_bits() & 0xFFFF_E000 | 0x0080_0000 }

/// Integer-valued floats in -25..25.
fn ints(r: &mut Rng, n: usize) -> Vec<f32> {
    (0..n).map(|_| (r.next() % 50) as f32 - 25.0).collect()
}

/// Whether `i` is one of the 64 positions of the steps' spread samples.
fn in_sample(n: usize, i: usize) -> bool {
    let step = (n / 64).max(1);
    i.is_multiple_of(step) && i / step < 64
}

/// The test inputs of `n` keys (raw bits), ordinary then adversarial.
#[allow(clippy::vec_init_then_push)]
fn cases(n: usize, seed: u64) -> Vec<(&'static str, Vec<u32>)> {
    let mut r = Rng(seed);
    let mut c: Vec<(&'static str, Vec<u32>)> = Vec::new();
    c.push(("equal", vec![2.5f32.to_bits(); n]));
    c.push(("bits", (0..n).map(|_| r.next() as u32).collect()));
    c.push(("signed", bits_of((0..n).map(|_| unit(&mut r) * 10.0))));
    c.push(("positive", bits_of((0..n).map(|_| unit(&mut r).abs() * 1e3))));
    let mut ordered: Vec<f32> = (0..n).map(|_| unit(&mut r) * 10.0).collect();
    ordered.sort_by(f32::total_cmp);
    c.push(("sorted", bits_of(ordered.iter().copied())));
    c.push(("descending", bits_of(ordered.iter().rev().copied())));
    c.push(("nearly sorted", {
        let mut v = ordered.clone();
        for _ in 0..n / 100 + 1 {
            if n > 1 {
                let i = (r.next() % (n as u64 - 1)) as usize;
                v.swap(i, i + 1);
            }
        }
        bits_of(v.into_iter())
    }));
    c.push(("integers", bits_of(ints(&mut r, n).into_iter())));
    // Distinct (sorted keys with duplicates show turns on their plateaus).
    c.push(("sorted integers", bits_of((0..n).map(|i| i as f32 - (n / 2) as f32))));
    c.push(("wide integers", bits_of((0..n).map(|_| (r.next() % (1 << 24)) as f32))));
    c.push(("grid 1/4", bits_of((0..n).map(|_| (r.next() % 400) as f32 * 0.25 - 50.0))));
    c.push(("grid 1/16", bits_of((0..n).map(|_| (r.next() % 400) as f32 / 16.0 - 12.0))));
    c.push(("grid 1/32", bits_of((0..n).map(|_| (r.next() % 400) as f32 / 32.0 - 6.0))));
    c.push(("zeros", {
        (0..n)
            .map(|_| match r.next() % 4 {
                0 => 0u32,
                1 => 0x8000_0000,
                _ => (nonzero(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    c.push(("integers and zeros", {
        // Signed zeros set aside, then the rest sorted as integers inside
        // (the nested float steps).
        ints(&mut r, n)
            .into_iter()
            .map(|x| match r.next() % 4 {
                0 => 0x8000_0000,
                1 => 0,
                _ => {
                    if x == 0.0 {
                        1.0f32.to_bits()
                    } else {
                        x.to_bits()
                    }
                },
            })
            .collect()
    }));
    c.push(("zeros and nan", {
        (0..n)
            .map(|_| match r.next() % 5 {
                0 => 0u32,
                1 => 0x8000_0000,
                2 => f32::NAN.to_bits(),
                3 => (-f32::NAN).to_bits(),
                _ => (unit(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    c.push(("narrow sides", (0..n).map(|_| narrow_key(&mut r)).collect()));
    c.push(("nan", {
        (0..n)
            .map(|_| match r.next() % 20 {
                0 => f32::NAN.to_bits(),
                1 => (-f32::NAN).to_bits(),
                _ => (unit(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    c.push(("inf and subnormals", {
        (0..n)
            .map(|_| match r.next() % 6 {
                0 => f32::INFINITY.to_bits(),
                1 => f32::NEG_INFINITY.to_bits(),
                2 => (r.next() as u32 & 0x807F_FFFF) | 1,
                _ => (unit(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    c.push(("few values, both signs", {
        let vals = [1.5f32, -2.5, 3.25, -0.75];
        bits_of((0..n).map(|_| vals[(r.next() % 4) as usize]))
    }));
    // Adversarial: what the samples see is not what the whole array holds.
    c.push(("zeros at the sample only", {
        (0..n)
            .map(|i| {
                if in_sample(n, i) {
                    if (i / (n / 64).max(1)) & 1 == 1 {
                        0x8000_0000
                    } else {
                        0
                    }
                } else {
                    (nonzero(&mut r) * 10.0).to_bits()
                }
            })
            .collect()
    }));
    c.push(("integers, a 0.5 off the sample", {
        let mut v = ints(&mut r, n);
        let at = (0..n).rev().find(|&i| !in_sample(n, i)).unwrap_or(n - 1);
        v[at] = 0.5;
        bits_of(v.into_iter())
    }));
    c.push(("grid 1/4, a 1/8 off the sample", {
        let mut v: Vec<f32> = (0..n).map(|_| (r.next() % 400) as f32 * 0.25 - 50.0).collect();
        let at = (0..n).rev().find(|&i| !in_sample(n, i)).unwrap_or(n - 1);
        v[at] = 0.125;
        bits_of(v.into_iter())
    }));
    c.push(("integers, a -0.0 inside", {
        let mut v = ints(&mut r, n);
        v[n / 2 + 1] = -0.0;
        bits_of(v.into_iter())
    }));
    c.push(("integers, 2^30 off the sample", {
        let mut v = ints(&mut r, n);
        let at = (0..n).rev().find(|&i| !in_sample(n, i)).unwrap_or(n - 1);
        v[at] = (1u32 << 30) as f32;
        bits_of(v.into_iter())
    }));
    c.push(("integers, above 2^30 off the sample", {
        let mut v = ints(&mut r, n);
        let at = (0..n).rev().find(|&i| !in_sample(n, i)).unwrap_or(n - 1);
        v[at] = 2f32.powi(30) + 128.0;
        bits_of(v.into_iter())
    }));
    c.push(("integers, a NaN at the end", {
        let mut v = ints(&mut r, n);
        v[n - 1] = f32::NAN;
        bits_of(v.into_iter())
    }));
    c.push(("narrow at the sample only", {
        (0..n)
            .map(|i| {
                if in_sample(n, i) {
                    narrow_key(&mut r)
                } else {
                    (nonzero(&mut r) * 8.0).to_bits() | 1
                }
            })
            .collect()
    }));
    c.push(("both signs, all 254 exponents", {
        (0..n).map(|i| ((i as u32 % 254 + 1) << 23) | (r.next() as u32 & 0x807F_FFFF)).collect()
    }));
    c
}

/// Every case at every size through `step`, its contract checked; returns
/// the names of the cases it sorted at each size.
fn check_step(
    name: &str,
    float_order: bool,
    step: impl Fn(&mut [u32]) -> bool,
) -> Vec<(usize, &'static str)> {
    let mut fired = Vec::new();
    for &n in STEP_SIZES {
        for (shape, a) in cases(n, n as u64) {
            let mut got = a.clone();
            let done = step(&mut got);
            let what = format!("{} {} n={}", name, shape, n);
            if done {
                fired.push((n, shape));
                let sorted = if float_order {
                    sorted_by(&got, float_key_32)
                } else {
                    sorted_by(&got, |b: u32| b ^ 1 << 31)
                };
                assert!(sorted, "{}: not sorted", what);
                assert!(same_values(&got, &a), "{}: values changed", what);
            } else {
                assert!(got == a, "{}: gave up but changed the keys", what);
            }
        }
    }
    fired
}

/// The step sorted `shape` at size `n`.
fn fired_on(fired: &[(usize, &str)], n: usize, shape: &str) -> bool {
    fired.iter().any(|&(m, s)| m == n && s == shape)
}

#[test]
fn float_steps_contract() {
    // Called on the whole slice, as `sort_bits` hands it (the steps run there
    // only); a part of it is left alone.
    let fired = check_step("float_steps", true, |b| {
        let s = as_i32(b);
        let scope = Scope::enter(s);
        let done = hook::float_steps(s, true);
        drop(scope);
        done
    });
    let mut part = cases(1000, 1000).into_iter().find(|c| c.0 == "integers and zeros").unwrap().1;
    let before = part.clone();
    let s = as_i32(&mut part);
    let scope = Scope::enter(s);
    assert!(!hook::float_steps(&mut s[1..], true), "float_steps: ran on a part of the slice");
    drop(scope);
    assert!(part == before, "float_steps: changed a part of the slice");
    assert!(fired_on(&fired, 1000, "integers and zeros"), "float_steps: zeros and integers");
    // The rest once the zeros are set aside is sorted as integers inside.
    let mixed = cases(1000, 1000).into_iter().find(|c| c.0 == "integers and zeros").unwrap().1;
    let mut rest: Vec<u32> = mixed.into_iter().filter(|&k| k << 1 != 0).collect();
    assert!(integers::sort(&mut rest), "float_steps: the nested integer step");
}

#[test]
fn zeros_aside_contract() {
    let fired = check_step("zeros_aside", true, hook::zeros_aside);
    for &n in &[64usize, 1000, 4095] {
        assert!(fired_on(&fired, n, "zeros"), "zeros_aside: zeros n={}", n);
        assert!(
            fired_on(&fired, n, "zeros at the sample only"),
            "zeros_aside: sample only n={}",
            n
        );
    }
    assert!(!fired.iter().any(|&(n, _)| n >= 4096), "zeros_aside: fired from 4096 keys");
    // Exactly 7 or 8 zeros among the 64 sample keys, none elsewhere.
    let n = 1000;
    for (zeros, takes) in [(7usize, false), (8, true)] {
        let mut r = Rng(3);
        let mut seen = 0;
        let mut a: Vec<u32> = Vec::with_capacity(n);
        for i in 0..n {
            if in_sample(n, i) && seen < zeros {
                seen += 1;
                a.push(0);
            } else {
                a.push((nonzero(&mut r) * 10.0).to_bits());
            }
        }
        let mut got = a.clone();
        assert_eq!(
            hook::zeros_aside(&mut got),
            takes,
            "zeros_aside: {} zeros in the sample",
            zeros
        );
    }
}

#[test]
fn integers_contract() {
    let fired = check_step("integers", true, integers::sort);
    // From 128 keys (at 64 every key is in the sample: nothing is "off" it).
    for &n in &[128usize, 1000, 16_383] {
        assert!(fired_on(&fired, n, "integers"), "integers n={}", n);
        assert!(fired_on(&fired, n, "grid 1/4"), "grid 1/4 n={}", n);
        assert!(fired_on(&fired, n, "grid 1/16"), "grid 1/16 n={}", n);
        assert!(fired_on(&fired, n, "integers, 2^30 off the sample"), "2^30 n={}", n);
        for shape in [
            "grid 1/32",
            "sorted integers",
            "integers, a 0.5 off the sample",
            "grid 1/4, a 1/8 off the sample",
            "integers, above 2^30 off the sample",
            "integers, a NaN at the end",
            "integers, a -0.0 inside",
        ] {
            assert!(!fired_on(&fired, n, shape), "integers sorted {} n={}", shape, n);
        }
    }
    assert!(!fired.iter().any(|&(_, s)| s == "wide integers"), "integers: span past max(4n, 2^16)");
    // Past 2^14 keys, grids only, up to `GRID_MAX_KEYS`.
    assert!(!fired_on(&fired, 16_384, "integers"), "integers past 2^14");
    let grid_large = fired_on(&fired, 16_385, "grid 1/4");
    assert_eq!(grid_large, integers::GRID_MAX_KEYS > 16_385, "grid 1/4 past 2^14");
    let below = fired_on(&fired, 131_071, "grid 1/4");
    assert_eq!(below, integers::GRID_MAX_KEYS > 131_071, "grid 1/4 at 131 071");
    assert!(!fired_on(&fired, 131_072, "grid 1/4"), "grid 1/4 at GRID_MAX_KEYS (ARM) or beyond");
}

#[test]
fn split_contract() {
    let fired = check_step("split", true, split::sort);
    // Both branches reached: narrow at the sample and exactly, or narrow at
    // the sample only (the partitioned keys sorted whole).
    for &n in &[65_536usize, 262_145] {
        let mut r = Rng(1);
        let narrow: Vec<u32> = (0..n).map(|_| narrow_key(&mut r)).collect();
        assert!(split::sign_stats(narrow.iter().copied()).narrow_sides(), "narrow sides n={}", n);
        assert!(fired_on(&fired, n, "narrow sides"), "split: narrow sides n={}", n);
        let liar =
            cases(n, n as u64).into_iter().find(|c| c.0 == "narrow at the sample only").unwrap().1;
        let step = n / 64;
        assert!(split::sign_stats((0..64).map(|i| liar[i * step])).narrow_sides(), "liar sample");
        assert!(!split::sign_stats(liar.iter().copied()).narrow_sides(), "liar exact n={}", n);
        assert!(fired_on(&fired, n, "narrow at the sample only"), "split: fallback n={}", n);
    }
    assert!(!fired.iter().any(|&(n, _)| n < 65_536), "split: fired below 2^16");
}

/// Keys of `n` with both signs, exponents `lo..=lo + span` (all present in
/// the first 64 keys) and random mantissas, in random order.
fn exponent_span(n: usize, lo: u32, span: u32, seed: u64) -> Vec<u32> {
    let mut r = Rng(seed);
    (0..n)
        .map(|i| {
            let e = lo + (i as u32 % (span + 1));
            ((r.next() as u32) & 0x8000_0000) | (e << 23) | (r.next() as u32 & 0x7F_FFFF)
        })
        .collect()
}

#[test]
fn lsd_gate_contract() {
    let small = check_step("lsd_gate small", false, lsd_gate::small);
    let chunk = check_step("lsd_gate chunk", false, lsd_gate::chunk);
    assert!(fired_on(&small, 1000, "signed"), "lsd_gate small: signed 1000");
    assert!(
        !small.iter().any(|&(n, _)| !(257..=1 << 18).contains(&n)),
        "lsd_gate small: size limits"
    );
    assert!(
        !chunk.iter().any(|&(n, _)| !(257..=1 << 18).contains(&n)),
        "lsd_gate chunk: size limits"
    );
    // Exponent span limits (`EXP_SPAN`, at least 2), few distinct values.
    for &(span, takes) in &[(0u32, false), (1, false), (2, true), (24, true), (25, false)] {
        let keys = exponent_span(1000, 100, span, span as u64);
        assert_eq!(lsd_gate::takes(&keys), takes, "takes: exponent span {}", span);
    }
    let few = cases(1000, 7).into_iter().find(|c| c.0 == "few values, both signs").unwrap().1;
    assert!(!lsd_gate::takes(&few), "takes: few distinct values");
    // Ordered keys whose first 64 have both signs and few exponents: the
    // turns reject them (sorted in the i32 order of their raw bits).
    let mut ordered = exponent_span(1000, 100, 10, 5);
    ordered.sort_unstable_by_key(|&b| b as i32);
    assert!(!lsd_gate::takes(&ordered), "takes: ordered keys (turns)");
    // `small` at its size limits; `chunk` per architecture: x86 at every size
    // from 257, ARM from 2^16 or with a NaN among the first 64 keys.
    let gate = |n: usize, nan: bool, f: fn(&mut [u32]) -> bool| {
        let mut a = exponent_span(n, 100, 10, n as u64);
        if nan {
            a[10] = f32::NAN.to_bits();
        }
        f(&mut a)
    };
    assert!(
        !gate(256, false, lsd_gate::small) && gate(257, false, lsd_gate::small),
        "small at 257"
    );
    assert!(
        gate(1 << 18, false, lsd_gate::small) && !gate((1 << 18) + 1, false, lsd_gate::small),
        "small at 2^18"
    );
    assert!(gate(257, false, lsd_gate::chunk), "chunk at 257");
    assert!(gate(65_536, false, lsd_gate::chunk), "chunk at 65 536");
    assert!(gate(1000, true, lsd_gate::chunk), "chunk with a NaN");
    // The LSD itself on both sides of its stack buffer (byte digits up to
    // 1024 keys, beyond on ARM its own digits): random bits of both signs.
    for &n in &[1023usize, 1024, 1025, 4096, 70_000] {
        let mut r = Rng(n as u64);
        let a: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        let mut got = a.clone();
        assert!(lsd_gate::sorted(&mut got), "lsd n={}", n);
        assert!(sorted_by(&got, |b: u32| b ^ 1 << 31), "lsd n={}: not sorted", n);
        assert!(same_values(&got, &a), "lsd n={}: values changed", n);
    }
}

#[test]
fn all_equal_contract() {
    let mut r = Rng(9);
    for &n in STEP_SIZES.iter().chain(&[3000usize, 5000]) {
        for (shape, a) in cases(n, n as u64) {
            let truth = a.iter().all(|&k| k == a[0]);
            assert_eq!(all_equal(&a), truth, "all_equal {} n={}", shape, n);
        }
        // One key different: the ends, the middle, the last full block of 64,
        // the rest after it, after the first group of 16 blocks, at random.
        let rest = n - n % 64;
        let mut at = vec![0, 1, n / 2, n - 2, n - 1, rest.saturating_sub(1), rest.min(n - 1)];
        at.push(1100.min(n - 1));
        at.extend((0..8).map(|_| (r.next() % n as u64) as usize));
        for &i in &at {
            let mut b = vec![7u32; n];
            b[i] ^= 1;
            assert!(!all_equal(&b), "all_equal: one differs at {} n={}", i, n);
        }
    }
}

/// The whole f32 sort on the same cases and the chain's routing sizes: the
/// total order, same values; every size of the networks on the registers too.
#[test]
fn sort_bits_cases() {
    for n in SORT_SIZES.iter().copied().chain(33..=130) {
        let built = if n < 64 { cases(64, n as u64) } else { cases(n, n as u64) };
        for (shape, a) in built {
            let a: Vec<u32> = a.into_iter().take(n).collect();
            let mut got = a.clone();
            sort_bits(&mut got);
            let what = format!("sort_bits {} n={}", shape, n);
            assert!(sorted_by(&got, float_key_32), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
        }
    }
}

/// Keys sorted across zero in the float order: every special value (-NaN,
/// -inf, a subnormal, both zeros, +inf, +NaN) and duplicates.
fn across(n: usize) -> Vec<u32> {
    let mut v: Vec<f32> = (0..n).map(|i| (i as f32 - (n / 3) as f32 - 0.5) * 0.75).collect();
    if n >= 8 {
        v[0] = -f32::NAN;
        v[1] = f32::NEG_INFINITY;
        v[n - 1] = f32::NAN;
        v[n - 2] = f32::INFINITY;
        v[n / 2] = v[n / 2 - 1];
    }
    let mut b = bits_of(v.into_iter());
    b.sort_by_key(|&k| float_key_32(k));
    if n >= 8 {
        b[n / 3] = (-0.0f32).to_bits();
    }
    b.sort_by_key(|&k| float_key_32(k));
    b
}

/// `across_zero`: sorted or reversed across zero taken (the reversed ones
/// reversed), one pair out of order anywhere (ends, around the blocks of
/// 64 pairs, middle) left untouched unless the prefix before it holds half
/// the array (then sorted), ends of one sign left untouched; plus the
/// step's contract on every case.
#[test]
fn across_zero_contract() {
    check_step("across_zero", true, across_zero);
    for &n in [2usize, 3, 63, 64, 65, 66, 129].iter().chain(STEP_SIZES) {
        let up = across(n);
        let mut got = up.clone();
        assert!(across_zero(&mut got) && got == up, "across_zero: sorted n={}", n);
        let mut down: Vec<u32> = up.iter().rev().copied().collect();
        assert!(across_zero(&mut down) && down == up, "across_zero: reversed n={}", n);
        if n < 4 {
            continue;
        }
        for &i in &[0, 1, 62, 63, 64, 65, n / 2, n - 3, n - 2] {
            if i + 1 >= n || float_key_32(up[i]) == float_key_32(up[i + 1]) {
                continue;
            }
            let mut b = up.clone();
            b.swap(i, i + 1);
            let kept = b.clone();
            // A prefix of half the array or more in the float order: its
            // tail sorted and merged (tail-first), else untouched.
            let done = across_zero(&mut b);
            assert_eq!(done, i + 1 >= n / 2, "swap at {} n={}", i, n);
            assert!(if done { b == up } else { b == kept }, "swap at {} n={}", i, n);
            let mut d: Vec<u32> = kept.iter().rev().copied().collect();
            let kept = d.clone();
            assert!(
                !across_zero(&mut d) && d == kept,
                "across_zero: reversed swap at {} n={}",
                i,
                n
            );
        }
    }
    let mut pos = bits_of((1..1000).map(|i| i as f32));
    assert!(!across_zero(&mut pos), "across_zero: one sign");
}

/// A heavy value with integer keys beside it: the chain sorts the other keys
/// again, where the float steps must not run (2.1.9 put a negative heavy value
/// before every other key: 20 000 keys, 60 % of -3.0, integers -1000..1000).
#[test]
fn heavy_value_beside_integers() {
    let mut r = Rng(0x1234_5678_9abc_def0);
    for &n in &[1000usize, 4096, 5000, 16_383, 16_384, 20_000, 50_000, 100_000] {
        for &(heavy, pct) in
            &[(-7.5f32, 70u64), (-3.0, 60), (-0.5, 80), (7.5, 70), (-7.5, 40), (-0.0, 60)]
        {
            let v: Vec<f32> =
                (0..n)
                    .map(|_| {
                        if r.next() % 100 < pct {
                            heavy
                        } else {
                            (r.next() % 2001) as f32 - 1000.0
                        }
                    })
                    .collect();
            let mut want = v.clone();
            want.sort_by(f32::total_cmp);
            let mut got = v;
            sort(&mut got);
            assert!(
                got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()),
                "n {} heavy {} ({} %)",
                n,
                heavy,
                pct
            );
        }
    }
}

/// `sort` gives the total order (bit for bit), and leaves the thread's state
/// as it found it.
fn check_total(v: Vec<f32>, what: &str) {
    let mut want = v.clone();
    want.sort_by(f32::total_cmp);
    let mut got = v;
    sort(&mut got);
    assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits()), "{}", what);
    assert!(TOP.with(|t| t.get()) == (0, 0), "{}: TOP left set", what);
    assert!(!FLOAT_ORDER.with(|f| f.get()), "{}: FLOAT_ORDER left set", what);
}

/// The other float steps inside the sort of the keys beside a heavy value:
/// signed zeros set aside, a grid of quarters (ARM: integer steps up to
/// 2^17 keys; x86: the split), f16 upcasts of both signs (the split), a
/// sorted head with the heavy value in the tail, several heavy values of both
/// signs. The heavy value of the grid and f16 cases, -1e30, varies on its low
/// bits and lies beyond every other key: the whole array is too wide for the
/// split at the top, the keys beside it are not (an f16 heavy value such as
/// -3.0 let the top split sort everything). Each case failed on 2.1.9.
#[test]
fn heavy_value_beside_each_float_step() {
    let mut r = Rng(0x0bad_cafe_f00d_1234);
    let pick = |r: &mut Rng, pct: u64, heavy: f32, rest: &dyn Fn(&mut Rng) -> f32| {
        if r.next() % 100 < pct {
            heavy
        } else {
            rest(r)
        }
    };
    for &n in &[10_000usize, 12_000] {
        let v: Vec<f32> = (0..n)
            .map(|i| {
                if i % 100 < 8 {
                    if i % 2 == 0 {
                        0.0
                    } else {
                        -0.0
                    }
                } else {
                    pick(&mut r, 76, -3.0, &|r| unit(r) * 100.0)
                }
            })
            .collect();
        check_total(v, &format!("zeros beside a heavy value n={}", n));
    }
    for &n in &[140_000usize, 200_000] {
        let v: Vec<f32> = (0..n)
            .map(|_| pick(&mut r, 50, -1.0e30, &|r| (r.next() % 4001) as f32 / 4.0 - 500.0))
            .collect();
        check_total(v, &format!("quarters beside a heavy value n={}", n));
        let v: Vec<f32> =
            (0..n).map(|_| pick(&mut r, 50, -1.0e30, &|r| f32::from_bits(narrow_key(r)))).collect();
        check_total(v, &format!("f16 upcasts beside a heavy value n={}", n));
    }
    for &n in &[20_000usize, 50_000] {
        // A head in order as raw bits too (positive, not integers), a positive
        // last key (first <= last): the sorted prefix is the head, the tail
        // goes through the path, its heavy value, then the integer step.
        let mut v: Vec<f32> = (0..n / 2).map(|i| i as f32 + 0.3).collect();
        v.extend(
            (0..n - n / 2 - 1)
                .map(|_| pick(&mut r, 60, -3.5, &|r| (r.next() % 2001) as f32 - 1000.0)),
        );
        v.push(5000.0);
        check_total(v, &format!("sorted head, heavy value in the tail n={}", n));
        let v: Vec<f32> = (0..n)
            .map(|_| match r.next() % 4 {
                0 => -3.0,
                1 => 2.0,
                2 => -0.0,
                _ => (r.next() % 2001) as f32 - 1000.0,
            })
            .collect();
        check_total(v, &format!("heavy values of both signs n={}", n));
    }
}

/// `across_zero`: negatives only, sorted
/// in the float order, taken as they are; a prefix of half the array or
/// more in the float order (one pair swapped in the middle): its tail
/// sorted and merged; negatives sorted the other way left untouched (n >= 4:
/// a prefix of one key). The step's contract on every case of the tests.
#[test]
fn across_zero_negatives_only() {
    check_step("across_zero", true, across_zero);
    for &n in [2usize, 3, 63, 64, 65, 66, 129].iter().chain(STEP_SIZES) {
        let up = bits_of((0..n).map(|i| -((n - i) as f32) * 0.5));
        let mut got = up.clone();
        assert!(across_zero(&mut got) && got == up, "negatives sorted n={}", n);
        if n >= 4 {
            let mut down: Vec<u32> = up.iter().rev().copied().collect();
            let kept = down.clone();
            assert!(!across_zero(&mut down) && down == kept, "negatives reversed n={}", n);
            let mut b = up.clone();
            b.swap(n / 2, n / 2 + 1);
            assert!(across_zero(&mut b) && b == up, "negatives swapped n={}", n);
        }
    }
}

/// `float_run` (and `run_end`) against a pair-by-pair scan of the float
/// order and of its reverse: sorted keys of both signs (specials, ties)
/// broken at every position class (each side of a block of 64, the last
/// keys), every length around the blocks.
#[test]
fn float_run_matches_pairs() {
    let mut r = Rng(53);
    let naive = |b: &[u32], up: bool| {
        (1..b.len())
            .find(|&j| {
                let (x, y) = (total_order_key(b[j - 1]), total_order_key(b[j]));
                if up {
                    x > y
                } else {
                    x < y
                }
            })
            .unwrap_or(b.len())
    };
    let specials =
        [0.0f32, -0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN, 1e-40, -1e-40];
    for n in [1usize, 2, 63, 64, 65, 127, 128, 129, 200, 1000] {
        for _ in 0..10 {
            let mut v: Vec<f32> = (0..n)
                .map(|_| {
                    if r.next().is_multiple_of(5) {
                        specials[(r.next() % 8) as usize]
                    } else {
                        (r.next() % 101) as f32 - 50.0
                    }
                })
                .collect();
            v.sort_by(f32::total_cmp);
            let up = bits_of(v.iter().copied());
            let down: Vec<u32> = up.iter().rev().copied().collect();
            for base in [&up, &down] {
                for i in [0, 1, 62, 63, 64, 65, n / 2, n.saturating_sub(2), n.saturating_sub(1)] {
                    if i + 1 >= n {
                        continue;
                    }
                    let mut b = base.clone();
                    b.swap(i, i + 1);
                    for c in [base, &b] {
                        assert_eq!(float_run::<true>(c), naive(c, true), "n={} i={}", n, i);
                        assert_eq!(float_run::<false>(c), naive(c, false), "n={} i={}", n, i);
                    }
                }
            }
            for from in [0, 1, n / 2] {
                assert_eq!(run_end::<true>(&up, from), n, "n={} from={}", n, from);
            }
        }
    }
}

/// The tail-first answer of `across_zero` sorted keys of both
/// signs with one key moved to the end (Front), the middle key copied to
/// the end (Middle), a pipe organ, a random tail of a tenth, a prefix of
/// half the array exactly and one key short of it: sorted bit for bit when
/// taken, untouched when not; taken exactly from half the array.
#[test]
fn across_zero_tail_first() {
    let mut r = Rng(59);
    for n in [65usize, 128, 129, 1000, 4097] {
        let mut v: Vec<f32> = (0..n).map(|_| (r.next() % 20_001) as f32 / 10.0 - 1000.0).collect();
        v[0] = -2000.0;
        v.sort_by(f32::total_cmp);
        let mut front = v.clone();
        front[n - 1] = -3000.0;
        let mut middle = v.clone();
        middle[n - 1] = v[n / 2];
        let organ: Vec<f32> =
            v.iter().step_by(2).chain(v.iter().skip(1).step_by(2).rev()).copied().collect();
        let mut tail = v.clone();
        for x in tail[n - n / 10..].iter_mut() {
            *x = (r.next() % 2001) as f32 - 1000.0;
        }
        let mut half = v.clone();
        half[n / 2..].reverse();
        half[n / 2] = -2500.0;
        let mut short = v.clone();
        short[n / 2 - 1] = -2500.0;
        for (name, a, taken) in [
            ("front", front, true),
            ("middle", middle, true),
            ("organ", organ, true),
            ("tail", tail, true),
            ("half", half, true),
            ("short", short, false),
        ] {
            let mut want = a.clone();
            want.sort_by(f32::total_cmp);
            let mut got = bits_of(a.iter().copied());
            let kept = got.clone();
            let done = across_zero(&mut got);
            assert_eq!(done, taken, "{} n={}", name, n);
            if done {
                assert_eq!(got, bits_of(want.into_iter()), "{} n={}", name, n);
            } else {
                assert_eq!(got, kept, "{} n={}", name, n);
            }
        }
    }
}

/// `ordered_flip` a nearly sorted array of both signs is taken
/// (sorted) only beyond `cf32::LIGHT_MAX` keys; random keys are not
/// (untouched).
#[test]
fn ordered_flip_gate() {
    let mut r = Rng(61);
    let m = cf32::LIGHT_MAX;
    for n in [m - 1, m, m + 1, 20_000] {
        let mut v: Vec<f32> = (0..n).map(|i| i as f32 - (n / 2) as f32 + 0.5).collect();
        for _ in 0..4 {
            let (i, j) = ((r.next() % n as u64) as usize, (r.next() % n as u64) as usize);
            v.swap(i, j);
        }
        let mut want = v.clone();
        want.sort_by(f32::total_cmp);
        let mut got = bits_of(v.iter().copied());
        let kept = got.clone();
        let done = ordered_flip(&mut got);
        assert_eq!(done, n > m, "n={}", n);
        if done {
            assert_eq!(got, bits_of(want.into_iter()), "n={}", n);
        } else {
            assert_eq!(got, kept, "n={}", n);
        }
        let mut random = bits_of((0..n).map(|_| (r.next() % 2001) as f32 - 1000.0));
        let kept = random.clone();
        assert!(!ordered_flip(&mut random) && random == kept, "random n={}", n);
    }
}

/// The order test on the f32 bits: ordered across zero (sorted but the
/// last key, a pipe organ) taken; random keys of both signs and ordered
/// keys of one sign not.
#[test]
fn ordered_across_zero_on_shapes() {
    let n = 5000;
    let mut v: Vec<f32> = (0..n).map(|i| i as f32 - 2500.5).collect();
    v[n - 1] = -3000.0;
    assert!(ordered_across_zero(&bits_of(v.iter().copied())));
    let organ = (0..n).map(|i| if i < n / 2 { i } else { n - i } as f32 - 1000.25);
    assert!(ordered_across_zero(&bits_of(organ)));
    let mut r = Rng(9);
    let random = (0..n).map(|_| (r.next() % 10_000) as f32 - 4999.5);
    assert!(!ordered_across_zero(&bits_of(random)));
    assert!(!ordered_across_zero(&bits_of((0..n).map(|i| i as f32 + 0.5))));
}

/// `flip_key`: its own inverse, and the floats' total order as i32 on
/// every special value.
#[test]
fn flip_key_gives_the_total_order() {
    let mut v = [
        f32::NAN,
        -f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        0.0,
        -0.0,
        1e-40,
        -1e-40,
        1.5,
        -1.5,
        f32::MAX,
        f32::MIN,
    ];
    v.sort_by(|a, b| a.total_cmp(b));
    let keys: Vec<i32> = v.iter().map(|x| flip_key(x.to_bits() as i32)).collect();
    assert!(keys.windows(2).all(|w| w[0] < w[1]));
    for x in v {
        let b = x.to_bits() as i32;
        assert_eq!(flip_key(flip_key(b)), b);
    }
}

/// `sort_flipped` gives the `total_cmp` order bit for bit on every size of
/// the whole sort, for ordered, special, random and few-valued keys, and
/// leaves the thread's float state as it found it.
#[test]
fn sort_flipped_total_order() {
    let mut r = Rng(23);
    let specials =
        [0.0f32, -0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN, 1e-40, -1e-40];
    for &n in SORT_SIZES {
        for shape in 0..4 {
            let a: Vec<u32> = bits_of((0..n).map(|i| match shape {
                0 => i as f32 - (n / 2) as f32,
                1 => specials[(r.next() % 8) as usize],
                2 => f32::from_bits(r.next() as u32),
                _ => (r.next() % 7) as f32 - 3.0,
            }));
            let mut want = a.clone();
            want.sort_by_key(|&k| float_key_32(k));
            let mut got = a.clone();
            sort_flipped(as_i32(&mut got));
            assert_eq!(got, want, "n={} shape={}", n, shape);
            assert!(!FLOAT_ORDER.with(|f| f.get()));
            assert_eq!(TOP.with(|t| t.get()), (0, 0));
        }
    }
}

/// The whole sort on the ordered
/// generators of both signs, every disturbance, against `total_cmp` (the
/// generators are built with the feature `voracious_multithread`).
#[cfg(feature = "voracious_multithread")]
#[test]
fn sort_ordered_across_zero_end_to_end() {
    use crate::generators::float_extra::extra_f32 as g;
    let gens: [fn(usize) -> Vec<f32>; 10] = [
        g::asc_signed,
        g::desc_signed,
        g::front_signed,
        g::middle_signed,
        g::almost_signed,
        g::almost_desc_signed,
        g::organ_signed,
        g::saw_signed,
        g::asc_tail_signed,
        g::asc_negative,
    ];
    for &n in SORT_SIZES {
        for (k, gen) in gens.iter().enumerate() {
            let a = bits_of(gen(n).into_iter());
            let mut want = a.clone();
            want.sort_by_key(|&k| float_key_32(k));
            let mut got = a.clone();
            sort_bits(&mut got);
            assert_eq!(got, want, "n={} generator {}", n, k);
        }
    }
}

/// `float_prefix` against a pair-by-pair scan of the float order, on
/// arrays whose first key is negative: sorted keys of both signs (signed
/// zeros, NaNs, infinities, subnormals, ties) broken at every position class,
/// negatives only, every length around the run scans' blocks.
#[test]
fn float_prefix_matches_pairs() {
    let mut r = Rng(89);
    let naive = |b: &[u32]| {
        (1..b.len()).find(|&j| total_order_key(b[j - 1]) > total_order_key(b[j])).unwrap_or(b.len())
    };
    let specials =
        [0.0f32, -0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN, 1e-40, -1e-40];
    for n in [1usize, 2, 31, 32, 33, 63, 64, 65, 129, 1000] {
        for neg_only in [false, true] {
            let mut v: Vec<f32> = (0..n)
                .map(|_| {
                    let x = if r.next().is_multiple_of(5) {
                        specials[(r.next() % 8) as usize]
                    } else {
                        (r.next() % 101) as f32 - 50.0
                    };
                    if neg_only {
                        -x.abs()
                    } else {
                        x
                    }
                })
                .collect();
            v[0] = -100.0;
            v.sort_by(f32::total_cmp);
            let up = bits_of(v.iter().copied());
            for i in [0, 1, 30, 31, 32, 33, n / 2, n.saturating_sub(2)] {
                let mut b = up.clone();
                if i + 1 < n {
                    b.swap(i, i + 1);
                }
                if b[0] >> 31 == 0 {
                    continue;
                }
                assert_eq!(float_prefix(&b), naive(&b), "n={} i={} neg_only={}", n, i, neg_only);
            }
        }
    }
}

/// Tail-first inside tail-first (f32): a prefix of half the array ascending
/// in the floats' order, then a tail whose own first half is ascending too
/// (starting negative), then a random end; and a tail of negatives
/// descending. The whole sort against `total_cmp`, the thread's float state
/// left as found (`check_total`).
#[test]
fn sort_tail_first_nested() {
    let mut r = Rng(101);
    for n in [130usize, 1000, 10_000] {
        let ramp = |m: usize, lo: f32| (0..m).map(move |i| lo + i as f32 * 0.25);
        let mut a: Vec<f32> = ramp(n / 2, -100.0).collect();
        let rest = n - n / 2;
        a.extend(ramp(rest / 2, -50.0));
        a.extend((0..rest - rest / 2).map(|_| (r.next() % 2001) as f32 - 1000.0));
        check_total(a, &format!("nested n={}", n));
        let mut b: Vec<f32> = ramp(n / 2, -100.0).collect();
        b.extend((0..n - n / 2).map(|i| -1000.0 - i as f32));
        check_total(b, &format!("negative descending tail n={}", n));
    }
}

/// `ordered_flip`: a negative key at each end, the last one out of its place, is an order across
/// zero as well.
#[test]
fn ordered_flip_negative_ends() {
    let n = 20_000;
    let mut v: Vec<f32> = (0..n).map(|i| i as f32 * 1.37 - 9000.5).collect();
    v[n - 1] = -3.25;
    let mut got = bits_of(v.iter().copied());
    v.sort_unstable_by(f32::total_cmp);
    assert!(ordered_flip(&mut got) && got == bits_of(v.into_iter()));
}
