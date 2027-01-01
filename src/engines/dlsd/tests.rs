//! Unit tests of `v2/engines/dlsd/mod.rs` (a child module: sees its private items).

use std::mem::MaybeUninit;

use crate::testing::*;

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
        crate::engines::vendor::intel() && x86_detected!("bmi2")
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
    // Two passes: both of the width that the number of keys asks for.
    for &n in &[3000usize, 7000, 10_000, 100_000] {
        let filled = super::filled_digit(usize::BITS - n.leading_zeros());
        let l = du64::Layout::new(2 * filled - 1, 64, n);
        assert!((l.digits, l.width, l.base) == (2, filled, 64 - 2 * filled), "n {}", n);
    }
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

/// `has_gap`: a run of `GAP_BITS` constant bits or more strictly inside the
/// varying bits, not below the lowest or above the highest.
#[test]
fn has_gap_needs_a_run_inside() {
    use super::du64::has_gap;
    let g = super::GAP_BITS;
    assert!(!has_gap(0));
    assert!(!has_gap(u64::MAX));
    assert!(!has_gap(0xFF00), "runs below and above only");
    let with = |run: u32| (1u64 << (run + 8)) | 0xFF;
    assert!(has_gap(with(g)), "a run of GAP_BITS");
    assert!(!has_gap(with(g - 1)), "one bit short");
    assert!(has_gap(with(20)));
}

/// `place_digits`: from the top varying bit down, each digit's top on the
/// highest varying bit left (the runs skipped), until `want` varying bits
/// are covered; shifts least significant first; `None` beyond 4 digits.
#[test]
fn place_digits_skips_the_runs() {
    use super::du64::place_digits;
    // Snowflake-like: bits 22-62 (41) and 0-16, a run at 17-21.
    let var: u64 = (((1u64 << 41) - 1) << 22) | ((1 << 17) - 1);
    let (shifts, d, covered) = place_digits(var, 8, 16).unwrap();
    assert_eq!((d, &shifts[..d]), (2, &[47u32, 55][..]));
    assert_eq!((covered & var).count_ones(), 16);
    // Across the run: the next digit's top on bit 16.
    let low_var: u64 = (0xFF << 22) | 0xFF;
    let (shifts, d, covered) = place_digits(low_var, 8, 16).unwrap();
    assert_eq!((d, &shifts[..d]), (2, &[0u32, 22][..]));
    assert_eq!(covered & low_var, low_var);
    // More than 4 digits needed: None.
    assert!(place_digits(u64::MAX, 8, 64).is_none());
    assert!(place_digits(0, 8, 8).is_none());
}

/// `gapped_digits`: log2(n) + 3 varying bits covered (fewer when fewer
/// vary); widened only when that saves a pass, within log2(n) - 3 bits, not
/// adding a finish, below an exact plain prefix's passes.
#[test]
fn gapped_digits_rules() {
    use super::du64::{gapped_digits, Layout};
    let n = 10_000; // log2(n) + 3 = 17, cap log2(n) - 3 = 11
    let var: u64 = (((1u64 << 41) - 1) << 22) | ((1 << 17) - 1);
    // A plain prefix of one byte digit: the gapped digits 8 bits wide.
    let layout = Layout::new(8, 63, n);
    assert_eq!(layout.width, 8);
    let (_, d, covered, width) = gapped_digits(var, &layout, n).unwrap();
    assert!((covered & var).count_ones() >= 17, "log2(n) + 3 bits covered");
    assert!(width <= 11, "within log2(n) - 3 bits a digit");
    // 2 digits of 8 cover 16 < 17: 3 at width 8, widened to 2 digits of 9.
    assert_eq!((d, width), (2, 9));
    // Few varying bits (two runs of 6 around a run of 4): all of them.
    let few: u64 = (0x3F << 10) | 0x3F;
    let (_, _, covered, _) = gapped_digits(few, &layout, n).unwrap();
    assert_eq!(covered & few, few);
    // An exact plain prefix of 2 digits: no widening to as many passes.
    let exact = Layout::new(16, 16, n);
    assert!(exact.exact);
    if let Some((_, d, _, _)) = gapped_digits(var, &exact, n) {
        assert!(d < exact.digits || d == 3, "widened to as many passes as the exact prefix");
    }
}

/// `highest_run`: the highest run of `GAP_BITS` constant bits under the top
/// varying bit, whole, not touching bit 0.
#[test]
fn highest_run_is_the_top_run() {
    use super::du64::highest_run;
    let g = super::GAP_BITS;
    let var: u64 = (0xFF << 40) | (0xFF << 20) | 0xFF;
    assert_eq!(highest_run(var), (28, 40));
    assert_eq!(highest_run(u64::MAX), (0, 0));
    assert_eq!(highest_run(0xFF << 8), (0, 0), "a run touching bit 0 only");
    let short = (1u64 << (8 + g - 1)) | 0xFF;
    assert_eq!(highest_run(short), (0, 0), "a run one bit short");
}

