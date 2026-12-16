//! Unit tests of `v2/engines/dlsd/mod.rs` (a child module: sees its private items).

use std::mem::MaybeUninit;

use crate::v2::testing::*;

/// Every module: `dlsd` sorts raw bits in the codec's order;
/// `dlsd_encoded` gives the same result from encoded keys (scratch
/// reused); `dlsd_unless` leaves the array untouched when its sample is
/// rejected and sorts it otherwise.
macro_rules! check {
    ($m:ident, $w:ident, $u:ty, $key:expr) => {{
        use super::super::lsd::$w as w;
        use super::$m as d;
        let key: fn($u) -> $u = $key;
        let mut scratch: Vec<MaybeUninit<$u>> = Vec::new();
        for_each_case::<$u>(|shape, a| {
            let what = format!("{} {} n={}", stringify!($m), shape, a.len());
            let mut got = a.clone();
            d::dlsd(&mut got);
            assert!(sorted_by(&got, key), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
            let mut keys: Vec<$u> = a.iter().map(|&b| w::encode_key(b)).collect();
            d::dlsd_encoded(&mut keys, &mut scratch);
            assert!(keys == got, "{}: dlsd_encoded differs", what);
            let mut kept = a.clone();
            if !d::dlsd_unless(&mut kept, &mut scratch, |_| true) {
                assert!(kept == a, "{}: rejected but changed", what);
            }
            let mut sorted = a.clone();
            assert!(d::dlsd_unless(&mut sorted, &mut scratch, |_| false));
            assert!(sorted == got, "{}: dlsd_unless differs", what);
        });
    }};
}

#[test]
fn floats() {
    check!(d32, w32, u32, float_key_32);
    check!(d64, w64, u64, float_key_64);
}

#[test]
fn unsigned() {
    check!(du32, wu32, u32, |b| b);
    check!(du64, wu64, u64, |b| b);
    check!(du128, wu128, u128, |b| b);
}

#[test]
fn signed() {
    check!(di32, wi32, u32, |b| b ^ 1 << 31);
    check!(di64, wi64, u64, |b| b ^ 1 << 63);
    check!(di128, wi128, u128, |b| b ^ 1 << 127);
}

/// x86-64 generic builds on a CPU with BMI2: the twins of the 32-bit stack
/// DLSD, called directly (the plain modules take them on such a CPU), sort
/// every case and every size limit: `s32u_bmi2` in the unsigned order,
/// `s32i_bmi2` in the signed order of the raw bits, `packed_big` likewise
/// when it takes the keys.
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[test]
fn bmi2_twins() {
    if !std::arch::is_x86_feature_detected!("bmi2") {
        return;
    }
    for_each_case::<u32>(|shape, v| {
        // The chains call these engines on non-empty arrays only (the
        // short sorts take the small ones first).
        if v.is_empty() {
            return;
        }
        let mut want = v.clone();
        want.sort_unstable();
        let mut got = v.clone();
        // SAFETY: the CPU has BMI2 (checked above).
        unsafe { super::s32u_bmi2::dlsd(&mut got) };
        assert!(got == want, "s32u_bmi2 {} n={}", shape, v.len());
        let mut got = v.clone();
        // SAFETY: as above.
        unsafe { super::s32i_bmi2::dlsd(&mut got) };
        assert!(sorted_by(&got, |b: u32| b ^ 1 << 31), "s32i_bmi2 {} n={}", shape, v.len());
        assert!(same_values(&got, &v), "s32i_bmi2 {} n={}: values", shape, v.len());
        let mut got = v.clone();
        // SAFETY: as above.
        if unsafe { super::s32u_bmi2::packed_big(&mut got) } {
            assert!(got == want, "s32u_bmi2::packed_big {} n={}", shape, v.len());
        } else {
            assert!(got == v, "s32u_bmi2::packed_big {} n={}: refused but changed", shape, v.len());
        }
    });
}

/// x86-64 generic builds on a CPU with BMI2: the twins of the 64-bit DLSD,
/// called directly (the plain modules take them on such a CPU, and the
/// plain bodies then run on CPUs without BMI2 only), through every entry.
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[test]
fn bmi2_twins_64() {
    if !std::arch::is_x86_feature_detected!("bmi2") {
        return;
    }
    // SAFETY: the CPU has BMI2 (checked above).
    unsafe {
        check!(du64_bmi2, wu64, u64, |b| b);
        check!(di64_bmi2, wi64, u64, |b| b ^ 1 << 63);
    }
}

/// The separate small sort's engine (`mu64`, `mi64`; their BMI2 twins on
/// x86-64 generic builds with a BMI2 CPU): `dlsd` sorts every case in the
/// codec's order; `dlsd_unless_dups` either sorts or leaves the keys as they
/// were (its decline: repeated keys in the sample).
macro_rules! check_small {
    ($m:ident, $key:expr) => {{
        use super::$m as d;
        let key: fn(u64) -> u64 = $key;
        for_each_case::<u64>(|shape, a| {
            let what = format!("{} {} n={}", stringify!($m), shape, a.len());
            let mut got = a.clone();
            d::dlsd(&mut got);
            assert!(sorted_by(&got, key), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
            for dups in [0, 2, 4] {
                let mut kept = a.clone();
                if d::dlsd_unless_dups(&mut kept, dups) {
                    assert!(kept == got, "{}: dlsd_unless_dups({}) differs", what, dups);
                } else {
                    assert!(kept == a, "{}: declined ({}) but changed", what, dups);
                }
            }
        });
    }};
}

#[test]
fn small64() {
    check_small!(mu64, |b| b);
    check_small!(mi64, |b| b ^ 1 << 63);
}

#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[test]
fn bmi2_twins_small64() {
    if !std::arch::is_x86_feature_detected!("bmi2") {
        return;
    }
    // SAFETY: the CPU has BMI2 (checked above).
    unsafe {
        check_small!(mu64_bmi2, |b| b);
        check_small!(mi64_bmi2, |b| b ^ 1 << 63);
    }
}

/// The twins' gate: never on a CPU without BMI2, and read once (the same
/// answer at every call).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[test]
fn bmi2_gate() {
    let first = super::bmi2();
    assert!(!first || std::arch::is_x86_feature_detected!("bmi2"));
    assert_eq!(
        first,
        // `x86_detected!`: false under `--cfg voracious_scalar`, as the gate.
        crate::v2::engines::vendor::intel() && x86_detected!("bmi2")
    );
    assert_eq!(first, super::bmi2());
}

/// Keys whose prefix covers (nearly) the whole key, so that the layout sorts
/// the whole key in wider digits from `WHOLE_KEY_MIN` keys: tight clusters
/// (a prefix as long as the key) and composite keys (64 high halves, random
/// low halves: a prefix two bits short of the key); around the bound and on
/// larger arrays, unsigned, signed and float modules of 32 and 64 bits.
#[test]
fn whole_key_layout() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03u64);
    let mut next = move || rng.next();
    let highs: Vec<u64> = (0..64).map(|_| next() >> 32 << 32).collect();
    let m = super::WHOLE_KEY_MIN;
    for &n in [m - 1, m, m + 1, 20_000, 100_000].iter() {
        let centres: Vec<u64> = (0..n / 200).map(|_| next() >> 1).collect();
        let shapes: Vec<(&str, Vec<u64>)> = vec![
            ("clusters", (0..n).map(|i| centres[i % centres.len()] + next() % 1024).collect()),
            ("composite", (0..n).map(|_| highs[(next() % 64) as usize] | next() >> 32).collect()),
        ];
        // Spans of 2^20 to 2^27 (x86: not handed to the LSD, so the widened
        // passes run there too; the prefix often as long as the whole key's
        // digits, inexact): clusters and composite keys within the span.
        for span in [20u32, 22, 24, 27] {
            let lo = next() as u32 >> 4;
            let c: Vec<u32> = (0..n / 200).map(|_| next() as u32 & ((1 << span) - 1)).collect();
            let hi: Vec<u32> =
                (0..64).map(|_| next() as u32 & ((1 << span) - 1) >> 8 << 8).collect();
            let spans: [(&str, Vec<u32>); 2] = [
                ("clusters", (0..n).map(|i| lo + (c[i % c.len()] | next() as u32 & 255)).collect()),
                (
                    "composite",
                    (0..n)
                        .map(|_| lo + (hi[(next() % 64) as usize] | next() as u32 & 255))
                        .collect(),
                ),
            ];
            for (shape, k) in spans {
                let what = |m: &str| format!("{} {} span 2^{} n={}", m, shape, span, n);
                let mut a = k.clone();
                super::du32::dlsd(&mut a);
                assert!(sorted_by(&a, |b| b) && same_values(&a, &k), "{}", what("du32"));
                let mut a = k.clone();
                super::di32::dlsd(&mut a);
                assert!(sorted_by(&a, |b| b ^ 1 << 31) && same_values(&a, &k), "{}", what("di32"));
            }
        }
        for (shape, keys) in shapes {
            let k32: Vec<u32> = keys.iter().map(|&k| (k >> 32) as u32).collect();
            let k32: Vec<u32> = if shape == "clusters" {
                keys.iter().map(|&k| (k >> 33 << 10 | k & 1023) as u32).collect()
            } else {
                k32.iter().zip(&keys).map(|(&h, &k)| h & 0xFFFF_0000 | k as u32 & 0xFFFF).collect()
            };
            let what = |m: &str| format!("{} {} n={}", m, shape, n);
            let mut a = k32.clone();
            super::du32::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b) && same_values(&a, &k32), "{}", what("du32"));
            let mut a = k32.clone();
            super::di32::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b ^ 1 << 31) && same_values(&a, &k32), "{}", what("di32"));
            let mut a = k32.clone();
            super::d32::dlsd(&mut a);
            assert!(sorted_by(&a, float_key_32) && same_values(&a, &k32), "{}", what("d32"));
            let mut a = keys.clone();
            super::du64::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b) && same_values(&a, &keys), "{}", what("du64"));
            let mut a = keys.clone();
            super::d64::dlsd(&mut a);
            assert!(sorted_by(&a, float_key_64) && same_values(&a, &keys), "{}", what("d64"));
        }
    }
}

