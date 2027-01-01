//! Unit tests of `v2/detectors/special/mod.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// The integer detectors of each type (`range`, `few`, `dense`): when
/// they answer `true` the array is sorted, else it holds the same
/// values (`range` and `few` leave it untouched). On the shapes they
/// exist for (narrow, few) they must answer `true`.
macro_rules! detectors {
    ($t:ident, $u:ty, $strict:expr) => {{
        use crate::pipelines::devour::$t::detectors as d;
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
            // `dense` takes the sorted sample (its callers sort it).
            let mut sorted = sample;
            sorted.sort_unstable();
            let mut got = a.clone();
            if d::dense(&mut got, &sorted) {
                assert!(sorted_by(&got, |x| x), "dense {}: not sorted", what);
                assert!(same_values(&got, &a), "dense {}: values changed", what);
            } else {
                assert!(same_values(&got, &a), "dense {}: gave up, values changed", what);
            }
        });
    }};
}

/// `dense`: a sample planted in a window (`dense_plant`: 48 of the 64
/// spread keys, random keys elsewhere) is refused by other spread keys,
/// the keys asked changed for others, the rest untouched (all was permuted before); a
/// window holding most keys is still sorted.
#[test]
fn dense_counts_before_partitioning() {
    use crate::adversarial::dense_plant;
    macro_rules! check {
        ($t:ident, $width:expr) => {{
            use crate::pipelines::devour::$t::detectors as d;
            for n in [DENSE_MIN, 8192, 100_000] {
                let a: Vec<$t> = dense_plant(n, $width, 3)[0].1.iter().map(|&x| x as $t).collect();
                let mut sample = spread(&a);
                sample.sort_unstable();
                let mut got = a.clone();
                let what = format!("{} n={}", stringify!($t), n);
                assert!(!d::dense(&mut got, &sample), "{}: plant accepted", what);
                // Only the sample's keys changed places, for keys at random.
                assert!(same_values(&got, &a), "{}: plant refused, values changed", what);
                let moved = got.iter().zip(&a).filter(|(x, y)| x != y).count();
                assert!((1..=2 * SAMPLE).contains(&moved), "{}: {} keys moved", what, moved);
                let near = |k: &$t| (*k as u64).wrapping_sub(sample[SAMPLE / 2] as u64);
                let still = spread(&got).iter().filter(|k| near(k) < 256).count();
                assert!(still <= 2, "{}: {} keys of the window still asked", what, still);
                // Most keys inside a 256-value window, one in 8 spread.
                let mut r = Rng(5);
                let base = a[0];
                let near = |r: &mut Rng| base.wrapping_add((r.next() % 256) as $t);
                let b: Vec<$t> = (0..n)
                    .map(|i| if i.is_multiple_of(8) { r.next() as $t } else { near(&mut r) })
                    .collect();
                let mut sample = spread(&b);
                sample.sort_unstable();
                let mut got = b.clone();
                assert!(d::dense(&mut got, &sample), "{}: dense refused", what);
                assert!(sorted_by(&got, |x| x) && same_values(&got, &b));
            }
        }};
    }
    check!(u32, 32);
    check!(i32, 32);
    check!(u64, 64);
    check!(i64, 64);
}