/// `above_run`: `m` is `min` above the highest run, the varying bits
/// unchanged below it and spanning the range above; no run: `(var, 0)`.
#[test]
fn above_run_keeps_the_bits_below() {
    use super::du64::above_run;
    // i64 keys around zero, encoded across 2^63: every raw bit varies above
    // the run 14-21; above it, the range's bits only.
    let var: u64 = !((1u64 << 22) - (1 << 14));
    let min: u64 = (1 << 63) - (1 << 40) + 5;
    let (v, m) = above_run(var, min, 41);
    assert_eq!(m, min & !((1u64 << 22) - 1));
    assert_eq!(v & ((1 << 22) - 1), var & ((1 << 22) - 1), "below the run unchanged");
    assert!(v >> 42 == 0, "above the run: the range only");
    assert_eq!(above_run(u64::MAX, 7, 64), (u64::MAX, 0));
}

/// `squeeze_pays` and `gapped_loses`: the squeeze only when it saves a pass
/// without adding a finish; the gapped digits refused against an exact plain
/// prefix in as many passes or with a finish.
#[test]
fn squeeze_and_refusal_rules() {
    use super::du64::{gapped_loses, highest_run, squeeze_pays, Layout};
    let n = 5000;
    let inexact = Layout::new(14, 40, n);
    let exact = Layout::new(16, 16, n);
    assert!(exact.exact && !inexact.exact);
    assert!(gapped_loses(&exact, exact.digits, false));
    assert!(gapped_loses(&exact, exact.digits - 1, true));
    assert!(!gapped_loses(&exact, exact.digits - 1, false));
    assert!(!gapped_loses(&inexact, 4, true));
    // Fields-like: 6 bits, a run of 20, 10 bits: squeezed, 16 bits in two
    // bytes; without, 2 digits of 8 cannot hold both fields exactly.
    let var: u64 = (0x3F << 30) | 0x3FF;
    let (lo, hi) = highest_run(var);
    assert_eq!((lo, hi), (10, 30));
    let layout = Layout::new(36, 36, n);
    let pays = squeeze_pays(var, lo, hi, &layout, n);
    let squeezed: u64 = (0x3F << 10) | 0x3FF;
    let (_, d_s, c_s, _) = super::du64::gapped_digits(squeezed, &layout, n).unwrap();
    let (_, d_u, c_u, _) = super::du64::gapped_digits(var, &layout, n).unwrap();
    let (e_s, e_u) = (squeezed & !c_s == 0, var & !c_u == 0);
    assert_eq!(pays, d_s < d_u && (e_s || !e_u) && !(layout.exact && d_s >= layout.digits));
    // Two bytes apart by a run of 4: two digits either way, refused.
    let tight: u64 = (0xFF << 12) | 0xFF;
    let (lo, hi) = highest_run(tight);
    assert_eq!((lo, hi), (8, 12));
    assert!(!squeeze_pays(tight, lo, hi, &Layout::new(8, 20, n), n));
    // A nibble and a nibble apart by 16: one digit squeezed, two without.
    let apart: u64 = (0xF << 20) | 0xF;
    let (lo, hi) = highest_run(apart);
    assert!(squeeze_pays(apart, lo, hi, &Layout::new(8, 24, n), n));
}

/// The gapped digits end to end (u64 and i64, from `GAPPED_MIN` keys and
/// beyond the old 131 072 bound): Snowflake ids, two fields, a range across
/// a power of two with a run, the run filled by one key (the adversary).
#[test]
fn gapped_sorts_end_to_end() {
    let mut r = Rng(71);
    for n in [super::GAPPED_MIN, 20_000, 140_000] {
        let snow: Vec<u64> = (0..n as u64)
            .map(|i| {
                ((1_700_000_000_000 + i / 4) << 22) | ((r.next() & 31) << 12) | (r.next() & 4095)
            })
            .collect();
        let fields: Vec<u64> =
            (0..n).map(|_| ((r.next() & 63) << 40) | (r.next() & 0x3FF)).collect();
        let straddle: Vec<u64> = (0..n)
            .map(|_| (1u64 << 40) - (1 << 28) + (((r.next() & 127) << 22) | (r.next() & 0x3FFF)))
            .collect();
        let mut filled = snow.clone();
        filled[n / 3] |= 7 << 17;
        for (what, keys) in
            [("snow", &snow), ("fields", &fields), ("straddle", &straddle), ("filled", &filled)]
        {
            let mut a = keys.clone();
            super::du64::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b) && same_values(&a, keys), "u64 {} n={}", what, n);
            // i64 around zero (encoded across 2^63).
            let s: Vec<u64> = keys.iter().map(|&k| k.wrapping_sub(1 << 40)).collect();
            let mut b = s.clone();
            super::di64::dlsd(&mut b);
            assert!(sorted_by(&b, |x| x as i64) && same_values(&b, &s), "i64 {} n={}", what, n);
        }
    }
}

