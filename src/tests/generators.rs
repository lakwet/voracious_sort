//! The generator lists themselves: each distribution once per list (the
//! benchmark files key their rows by its name), labels in the common format,
//! and the shapes the f64 generators promise.

use crate::generators as g;

type Gens<T> = Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>;

fn check_names<T>(label: &str, gens: Gens<T>) {
    let mut seen = std::collections::HashSet::new();
    for (_, name) in gens {
        assert!(seen.insert(name), "{}: {} listed twice", label, name);
        assert!(
            name.len() >= 15 && name.starts_with("-- ") && name.ends_with(':'),
            "{}: label {:?} not in the format \"-- <name, 11 chars at least>:\"",
            label,
            name
        );
    }
}

#[test]
fn float_lists_have_each_distribution_once() {
    check_names("f32", g::float_32::generators_f32());
    check_names("f64", g::float_64::generators_f64());
}

#[test]
fn f32_up_keeps_the_low_mantissa_bits_zero() {
    let keys = g::float_64::helper_random_array_f32_up_f64(10_000);
    assert!(keys.iter().all(|k| k.to_bits() & ((1u64 << 29) - 1) == 0));
    assert!(keys.iter().all(|&k| (k as f32) as f64 == k));
    assert!(keys.iter().any(|&k| k < 0.0) && keys.iter().any(|&k| k > 0.0));
}

#[test]
fn int53_keys_are_exact_integers_below_2_pow_53() {
    let keys = g::float_64::helper_random_array_int53_f64(10_000);
    let max = (1u64 << 53) as f64;
    assert!(keys.iter().all(|&k| k >= 0.0 && k < max && k.fract() == 0.0));
    assert!(keys.iter().any(|&k| k > u32::MAX as f64));
}

#[test]
fn epoch_ms_keys_are_whole_milliseconds_of_one_year() {
    let keys = g::float_64::helper_random_array_epoch_ms_f64(10_000);
    let (start, year) = (1.7e12, 365.0 * 24.0 * 3600.0 * 1000.0);
    assert!(keys.iter().all(|&k| k >= start && k < start + year && k.fract() == 0.0));
    assert!(keys.windows(2).any(|w| w[0] > w[1]));
}

