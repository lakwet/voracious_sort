//! Tests of the key types: their bits, their order, the digits of their magnitude,
//! each type end to end.

use super::arrays::{of_narrow, Narrow, Word};
use super::digits::{Key, BUCKETS};
use super::float::{of_f32, of_f64, window, F32, F64};
use super::sized::{of_isize, of_usize};
use super::tests::{shapes, Rng};
use super::words::{of_arrays, Words};
use super::{magnitude, sort_mt_cfg, Config};
use crate::v2::pipelines::ravenous::{f32_bits, f64_bits};

/// Random bits, small numbers on both sides of 0 in every type, the types' ends; for
/// the floats: both zeros, the infinities, NaNs of both signs, subnormals, whole
/// numbers and numbers from -1 to 1.
fn bits(n: usize, seed: u64) -> Vec<u64> {
    let mut rng = Rng(seed);
    let mut all: Vec<u64> = (0..n as u64).map(|i| match (i % 8, rng.next()) {
        (0, x) => x >> (rng.next() % 64),
        (1, x) => !(x >> (rng.next() % 64)),
        (2, x) => (x as i64 as f64 / i64::MAX as f64).to_bits(),
        (3, x) => u64::from((x as i64 as f32 / i64::MAX as f32).to_bits()),
        (4, x) => (x % 1000) as f64 as u64,
        (5, x) => u64::from(((x % 1000) as f32 - 500.0).to_bits()),
        (6, x) => ((x % 1000) as f64 - 500.0).to_bits(),
        (_, x) => x,
    }).collect();
    all.extend([0, 1, u64::MAX, 1 << 63, 1 << 31, i64::MAX as u64, i32::MAX as u64]);
    all.extend([f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 5e-324].map(f64::to_bits));
    let singles = [f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN, 1e-45];
    all.extend(singles.map(|x| u64::from(x.to_bits())));
    all
}

/// `Key` against the type's own order: the bits in this order, the key back from them,
/// the digits those of the bits, the smallest and the largest.
#[test]
fn gargantua_types_bits() {
    fn check<T: Key + std::fmt::Debug>(mut keys: Vec<T>) {
        let ends = T::extremes(&keys);
        assert_eq!(T::extremes(&[]), None);
        keys.sort_unstable();
        assert_eq!(ends, Some((keys[0], keys[keys.len() - 1])));
        assert!(keys.windows(2).all(|w| (w[0] < w[1]) == (w[0].high(0) < w[1].high(0))));
        for &k in &keys {
            assert_eq!(T::from_bits(k.high(0)), k);
            for shift in 0..8 * T::BYTES as u32 {
                assert_eq!(k.high(shift), k.high(0) >> shift);
                assert_eq!(k.digit(shift) as u64, k.high(shift) % 256);
            }
        }
    }
    let bits = bits(3000, 1);
    check::<u32>(bits.iter().map(|&b| b as u32).collect());
    check::<i32>(bits.iter().map(|&b| b as i32).collect());
    check::<u64>(bits.clone());
    check::<i64>(bits.iter().map(|&b| b as i64).collect());
    check::<F32>(bits.iter().map(|&b| F32(b as u32)).collect());
    check::<F64>(bits.iter().map(|&b| F64(b)).collect());
    check::<u8>(bits.iter().map(|&b| b as u8).collect());
    check::<i8>(bits.iter().map(|&b| b as i8).collect());
    check::<u16>(bits.iter().map(|&b| b as u16).collect());
    check::<i16>(bits.iter().map(|&b| b as i16).collect());
    check::<bool>(bits.iter().map(|&b| b % 2 == 1).collect());
    check::<char>(bits.iter().map(|&b| char_of(b)).collect());
}

/// A char from random bits: ASCII, or any code point.
fn char_of(bits: u64) -> char {
    let point = if bits.is_multiple_of(3) { bits % 128 } else { bits % 0x11_0000 };
    char::from_u32(point as u32).unwrap_or('\u{10FFFF}')
}

/// The floats' keys: `total_cmp`, by every operator.
#[test]
fn gargantua_floats_order() {
    let bits = bits(60, 2);
    for (&a, &b) in bits.iter().flat_map(|a| bits.iter().map(move |b| (a, b))) {
        let want = f64::from_bits(a).total_cmp(&f64::from_bits(b));
        let (x, y) = (F64(a), F64(b));
        assert_eq!((x.cmp(&y), x.partial_cmp(&y)), (want, Some(want)));
        assert_eq!((x < y, x <= y, x > y, x >= y),
                   (want.is_lt(), want.is_le(), want.is_gt(), want.is_ge()));
        let want = f32::from_bits(a as u32).total_cmp(&f32::from_bits(b as u32));
        let (x, y) = (F32(a as u32), F32(b as u32));
        assert_eq!((x.cmp(&y), x < y, x <= y), (want, want.is_lt(), want.is_le()));
        assert_eq!((x > y, x >= y), (want.is_gt(), want.is_ge()));
    }
}

/// A digit of the magnitude over `keys`: in their order, below 256, its keys equal
/// from the bit said.
fn check_digit(mut keys: Vec<u64>, digit: impl Fn(u64) -> usize,
               equal_from: impl Fn(usize) -> u32) {
    keys.sort_unstable();
    for pair in keys.windows(2) {
        let (a, b) = (digit(pair[0]), digit(pair[1]));
        assert!(a <= b && b < BUCKETS, "{:x?}: {} {}", pair, a, b);
        if a == b {
            let bit = equal_from(a);
            let above = |k: u64| k.checked_shr(bit).unwrap_or(0);
            assert_eq!(above(pair[0]), above(pair[1]), "{:x?} digit {}", pair, a);
        }
    }
}

