//! Unit tests of `v2/ravenous/f32` (a child module: sees its private items).
//! Each float step and gate is called directly, on ordinary and adversarial
//! inputs, at every size limit of the code: a step that answers true leaves
//! the keys sorted (float order, or i32 order for the LSD gate, whose
//! negatives the chain reverses after), one that answers false leaves them
//! untouched; the values never change.

use super::*;
use crate::v2::testing::*;

/// Sizes around every limit of the f32 steps: the 64-key samples, the LSD
/// gate (257, the stack buffer 1024, 2^18), the signed zeros (4096), the
/// integer path (2^14, grids up to 2^17 on ARM), the split (2^16).
const STEP_SIZES: &[usize] = &[
    63, 64, 65, 256, 257, 1000, 1023, 1024, 1025, 4095, 4096, 4097, 16_383, 16_384, 16_385,
    65_535, 65_536, 65_537, 131_071, 131_072, 131_073, 262_144, 262_145,
];

fn bits_of(v: impl Iterator<Item = f32>) -> Vec<u32> { v.map(f32::to_bits).collect() }

/// A float in [-1, 1) from the generator.
fn unit(r: &mut Rng) -> f32 { (r.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0 }

/// The test inputs of `n` keys (raw bits), ordinary then adversarial.
fn cases(n: usize, seed: u64) -> Vec<(&'static str, Vec<u32>)> {
    let mut r = Rng(seed);
    let step = (n / 64).max(1);
    let mut c: Vec<(&'static str, Vec<u32>)> = Vec::new();
    c.push(("equal", vec![2.5f32.to_bits(); n]));
    c.push(("bits", (0..n).map(|_| r.next() as u32).collect()));
    c.push(("signed", bits_of((0..n).map(|_| unit(&mut r) * 10.0))));
    c.push(("positive", bits_of((0..n).map(|_| unit(&mut r).abs() * 1e3))));
    c.push(("sorted", {
        let mut v: Vec<f32> = (0..n).map(|_| unit(&mut r) * 10.0).collect();
        v.sort_by(f32::total_cmp);
        bits_of(v.into_iter())
    }));
    c.push(("integers", bits_of((0..n).map(|_| (r.next() % 50) as f32 - 25.0))));
    c.push(("wide integers", bits_of((0..n).map(|_| (r.next() % (1 << 24)) as f32))));
    c.push(("grid", bits_of((0..n).map(|_| (r.next() % 400) as f32 * 0.25 - 50.0))));
    c.push(("zeros", {
        (0..n)
            .map(|_| match r.next() % 4 {
                0 => 0u32,
                1 => 0x8000_0000,
                _ => (unit(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    c.push(("narrow sides", {
        // Both signs, 10-bit mantissas over a few exponents (f16 upcasts).
        (0..n).map(|_| (unit(&mut r) * 8.0).to_bits() & 0xFFFF_E000).collect()
    }));
    c.push(("nan", {
        (0..n)
            .map(|_| match r.next() % 20 {
                0 => f32::NAN.to_bits(),
                1 => (-f32::NAN).to_bits(),
                _ => (unit(&mut r) * 10.0).to_bits(),
            })
            .collect()
    }));
    // Adversarial: what the samples see is not what the whole array holds.
    c.push(("zeros at the sample only", {
        (0..n)
            .map(|i| if i % step == 0 { 0x8000_0000 * (i as u32 & 1) } else { (unit(&mut r) * 10.0).to_bits() })
            .collect()
    }));
    let ints = |r: &mut Rng| -> Vec<f32> { (0..n).map(|_| (r.next() % 50) as f32 - 25.0).collect() };
    c.push(("integers, last key 0.5", {
        let mut v = ints(&mut r);
        v[n - 1] = 0.5;
        bits_of(v.into_iter())
    }));
    c.push(("integers, a -0.0 inside", {
        let mut v = ints(&mut r);
        v[n / 2 + 1] = -0.0;
        bits_of(v.into_iter())
    }));
    c.push(("integers, one beyond 2^30", {
        let mut v = ints(&mut r);
        v[n - 2] = 3e9;
        bits_of(v.into_iter())
    }));
    c.push(("integers, a NaN at the end", {
        let mut v = ints(&mut r);
        v[n - 1] = f32::NAN;
        bits_of(v.into_iter())
    }));
    c.push(("narrow at the sample only", {
        (0..n)
            .map(|i| {
                let x = (unit(&mut r) * 8.0).to_bits();
                if i % step == 0 { x & 0xFFFF_E000 } else { x }
            })
            .collect()
    }));
    c.push(("both signs, all 254 exponents", {
        (0..n).map(|i| ((i as u32 % 254 + 1) << 23) | (r.next() as u32 & 0x807F_FFFF)).collect()
    }));
    c
}

/// Calls `step` on every case at every size and checks its contract; the
/// step must sort some of them (a test where it always declines checks
/// nothing).
fn check_step(name: &str, float_order: bool, step: impl Fn(&mut [u32]) -> bool) {
    let mut fired = 0;
    for &n in STEP_SIZES {
        for (shape, a) in cases(n, n as u64) {
            let mut got = a.clone();
            let done = step(&mut got);
            fired += done as usize;
            let what = format!("{} {} n={}", name, shape, n);
            if done {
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
    assert!(fired > 0, "{}: never sorted a case", name);
}

#[test]
fn float_steps_contract() {
    check_step("float_steps", true, |b| hook::float_steps(as_i32(b)));
}

#[test]
fn integers_contract() { check_step("integers", true, integers::sort); }

#[test]
fn split_contract() { check_step("split", true, split::sort); }

#[test]
fn lsd_gate_contract() {
    check_step("lsd_gate small", false, lsd_gate::small);
    check_step("lsd_gate chunk", false, lsd_gate::chunk);
}

#[test]
fn all_equal_contract() {
    for &n in STEP_SIZES {
        for (shape, a) in cases(n, n as u64) {
            let truth = a.iter().all(|&k| k == a[0]);
            assert_eq!(all_equal(&a), truth, "all_equal {} n={}", shape, n);
            // One key different at the start, the middle, the end.
            for at in [0, n / 2, n - 1] {
                let mut b = vec![a[0]; n];
                b[at] ^= 1;
                assert!(!all_equal(&b), "all_equal one differs at {} n={}", at, n);
            }
        }
    }
}

/// The whole f32 sort on the same cases: the total order, same values.
#[test]
fn sort_bits_cases() {
    for &n in STEP_SIZES {
        for (shape, a) in cases(n, n as u64) {
            let mut got = a.clone();
            sort_bits(&mut got);
            let what = format!("sort_bits {} n={}", shape, n);
            assert!(sorted_by(&got, float_key_32), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
        }
    }
}