/// The small engine's few values (`few_learned`): at most 4 values in the
/// sorted sample each seen twice, counted; one seen once only with `learn`
/// (the count learns a value the sample missed: a fourth value absent from
/// it is still counted); a fifth value in the keys refuses, untouched.
#[test]
fn few_learned_rules() {
    use super::mu64::{few_count_learning, few_learned};
    let mut r = Rng(43);
    let vals = [3u64, 1 << 40, 7, u64::MAX];
    let keys: Vec<u64> = (0..2000).map(|_| vals[(r.next() % 4) as usize]).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    // Every value twice in the sample.
    let sample = [3u64, 3, 7, 7, 1 << 40, 1 << 40, u64::MAX, u64::MAX];
    let mut got = keys.clone();
    assert!(few_learned(&mut got, &sample, false));
    assert!(got == want);
    // One value seen once: only with `learn`.
    let once = [3u64, 3, 7, 7, 1 << 40, u64::MAX, u64::MAX, u64::MAX];
    let mut got = keys.clone();
    assert!(!few_learned(&mut got, &once, false) && got == keys);
    assert!(few_learned(&mut got, &once, true) && got == want);
    // Two seen once: refused either way.
    let twice_once = [3u64, 7, 7, 7, 1 << 40, u64::MAX, u64::MAX, u64::MAX];
    let mut got = keys.clone();
    assert!(!few_learned(&mut got, &twice_once, true) && got == keys);
    // The count learns a value the sample missed (3 known, the fourth not).
    let mut got = keys.clone();
    assert!(few_count_learning(&mut got, [3, 7, 1 << 40, 0], 3) && got == want);
    // A fifth value as the last key: refused, untouched.
    let mut late = keys.clone();
    *late.last_mut().unwrap() = 12345;
    let mut got = late.clone();
    assert!(!few_count_learning(&mut got, [3, 7, 1 << 40, u64::MAX], 4) && got == late);
    let mut got = late.clone();
    assert!(!few_count_learning(&mut got, [3, 7, 0, 0], 2) && got == late);
}

/// The small engine's declines (`dlsd_unless_dups`, the separate sort's
/// flags): a prefix of 6 digits or more declined with nothing done; other keys sorted, one value
/// on most of them or not.
#[test]
fn small_engine_declines() {
    use super::mu64::{dlsd_unless_dups, DECLINE_PREFIX};
    let mut r = Rng(47);
    let flags = 6 * DECLINE_PREFIX;
    for n in [500usize, 1024, 3000] {
        // Random 64-bit keys: two byte digits, sorted.
        let unif: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let mut got = unif.clone();
        assert!(dlsd_unless_dups(&mut got, flags));
        let mut want = unif.clone();
        want.sort_unstable();
        assert!(got == want, "n={}", n);
        // One value on 60 % of the keys: set aside, the others sorted.
        let dom: Vec<u64> = (0..n).map(|i| if i % 5 < 3 { 99 } else { r.next() }).collect();
        let (mut got, mut want) = (dom.clone(), dom);
        want.sort_unstable();
        assert!(dlsd_unless_dups(&mut got, flags) && got == want, "n={}", n);
    }
    // Clusters of 200 keys within 1024, centres far apart: a long prefix;
    // declined untouched, or sorted, never anything else.
    let centres: Vec<u64> = (0..5).map(|_| r.next() >> 1).collect();
    let clusters: Vec<u64> = (0..1000).map(|i| centres[i % 5] + r.next() % 1024).collect();
    let mut got = clusters.clone();
    if dlsd_unless_dups(&mut got, 6 * DECLINE_PREFIX) {
        let mut want = clusters.clone();
        want.sort_unstable();
        assert!(got == want);
    } else {
        assert!(got == clusters);
    }
}

/// `keys_as_they_are`: only with no run squeezed out and nothing subtracted;
/// the gapped sort end to end on keys read as they are (two fields, a key
/// with both fields 0) and on keys transformed (the same fields above a
/// constant high bit: `min`'s part above the run subtracted).
#[test]
fn gapped_keys_as_they_are() {
    use super::du64::keys_as_they_are;
    assert!(keys_as_they_are(0, 0));
    assert!(!keys_as_they_are(12, 0));
    assert!(!keys_as_they_are(0, 1 << 50));
    let mut r = Rng(73);
    for n in [super::GAPPED_MIN, 30_000] {
        let mut plain: Vec<u64> =
            (0..n).map(|_| ((r.next() & 63) << 40) | (r.next() & 0x3FF)).collect();
        plain[n / 2] = 0;
        let shifted: Vec<u64> = plain.iter().map(|&k| k | (1 << 50) | (1 << 41)).collect();
        for (what, keys) in [("plain", &plain), ("shifted", &shifted)] {
            let mut a = keys.clone();
            super::du64::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b) && same_values(&a, keys), "{} n={}", what, n);
        }
    }
}

/// `const_width`: 64-bit keys, two digits of 9 to 12 bits, from `BYTES_MIN`
/// keys (not 8 bits: the two bytes; not 13, three digits, 32-bit keys or
/// fewer keys); the DLSD end to end on layouts it takes (widths 9 to 12,
/// with a finish and exact).
#[test]
fn const_width_rule_and_sorts() {
    use super::du64::{const_width, Layout};
    let at = |w: u32, d: usize| {
        let mut l = Layout::new(64, 64, 100_000);
        l.width = w;
        l.digits = d;
        l
    };
    for w in 9..=12 {
        assert!(const_width(&at(w, 2), super::BYTES_MIN), "w={}", w);
    }
    assert!(!const_width(&at(8, 2), super::BYTES_MIN));
    assert!(!const_width(&at(13, 2), super::BYTES_MIN));
    assert!(!const_width(&at(10, 3), super::BYTES_MIN));
    assert!(!const_width(&at(10, 2), super::BYTES_MIN - 1));
    assert!(!super::du32::const_width(&super::du32::Layout::new(20, 32, 100_000), 100_000));
    let mut r = Rng(79);
    for n in [super::BYTES_MIN, 8192, 10_000, 20_000, 40_000, 100_000] {
        let wide: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let narrow: Vec<u64> = (0..n).map(|_| r.next() & 0x3FFFFF).collect();
        for (what, keys) in [("wide", &wide), ("narrow", &narrow)] {
            let mut a = keys.clone();
            super::du64::dlsd(&mut a);
            assert!(sorted_by(&a, |b| b) && same_values(&a, keys), "{} n={}", what, n);
            let s: Vec<u64> = keys.iter().map(|&k| k ^ (1 << 63)).collect();
            let mut b = s.clone();
            super::di64::dlsd(&mut b);
            assert!(sorted_by(&b, |x| x as i64) && same_values(&b, &s), "i64 {} n={}", what, n);
        }
    }
}