/// The ordered generators of both signs: keys of both signs (negatives only
/// for Asc -), and the shape each promises in the floats' order, checked on
/// f32 and f64 at sizes where every disturbance exists.
#[test]
fn signed_ordered_generators_cross_zero() {
    use crate::generators::float_extra::{extra_f32 as a, extra_f64 as b};
    fn check<T: Copy + PartialOrd + Default + std::fmt::Debug>(
        name: &str,
        v: &[T],
        cmp: impl Fn(&T, &T) -> std::cmp::Ordering,
    ) {
        let n = v.len();
        let zero = T::default();
        let neg = v.iter().filter(|&&x| x < zero).count();
        if name == "asc_negative" {
            assert_eq!(neg, n, "{}", name);
        } else {
            assert!(neg > 0 && neg < n, "{}: {} negatives of {}", name, neg, n);
        }
        let falls = v.windows(2).filter(|w| cmp(&w[0], &w[1]).is_gt()).count();
        let rises = v.windows(2).filter(|w| cmp(&w[0], &w[1]).is_lt()).count();
        let log = n.ilog2() as usize;
        match name {
            "front" | "middle" => assert_eq!(falls, 1, "{}", name),
            "almost" => assert!(falls <= 2 * log && falls > 0, "{}: {}", name, falls),
            "almost_desc" => assert!(rises <= 2 * log && rises > 0, "{}: {}", name, rises),
            "organ" => {
                let peak = (0..n).max_by(|&i, &j| cmp(&v[i], &v[j])).unwrap();
                assert!(v[..=peak].windows(2).all(|w| cmp(&w[0], &w[1]).is_le()), "{}", name);
                assert!(v[peak..].windows(2).all(|w| cmp(&w[0], &w[1]).is_ge()), "{}", name);
            },
            "saw" => assert!(falls >= log / 2 && falls <= 2 * log, "{}: {}", name, falls),
            "asc_tail" => {
                let cut = n * 9 / 10;
                assert!(v[..cut].windows(2).all(|w| cmp(&w[0], &w[1]).is_le()), "{}", name)
            },
            _ => assert_eq!(falls, 0, "{}", name),
        }
    }
    for n in [1000usize, 65_536] {
        let gens32: [(&str, fn(usize) -> Vec<f32>); 8] = [
            ("front", a::front_signed),
            ("middle", a::middle_signed),
            ("almost", a::almost_signed),
            ("almost_desc", a::almost_desc_signed),
            ("organ", a::organ_signed),
            ("saw", a::saw_signed),
            ("asc_tail", a::asc_tail_signed),
            ("asc_negative", a::asc_negative),
        ];
        for (name, g) in gens32 {
            check(name, &g(n), |x: &f32, y: &f32| x.total_cmp(y));
        }
        let gens64: [(&str, fn(usize) -> Vec<f64>); 8] = [
            ("front", b::front_signed),
            ("middle", b::middle_signed),
            ("almost", b::almost_signed),
            ("almost_desc", b::almost_desc_signed),
            ("organ", b::organ_signed),
            ("saw", b::saw_signed),
            ("asc_tail", b::asc_tail_signed),
            ("asc_negative", b::asc_negative),
        ];
        for (name, g) in gens64 {
            check(name, &g(n), |x: &f64, y: &f64| x.total_cmp(y));
        }
    }
    for v in [b::bimodal_tight(10_000)] {
        let mut d: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
        d.sort_unstable();
        d.dedup();
        assert!(d.len() > 1000 && d.len() <= 2000, "bimodal tight: {} distinct", d.len());
        assert!(v.iter().any(|&x| x < 0.0) && v.iter().any(|&x| x > 0.0));
    }
    let v = a::bimodal_tight(10_000);
    assert!(v.iter().any(|&x| x < 0.0) && v.iter().any(|&x| x > 0.0));
    for n in [0usize, 1, 2, 3] {
        assert_eq!(a::saw_signed(n).len(), n);
        assert_eq!(b::organ_signed(n).len(), n);
        assert_eq!(b::front_signed(n).len(), n);
        assert_eq!(a::asc_tail_signed(n).len(), n);
    }
}

/// The signed lists, each distribution once with the ordered shapes of both
/// signs appended; those shapes cross zero (negatives only for Asc -) and
/// keep their order: sorted, reversed, one or log2(n) disturbances, a pipe
/// organ, saw teeth, a random tail.
#[test]
fn signed_cross_generators() {
    use crate::generators::signed_cross as c;
    check_names("i8", g::signed_i8::generators_i8());
    check_names("i16", g::signed_i16::generators_i16());
    check_names("i32", g::signed_i32::generators_i32());
    check_names("i64", g::signed_i64::generators_i64());
    fn check<T: Ord + Copy + Default + std::fmt::Debug>(gens: Gens<T>, n: usize) {
        let zero = T::default();
        let log = n.ilog2() as usize;
        for (gen, name) in gens {
            let v = gen(n);
            assert_eq!(v.len(), n, "{}", name);
            let neg = v.iter().filter(|&&x| x < zero).count();
            let falls = v.windows(2).filter(|w| w[0] > w[1]).count();
            let rises = v.windows(2).filter(|w| w[0] < w[1]).count();
            if name.starts_with("-- Asc -") {
                assert_eq!(neg, n, "{}", name);
            } else {
                assert!(neg > 0 && neg < n, "{}: {} negatives", name, neg);
            }
            match name.trim_start_matches("-- ").split(' ').next().unwrap() {
                "Asc" => assert_eq!(falls, 0, "{}", name),
                "Desc" => assert_eq!(rises, 0, "{}", name),
                "Front" | "Middle" => assert!(falls <= 1, "{}", name),
                "Almost" => assert!(falls <= 2 * log, "{}: {}", name, falls),
                "AlmDesc" => assert!(rises <= 2 * log, "{}: {}", name, rises),
                "Organ" => {
                    let peak = (0..n).max_by_key(|&i| v[i]).unwrap();
                    assert!(v[..=peak].windows(2).all(|w| w[0] <= w[1]), "{}", name);
                    assert!(v[peak..].windows(2).all(|w| w[0] >= w[1]), "{}", name);
                },
                "Saw" => assert!(falls <= 2 * log, "{}: {}", name, falls),
                "AscTail" => {
                    assert!(v[..n * 9 / 10].windows(2).all(|w| w[0] <= w[1]), "{}", name)
                },
                other => panic!("unexpected {}", other),
            }
        }
    }
    for n in [1000usize, 65_536] {
        check(c::cross_i8::generators(), n);
        check(c::cross_i16::generators(), n);
        check(c::cross_i32::generators(), n);
        check(c::cross_i64::generators(), n);
    }
    for n in [0usize, 1, 2, 3] {
        assert_eq!(c::cross_i32::saw(n).len(), n);
        assert_eq!(c::cross_i64::organ(n).len(), n);
        assert_eq!(c::cross_i8::front(n).len(), n);
        assert_eq!(c::cross_i16::asc_tail(n).len(), n);
    }
}