/// `confirmed`: half of the keys asked at least in `[lo, lo + span]`, both ends included,
/// signed keys through the wrapping difference; the keys of the sample itself are not asked;
/// from the fewest keys asked (128) to the most (1024).
#[test]
fn dense_confirmed_by_other_keys() {
    use crate::adversarial::spread_position;
    use crate::pipelines::devour::{i32::detectors as di, u32::detectors as du};
    for n in [DENSE_MIN, DENSE_MIN + 1, 32 * 1024, 100_000, 1 << 20] {
        let asked = (n / 32).clamp(128, 1024);
        let ends = |i: usize| [10u32, 20][i % 2];
        let mut a = vec![0u32; n];
        // Inside at the sample's positions only: the other keys say no.
        (0..SAMPLE).for_each(|i| a[spread_position(i, n)] = ends(i));
        assert!(!du::confirmed(&a, 10, 10), "{} keys", n);
        // Half of the keys asked inside, then one fewer.
        let at: Vec<usize> = (SAMPLE..SAMPLE + asked).map(|i| spread_position(i, n)).collect();
        let mut apart = at.clone();
        apart.sort_unstable();
        apart.dedup();
        assert_eq!(apart.len(), asked, "{} keys: positions asked twice", n);
        a = vec![21; n];
        at[..asked / 2].iter().enumerate().for_each(|(i, &p)| a[p] = ends(i));
        assert!(du::confirmed(&a, 10, 10), "{} keys", n);
        a[at[0]] = 9;
        assert!(!du::confirmed(&a, 10, 10), "{} keys", n);
        // The half inside is asked last.
        a = vec![21; n];
        at[asked / 2..].iter().enumerate().for_each(|(i, &p)| a[p] = ends(i));
        assert!(du::confirmed(&a, 10, 10), "{} keys", n);
        a[at[asked - 1]] = 9;
        assert!(!du::confirmed(&a, 10, 10), "{} keys", n);
        // [-5, 4]: lo = -5 as u32, span = 9.
        let b: Vec<i32> = (0..n).map(|i| [-5, 4][i % 2]).collect();
        assert!(di::confirmed(&b, -5i32 as u32, 9) && !di::confirmed(&b, -4i32 as u32, 7));
    }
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
    use crate::detectors::inspect::presorted::probe_pairs;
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
    // The fewest keys looked at.
    for n in [999usize, 1000] {
        let mut got: Vec<u64> = (0..n).map(|i| (i / 40) as u64 * 0x9E37_79B9 % 1000).collect();
        let values = got.clone();
        let done = plateaus::plateaus(&mut got, 32);
        assert_eq!(done, n == 1000);
        assert!(if done { sorted_by(&got, |x| x) } else { got == values });
        assert!(same_values(&got, &values));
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
    ($f:ty, $detect:path, $key:expr) => {{
        let key = $key;
        let mut r = Rng(37);
        let specials = [<$f>::NAN, -<$f>::NAN, 0.0, -0.0, <$f>::INFINITY, <$f>::NEG_INFINITY];
        for &n in [129usize, 1000, 20_000].iter() {
            let cases: Vec<(&str, Vec<$f>, bool)> = vec![
                ("constant", vec![2.5; n], true),
                ("integers", (0..n).map(|_| (r.next() % 50) as $f - 25.0).collect(), true),
                ("few", (0..n).map(|_| [1.5, -3.0, 1e9][(r.next() % 3) as usize]).collect(), false),
                ("specials", (0..n).map(|_| specials[(r.next() % 6) as usize]).collect(), false),
                ("random", (0..n).map(|_| <$f>::from_bits(r.next() as _)).collect(), false),
            ];
            for (name, a, found) in cases {
                {
                    let mut got = a.clone();
                    let done = $detect(&mut got);
                    let what = format!("{} detect {} n={}", stringify!($f), name, n);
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
    floats!(f64, floats::detect64, |x: f64| float_key_64(x.to_bits()));
}

/// The probe budget of the few-values counts (`FEW_PROBES`): 256 values
/// whose hashes fall in one slot make the count give up, nothing written;
/// 256 values whose hashes spread are counted. Integer count (both table
/// sizes), called directly.
#[test]
fn few_counts_give_up_on_colliding_hashes() {
    use crate::adversarial::{draw, hash_collide, Rng as ARng};
    use crate::pipelines::devour::u64::detectors as d;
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
        crate::pipelines::devour::u32::sort(&mut got);
        let mut e = a.clone();
        e.sort_unstable();
        assert!(got == e, "u32 n={}", n);
        let mut got = b.clone();
        crate::pipelines::devour::u64::sort(&mut got);
        let mut e = b.clone();
        e.sort_unstable();
        assert!(got == e, "u64 n={}", n);
        let mut got = c.clone();
        crate::pipelines::devour::char::sort(&mut got);
        let mut e = c.clone();
        e.sort_unstable();
        assert!(got == e, "char n={}", n);
        assert!(RESTS_OFF.with(|x| x.get()) >= 1, "n={}: no rest sorted with the step off", n);
        assert!(!heavy_off(), "n={}: the step left off", n);
    }
}

/// Most keys of a sorted sample inside a window narrower than `w` (the
/// rule of `dense`, counted key by key).
fn best_window(sample: &[u32; SAMPLE], w: u128) -> usize {
    let mut s = *sample;
    s.sort_unstable();
    (0..SAMPLE).map(|i| s[i..].iter().filter(|&&x| ((x - s[i]) as u128) < w).count()).max().unwrap()
}

/// A sample with `inside` keys in a window narrower than `w` and the
/// others far apart, each outsider in its own pair of neighbours
/// (`paired` false) or the outsiders packed in pairs.
fn windowed_sample(inside: usize, w: u32, paired: bool) -> [u32; SAMPLE] {
    let mut s = [0u32; SAMPLE];
    let out = SAMPLE - inside;
    for (i, slot) in s.iter_mut().enumerate() {
        let outsider = if paired { i < out } else { i % 2 == 0 && i / 2 < out };
        *slot =
            if outsider { (1 << 30) + (i as u32) * (4 * w) } else { 1000 + (i as u32 * 7919) % w };
    }
    s
}

/// The test asked before sorting the sample never refuses a
/// sample `dense` would accept: at the limit (3 / 4 of the keys in the
/// window, the outsiders spoiling as many pairs as they can), on every
/// test case, for several sizes; and it refuses spread keys.
#[test]
fn dense_possible_never_refuses_a_dense_sample() {
    use crate::pipelines::devour::u32::detectors as d;
    for n in [DENSE_MIN, 8192, 100_000, 1 << 20] {
        let w = (RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) / 2) as u32;
        // Exactly 3 / 4 inside, one outsider per pair: SAMPLE / 4 close pairs.
        let limit = windowed_sample(3 * SAMPLE / 4, w, false);
        assert_eq!(best_window(&limit, w as u128), 3 * SAMPLE / 4);
        assert!(d::dense_possible(n, &limit), "pairs: limit refused, n={}", n);
        // One key fewer inside: `dense` refuses, and so does the test.
        let under = windowed_sample(3 * SAMPLE / 4 - 1, w, false);
        assert!(4 * best_window(&under, w as u128) < 3 * SAMPLE);
        assert!(!d::dense_possible(n, &under), "pairs: 47 inside accepted, n={}", n);
        // Outsiders packed in pairs: more close pairs than needed.
        assert!(d::dense_possible(n, &windowed_sample(3 * SAMPLE / 4, w, true)));
        // Spread keys: refused.
        let mut spread_keys = [0u32; SAMPLE];
        for (i, slot) in spread_keys.iter_mut().enumerate() {
            *slot = (i as u32).wrapping_mul(0x9E37_79B9);
        }
        assert!(!d::dense_possible(n, &spread_keys));
    }
    let mut dense_samples = 0;
    for_each_case::<u32>(|shape, a| {
        if a.is_empty() {
            return;
        }
        let sample = spread(&a);
        for n in [DENSE_MIN, 8192, 100_000, 1 << 20] {
            let w = (RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) / 2) as u128;
            if 4 * best_window(&sample, w) >= 3 * SAMPLE {
                dense_samples += 1;
                assert!(d::dense_possible(n, &sample), "pairs: {} n={}", shape, n);
            }
        }
    });
    assert!(dense_samples > 0, "no test case has a dense sample");
}

/// The heavy test never refuses a sample holding a value
/// `SAMPLE / 8` times (wherever its copies lie), and refuses a sample
/// whose values are all seen less often (slots without collision).
#[test]
fn heavy_possible_never_refuses_a_heavy_sample() {
    use super::heavy::heavy_possible;
    let slot = |v: u32| (v.wrapping_mul(0x9E37_79B9) >> 24) as u8;
    for step in [1, 3, 7, 8] {
        let mut s: [u32; SAMPLE] = std::array::from_fn(|i| 1000 + i as u32);
        for k in 0..SAMPLE / 8 {
            s[(k * step) % SAMPLE] = 77;
        }
        assert!(heavy_possible(&s, slot), "8 copies refused, step {}", step);
        assert!(heavy_possible(&s, |_| 0), "one slot for all");
    }
    // Every value 7 times at most (9 values x 7 + 1), one slot per value.
    let s: [u32; SAMPLE] = std::array::from_fn(|i| (i / (SAMPLE / 8 - 1)) as u32);
    assert!(!heavy_possible(&s, |v| v as u8));
    // All distinct.
    let s: [u32; SAMPLE] = std::array::from_fn(|i| i as u32);
    assert!(!heavy_possible(&s, |v| v as u8));
    for_each_case::<u32>(|shape, a| {
        if a.is_empty() {
            return;
        }
        let sample = spread(&a);
        let most = sample.iter().map(|&v| sample.iter().filter(|&&x| x == v).count()).max();
        if most.unwrap() >= SAMPLE / 8 {
            assert!(heavy_possible(&sample, slot), "{} n={}", shape, a.len());
        }
    });
}

/// The stop of `few` on a sample all distinct (`adversarial::distinct_sample`):
/// the integer `few` refuses
/// the array whose 64 sample keys are distinct and leave it untouched; with
/// one value repeated among them they count it (100 values) and sort it.
#[test]
fn few_stops_on_a_distinct_sample() {
    use crate::adversarial::distinct_sample;
    // From 8192 keys: the sample of `few` reads 256 keys there and accepts
    // up to 128 values (below, 100 values pass its limit of half the sample).
    for n in [8192usize, 30_000, 100_000] {
        let cases = distinct_sample(n, 32, n as u64);
        for (k, (name, raw)) in cases.iter().enumerate() {
            let fires = k == 1;
            let what = format!("{} n={}", name, n);
            macro_rules! int {
                ($t:ty, $few:expr) => {{
                    let a: Vec<$t> = raw.iter().map(|&x| x as $t).collect();
                    let mut got = a.clone();
                    assert_eq!($few(&mut got, &spread(&a)), fires, "{} {}", stringify!($t), what);
                    if fires {
                        let mut e = a.clone();
                        e.sort_unstable();
                        assert!(got == e, "{} {}: not sorted", stringify!($t), what);
                    } else {
                        assert!(got == a, "{} {}: refused but changed", stringify!($t), what);
                    }
                }};
            }
            int!(u32, crate::pipelines::devour::u32::detectors::few);
            int!(i32, crate::pipelines::devour::i32::detectors::few);
            int!(u64, crate::pipelines::devour::u64::detectors::few);
            int!(i64, crate::pipelines::devour::i64::detectors::few);
        }
    }
}

/// `heavy_from_spread` from `DENSE_MIN` keys sorts its sample only when a
/// counter reaches `SAMPLE / 8`: an array with one value for half of its
/// keys is taken and sorted; distinct keys are refused, untouched (also
/// with one counter per key: no value can be heavy); below `DENSE_MIN` the
/// 8 picks decide as before.
#[test]
fn heavy_from_spread_refuses_without_sorting_the_sample() {
    use super::heavy::heavy_from_spread;
    let eq = |x: u64, y: u64| x == y;
    let lt = |x: u64, y: u64| x < y;
    let sort = |r: &mut [u64]| r.sort_unstable();
    let mut r = Rng(71);
    for n in [DENSE_MIN - 1, DENSE_MIN, 8192, 50_000] {
        let heavy: Vec<u64> =
            (0..n).map(|_| if r.next().is_multiple_of(2) { 42 } else { r.next() }).collect();
        let mut got = heavy.clone();
        assert!(
            heavy_from_spread(&mut got, spread(&heavy), 0, &sort, eq, lt, slot8),
            "n={}: heavy value missed",
            n
        );
        let mut e = heavy.clone();
        e.sort_unstable();
        assert!(got == e, "n={}: not sorted", n);
        let distinct: Vec<u64> = (0..n).map(|_| r.next()).collect();
        for exact in [false, true] {
            let mut got = distinct.clone();
            let slot = |x: u64| if exact { (x % 251) as u8 } else { slot8(x) };
            assert!(!heavy_from_spread(&mut got, spread(&distinct), 0, &sort, eq, lt, slot));
            assert!(got == distinct, "n={}: refused but changed", n);
        }
    }
}

/// `slot8`: equal bits share a counter, and 64 random keys spread over the
/// 256 counters (no counter holds an eighth of them).
#[test]
fn slot8_spreads_keys() {
    assert_eq!(slot8(12345), slot8(12345));
    let mut r = Rng(9);
    let mut counts = [0usize; 256];
    for _ in 0..SAMPLE {
        counts[slot8(r.next()) as usize] += 1;
    }
    assert!(counts.iter().all(|&c| c < SAMPLE / 8));
    assert!(counts.iter().filter(|&&c| c > 0).count() > SAMPLE / 2);
}

/// `few_hopeless`: the values seen plus the ones foreseen, against
/// `FEW_MAX`; the two cases of the foresight.
#[test]
fn few_hopeless_foresees_the_values_not_seen() {
    let (n, s) = (8192, 256);
    // No value seen once: only the values seen count.
    assert!(!few_hopeless(FEW_MAX, 0, 0, n, s));
    assert!(few_hopeless(FEW_MAX + 1, 0, 0, n, s));
    // Up to 3 singletons: Chao1 (3 values at most), whatever the length.
    assert!(!few_hopeless(FEW_MAX - 3, 3, 0, n, s));
    // Chao1 with 3 singletons, none twice: 3 x 2 / 2 = 3 values foreseen.
    assert!(few_hopeless(FEW_MAX - 2, 3, 0, n, s));
    assert!(!few_hopeless(10, 3, 0, 1 << 30, s));
    // 4 singletons beside 6 repeated values: a tail, met at the sample's
    // rate along the array, 4 x (n - 256) / 256 more values.
    assert!(!few_hopeless(10, 4, 0, 256 + 61 * 256, s));
    assert!(few_hopeless(10, 4, 0, 256 + 62 * 256, s));
    assert!(few_hopeless(10, 4, 0, usize::MAX, s));
    // One value for 9 keys of 10, the rest distinct, 4096 keys (128 read:
    // 14 values, 13 once): 13 x 31 more.
    assert!(few_hopeless(14, 13, 0, 4096, 128));
    // The same shape at 2000 keys (62 read, 6 once): 7 + 187 values.
    assert!(!few_hopeless(7, 6, 0, 2000, 62));
    // 4 heavy values and distinct keys, 1000 keys (31 read: 16 values, 12
    // once), one heavy value seen twice by chance: still a tail.
    assert!(few_hopeless(16, 12, 1, 1000, 31));
    // 8 repeated values: a tail; 9: Chao1 (4 x 3 / 2 more values).
    assert!(few_hopeless(12, 4, 0, 1 << 20, s));
    assert!(!few_hopeless(13, 4, 0, 1 << 20, s));
    // More repeated values: Chao1, whatever the length. 100 values in
    // equal shares (about 92 seen, 20 once, 25 twice): 92 + 20 x 19 / 52.
    assert!(!few_hopeless(92, 20, 25, 1 << 30, s));
    assert!(!few_hopeless(40, 22, 1, 1 << 30, s));
    assert!(few_hopeless(40, 31, 1, n, s));
}

/// `few_sample` called directly: the distinct values of the sample when a
/// count can be hoped, `None` as soon as half of the sample is distinct,
/// at key 64 when the first 64 are distinct (no key read after), and at
/// the end when the singletons foresee too many values; the keys read:
/// `n / 32`, 16 to 256.
#[test]
fn few_sample_rules() {
    let hash = |v: u64| (v.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS)) as usize;
    let run = |n: usize, key: &dyn Fn(usize) -> u64| {
        let mut read = 0;
        let got = few_sample(
            n,
            |i| {
                assert_eq!(i, read, "keys asked in order, once each");
                read += 1;
                key(i)
            },
            hash,
        );
        (got.map(|(distinct, _)| distinct), read)
    };
    // Few values: every key of the sample read, its distinct values returned.
    for (n, s) in [(129usize, 16usize), (512, 16), (1024, 32), (8192, 256), (1 << 20, 256)] {
        assert_eq!(run(n, &|i| (i % 5) as u64), (Some(5), s), "n={}", n);
    }
    // One value: the same key at every position.
    assert_eq!(run(8192, &|_| 7), (Some(1), 256));
    // All distinct: given up when more than half of a short sample is
    // distinct, at key 64 of a longer one.
    assert_eq!(run(512, &|i| i as u64), (None, 9));
    assert_eq!(run(8192, &|i| i as u64), (None, 64));
    // 63 distinct among the first 64, then the same values again: read on,
    // accepted.
    let late = |i: usize| (i % 63) as u64;
    assert_eq!(run(8192, &late), (Some(63), 256));
    // More than half distinct later on: given up at the 129th value.
    let many = |i: usize| if i < 64 { (i / 2) as u64 } else { i as u64 };
    assert_eq!(run(8192, &many), (None, 64 + 97));
    // A heavy-hitter shape: one value for 9 keys of 10, the others distinct
    // (26 values, 25 seen once): the estimate refuses at the end.
    let sparse = |i: usize| if i.is_multiple_of(10) { 1000 + i as u64 } else { 0 };
    assert_eq!(run(8192, &sparse), (None, 256));
    // The same shape with every rare value seen three times: accepted.
    let repeated = |i: usize| if i.is_multiple_of(10) { 1000 + (i / 30) as u64 } else { 0 };
    assert!(run(8192, &repeated).0.is_some());
    // The copies of the most frequent value (at most 255), and the keys read.
    assert_eq!(few_sample(8192, |_| 7u64, hash), Some((1, 255)));
    assert_eq!(few_sample(1024, |i| (i % 5) as u64, hash), Some((5, 7)));
    assert_eq!(
        few_sample(8192, |i| if i % 4 == 0 { (i % 28) as u64 } else { 99 }, hash),
        Some((8, 192))
    );
    for (n, s) in [(100usize, 16usize), (512, 16), (1024, 32), (8192, 256), (1 << 20, 256)] {
        assert_eq!(few_sample_len(n), s);
    }
    // `spread_at`: the positions of `spread`.
    let a: Vec<u32> = (0..10_007).collect();
    let sample = spread(&a);
    for (i, &v) in sample.iter().enumerate() {
        assert_eq!(spread_at(i, a.len()), v as usize);
    }
}

/// The few-values counts on a heavy-hitter shape (one value for 4 keys of
/// 5, the others distinct): the integer `few` refuses
/// on the sample, nothing written.
#[test]
fn few_refuses_values_foreseen_by_the_singletons() {
    for n in [8192usize, 100_000] {
        let mut r = Rng(n as u64);
        let a: Vec<u64> =
            (0..n).map(|_| if r.next().is_multiple_of(5) { r.next() | 1 } else { 0 }).collect();
        let mut got = a.clone();
        assert!(!crate::pipelines::devour::u64::detectors::few(&mut got, &spread(&a)));
        assert!(got == a, "n={}: refused but changed", n);
        let u: Vec<u32> = a.iter().map(|&x| x as u32).collect();
        let mut got = u.clone();
        assert!(!crate::pipelines::devour::u32::detectors::few(&mut got, &spread(&u)));
        assert!(got == u);
    }
}

/// `adversarial::singletons_alone` (12 values, 8 repeated and 4 seen once
/// by the sample): the count is taken while the 4 singletons
/// foresee few values (4096 keys: 124 more), refused for nothing from
/// 30 000 keys (the array untouched): the price of the rule's first case.
#[test]
fn few_on_four_singletons() {
    use crate::adversarial::singletons_alone;
    for (n, counted) in [(4096usize, true), (30_000, false), (100_000, false)] {
        let raw = &singletons_alone(n, 32, 21)[0].1;
        let a: Vec<u32> = raw.iter().map(|&x| x as u32).collect();
        let mut got = a.clone();
        let done = crate::pipelines::devour::u32::detectors::few(&mut got, &spread(&a));
        assert_eq!(done, counted, "n={}", n);
        if done {
            let mut e = a.clone();
            e.sort_unstable();
            assert!(got == e, "n={}: not sorted", n);
        } else {
            assert!(got == a, "n={}: refused but changed", n);
        }
    }
}

/// `sample_in_order_pays` called directly: never below `HEAVY_MIN` keys;
/// below `DENSE_MIN` the answer of `may_be_heavy` (the dense test is not
/// asked); from `DENSE_MIN` the dense test or a counter at `SAMPLE / 8`.
#[test]
fn sample_in_order_pays_asks_each_refusal() {
    use super::heavy::{may_be_heavy, sample_in_order_pays, HEAVY_MIN};
    let distinct: [u8; SAMPLE] = std::array::from_fn(|i| i as u8);
    let mut heavy = distinct;
    for k in 0..SAMPLE / 8 {
        heavy[k * 8 + 1] = 200;
    }
    for sample in [&distinct, &heavy] {
        assert!(!sample_in_order_pays(HEAVY_MIN - 1, sample, || panic!("asked"), |x| x));
        for n in [HEAVY_MIN, DENSE_MIN - 1] {
            assert_eq!(
                sample_in_order_pays(n, sample, || panic!("asked"), |x| x),
                may_be_heavy(sample, |x, y| x == y)
            );
        }
    }
    for n in [DENSE_MIN, 1 << 20] {
        assert!(!sample_in_order_pays(n, &distinct, || false, |x| x));
        assert!(sample_in_order_pays(n, &distinct, || true, |x| x));
        assert!(sample_in_order_pays(n, &heavy, || false, |x| x));
    }
}

/// `HeavyOff`: the step is off while a guard lives, nested guards restore
/// the state they found, and a panic under a guard restores it too.
#[test]
fn heavy_off_guard_restores_its_state() {
    use super::heavy::{heavy_off, HeavyOff};
    assert!(!heavy_off());
    {
        let _outer = HeavyOff::new();
        assert!(heavy_off());
        {
            let _inner = HeavyOff::new();
            assert!(heavy_off());
        }
        assert!(heavy_off(), "the inner guard turned the step back on");
    }
    assert!(!heavy_off());
    let caught = std::panic::catch_unwind(|| {
        let _guard = HeavyOff::new();
        panic!("under the guard");
    });
    assert!(caught.is_err());
    assert!(!heavy_off(), "a panic left the step off");
}

/// `heavy_sorted_by` called directly on its three branches: a value heavy
/// in the sample only (the rest is sorted with the step off, counted); a
/// value heavy in the array (the rest sorted with the step on); the step
/// off (declined, nothing moved).
#[test]
fn heavy_sorted_by_branches() {
    use super::heavy::{heavy_off, heavy_sorted_by, HeavyOff, RESTS_OFF};
    let eq = |x: u64, y: u64| x == y;
    let lt = |x: u64, y: u64| x < y;
    let mut r = Rng(5);
    let n = 5000;
    // The sample: 32 copies of 7, then distinct keys above it, in order.
    let sample: [u64; SAMPLE] = std::array::from_fn(|i| if i < 32 { 7 } else { 1000 + i as u64 });
    for (copies, off) in [(10usize, true), (n / 2, false)] {
        let mut a: Vec<u64> = (0..n).map(|_| 100 + r.next() % 1_000_000).collect();
        for slot in a.iter_mut().take(copies) {
            *slot = 7;
        }
        let seen_off = std::cell::Cell::new(None);
        let sort = |rest: &mut [u64]| {
            seen_off.set(Some(heavy_off()));
            rest.sort_unstable();
        };
        let before = RESTS_OFF.with(|c| c.get());
        let mut got = a.clone();
        assert!(heavy_sorted_by(&mut got, &sample, 0, &sort, eq, lt), "copies={}", copies);
        a.sort_unstable();
        assert!(got == a, "copies={}: not sorted", copies);
        assert_eq!(seen_off.get(), Some(off), "copies={}", copies);
        assert_eq!(RESTS_OFF.with(|c| c.get()) - before, off as usize, "copies={}", copies);
        assert!(!heavy_off(), "copies={}: the step left off", copies);
    }
    let a: Vec<u64> = (0..n).map(|i| if i % 2 == 0 { 7 } else { 100 + r.next() % 1000 }).collect();
    let mut got = a.clone();
    let _guard = HeavyOff::new();
    assert!(!heavy_sorted_by(&mut got, &sample, 0, &|_: &mut [u64]| panic!("sorted"), eq, lt));
    assert!(got == a);
}

/// The spread positions beyond 2^32 keys (a slice of a zero-sized type
/// costs no memory): inside the array, spread over all of it, and no
/// overflow in the product (it passed 2^64 at position 3 of 5 x 2^30 keys).
#[cfg(target_pointer_width = "64")]
#[test]
fn spread_positions_beyond_4g_keys() {
    let n = 5usize << 30;
    let units = vec![(); n];
    let _ = spread(&units);
    for i in 0..256 {
        assert!(spread_at(i, n) < n);
    }
    assert!((0..64).any(|i| spread_at(i, n) > u32::MAX as usize));
    // Below 2^32 keys: the positions as before.
    for (i, n) in [(3usize, 1000usize), (63, 1 << 20), (255, u32::MAX as usize)] {
        let old =
            ((((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize;
        assert_eq!(spread_at(i, n), old);
    }
}

/// `range_counted`: a narrow range counted as `range` does; keys at both ends of the domain,
/// which `range` sorts, refused with nothing written.
#[test]
fn range_counted_leaves_both_ends() {
    use crate::adversarial::Rng as ARng;
    use crate::pipelines::devour::u32::detectors as d;
    let mut r = ARng(23);
    let narrow: Vec<u32> = (0..100_000).map(|_| 5_000_000 + (r.next() % 1000) as u32).collect();
    let mut got = narrow.clone();
    assert!(d::range_counted(&mut got, &spread(&narrow)));
    assert!(sorted_by(&got, |x| x) && same_values(&got, &narrow));
    let end = |k: u64| (k % 30_000) as u32 ^ ((k >> 63) as u32).wrapping_neg();
    let ends: Vec<u32> = (0..100_000).map(|_| end(r.next())).collect();
    let mut got = ends.clone();
    assert!(!d::range_counted(&mut got, &spread(&ends)));
    assert!(got == ends);
    assert!(d::range(&mut got, &spread(&ends)));
    assert!(sorted_by(&got, |x| x) && same_values(&got, &ends));
}

/// `range_whole` (64-bit chain, after `few`): keys spanning at most n
/// integers counted from `FRESH_BUFFER` bytes of keys (u64 and i64 around
/// zero), refused one key below that size, refused with nothing written
/// when a key past the span widens it beyond n (exact bounds), when the
/// counters exceed the largest cache's budget, and for 32-bit keys.
#[test]
fn range_whole_counts_spans_within_n_from_fresh_buffers() {
    use crate::adversarial::Rng as ARng;
    use crate::pipelines::devour::{
        i64::detectors as di, u32::detectors as d32, u64::detectors as d,
    };
    let min_n = crate::cache::FRESH_BUFFER / 8;
    let mut r = ARng(21);
    let span_keys = |n: usize, span: u64, r: &mut ARng| -> Vec<u64> {
        (0..n).map(|_| (1 << 40) + r.next() % span).collect()
    };
    // Counted at the size, the span n.
    let a = span_keys(min_n, min_n as u64, &mut r);
    let mut got = a.clone();
    assert!(d::range_whole(&mut got, &spread(&a)));
    assert!(sorted_by(&got, |x| x) && same_values(&got, &a));
    // One key fewer: refused, untouched.
    let a = span_keys(min_n - 1, min_n as u64 / 2, &mut r);
    let mut got = a.clone();
    assert!(!d::range_whole(&mut got, &spread(&a)));
    assert!(got == a);
    // i64 around zero.
    let s: Vec<i64> =
        (0..2 * min_n).map(|_| (r.next() % (2 * min_n as u64)) as i64 - min_n as i64).collect();
    let mut got = s.clone();
    assert!(di::range_whole(&mut got, &spread(&s)));
    assert!(sorted_by(&got, |x| x) && same_values(&got, &s));
    // A key the sample misses, n + 1 past the minimum: refused, untouched.
    let n = 2 * min_n;
    let mut a = span_keys(n, n as u64 / 2, &mut r);
    let lo = *a.iter().min().unwrap();
    let missed = (0..n).find(|&i| !(0..SAMPLE).any(|j| spread_at(j, n) == i)).unwrap();
    a[missed] = lo + n as u64;
    let mut got = a.clone();
    assert!(!d::range_whole(&mut got, &spread(&a)));
    assert!(got == a);
    // A sample span already beyond n: refused, untouched.
    let a: Vec<u64> = (0..n).map(|_| r.next()).collect();
    let mut got = a.clone();
    assert!(!d::range_whole(&mut got, &spread(&a)));
    assert!(got == a);
    // Counters beyond the largest cache's budget: refused, untouched.
    {
        let _cache = crate::testing::ForcedCache::new(64 << 10);
        let a = span_keys(n, n as u64, &mut r);
        let mut got = a.clone();
        assert!(!d::range_whole(&mut got, &spread(&a)));
        assert!(got == a);
    }
    // 32-bit keys: never.
    let u: Vec<u32> = (0..4 * min_n).map(|_| (r.next() % 1000) as u32).collect();
    let mut got = u.clone();
    assert!(!d32::range_whole(&mut got, &spread(&u)));
    assert!(got == u);
}

/// `sample_in_order_pays` below `DENSE_MIN`: a sample whose 8 picks hold a
/// heavy value pays from `HEAVY_MIN` keys, not below.
#[test]
fn sample_in_order_pays_heavy_from_heavy_min() {
    use super::heavy::{may_be_heavy, sample_in_order_pays, HEAVY_MIN};
    let mut heavy: [u8; SAMPLE] = std::array::from_fn(|i| i as u8);
    for k in 0..SAMPLE / 8 {
        heavy[k * 8] = 200;
    }
    assert!(may_be_heavy(&heavy, |x, y| x == y));
    assert!(!sample_in_order_pays(HEAVY_MIN - 1, &heavy, || panic!("asked"), |x| x));
    assert!(sample_in_order_pays(HEAVY_MIN, &heavy, || panic!("asked"), |x| x));
}

/// Identifiers, each once: counted where this thread alone sorts them, left where several threads
/// do next (`range_beside`, `range_counted`), which count four keys for each counter.
#[test]
fn wide_range_left_to_the_threads() {
    use crate::adversarial::Rng as ARng;
    use crate::pipelines::devour::u32::detectors as d;
    let _forced = crate::testing::ForcedCache::new(12 << 20);
    let (n, mut r) = (1u32 << 16, ARng(77));
    let shuffled = |values: u32, r: &mut ARng| {
        let mut a: Vec<u32> = (0..n).map(|i| 1_000_000 + i % values).collect();
        (1..a.len()).rev().for_each(|i| a.swap(i, r.next() as usize % (i + 1)));
        a
    };
    let sorted = |a: &[u32]| {
        let mut want = a.to_vec();
        want.sort_unstable();
        want
    };
    let once = shuffled(n, &mut r);
    let mut got = once.clone();
    assert!(!d::range_beside(&mut got, &spread(&once)) && got == once);
    assert!(!d::range_counted(&mut got, &spread(&once)) && got == once);
    assert!(d::range(&mut got, &spread(&once)) && got == sorted(&once));
    let four = shuffled(n / 4 - 1, &mut r);
    for count in [d::range, d::range_beside, d::range_counted] {
        let mut got = four.clone();
        assert!(count(&mut got, &spread(&four)) && got == sorted(&four));
    }
}

/// `range` on the traps of the counts (`adversarial::counted_traps`), caches small and large:
/// sorted when it says so, every key there and none moved otherwise; the far key is always refused.
#[test]
fn wide_range_meets_its_traps() {
    use crate::adversarial::counted_traps;
    macro_rules! check {
        ($t:ident, $width:expr) => {{
            use crate::pipelines::devour::$t::detectors as d;
            for cache in [256 << 10, 12 << 20] {
                let _small = crate::testing::ForcedCache::new(cache);
                for n in [4096, 70_000, 300_000] {
                    for (name, keys) in counted_traps(n, $width, 21) {
                        let a: Vec<$t> = keys.iter().map(|&k| k as $t).collect();
                        let mut got = a.clone();
                        let counted = d::range(&mut got, &spread(&a));
                        let what = format!("{} {} n={} cache={}", stringify!($t), name, n, cache);
                        if counted {
                            assert!(sorted_by(&got, |x| x) && same_values(&got, &a), "{}", what);
                        } else {
                            assert!(got == a, "{}: refused, keys moved", what);
                        }
                        assert!(!counted || name != "counted, one far", "{}", what);
                    }
                }
            }
        }};
    }
    check!(u32, 32);
    check!(i32, 32);
    check!(u64, 64);
    check!(i64, 64);
}