/// i64 keys (raw bits) in the order of their encoded keys (the sign bit
/// flipped), and the sorted copy of `a`.
fn i64_order(a: &[u64]) -> Vec<u64> {
    let mut want = a.to_vec();
    want.sort_unstable_by_key(|&k| k ^ 1 << 63);
    want
}

/// Raw i64 keys around 0 (encoded: `span_bits` bits around 2^63), sorted
/// up to groups of equal `encoded >> base` and shuffled inside each group
/// (the state an inexact prefix leaves); `encoded`: the keys given encoded.
fn grouped_i64(r: &mut Rng, n: usize, span_bits: u32, base: u32, encoded: bool) -> Vec<u64> {
    let low = (1u64 << 63) - (1u64 << (span_bits - 1));
    let mut tagged: Vec<(u64, u64)> =
        (0..n).map(|_| ((r.next() >> (64 - span_bits)).wrapping_add(low), r.next())).collect();
    tagged.sort_unstable_by_key(|&(e, tag)| (e >> base, tag));
    tagged.iter().map(|&(e, _)| if encoded { e } else { e ^ 1 << 63 }).collect()
}

/// `insertion_by`: sorts by its key (the encoded i64 order on raw bits), on
/// 0, 1, 2, 16 and 17 keys, with repeated keys.
#[test]
fn insertion_by_sorts_by_key() {
    let mut r = Rng(83);
    for n in [0usize, 1, 2, 16, 17, 40] {
        let a: Vec<u64> = (0..n).map(|_| r.next() >> (r.next() % 64) as u32).collect();
        let mut got = a.clone();
        super::di64::insertion_by(&mut got, |k| k ^ 1 << 63);
        assert!(got == i64_order(&a), "n={}", n);
    }
}

/// `finish_by_insertion`: keys sorted up to small groups, given encoded
/// (`DEC` false) or decoded (`DEC` true), come out sorted and decoded; past
/// its budget of moves (keys in reverse) it gives up and keeps the keys.
#[test]
fn finish_by_insertion_both_codings() {
    let mut r = Rng(89);
    for n in [1usize, 15, 16, 17, 33, 1000] {
        for encoded in [true, false] {
            let a = grouped_i64(&mut r, n, 16, 4, encoded);
            let raw: Vec<u64> = a.iter().map(|&k| if encoded { k ^ 1 << 63 } else { k }).collect();
            let mut got = a.clone();
            let done = if encoded {
                super::di64::finish_by_insertion::<false>(&mut got)
            } else {
                super::di64::finish_by_insertion::<true>(&mut got)
            };
            assert!(done && got == i64_order(&raw), "n={} encoded={}", n, encoded);
        }
    }
    let raw: Vec<u64> = (0..1000u64).rev().map(|k| k ^ 1 << 63).collect();
    for dec in [false, true] {
        let mut got: Vec<u64> = raw.iter().map(|&k| if dec { k } else { k ^ 1 << 63 }).collect();
        let done = if dec {
            super::di64::finish_by_insertion::<true>(&mut got)
        } else {
            super::di64::finish_by_insertion::<false>(&mut got)
        };
        let mut back: Vec<u64> = got.iter().map(|&k| if dec { k } else { k ^ 1 << 63 }).collect();
        back.sort_unstable();
        let mut want = raw.clone();
        want.sort_unstable();
        assert!(!done && back == want, "dec={}", dec);
    }
}