/// Keys of `bits` bits: every power of two and its neighbours, `offset` further, and
/// random ones over every magnitude.
fn magnitudes(bits: u32, offset: u64) -> Vec<u64> {
    let mut rng = Rng(91);
    let around = |b: u32| (0..9u64).map(move |i| (1u64 << b).wrapping_add(i).wrapping_sub(4));
    let mut keys: Vec<u64> = (0..bits).flat_map(around).collect();
    keys.extend((0..5000).map(|_| rng.next() >> (rng.next() % 64)));
    keys.extend([0, u64::MAX]);
    let negated: Vec<u64> = keys.iter().map(|k| k.wrapping_neg()).collect();
    keys.extend(negated);
    keys.iter().map(|k| k.wrapping_add(offset) & u64::MAX >> (64 - bits)).collect()
}

/// The integers' digits, unsigned and signed: small keys near 0 and near the middle.
#[test]
fn gargantua_magnitude_digit() {
    use magnitude::{signed, unsigned};
    for bits in [32, 64] {
        let middle = 1 << (bits - 1);
        for offset in [0, middle] {
            let keys = magnitudes(bits, offset);
            check_digit(keys.clone(), |k| unsigned::digit(k, bits, 1),
                        |d| unsigned::equal_from(d, bits, 1));
            check_digit(keys, |k| signed::digit(k, bits, 1), |d| signed::equal_from(d, bits, 1));
        }
        let at = |k: u64| signed::digit(middle.wrapping_add(k), bits, 1);
        assert_eq!((at(0), at(1), at(1u64.wrapping_neg()), at(2u64.wrapping_neg())),
                   (128, 129, 127, 126));
        let ends = if bits == 32 { (8, 247) } else { (2, 253) };
        assert_eq!((signed::digit(0, bits, 1), at(middle - 1)), ends);
    }
    assert_eq!((unsigned::digit(0, 64, 1), unsigned::digit(8, 32, 1)), (0, 8));
    let from = |k, bits| unsigned::equal_from(unsigned::digit(k, bits, 1), bits, 1);
    assert_eq!((from(8, 32), from(u64::MAX, 64), from(1 << 31, 32)), (0, 61, 28));
}

/// The floats' window: in order and equal from the bit said for every form, on keys that its
/// sample did not show: larger, of the other sign, infinite, not numbers.
#[test]
fn gargantua_window_digit() {
    let all = bits(4000, 3);
    let samples: [&dyn Fn(f64) -> f64; 3] = [&|x| x, &|x| x.abs(), &|x| -x.abs()];
    for near in samples {
        let mut rng = Rng(5);
        let mut unit = || near(rng.next() as i64 as f64 / i64::MAX as f64);
        let (f64s, f32s): (Vec<_>, Vec<_>) = (0..256).map(|_| unit()).map(|x| {
            (F64(x.to_bits()), F32((x as f32).to_bits()))
        }).unzip();
        let form = window::form(&f64s, 56, 1, 1, 8).expect("f64: even in the window");
        let keys = all.iter().map(|&b| f64_bits::encode(b)).chain(f64s.iter().map(|k| k.high(0)));
        check_digit(keys.collect(), |k| window::digit(k, 64, form),
                    |d| window::equal_from(d, 64, form));
        let form = window::form(&f32s, 24, 1, 1, 8).expect("f32: even in the window");
        let keys = all.iter().map(|&b| u64::from(f32_bits::encode(b as u32)));
        let keys = keys.chain(f32s.iter().map(|k| k.high(0)));
        check_digit(keys.collect(), |k| window::digit(k, 32, form),
                    |d| window::equal_from(d, 32, form));
        let mut counts = [0; BUCKETS];
        f32s.iter().for_each(|k| counts[window::digit(k.high(0), 32, form)] += 1);
        assert!(counts.iter().all(|&c| c < 256 / 8), "{:?}", counts);
    }
}

/// `window::form`: none where the first byte is as even (every exponent as likely), nor
/// without keys.
#[test]
fn gargantua_window_form() {
    let mut rng = Rng(7);
    let random: Vec<F64> = (0..256).map(|_| F64(rng.next())).collect();
    assert_eq!(window::form(&random, 56, 1, 1, 8), None);
    assert_eq!(window::form::<F64>(&[], 56, 1, 1, 8), None);
    assert_eq!(window::form(&[F32(7); 256], 24, 1, 1, 8), None);
}

/// Every type end to end: random bits, the shapes of the integers' tests around 0 and
/// around the middle, keys over many magnitudes, a sample that hides others, one thread and
/// four, small caches and those of the machine.
#[test]
fn gargantua_types_sorted() {
    fn check<T: Key + std::fmt::Debug>(name: &str, keys: Vec<T>) {
        let mut want = keys.clone();
        want.sort_unstable();
        // The production's way, then small arrays by groups in place (and its trials).
        for variant in ["a24slmgbonewA", "a24slmgboewARMEG", "a24slmgboewARMEGQ",
                        "a24slmgboewARMEGW"] {
            for t in [1, 4] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, Config::parse(variant).unwrap(), true);
                assert!(got == want, "{} {} keys, t {}, {}", name, keys.len(), t, variant);
            }
        }
    }
    fn cases(n: usize) {
        let mut inputs = shapes(n, 64, 11);
        inputs.extend(shapes(n, 32, 12));
        inputs.push(bits(n, 13));
        inputs.push(magnitudes(64, 1 << 63).into_iter().cycle().take(n).collect());
        let mut rng = Rng(15);
        let unit: Vec<f64> = (0..n).map(|_| rng.next() as i64 as f64 / i64::MAX as f64).collect();
        inputs.push(unit.iter().map(|x| x.to_bits()).collect());
        inputs.push(unit.iter().map(|x| u64::from((*x as f32).to_bits())).collect());
        inputs.push(unit.iter().map(|x| (x * 1000.0).round().to_bits()).collect());
        let sampled = crate::adversarial::magnitude_sampled(n, 64, 5);
        inputs.extend(sampled.iter().map(|(_, a)| a.iter().map(|&k| k as u64).collect()));
        let float = crate::adversarial::float_order_plant(n, 64, 5);
        inputs.extend(float.iter().map(|(_, a)| a.iter().map(|&k| k as u64).collect()));
        let grids = [32, 64].map(|width| crate::adversarial::float_grid(n, width, 5));
        inputs.extend(grids.iter().flatten().map(|(_, a)| a.iter().map(|&k| k as u64).collect()));
        for (i, input) in inputs.into_iter().enumerate() {
            let name = format!("input {i}");
            check::<i32>(&name, input.iter().map(|&b| b as i32).collect());
            check::<i64>(&name, input.iter().map(|&b| b as i64).collect());
            check::<F32>(&name, input.iter().map(|&b| F32(b as u32)).collect());
            check::<F64>(&name, input.iter().map(|&b| F64(b)).collect());
            check::<char>(&name, input.iter().map(|&b| char_of(b)).collect());
        }
    }
    cases(400_000);
    let _l2 = crate::v2::testing::ForcedCache::new(64 << 10);
    vec![0, 1, 2, 3, 1500, 100_000].into_iter().for_each(cases);
}

