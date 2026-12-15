//! Unit tests of `v2/detectors/special/mod.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

/// The integer detectors of each type (`range`, `few`, `dense`): when
/// they answer `true` the array is sorted, else it holds the same
/// values (`range` and `few` leave it untouched). On the shapes they
/// exist for (narrow, few) they must answer `true`.
macro_rules! detectors {
    ($t:ident, $u:ty, $strict:expr) => {{
        use crate::v2::pipelines::devour::$t::detectors as d;
        for_each_case::<$u>(|shape, raw| {
            let a: Vec<$t> = raw.iter().map(|&x| x as $t).collect();
            if a.is_empty() {
                return;
            }
            let what = format!("{} {} n={}", stringify!($t), shape, a.len());
            // The narrow shape built from the low bits only.
            let narrow =
                shape == "narrow" && a.len() >= 2000 && raw.iter().all(|&x| (x as u64) < 1 << 32);
            let sample = spread(&a);
            let mut got = a.clone();
            if d::range(&mut got, &sample) {
                assert!(sorted_by(&got, |x| x), "range {}: not sorted", what);
                assert!(same_values(&got, &a), "range {}: values changed", what);
            } else {
                assert!(got == a, "range {}: gave up but changed", what);
                assert!(!($strict && narrow), "range {}: narrow keys missed", what);
            }
            let mut got = a.clone();
            if d::few(&mut got, &sample) {
                assert!(sorted_by(&got, |x| x), "few {}: not sorted", what);
                assert!(same_values(&got, &a), "few {}: values changed", what);
            } else {
                assert!(got == a, "few {}: gave up but changed", what);
                let few = shape == "few" && a.len() >= FEW_MIN;
                assert!(!($strict && few), "few {}: few values missed", what);
            }
            let mut got = a.clone();
            if d::dense(&mut got, &sample) {
                assert!(sorted_by(&got, |x| x), "dense {}: not sorted", what);
            }
            assert!(same_values(&got, &a), "dense {}: values changed", what);
        });
    }};
}

#[test]
fn integer_detectors() {
    detectors!(u8, u8, false);
    detectors!(i8, u8, false);
    detectors!(u16, u16, false);
    detectors!(i16, u16, false);
    detectors!(u32, u32, true);
    detectors!(i32, u32, true);
    detectors!(u64, u64, true);
    detectors!(i64, u64, true);
}

/// Long runs of equal keys are rewritten in order; anything else is
/// left as it was.
#[test]
fn plateaus() {
    use crate::v2::detectors::inspect::presorted::probe_pairs;
    let mut r = Rng(29);
    for &n in [1024usize, 5000, 20_000].iter() {
        for &run in [1usize, 50, 500].iter() {
            let a: Vec<u32> =
                (0..n).map(|i| ((i / run) as u64 * 0x9E37_79B9 % 1000) as u32).collect();
            let mut got = a.clone();
            let equal = probe_pairs(&got).equal();
            if plateaus::plateaus(&mut got, equal) {
                assert!(sorted_by(&got, |x| x), "n={} run={}: not sorted", n, run);
                assert!(same_values(&got, &a), "n={} run={}: values changed", n, run);
            } else {
                assert!(got == a, "n={} run={}: gave up but changed", n, run);
                assert!(run < 500, "n={} run={}: plateaus missed", n, run);
            }
        }
        let a: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        assert!(!plateaus::plateaus(&mut a.clone(), 0));
    }
}