/// `finish_group`, `finish_groups_by` and `finish_prefix`: groups of one
/// key, of `GROUP_INSERTION` keys or fewer and larger (the DLSD again),
/// given encoded or decoded, the insertion skipped or not: sorted, decoded.
#[test]
fn finish_groups_both_codings() {
    use super::di64::{finish_group, finish_groups_by, finish_prefix, Scratch};
    let mut r = Rng(97);
    let mut stack = [MaybeUninit::<u64>::uninit(); 64];
    let mut heap = Vec::new();
    // (keys, span bits, prefix base): groups of about 1, 12 and 47 keys.
    for (n, span, base) in [(1000usize, 40, 4), (200, 24, 20), (3000, 24, 18)] {
        for encoded in [true, false] {
            let a = grouped_i64(&mut r, n, span, base, encoded);
            let raw: Vec<u64> = a.iter().map(|&k| if encoded { k ^ 1 << 63 } else { k }).collect();
            let want = i64_order(&raw);
            let what = format!("n={} base={} encoded={}", n, base, encoded);
            let mut s = Scratch { stack: &mut stack, heap: &mut heap };
            let mut got = a.clone();
            if encoded {
                finish_groups_by::<false>(&mut got, &mut s, |k| k >> base);
            } else {
                finish_groups_by::<true>(&mut got, &mut s, |k| k >> base);
            }
            assert!(got == want, "groups {}", what);
            for skip in [false, true] {
                let mut got = a.clone();
                finish_prefix(&mut got, &mut s, |k| k >> base, !encoded, skip);
                assert!(got == want, "prefix {} skip={}", what, skip);
            }
        }
    }
    for n in [1usize, super::GROUP_INSERTION, super::GROUP_INSERTION + 1, 3000] {
        for encoded in [true, false] {
            let a = grouped_i64(&mut r, n, 64, 0, encoded);
            let raw: Vec<u64> = a.iter().map(|&k| if encoded { k ^ 1 << 63 } else { k }).collect();
            let mut s = Scratch { stack: &mut stack, heap: &mut heap };
            let mut got: Vec<u64> = a.iter().rev().copied().collect();
            if encoded {
                finish_group::<false>(&mut got, &mut s);
            } else {
                finish_group::<true>(&mut got, &mut s);
            }
            assert!(got == i64_order(&raw), "one group n={} encoded={}", n, encoded);
        }
    }
}

/// The small engine's two bytes (`two_digits`): each byte digit passed or
/// not (both, the low only, the high only, neither), the prefix exact or
/// finished, from `key - min` or the encoded key, both counter types: i64
/// keys sorted in their order.
#[test]
fn small_two_bytes_every_pass() {
    use super::mi64::{two_digits, Scratch};
    let mut r = Rng(101);
    let mut stack = [MaybeUninit::<u64>::uninit(); 4096];
    let mut heap = Vec::new();
    // (offset mask, base): the bits that vary in `key - min`, the prefix base.
    let shapes: [(u64, u32); 9] = [
        (0xFFFF, 0),
        (0xFF, 0),
        (0xFF00, 0),
        (0, 0),
        (0xFF_FFFF, 8),
        (0xFFFF, 8),
        (0xFF_00FF, 8),
        (0xFF, 8),
        (0xFFFF_FF00, 16),
    ];
    for n in [2usize, 500, 3000] {
        for &(mask, base) in &shapes {
            let centre = r.next() >> 1;
            let a: Vec<u64> = (0..n).map(|_| (centre + (r.next() & mask)) ^ 1 << 63).collect();
            let min = a.iter().map(|&k| k ^ 1 << 63).min().unwrap();
            let want = i64_order(&a);
            for one_lane in [false, true] {
                let mut s = Scratch { stack: &mut stack, heap: &mut heap };
                let mut got = a.clone();
                two_digits::<true, u16, 256>(&mut got, &mut s, min, base, one_lane);
                assert!(got == want, "u16 n={} mask={:x} base={}", n, mask, base);
                let mut got = a.clone();
                two_digits::<true, u32, 256>(&mut got, &mut s, min, base, one_lane);
                assert!(got == want, "u32 n={} mask={:x} base={}", n, mask, base);
            }
        }
        let a: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let mut s = Scratch { stack: &mut stack, heap: &mut heap };
        let mut got = a.clone();
        two_digits::<false, u32, 256>(&mut got, &mut s, 0, 48, false);
        assert!(got == i64_order(&a), "encoded n={}", n);
    }
}

/// One value on a quarter of the keys to nearly all, or two, among random keys, near ones or keys
/// on both of its sides; the smallest key, the largest: set aside or not, sorted.
#[test]
fn small_heavy_value() {
    let mut r = Rng(25);
    for n in [170usize, 256, 501, 1000, 2047] {
        for share in [20, 26, 40, 70, 95, 99] {
            for shape in 0..5 {
                let (first, second) = (r.next(), r.next());
                let value = [first, first, 0, u64::MAX, 1 << 63][shape];
                let a: Vec<u64> = (0..n)
                    .map(|_| match r.next() % 100 {
                        x if x < share && (shape != 1 || x % 2 == 0) => value,
                        x if x < share => second,
                        _ if share == 40 => value.wrapping_add(r.next() >> 50),
                        _ => r.next(),
                    })
                    .collect();
                let mut got = a.clone();
                super::mi64::dlsd(&mut got);
                assert!(got == i64_order(&a), "i64, {} keys, {} %, {}", n, share, shape);
                let (mut got, mut want) = (a.clone(), a);
                super::mu64::dlsd(&mut got);
                want.sort_unstable();
                assert!(got == want, "u64, {} keys, {} %, {}", n, share, shape);
            }
        }
    }
}