/// The narrow types: random keys, few and two values, one that a sample misses, sorted,
/// reversed, long plateaus; over and under the size worth several threads.
#[test]
fn gargantua_narrow_sorted() {
    fn check<T: Key + std::fmt::Debug>(of: fn(u64) -> T) {
        for n in [0, 1, 2, 1000, 700_000, 6_000_000] {
            let mut rng = Rng(n as u64);
            let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
            let few = |values: u64| random.iter().map(|k| k % values * 11).collect::<Vec<_>>();
            let mut late = few(3);
            late.iter_mut().skip(n / 2).step_by(977).for_each(|k| *k = u64::MAX);
            let plateaus = (0..n).map(|i| random[i / 9000]).collect();
            let runs = (0..n as u64).map(|i| i / 40 % 50_000).collect();
            for (i, keys) in [few(1), few(2), late, plateaus, runs, random].iter().enumerate() {
                let keys: Vec<T> = keys.iter().map(|&k| of(k)).collect();
                let mut want = keys.clone();
                want.sort_unstable();
                let reversed = want.iter().rev().copied().collect();
                for (j, keys) in vec![keys, want.clone(), reversed].into_iter().enumerate() {
                    for t in [1, 4] {
                        let mut got = keys.clone();
                        sort_mt_cfg(&mut got, t, Config::parse("a24slmgbonewA").unwrap(), true);
                        assert!(got == want, "{} keys, input {} order {} t {}", n, i, j, t);
                    }
                }
            }
        }
    }
    check(|k| k as u8);
    check(|k| k as i8);
    check(|k| k as u16);
    check(|k| k as i16);
    check(|k| k % 2 == 1);
}

/// The counts of the narrow keys: every byte value in its place, any length, the bytes
/// of `i8` and `bool` too; two values and others among them.
#[test]
fn gargantua_narrow_counts() {
    use super::dense::{count_sort, Window};
    fn check<T: Key + std::fmt::Debug>(keys: Vec<T>, window: Window, sorted: bool) {
        for t in [1, 3] {
            let (mut want, mut got) = (keys.clone(), keys.clone());
            if sorted {
                want.sort_unstable();
            }
            let done = super::crew::with(t, |crew| count_sort(&mut got, window, t, crew));
            assert_eq!(done, sorted);
            assert!(got == want, "{} keys, t {}", keys.len(), t);
        }
    }
    let bits = bits(9000, 21);
    let bytes = Window::exact(0, 255);
    for n in [1, 7, 8, 9, 256, 9000] {
        check::<u8>(bits[..n].iter().map(|&b| b as u8).collect(), bytes, true);
        check::<i8>(bits[..n].iter().map(|&b| b as i8).collect(), bytes, true);
        check::<bool>(bits[..n].iter().map(|&b| b % 2 == 0).collect(), Window::exact(0, 1), true);
        let two = |i: usize| if i.is_multiple_of(3) { 700u32 } else { 701 };
        check::<u32>((0..n).map(two).collect(), Window::exact(700, 701), true);
    }
    // One key in 100 elsewhere: aside; one in 8: said not to be.
    for (rare, sorted) in [(100, true), (8, false)] {
        let two = |i: usize| if i % rare == 1 { i as u32 } else { 5000 + i as u32 % 2 };
        check::<u32>((0..9000).map(two).collect(), Window::exact(5000, 5001), sorted);
    }
}