/// Heavy hitters: half the keys on one value, a fifth on another, the
/// rest random: extracted, then the rest sorted. Random keys: the
/// filter says no and the extraction gives up, values kept.
#[test]
fn heavy() {
    use heavy::*;
    let mut r = Rng(31);
    let eq = |a: u64, b: u64| a == b;
    let lt = |a: u64, b: u64| a < b;
    let sort = |a: &mut [u64]| a.sort_unstable();
    for &n in [HEAVY_MIN, 10_000, 100_000].iter() {
        let hit: Vec<u64> = (0..n)
            .map(|_| match r.next() % 10 {
                0..=4 => 42,
                5 | 6 => 7,
                _ => r.next(),
            })
            .collect();
        let random: Vec<u64> = (0..n).map(|_| r.next()).collect();
        for (name, a) in [("heavy", hit), ("random", random)].iter() {
            let mut sample = spread(a);
            sample.sort_unstable();
            let mut got = a.clone();
            let done = heavy_sorted_by(&mut got, &sample, HEAVY_MIN, &sort, eq, lt);
            if done {
                assert!(sorted_by(&got, |x| x), "{} n={}: not sorted", name, n);
            }
            assert!(same_values(&got, a), "{} n={}: values changed", name, n);
            assert_eq!(done, *name == "heavy", "{} n={}", name, n);
            assert_eq!(may_be_heavy(&sample, eq), *name == "heavy", "{} n={}: filter", name, n);
        }
    }
    // One dominant value among spread ones; not when another value holds
    // an eighth of the sample (here on the 8 picks, every 8th key).
    let mut s = [0u64; SAMPLE];
    for (i, v) in s.iter_mut().enumerate() {
        *v = if i % 3 == 0 { i as u64 + 100 } else { 5 };
    }
    assert!(dominant(&s, eq));
    let mut few = [0u64; SAMPLE];
    for (i, v) in few.iter_mut().enumerate() {
        *v = (i % 8 == 0) as u64;
    }
    assert!(!dominant(&few, eq));
}

/// Float detectors: constant arrays and integer-valued floats (a range
/// of 50: at least 2 keys per counter from 129 keys) are sorted by
/// `detect`, few distinct values by `few`; when they answer
/// `true` the array is in the total order (NaN, -0.0 included), else
/// it is untouched.
macro_rules! floats {
    ($f:ty, $detect:path, $few:path, $key:expr) => {{
        let key = $key;
        let mut r = Rng(37);
        let specials = [<$f>::NAN, -<$f>::NAN, 0.0, -0.0, <$f>::INFINITY, <$f>::NEG_INFINITY];
        for &n in [129usize, 1000, 20_000].iter() {
            let cases: Vec<(&str, Vec<$f>, bool, bool)> = vec![
                ("constant", vec![2.5; n], true, true),
                ("integers", (0..n).map(|_| (r.next() % 50) as $f - 25.0).collect(), true, false),
                (
                    "few",
                    (0..n).map(|_| [1.5, -3.0, 1e9][(r.next() % 3) as usize]).collect(),
                    false,
                    true,
                ),
                (
                    "specials",
                    (0..n).map(|_| specials[(r.next() % 6) as usize]).collect(),
                    false,
                    true,
                ),
                ("random", (0..n).map(|_| <$f>::from_bits(r.next() as _)).collect(), false, false),
            ];
            for (name, a, by_detect, by_few) in cases {
                for &(which, found) in [("detect", by_detect), ("few", by_few)].iter() {
                    let mut got = a.clone();
                    let done =
                        if which == "detect" { $detect(&mut got) } else { $few(&mut got, None) };
                    let what = format!("{} {} {} n={}", stringify!($f), which, name, n);
                    if done {
                        assert!(
                            got.windows(2).all(|w| key(w[0]) <= key(w[1])),
                            "{}: not sorted",
                            what
                        );
                    } else {
                        let same = got.iter().zip(&a).all(|(x, y)| x.to_bits() == y.to_bits());
                        assert!(same, "{}: gave up but changed", what);
                    }
                    assert!(done || !found, "{}: missed", what);
                }
            }
        }
    }};
}

#[test]
fn float_detectors() {
    // f32 has no such detectors since 2.1.8 (its float steps are part of the
    // 32-bit chain's profile, tested end to end with the sorts).
    floats!(f64, floats::detect64, floats::few64, |x: f64| float_key_64(x.to_bits()));
}