/// Heavy values one under the other, each on `share` % of the keys left (a geometric law): set aside
/// in a loop, as many as there are, and put back in order; the caller's detectors decline nothing
/// once keys have moved.
#[test]
fn small_heavy_values_in_levels() {
    let mut r = Rng(31);
    for n in [65usize, 170, 300, 1000, 3000, 4096] {
        for share in [26, 30, 50, 75] {
            let mut a: Vec<u64> = Vec::new();
            while n - a.len() > 1 {
                let (value, count) = (r.next(), ((n - a.len()) * share / 100).max(1));
                a.extend(std::iter::repeat_n(value, count));
            }
            a.push(0);
            (1..n).rev().for_each(|i| a.swap(i, r.next() as usize % (i + 1)));
            let mut want = a.clone();
            want.sort_unstable();
            let (mut got, mut signed) = (a.clone(), a.clone());
            super::mu64::dlsd(&mut got);
            assert!(got == want, "{} keys, {} %", n, share);
            super::mi64::dlsd(&mut signed);
            assert!(signed == i64_order(&a), "i64, {} keys, {} %", n, share);
            let mut asked = a.clone();
            let sorted = super::mu64::dlsd_unless_dups(&mut asked, usize::MAX >> 8);
            assert!(asked == if sorted { want } else { a }, "asked, {} keys, {} %", n, share);
        }
    }
}

/// Two digits of 5, 6 and 7 bits: keys of at most twice as many bits, every remainder of the counts
/// taken from four places; then the sizes that choose them, through the engine.
#[test]
fn small_two_narrow_digits() {
    use super::mi64::{dlsd, two_digits, Scratch};
    let mut r = Rng(14);
    let mut stack = [MaybeUninit::<u64>::uninit(); 4096];
    let mut heap = Vec::new();
    for n in (2..40).chain(300..310) {
        for bits in 9..=16u32 {
            let near = r.next() >> 1;
            let a: Vec<u64> =
                (0..n).map(|_| (near + (r.next() >> (64 - bits))) ^ 1 << 63).collect();
            let min = a.iter().map(|&k| k ^ 1 << 63).min().unwrap();
            let want = i64_order(&a);
            for one_lane in [false, true] {
                let mut s = Scratch { stack: &mut stack, heap: &mut heap };
                let mut got = a.clone();
                match bits {
                    9 | 10 => two_digits::<true, u16, 32>(&mut got, &mut s, min, 0, one_lane),
                    11 | 12 => two_digits::<true, u16, 64>(&mut got, &mut s, min, 0, one_lane),
                    13 | 14 => two_digits::<true, u16, 128>(&mut got, &mut s, min, 0, one_lane),
                    _ => two_digits::<true, u16, 256>(&mut got, &mut s, min, 0, one_lane),
                }
                assert!(got == want, "n={} bits={}", n, bits);
            }
        }
    }
    for n in [150usize, 301, 500, 1000, 1023, 2000] {
        for bits in 1..=20u32 {
            for near in [r.next() >> 1, 0, (1 << 63) - (1 << (bits - 1))] {
                let a: Vec<u64> =
                    (0..n).map(|_| (near + (r.next() >> (64 - bits))) ^ 1 << 63).collect();
                let mut got = a.clone();
                dlsd(&mut got);
                assert!(got == i64_order(&a), "engine: n={} bits={} near={:x}", n, bits, near);
            }
        }
    }
}

/// The decoded finish only for the XOR codecs: the integers (unsigned:
/// identity; signed: the sign bit) yes, the floats (a sign test per key) no.
#[test]
fn decoded_finish_codecs() {
    assert!(super::du64::dec_pays());
    assert!(super::di64::dec_pays());
    assert!(super::s32u::dec_pays());
    assert!(super::s32i::dec_pays());
    assert!(!super::d64::dec_pays());
    assert!(!super::du128::dec_pays());
    assert!(!super::di128::dec_pays());
}

/// `gapped_bytes`: two bytes split by a constant run of `GAP_BITS` bits or
/// more; refused at 16 varying bits or fewer at the top, with nothing below
/// the high byte, a run one bit short, or as many varying bits as the range
/// has.
#[test]
fn small_gapped_bytes_rules() {
    use super::mu64::gapped_bytes;
    let top = 0xFFu64 << 40;
    assert_eq!(gapped_bytes(top | 0xFF, 64), Some((0, 40)));
    // The run below the high byte exactly `GAP_BITS`, then one bit short.
    let g = 40 - super::GAP_BITS;
    assert_eq!(gapped_bytes(top | 1 << (g - 1), 64), Some((g.saturating_sub(8), 40)));
    assert_eq!(gapped_bytes(top | 1 << g, 64), None);
    assert_eq!(gapped_bytes(0xFFFF, 64), None);
    assert_eq!(gapped_bytes(top, 64), None);
    let var = top | 0xFF;
    assert_eq!(gapped_bytes(var, var.count_ones()), None);
    assert_eq!(gapped_bytes(var, var.count_ones() + 1), Some((0, 40)));
}

/// `varying_bits`: the OR of every key XOR the first (encoded keys: identity
/// for u64, the sign flipped for i64, so both give the same bits here).
#[test]
fn small_varying_bits() {
    assert_eq!(super::mu64::varying_bits(&[5, 7, 4]), 3);
    assert_eq!(super::mu64::varying_bits(&[9]), 0);
    assert_eq!(super::mi64::varying_bits(&[-1i64 as u64, 1]), (-1i64 as u64) ^ 1);
}

