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