/// `Layout::new` alone: the prefix's digits below `WHOLE_KEY_MIN`, the
/// whole key from it (fewer passes, or as many without the finish), never
/// for 128-bit keys; on a grid of every key width, prefix and size, the
/// digits cover the top bit, the lowest digit stays inside the key, and a
/// widened layout is exact with digits of at most `WHOLE_KEY_DIGIT` bits.
#[test]
fn layout_rule() {
    use super::{du128, du32, du64, WHOLE_KEY_DIGIT, WHOLE_KEY_MIN};
    // 32 bits, 8191 keys: 4 digits of 9 bits (cap log2(n) - 4).
    let l = du32::Layout::new(32, 32, WHOLE_KEY_MIN - 1);
    assert!((l.digits, l.width, l.base) == (4, 9, 0));
    // 8192 keys: 3 digits of 11 bits instead of 4 of 10.
    let l = du32::Layout::new(32, 32, WHOLE_KEY_MIN);
    assert!((l.digits, l.width, l.base, l.exact) == (3, 11, 0, true));
    // As many passes, the prefix inexact: widened to drop the finish.
    let l = du32::Layout::new(20, 22, 10_000);
    assert!((l.digits, l.width, l.base, l.exact) == (2, 11, 0, true));
    // The whole key would take more passes: the prefix stays.
    let l = du32::Layout::new(12, 32, 100_000);
    assert!((l.digits, l.width, l.base, l.exact) == (1, 12, 20, false));
    // 128-bit keys: never widened.
    let l = du128::Layout::new(40, 100, 100_000);
    assert!(!l.exact && l.base > 0);
    let sizes =
        [65usize, 1000, WHOLE_KEY_MIN - 1, WHOLE_KEY_MIN, WHOLE_KEY_MIN + 1, 1 << 20, 1 << 30];
    for &n in sizes.iter() {
        for top in 1..=64u32 {
            for prefix in 1..=top {
                let l = du64::Layout::new(prefix, top, n);
                let what = format!("prefix {} top {} n {}", prefix, top, n);
                assert!(
                    (1..=super::MAX_DIGIT_BITS).contains(&l.width),
                    "{}: width {}",
                    what,
                    l.width
                );
                assert!(l.digits >= 1 && l.buckets == 1 << l.width, "{}", what);
                assert!(l.base + l.digits as u32 * l.width >= top, "{}: top uncovered", what);
                assert!(l.base + (l.digits as u32 - 1) * l.width < top, "{}: digit out", what);
                assert!(l.exact == (l.base == 0), "{}", what);
                if n >= WHOLE_KEY_MIN && l.digits == top.div_ceil(WHOLE_KEY_DIGIT) as usize {
                    assert!(l.exact, "{}: the whole key's digits leave bits out", what);
                }
                if top <= 32 {
                    let s = du32::Layout::new(prefix, top, n);
                    assert!((s.digits, s.width, s.base) == (l.digits, l.width, l.base), "{}", what);
                }
            }
        }
    }
}

/// The forced-top-digit flag describes the last prefix only: set by an
/// earlier sort and left by a path that does not consume it (the gapped
/// sort: 64-bit keys with a constant run inside their varying bits), it is
/// cleared by the next prefix.
#[test]
fn forced_top_flag_cleared_by_each_prefix() {
    let mut r = Rng(67);
    for n in [super::GAPPED_MIN, 10_000] {
        let keys: Vec<u64> = (0..n).map(|_| (r.next() % 16) << 40 | (r.next() & 0xFFFF)).collect();
        super::FORCED_TOP.with(|f| f.set(true));
        let mut a = keys.clone();
        super::du64::dlsd(&mut a);
        assert!(sorted_by(&a, |b| b) && same_values(&a, &keys), "n={}", n);
        assert!(!super::FORCED_TOP.with(|f| f.get()), "n={}: flag left set", n);
    }
}