/// `two_bytes_gapped`: keys varying on two bytes split by a constant run,
/// and on bits below the low byte (then finished), sorted with u16 and u32
/// counters, from 2 keys up.
#[test]
fn small_two_bytes_gapped_sorts() {
    use super::mu64::{gapped_bytes, two_bytes_gapped, varying_bits, Scratch};
    let mut r = Rng(103);
    let mut stack = [MaybeUninit::<u64>::uninit(); 4096];
    let mut heap = Vec::new();
    let base = 0x1234u64 << 48;
    // (bits that vary): the bytes at 40 and 0; at 40 and 16 with bits below.
    for mask in [0xFFu64 << 40 | 0xFF, 0xFFu64 << 40 | 0xFF << 16 | 0xF] {
        for n in [2usize, 500, 3000] {
            let a: Vec<u64> = (0..n).map(|_| base | (r.next() & mask)).collect();
            let Some((lo, hi)) = gapped_bytes(varying_bits(&a), 64) else {
                // Two keys may vary on fewer bits: nothing to test there.
                assert!(n == 2);
                continue;
            };
            let mut want = a.clone();
            want.sort_unstable();
            let mut s = Scratch { stack: &mut stack, heap: &mut heap };
            let mut got = a.clone();
            two_bytes_gapped::<u16>(&mut got, &mut s, lo, hi);
            assert!(got == want, "u16 n={} mask={:x}", n, mask);
            let mut got = a.clone();
            two_bytes_gapped::<u32>(&mut got, &mut s, lo, hi);
            assert!(got == want, "u32 n={} mask={:x}", n, mask);
        }
    }
}

/// `sort_prefix_const`: two digits of 9 to 12 bits over `key - min`, from
/// bit 0 (exact: no finish) and from bit 5 (the finish sorts the rest).
#[test]
fn prefix_const_every_width() {
    use super::du64::{sort_prefix_const, Scratch};
    let mut r = Rng(107);
    let mut stack = [MaybeUninit::<u64>::uninit(); 4096];
    let mut heap = Vec::new();
    for base in [0u32, 5] {
        for n in [2usize, 1000, 5000] {
            let a: Vec<u64> = (0..n).map(|_| 1000 + (r.next() >> 40)).collect();
            let min = *a.iter().min().unwrap();
            let mut want = a.clone();
            want.sort_unstable();
            macro_rules! check {
                ($w:literal) => {{
                    let mut s = Scratch { stack: &mut stack, heap: &mut heap };
                    let mut got: Vec<u64> =
                        a.iter().map(|&k| k.min(min + (1 << (2 * $w + base)) - 1)).collect();
                    let mut want = got.clone();
                    want.sort_unstable();
                    sort_prefix_const::<true, $w>(&mut got, &mut s, min, base, 2);
                    assert!(got == want, "W={} n={} base={}", $w, n, base);
                }};
            }
            check!(9);
            check!(10);
            check!(11);
            check!(12);
            let _ = want;
        }
    }
}

/// `sort_gapped` and its `gapped_passes` (private, reached through
/// `dlsd_with`, their smallest public wrapper), u64 and i64 around zero, at
/// `GAPPED_MIN - 1` (not taken), `GAPPED_MIN`, `GAPPED_MIN + 1` and beyond:
/// keys read as they are (two fields, exact), transformed (`min` above the
/// run subtracted, the run squeezed), with a finish (Snowflake), with one
/// group of nearly every key (the insertion finish gives up, the groups
/// finish), and the adversaries: a filled run (`gap_filled`), the run filled
/// in the first key only (the XORs' reference) or at keys the 16-key sample
/// does not read. Each against `sort_unstable`; with `v2_trace`: never below
/// `GAPPED_MIN` nor when the full read finds no run, Snowflake from
/// `GAPPED_MIN` on, the fields (as they are and transformed) at 70 000 keys,
/// exact digits and digits with a finish both seen.
#[test]
fn sort_gapped_through_dlsd() {
    let g = super::GAPPED_MIN;
    let mut r = Rng(89);
    let mut scratch: Vec<MaybeUninit<u64>> = Vec::new();
    let (mut exact_seen, mut finish_seen) = (false, false);
    for n in [g - 1, g, g + 1, 3 * g + 7, 70_000] {
        let snow: Vec<u64> = (0..n as u64)
            .map(|i| {
                ((1_700_000_000_000 + i / 4) << 22) | ((r.next() & 31) << 12) | (r.next() & 4095)
            })
            .collect();
        let mut fields: Vec<u64> =
            (0..n).map(|_| ((r.next() & 63) << 40) | (r.next() & 0x3FF)).collect();
        fields[n / 2] = 0;
        let shifted: Vec<u64> = fields.iter().map(|&k| k | (1 << 50) | (1 << 41)).collect();
        // Every key but one in one group of the covered bits.
        let mut outlier: Vec<u64> = (0..n).map(|_| r.next() & 0xFFFF).collect();
        outlier[n / 3] |= ((1u64 << 40) - 1) << 22;
        let filled: Vec<u64> =
            crate::adversarial::gap_filled(n, 64, 5).iter().map(|&k| k as u64).collect();
        let mut first = snow.clone();
        first[0] |= 31 << 17;
        // The run filled at a key between the 16 spread positions: the
        // sample shows the run, the full read does not.
        let mut unread = fields.clone();
        unread[(n - 1) / 15 + 1] |= ((1u64 << 30) - 1) << 10;
        let built = [("snow", &snow), ("fields", &fields), ("shifted", &shifted)];
        let others = [("outlier", &outlier), ("filled", &filled), ("first", &first)];
        for (what, keys) in built.iter().chain(&others).chain(&[("unread", &unread)]) {
            let mut a = keys.to_vec();
            let steps = steps_of(|| super::du64::dlsd_with(&mut a, &mut scratch));
            let mut want = keys.to_vec();
            want.sort_unstable();
            assert!(a == want, "u64 {} n={}", what, n);
            let s: Vec<u64> = keys.iter().map(|&k| k.wrapping_sub(1 << 40)).collect();
            let mut b = s.clone();
            let steps_i = steps_of(|| super::di64::dlsd_with(&mut b, &mut scratch));
            assert!(b == i64_order(&s), "i64 {} n={}", what, n);
            let (Some(steps), Some(steps_i)) = (steps, steps_i) else { continue };
            let gapped = steps.contains(&"dlsd_gapped");
            assert_eq!(gapped, steps_i.contains(&"dlsd_gapped"), "u64 / i64 {} n={}", what, n);
            // Snowflake from `GAPPED_MIN` on (its plain prefix is inexact:
            // never refused); the two fields (as they are: digits from bit
            // 0) and shifted (transformed) where their digits win (at
            // 4096-4097 keys the plain prefix keeps them on the i5-4690K).
            let wanted = n >= g && (*what == "snow" || (n == 70_000 && *what != "outlier"));
            if n < g || *what == "unread" {
                assert!(!gapped, "{} n={}: {:?}", what, n, steps);
            } else if built.iter().any(|(b, _)| b == what) && wanted {
                assert!(gapped, "{} n={}: {:?}", what, n, steps);
            }
            for label in steps.iter().filter(|l| l.starts_with("gap_w")) {
                // `..._var{v}_cov{c}`: every varying bit covered (exact) or not.
                let mut it = label.rsplit('_');
                let cov = it.next().unwrap().trim_start_matches("cov");
                let var = it.next().unwrap().trim_start_matches("var");
                exact_seen |= cov == var;
                finish_seen |= cov != var;
            }
        }
    }
    if cfg!(all(feature = "v2_trace", feature = "voracious_multithread")) {
        assert!(exact_seen && finish_seen, "exact {} finish {}", exact_seen, finish_seen);
    }
}