/// The arrays of a fixed length: what each shape promises, on integers and floats; the same
/// arrays at each call.
#[test]
fn arrays_shapes() {
    use crate::generators::arrays::{made, order, Element, SHAPES};
    let n = 20_000;
    fn all<E: Element>(shape: &str, n: usize) -> Vec<[E; 3]> {
        (0..n).map(|i| made(shape, i, n)).collect()
    }
    let falls = |v: &[[u64; 3]]| v.windows(2).filter(|w| w[0] > w[1]).count();
    let firsts = |v: &[[u64; 3]]| {
        let mut firsts: Vec<u64> = v.iter().map(|a| a[0]).collect();
        firsts.sort_unstable();
        // How many there are, and how many arrays the most frequent one is in.
        let runs = firsts.chunk_by(|a, b| a == b).map(<[u64]>::len);
        (runs.clone().count(), runs.max().unwrap())
    };
    for shape in SHAPES {
        let v = all::<u64>(shape, n);
        assert_eq!(v, all::<u64>(shape, n), "{}", shape);
        let (values, most) = firsts(&v);
        let right = match shape {
            "Unif" => values == n,
            "First_100" | "Small_100" => values == 100 && most < n / 50,
            "Last" => values == 1 && v.iter().all(|a| a[1] == 7),
            "Almost" => (1..n / 40).contains(&falls(&v)),
            "Equal" => v.iter().all(|a| *a == v[0]),
            "Sorted" => v.is_sorted() && values > 100,
            "Reversed" => v.iter().rev().is_sorted() && values > 100,
            "Events" => most > n / 20 && v.windows(2).all(|w| w[0][1] < w[1][1]),
            "Edges" => most > n / 20 && values > n / 40,
            "Log" => values > n / 10 && v.windows(2).all(|w| w[0][0] <= w[1][0] + 8),
            "Points" | "Normal" => values > n / 4,
            "Dates" => values == 26 && v.iter().all(|a| a[1] <= 12 && a[2] <= 28),
            "Linked" => v.iter().all(|a| a[1] - a[0] < 16 && a[2] - a[0] < 16),
            "Prefix" => values > 100 && most > n / 20,
            "Counts" => v.iter().filter(|a| a[0] == 0 && a[1] == 0).count() > n * 9 / 10,
            _ => false,
        };
        assert!(
            right,
            "{}: {} first values, one of them in {}, {} falls",
            shape,
            values,
            most,
            falls(&v)
        );
    }
    // Both signs, and an order that agrees with the floats'.
    for shape in ["Points", "Normal"] {
        let (v, w) = (all::<f64>(shape, n), all::<i64>(shape, n));
        let below = v.iter().filter(|a| a[0] < 0.0).count();
        assert!((n / 5..n * 4 / 5).contains(&below), "{}: {} below 0", shape, below);
        assert!(w.iter().zip(&v).all(|(a, b)| (a[0] as f64 / 1000.0 - b[0]).abs() < 0.01));
        let narrow = all::<u8>(shape, n);
        assert!(narrow.iter().any(|a| a[0] < 128) && narrow.iter().any(|a| a[0] >= 128));
    }
    assert!(order(&[0.0f32, -0.0], &[0.0, 0.0]).is_lt() && order(&[1u8, 2], &[1, 2]).is_eq());
}