/// The floats' slices as keys: the same bits, sorted as `total_cmp` does.
#[test]
fn gargantua_floats_slices() {
    let bits = bits(50_000, 17);
    let mut f64s: Vec<f64> = bits.iter().map(|&b| f64::from_bits(b)).collect();
    let mut f32s: Vec<f32> = bits.iter().map(|&b| f32::from_bits(b as u32)).collect();
    let (mut want64, mut want32) = (f64s.clone(), f32s.clone());
    want64.sort_unstable_by(f64::total_cmp);
    want32.sort_unstable_by(f32::total_cmp);
    let variant = || Config::parse("a24slmgbonewA").unwrap();
    sort_mt_cfg(of_f64(&mut f64s), 4, variant(), true);
    sort_mt_cfg(of_f32(&mut f32s), 4, variant(), true);
    assert!(f64s.iter().zip(&want64).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(f32s.iter().zip(&want32).all(|(a, b)| a.to_bits() == b.to_bits()));
}

/// The sort of a part by the crate's steps: the engine given decoded keys.
#[test]
fn gargantua_floats_chain() {
    let _l2 = crate::v2::testing::ForcedCache::new(64 << 10);
    let mut keys: Vec<F64> = bits(60_000, 19).into_iter().map(F64).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    let called = std::cell::Cell::new(0);
    F64::chain_with(&mut keys, &|piece| {
        called.set(called.get() + piece.len());
        F64::leaf_sort(piece);
    });
    assert!(keys == want && called.get() > 0);
}

/// `squeeze`: places in the keys' order, a step apart, and the keys back; keys off the grid or
/// under the cut are no multiple of the step; no step without low bits in common.
#[test]
fn gargantua_squeeze() {
    use super::squeeze::Squeeze;
    fn check<T: Key + std::fmt::Debug>(bits: u32, step: u64, key: impl Fn(bool, u64) -> T) {
        let mut keys = vec![key(true, 0), key(false, 0)];
        for negative in [false, true] {
            keys.extend((100..164).map(|i| key(negative, i * step)));
        }
        keys.sort_unstable();
        let squeeze = T::squeeze(&keys);
        // The margin: a thirty-second of 63 steps.
        assert_eq!(squeeze, Squeeze { step, cut: 98 * step });
        let places: Vec<u64> = keys.iter().map(|k| k.squeezed(squeeze)).collect();
        assert!(places.windows(2).all(|w| w[0] < w[1] && (w[1] - w[0]) % step == 0));
        // 1 to 2 between a zero and the first key on each side: the margin.
        assert_eq!((places[129] - places[0]) / step, 63 + 2 + 1 + 2 + 63);
        assert!(keys.iter().zip(&places).all(|(&k, &p)| T::unsqueezed(p, squeeze, k) == k));
        for far in [1, step - 1, step, 98 * step, 100 * step + 1, 120 * step - 1] {
            let off = [false, true].map(|negative| key(negative, far).squeezed(squeeze) % step);
            assert!(off.iter().all(|&low| low != 0), "{} bits, {}", bits, far);
        }
        let none = Squeeze::default();
        assert_eq!(T::squeeze(&[key(false, step), key(true, 3)]), none);
        assert_eq!((T::squeeze(&[]), T::squeeze(&keys[64..66])), (none, none));
        let k = keys[7];
        assert_eq!((k.squeezed(none), T::unsqueezed(k.high(0), none, k)), (k.high(0), k));
    }
    check(32, 1 << 16, |negative, far| F32(u32::from(negative) << 31 | far as u32));
    check(64, 1 << 45, |negative, far| F64(u64::from(negative) << 63 | far));
    // Squeezed only when that halves the values: not whole numbers of one sign.
    let window = |keys: &[f32]| {
        let keys: Vec<F32> = keys.iter().map(|k| F32(k.to_bits())).collect();
        super::dense::Window::around(&keys).unwrap().squeeze.step > 0
    };
    assert_eq!((window(&[1.0, 2.0, 1000.0]), window(&[-1.0, 2.0, 1000.0])), (false, true));
    // The integers have none.
    assert_eq!(i32::squeeze(&[16, 32]), Squeeze::default());
}

/// `dense::Window` on a grid of floats: the sample's keys in it, a second one with the
/// small magnitudes; sorted by `mt::in_window` with keys between and under them, few.
#[test]
fn gargantua_floats_counted() {
    use super::{crew::with, dense::Window, mt::in_window};
    let n = 200_000;
    // Keys between the values are in too many places; many small ones would take a table of
    // every magnitude.
    let counted = [true, false, false, true, false];
    let cases = crate::adversarial::float_grid(n, 32, 9);
    for (i, ((name, keys), counted)) in cases.iter().zip(counted).enumerate() {
        let keys: Vec<F32> = keys.iter().map(|&k| F32(k as u32)).collect();
        let sample = super::top::sample(&keys);
        let window = Window::around(&sample).unwrap();
        assert!(window.shift == 12 && window.last < 7000, "{} {:?}", name, window);
        let (lo, hi) = F32::extremes(&keys).unwrap();
        let all = window.spanning::<F32>(super::top::Span::of(lo, hi));
        assert!((200_000..203_000).contains(&(all.last / 2)) || i == 1 || i == 2, "{:?}", all);
        for t in [1, 3] {
            let mut got = keys.clone();
            let done = with(t, |crew| in_window(&mut got, &sample, 32, crew));
            let mut want = keys.clone();
            if done {
                want.sort_unstable();
            }
            assert_eq!(done, counted, "{}", name);
            assert!(got == want, "{} t {}", name, t);
        }
    }
}

/// `words::varying`: the first word that varies and the bit it is shared from; none
/// when the keys are equal from the word asked.
#[test]
fn gargantua_words_varying() {
    use super::words::varying;
    let keys = [Words([7, 0x100, 5]), Words([7, 0x1ff, 9]), Words([7, 0x180, 5])];
    assert_eq!(varying(&keys, 0), Some((1, 8)));
    assert_eq!(varying(&keys, 1), Some((1, 8)));
    assert_eq!(varying(&keys, 2), Some((2, 4)));
    assert_eq!(varying(&keys[..1], 0), None);
    assert_eq!(varying(&[Words([1u64 << 63]), Words([0])], 0), Some((0, 64)));
    assert_eq!(varying::<2>(&[], 0), None);
}

/// `words::sort_roller` against the standard sort: random
/// words, few first words (long ties, sorted by the others), all first words equal,
/// keys in order, first words that differ only in their low bits or only in their
/// highest ones, all keys equal; one, two and three words; no key, one key, more keys
/// than a bucket in cache holds.
#[cfg(feature = "voracious_multithread")]
#[test]
fn gargantua_words_roller() {
    fn check<const N: usize>(n: usize, seed: u64) {
        let mut rng = Rng(seed);
        let mut make = |first: &mut dyn FnMut(u64, usize) -> u64, rest: u64| -> Vec<Words<N>> {
            let mut key = |i: usize| {
                let mut k = [0u64; N];
                k.iter_mut().for_each(|w| *w = rng.next() % rest);
                k[0] = first(k[0], i);
                Words(k)
            };
            (0..n).map(&mut key).collect()
        };
        let all = u64::MAX;
        let shapes = [make(&mut |_, _| 0, all), make(&mut |r, _| r % 7, all),
                      make(&mut |_, _| 42, all), make(&mut |_, i| i as u64, all),
                      make(&mut |r, _| (9 << 50) + r % 300, all),
                      make(&mut |r, _| (r % 4) << 61, 3), make(&mut |_, _| 5, 1)];
        let mut random = make(&mut |r, _| r, all);
        random.iter_mut().for_each(|k| k.0[0] = k.0[0].rotate_left(17) ^ seed);
        for (shape, keys) in shapes.iter().chain([&random]).enumerate() {
            let mut want = keys.clone();
            want.sort_unstable();
            let mut rolled = keys.clone();
            super::words::sort_roller(&mut rolled);
            assert!(rolled == want, "roller: {} words, {} keys, shape {}", N, n, shape);
        }
    }
    for n in [0, 1, 2, 33, 1000, 70_000, 300_000] {
        check::<1>(n, 91 + n as u64);
        check::<2>(n, 92 + n as u64);
        check::<3>(n, 93 + n as u64);
    }
}

/// The wide keys' digits of the magnitude, against the definition of `float` read on the
/// words: in order, equal from the bit said, every binade apart.
#[test]
fn gargantua_words_magnitude() {
    fn check<T: Wide>(signed: bool) {
        let wide = 8 * T::BYTES as u32;
        let mut keys = vec![T::of([0; 4]), T::of([u64::MAX; 4])];
        for (i, &x) in bits(3000, 41).iter().enumerate() {
            // A first bit anywhere, on both sides of 0.
            let (word, down) = (i % 4, x % 64);
            let mut words = [0, 1, 2, 3].map(|j| x.rotate_left(17 * j));
            words[word] = x >> down;
            words[..word].iter_mut().for_each(|w| *w = 0);
            keys.push(T::of(words));
            keys.push(T::of(words.map(|w| !w)));
        }
        for bit in 0..256 {
            let mut words = [0; 4];
            words[3 - bit / 64] = 1u64 << (bit % 64);
            keys.extend([T::of(words), T::of(words.map(|w| !w))]);
        }
        keys.sort_unstable();
        for pair in keys.windows(2) {
            let (a, b) = (pair[0].magnitude(1), pair[1].magnitude(1));
            assert!(a <= b && b < BUCKETS, "{:x?}: {} {}", pair, a, b);
            assert!(a < b || pair[0].apart(pair[1]) <= T::equal_from(a, 1), "{:x?} {}", pair, a);
        }
        let mut digits: Vec<usize> = keys.iter().map(|k| k.magnitude(1)).collect();
        digits.dedup();
        // At least a digit for every place of the first bit.
        let places = if signed { 2 * (wide - 1) } else { wide } as usize;
        assert!(digits.len() >= places, "{} digits of {} bits", digits.len(), wide);
    }
    check::<u128>(false);
    check::<i128>(true);
    check::<Words<2>>(false);
    check::<Words<3>>(false);
    check::<Words<4>>(false);
}

/// The two passes on groups whose keys differ far under the bit known: the window of 64
/// bits brought down there.
#[test]
fn gargantua_words_window() {
    use super::known::{Passes, Scratch, Way};
    let mut rng = Rng(43);
    let n = 20_000;
    let mut scratch = Scratch::<u128>::new();
    for (under, over, base) in [(40, 0, 0), (64, 0, 0), (30, 70, 56), (100, 0, 56), (10, 100, 46)] {
        let mut any = || u128::from(rng.next()) << 64 | u128::from(rng.next());
        let keys: Vec<u128> = (0..n).map(|_| 5 << 122 | (any() >> (128 - under)) << over).collect();
        let mut passes = Passes::<u128>::new(n, 120, &mut scratch.counted).unwrap();
        passes.count(&keys);
        assert_eq!(passes.way(), Way::Look, "{} bits over {}", under, over);
        let varying = passes.varying(|f| f(&keys));
        let want = (((1u128 << under) - 1) << over >> base) as u64;
        assert_eq!(varying, want, "{} bits over {}", under, over);
        assert!(passes.place(varying));
    }
}

/// The keys of several words as 256 bits, the low ones last.
trait Wide: Key + std::fmt::Debug {
    fn of(words: [u64; 4]) -> Self;
    /// Its words, the first one the most significant, in the keys' order.
    fn words(self) -> Vec<u64>;
}

impl Wide for u128 {
    fn of(words: [u64; 4]) -> Self { u128::from(words[2]) << 64 | u128::from(words[3]) }
    fn words(self) -> Vec<u64> { vec![(self >> 64) as u64, self as u64] }
}

impl Wide for i128 {
    fn of(words: [u64; 4]) -> Self { u128::of(words) as i128 }
    fn words(self) -> Vec<u64> { (self as u128 ^ 1 << 127).words() }
}

impl<const N: usize> Wide for Words<N> {
    fn of(words: [u64; 4]) -> Self { Words(std::array::from_fn(|i| words[4 - N + i])) }
    fn words(self) -> Vec<u64> { self.0.to_vec() }
}

/// `Key` for the keys of several words, against a bit after bit reading: the order, the 64
/// bits from any one up, the bit from which two keys are equal, the last word replaced.
#[test]
fn gargantua_words_bits() {
    fn check<T: Wide>() {
        let wide = 64 * T::default().words().len() as u32;
        assert_eq!(8 * T::BYTES as u32, wide);
        let random = bits(400, 1);
        let few = |i: usize| [0, 1, u64::MAX, 1 << 63, random[i]][random[i + 1] as usize % 5];
        let key = |i: usize| T::of([0, 7, 31, 64].map(|j| few(i + j)));
        let mut keys: Vec<T> = (0..300).map(key).collect();
        let bit = |k: T, b: u32| {
            let words = k.words();
            let word = words.len() - 1 - (b / 64) as usize;
            words[word] >> (b % 64) & 1
        };
        assert_eq!(T::extremes(&[]), None);
        let ends = keys.iter().min().copied().zip(keys.iter().max().copied());
        assert_eq!(T::extremes(&keys), ends);
        for (&a, &b) in keys.iter().zip(&keys[1..]) {
            let (x, y) = (a.words(), b.words());
            assert_eq!((a.cmp(&b), a.partial_cmp(&b)), (x.cmp(&y), Some(x.cmp(&y))));
            assert_eq!((a < b, a <= b, a > b, a >= b), (x < y, x <= y, x > y, x >= y));
            assert_eq!((a == b, a <= a, a < a), (x == y, true, false));
            let differ = (0..wide).rev().find(|&i| bit(a, i) != bit(b, i));
            assert_eq!((a.apart(b), a.apart(a)), (differ.map_or(0, |i| i + 1), 0));
            let low = a.with_low(5).words();
            assert_eq!(low.split_last(), Some((&5, &x[..x.len() - 1])));
            assert_eq!(a.mixed() == b.mixed(), a == b);
            assert_eq!(T::from_bits(b.high(0)).high(0), b.high(0));
        }
        for &k in keys.iter().take(40) {
            for shift in 0..wide {
                let want = (0..64).filter(|i| shift + i < wide)
                    .fold(0, |high, i| high | bit(k, shift + i) << i);
                assert_eq!((k.high(shift), k.digit(shift) as u64), (want, want % 256));
            }
        }
        keys.sort_unstable();
        let words: Vec<_> = keys.iter().map(|k| k.words()).collect();
        assert!(words.is_sorted());
    }
    check::<u128>();
    check::<i128>();
    check::<Words<2>>();
    check::<Words<3>>();
    check::<Words<4>>();
    assert_eq!((u64::apart(5, 5), u64::apart(4, 5), u32::apart(0, 1 << 31)), (0, 1, 32));
}

/// The span and the digit of keys of several words: the lowest one that covers them,
/// wherever they differ; every value of the span only when the last 64 bits hold it.
#[test]
fn gargantua_words_span() {
    use super::{crew::with, dense::Window, top::{span, Digit}};
    let mut rng = Rng(31);
    for from in 0..192u32 {
        // Two keys, equal but for a few values of the digit at `from`.
        let word = 3 - (from / 64) as usize;
        let key = |by: u64, low: u64| {
            let mut words = [0x5A5A, u64::MAX - 5, 77, 9];
            words[word] = by << (from % 64);
            words[word + 1..].iter_mut().for_each(|w| *w = low);
            Words(words)
        };
        // The values that fit in the word over the bit `from`.
        let values = (u64::MAX >> (from % 64)).min(200);
        let mut keys: Vec<_> = (0..500).map(|_| key(rng.next() % values, rng.next())).collect();
        keys.extend([key(0, 0), key(values, u64::MAX)]);
        let got = with(2, |crew| span(&keys, 256, crew)).expect("keys");
        assert_eq!(Window::all(got).is_some(), from < 64, "{:?}", got);
        let Digit { shift, first } = Digit::of_span(got).expect("a digit");
        assert!(shift <= from, "{} {:?}", from, got);
        keys.sort_unstable();
        let place = |k: &Words<4>| (k.digit(shift) + 256 - first) % 256;
        assert!(keys.is_sorted_by_key(place), "from {} {:?}", from, got);
        let spread = place(&keys[keys.len() - 1]) - place(&keys[0]);
        assert!(spread >= 127 || shift == 0, "from {} spread {}", from, spread);
    }
    let equal = vec![Words([1, 2, 3, 4]); 300];
    let got = with(2, |crew| span(&equal, 256, crew)).expect("keys");
    assert_eq!((got.lo, got.hi, Digit::of_span(got)), (4, 4, None));
    // The window over a sample stays with the keys of one word.
    assert!(Window::around(&equal).is_none() && Window::around(&[3u64, 5]).is_some());
}

/// Keys of several words end to end: their adversaries, the integers' shapes in the last
/// word, in the first one, in both; 1 and 4 threads, small caches and the machine's.
#[test]
fn gargantua_words_sorted() {
    fn check<T: Wide>(name: &str, keys: &[[u64; 4]]) {
        let keys: Vec<T> = keys.iter().map(|&words| T::of(words)).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        // The production's way, then small arrays by groups in place (and its trials).
        for variant in ["a24slmgbonewA", "a24slmgboewARMEG", "a24slmgboewARMEGQ",
                        "a24slmgboewARMEGW"] {
            for t in [1, 4] {
                let mut got = keys.clone();
                sort_mt_cfg(&mut got, t, Config::parse(variant).unwrap(), true);
                assert!(got == want, "{} {} keys, t {}, {}", name, keys.len(), t, variant);
            }
        }
    }
    fn cases(n: usize) {
        let mut inputs = crate::adversarial::far_words(n, 3);
        for keys in shapes(n, 64, 11) {
            let last = keys.last().copied().unwrap_or(0);
            inputs.push(("last", keys.iter().map(|&k| [0, 0, 1, k]).collect()));
            inputs.push(("first", keys.iter().map(|&k| [k, 0, k, 6]).collect()));
            inputs.push(("both", keys.iter().map(|&k| [k, last, k % 100, k]).collect()));
        }
        let wide = crate::adversarial::halves_apart(n, 128, 64, 7);
        let halves = wide.iter().map(|&k| [0, 0, (k >> 64) as u64, k as u64]);
        inputs.push(("halves", halves.collect()));
        for (name, keys) in &inputs {
            check::<u128>(name, keys);
            check::<i128>(name, keys);
            check::<Words<2>>(name, keys);
            check::<Words<3>>(name, keys);
            check::<Words<4>>(name, keys);
        }
    }
    cases(300_000);
    let _l2 = crate::v2::testing::ForcedCache::new(64 << 10);
    vec![0, 1, 2, 3, 1500, 60_000].into_iter().for_each(cases);
}

/// The arrays as keys, the leaves' sort, the steps before the engine: called on disorder
/// only.
#[test]
fn miri_gargantua_words() {
    let random = bits(200, 9);
    let mut keys: Vec<[u64; 2]> = random.windows(2).map(|w| [w[0] % 9, w[1]]).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    Words::leaf_sort(of_arrays(&mut keys));
    assert_eq!(keys, want);
    Words::chain_with(of_arrays(&mut keys), &|_| panic!("in order"));
    keys.reverse();
    Words::chain_with(of_arrays(&mut keys), &|piece| piece.sort_unstable());
    assert_eq!(keys, want);
    let mut wide: Vec<i128> = random.iter().map(|&k| i128::of([0, 0, k, k])).collect();
    i128::leaf_sort(&mut wide);
    assert!(wide.is_sorted());
}

/// The casts of the types: bytes read eight at a time, chars as code points, floats as keys,
/// each with the crate's steps around an engine.
#[test]
fn miri_gargantua_types() {
    use super::dense::{count_sort, Window};
    fn chain<T: Key + std::fmt::Debug>(mut keys: Vec<T>) {
        let mut want = keys.clone();
        want.sort_unstable();
        T::chain_with(&mut keys, &|piece| piece.sort_unstable());
        assert_eq!(keys, want);
    }
    let bits = bits(150, 5);
    let mut bytes: Vec<i8> = bits.iter().map(|&b| b as i8).collect();
    assert!(super::crew::with(2, |c| count_sort(&mut bytes, Window::exact(0, 255), 2, c)));
    assert!(bytes.is_sorted());
    chain::<char>(bits.iter().map(|&b| char_of(b)).collect());
    let mut floats: Vec<f32> = bits.iter().map(|&b| f32::from_bits(b as u32)).collect();
    chain::<F32>(super::float::of_f32(&mut floats).to_vec());
    let mut floats: Vec<f64> = bits.iter().map(|&b| f64::from_bits(b)).collect();
    F64::leaf_sort(super::float::of_f64(&mut floats));
    assert!(floats.is_sorted_by(|a, b| a.total_cmp(b).is_le()));
}

/// `sized`: the pointer-sized integers are read as the integers of their width, value
/// for value, and sorted as such on one thread and on several, at the sizes next to the
/// engine's small limits.
#[test]
fn gargantua_sized() {
    let bits = bits(3000, 7);
    let mut unsigned: Vec<usize> = bits.iter().map(|&b| b as usize).collect();
    let mut signed: Vec<isize> = bits.iter().map(|&b| b as isize).collect();
    let (u, i) = (unsigned.clone(), signed.clone());
    assert!(of_usize(&mut unsigned).iter().zip(&u).all(|(&a, &b)| a as usize == b));
    assert!(of_isize(&mut signed).iter().zip(&i).all(|(&a, &b)| a as isize == b));
    assert_eq!(of_usize(&mut []).len() + of_isize(&mut []).len(), 0);
    for (n, t) in [(0, 2), (1, 2), (2, 1), (33, 3), (3000, 1), (3000, 4), (200_000, 4)] {
        let mut rng = Rng(n as u64 + 11);
        let key = |j: usize| bits[j % bits.len()] as usize ^ rng.next() as usize >> (j % 64);
        let a: Vec<usize> = (0..n).map(key).collect();
        let b: Vec<isize> = a.iter().map(|&x| x as isize).collect();
        let (mut want_a, mut want_b) = (a.clone(), b.clone());
        want_a.sort_unstable();
        want_b.sort_unstable();
        for cfg in [Config::DEFAULT, Config::parse("a24slmgbonewA").unwrap()] {
            let (mut a, mut b) = (a.clone(), b.clone());
            sort_mt_cfg(of_usize(&mut a), t, cfg, true);
            sort_mt_cfg(of_isize(&mut b), t, cfg, true);
            assert!(a == want_a && b == want_b, "n {} t {}", n, t);
        }
    }
}

/// The arrays of narrow words tested: every word width, lengths on both sides of 64, 128
/// and 256 bits, and odd ones.
macro_rules! narrow_cases {
    ($check:ident) => {
        $check::<u8, 1>(); $check::<u8, 2>(); $check::<u8, 3>(); $check::<u8, 4>();
        $check::<u8, 7>(); $check::<u8, 8>(); $check::<u8, 9>(); $check::<u8, 16>();
        $check::<u8, 33>(); $check::<u16, 1>(); $check::<u16, 2>(); $check::<u16, 3>();
        $check::<u16, 4>(); $check::<u16, 5>(); $check::<u16, 17>(); $check::<u32, 1>();
        $check::<u32, 2>(); $check::<u32, 3>(); $check::<u32, 4>(); $check::<u32, 8>();
        $check::<u32, 9>();
    };
}

/// `Key` for the arrays of narrow words, against a bit after bit reading: the order, the
/// 64 bits from any one up, the bit from which two keys are equal, the low 64 bits
/// replaced, the digit of the magnitude in order and equal from the bit said.
#[test]
fn gargantua_arrays_bits() {
    fn check<W: Word, const N: usize>() {
        let wide = W::BITS * N as u32;
        assert_eq!(8 * Narrow::<W, N>::BYTES as u32, wide);
        let random = bits(400, 3);
        let top = 1 << (W::BITS - 1);
        let few = |i: usize| [0, 1, u64::MAX, top, random[i]][random[i + 1] as usize % 5];
        let word = |i: usize| W::low(few(i % 390));
        let key = |i: usize| Narrow::<W, N>(std::array::from_fn(|j| word(i + 7 * j)));
        let mut keys: Vec<_> = (0..300).map(key).collect();
        let bit = |k: Narrow<W, N>, b: u32| {
            k.0[N - 1 - (b / W::BITS) as usize].wide() >> (b % W::BITS) & 1
        };
        let from = |k: Narrow<W, N>, shift: u32| {
            (0..64).filter(|i| shift + i < wide).fold(0, |high, i| high | bit(k, shift + i) << i)
        };
        assert_eq!(Narrow::<W, N>::extremes(&[]), None);
        let ends = keys.iter().min().copied().zip(keys.iter().max().copied());
        assert_eq!(Narrow::extremes(&keys), ends);
        for (&a, &b) in keys.iter().zip(&keys[1..]) {
            let (x, y) = (a.0, b.0);
            assert_eq!((a.cmp(&b), a.partial_cmp(&b)), (x.cmp(&y), Some(x.cmp(&y))));
            assert_eq!((a < b, a <= b, a > b, a >= b), (x < y, x <= y, x > y, x >= y));
            assert_eq!((a == b, a <= a, a < a), (x == y, true, false));
            let differ = (0..wide).rev().find(|&i| bit(a, i) != bit(b, i));
            assert_eq!((a.apart(b), a.apart(a)), (differ.map_or(0, |i| i + 1), 0));
            let low = a.with_low(5);
            assert_eq!(from(low, 0), 5 & from(Narrow([W::low(u64::MAX); N]), 0));
            assert!((64..wide).all(|i| bit(low, i) == bit(a, i)));
            assert_eq!(a.mixed() == b.mixed(), a == b);
            assert_eq!(Narrow::<W, N>::from_bits(b.high(0)).high(0), b.high(0));
        }
        for &k in keys.iter().take(40) {
            for shift in 0..wide {
                let want = from(k, shift);
                assert_eq!((k.high(shift), k.digit(shift) as u64), (want, want % 256));
            }
        }
        // A first bit at every place, with ones and with zeros under it.
        for b in 0..wide {
            let one = |ones: bool| {
                let at = |j: usize| match (N - 1 - j) as u32 * W::BITS {
                    low if low > b => 0,
                    low if low + W::BITS <= b => u64::from(ones) * u64::MAX,
                    low => (1u64 << (b - low)) | (u64::from(ones) * ((1u64 << (b - low)) - 1)),
                };
                Narrow::<W, N>(std::array::from_fn(|j| W::low(at(j))))
            };
            keys.extend([one(false), one(true)]);
        }
        keys.sort_unstable();
        assert!(keys.iter().map(|k| k.0).collect::<Vec<_>>().is_sorted());
        for pair in keys.windows(2) {
            let (a, b) = (pair[0].magnitude(1), pair[1].magnitude(1));
            assert!(a <= b && b < BUCKETS, "{:x?}: {} {}", pair, a, b);
            let equal = Narrow::<W, N>::equal_from(a, 1);
            assert!(a < b || pair[0].apart(pair[1]) <= equal, "{:x?} {}", pair, a);
        }
    }
    narrow_cases!(check);
}

/// Arrays of narrow words end to end, on 1 and 4 threads, against the standard sort: the
/// integers' shapes in the last words, in the first ones, in all of them; the sizes next
/// to the small limits, small caches and the machine's.
#[test]
fn gargantua_arrays_sorted() {
    fn check<W: Word, const N: usize>() {
        fn sorted<W: Word, const N: usize>(name: &str, keys: &[[W; N]]) {
            let mut want = keys.to_vec();
            want.sort_unstable();
            for (t, cfg) in [(1, "a"), (4, "a"), (1, "a24slmgbonewA"), (4, "a24slmgbonewA")] {
                let mut got = keys.to_vec();
                sort_mt_cfg(of_narrow(&mut got), t, Config::parse(cfg).unwrap(), true);
                assert!(got == want, "{} {} keys of {} bytes, t {} {}", name, keys.len(),
                        size_of::<[W; N]>(), t, cfg);
            }
        }
        // The words of `k`, the low ones last, under words all equal to `over`.
        let last = |k: u64, over: u64| -> [W; N] {
            std::array::from_fn(|j| match (N - 1 - j) as u32 * W::BITS {
                low if low < 64 => W::low(k >> low),
                _ => W::low(over),
            })
        };
        let first = |k: u64| -> [W; N] {
            std::array::from_fn(|j| match j as u32 * W::BITS {
                up if up < 64 => W::low(k >> (64 - W::BITS - up)),
                _ => W::low(6),
            })
        };
        for n in [0, 1, 2, 3, 70, 1500, 40_000] {
            for (i, keys) in shapes(n, 64, 13).into_iter().enumerate() {
                if n == 40_000 && i % 4 != N % 4 {
                    continue;
                }
                sorted("last", &keys.iter().map(|&k| last(k, 1)).collect::<Vec<_>>());
                sorted("first", &keys.iter().map(|&k| first(k)).collect::<Vec<_>>());
                sorted("both", &keys.iter().map(|&k| last(k, k % 3)).collect::<Vec<_>>());
            }
        }
    }
    narrow_cases!(check);
    let _l2 = crate::v2::testing::ForcedCache::new(64 << 10);
    check::<u8, 3>();
    check::<u16, 4>();
    check::<u32, 3>();
}