/// `count_known` (private, reached through `few_count_learning`, its only
/// caller): u64 and i64 (encoded values), 1 to 4 values known, at the block
/// limits (`LEARN_HEAD` 64, then blocks of `LEARN_BLOCK` 1024: 63, 64, 65,
/// 1087, 1088, 1089, 2112, 2113 keys); the keys of known values only, or
/// with another value first met at a block's first or last key (learned
/// below 4 values); keys equal to a value in one 32-bit half only (another
/// value). Sorted as `sort_unstable` when at most 4 values; a fifth value
/// (at a block edge or last) refuses with the keys untouched.
#[test]
fn few_count_learning_counts_at_block_limits() {
    let mut r = Rng(97);
    let vals: [u64; 5] = [3, 1 << 40, (1 << 40) | 3, u64::MAX - 7, 1 << 63];
    let sizes = [1usize, 2, 63, 64, 65, 1000, 1087, 1088, 1089, 2112, 2113, 5000];
    for n in sizes {
        let edges = [None, Some(0), Some(63), Some(64), Some(1087), Some(1088), Some(n - 1)];
        for k in 1..=4usize {
            for &at in edges.iter().filter(|e| e.is_none_or(|e| e < n)) {
                let mut keys: Vec<u64> =
                    (0..n).map(|_| vals[(r.next() % k as u64) as usize]).collect();
                // Value k (the fifth when k is 4) first met at `at`.
                if let Some(at) = at {
                    keys[at] = vals[k];
                }
                for (enc, name) in [(0u64, "u64"), (1 << 63, "i64")] {
                    let reps: [u64; 4] = std::array::from_fn(|j| vals[j] ^ enc);
                    let mut got = keys.clone();
                    let ok = if enc == 0 {
                        super::mu64::few_count_learning(&mut got, reps, k)
                    } else {
                        super::mi64::few_count_learning(&mut got, reps, k)
                    };
                    let what = format!("{} n={} k={} at={:?}", name, n, k, at);
                    if k == 4 && at.is_some() {
                        assert!(!ok && got == keys, "a fifth value: {}", what);
                        continue;
                    }
                    assert!(ok, "{}", what);
                    let want = if enc == 0 { sorted_u64(&keys) } else { i64_order(&keys) };
                    assert!(got == want, "{}", what);
                }
            }
        }
    }
}

/// `keys` sorted.
fn sorted_u64(keys: &[u64]) -> Vec<u64> {
    let mut want = keys.to_vec();
    want.sort_unstable();
    want
}

/// The small engine for Miri: narrow digits, a heavy value, far keys.
#[test]
fn miri_small_engine() {
    let mut r = Rng(6);
    for n in [170usize, 300] {
        for shape in 0..4 {
            let a: Vec<u64> = (0..n)
                .map(|_| match shape {
                    0 => r.next() >> 52,
                    1 if r.next().is_multiple_of(2) => 7,
                    2 => 1 << 60 | r.next() >> 48,
                    _ => r.next(),
                })
                .collect();
            let (mut got, mut want) = (a.clone(), a);
            super::mu64::dlsd(&mut got);
            want.sort_unstable();
            assert!(got == want, "{} keys, shape {}", n, shape);
        }
    }
}