/// The probe budget of the few-values counts (`FEW_PROBES`): 256 values
/// whose hashes fall in one slot make the count give up, nothing written;
/// 256 values whose hashes spread are counted. Integer count (both table
/// sizes) and the float count, called directly.
#[test]
fn few_counts_give_up_on_colliding_hashes() {
    use crate::adversarial::{draw, hash_collide, Rng as ARng};
    use crate::v2::pipelines::devour::u64::detectors as d;
    let n = 1 << 16;
    let mut r = ARng(3);
    let spread_values: Vec<u128> = (0..256).map(|_| r.next() as u128).collect();
    for bits in [FEW_TABLE_BITS, FEW_TABLE_BITS + 2] {
        let collide = hash_collide(256, 64, bits, 5);
        for (what, values, counted) in
            [("colliding", collide, false), ("spread", spread_values.clone(), true)]
        {
            let a: Vec<u64> = draw(&values, n, 7).iter().map(|&x| x as u64).collect();
            let mut got = a.clone();
            let done = if bits == FEW_TABLE_BITS {
                d::few_count::<FEW_TABLE>(&mut got)
            } else {
                d::few_count::<FEW_TABLE_BIG>(&mut got)
            };
            assert_eq!(done, counted, "u64 {} bits {}", what, bits);
            if done {
                assert!(sorted_by(&got, |x| x) && same_values(&got, &a), "u64 {}", what);
            } else {
                assert!(got == a, "u64 {} bits {}: gave up but changed", what, bits);
            }
            // The float count samples first (at most half the sample
            // distinct): 64 values.
            let few_values = if counted { &spread_values[..64] } else { &values[..64] };
            let f: Vec<f64> =
                draw(few_values, n, 9).iter().map(|&x| f64::from_bits(x as u64)).collect();
            if bits == FEW_TABLE_BITS {
                let mut got = f.clone();
                let done = floats::few64(&mut got, None);
                assert_eq!(done, counted, "f64 {}", what);
                if !done {
                    let same = got.iter().zip(&f).all(|(x, y)| x.to_bits() == y.to_bits());
                    assert!(same, "f64 {}: gave up but changed", what);
                }
            }
        }
    }
}

/// The probe budget saturates instead of overflowing (2^30 keys and more
/// on a 32-bit target: a panic in debug builds), and is exact below.
#[test]
fn few_probe_budget_saturates() {
    assert_eq!(few_probe_budget(1000, FEW_TABLE), FEW_PROBES * 1000 + FEW_TABLE);
    assert_eq!(few_probe_budget(0, FEW_TABLE), FEW_TABLE);
    assert_eq!(few_probe_budget(usize::MAX / 2, FEW_TABLE), usize::MAX);
    assert_eq!(few_probe_budget(usize::MAX, 1), usize::MAX);
}

/// Values heavy in the sample only (16 copies at the spread positions):
/// the rest goes back through the chain with the heavy step off (counted),
/// sorted; the step is on again afterwards. 32 and 64-bit keys, char, at
/// sizes where the chains reach the heavy step.
#[test]
fn heavy_rest_sorted_with_the_step_off() {
    use crate::adversarial::{spread_position, Rng as ARng};
    use heavy::{heavy_off, RESTS_OFF};
    for n in [50_000usize, 100_000, 1_000_000] {
        let mut r = ARng(n as u64);
        let mut a: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        for i in 0..16 {
            a[spread_position(i * 4, n)] = 77;
        }
        let b: Vec<u64> = a.iter().map(|&x| (x as u64) << 20 | 5).collect();
        let c: Vec<char> = a.iter().map(|&x| char::from_u32(x % 0xD000).unwrap()).collect();
        RESTS_OFF.with(|x| x.set(0));
        let mut got = a.clone();
        crate::v2::pipelines::devour::u32::sort(&mut got);
        let mut e = a.clone();
        e.sort_unstable();
        assert!(got == e, "u32 n={}", n);
        let mut got = b.clone();
        crate::v2::pipelines::devour::u64::sort(&mut got);
        let mut e = b.clone();
        e.sort_unstable();
        assert!(got == e, "u64 n={}", n);
        let mut got = c.clone();
        crate::v2::pipelines::devour::char::sort(&mut got);
        let mut e = c.clone();
        e.sort_unstable();
        assert!(got == e, "char n={}", n);
        assert!(RESTS_OFF.with(|x| x.get()) >= 1, "n={}: no rest sorted with the step off", n);
        assert!(!heavy_off(), "n={}: the step left off", n);
    }
}
