//! The groups of the small arrays (`light::sort_grouped`) sorted by the vectorised quicksort
//! (`vquick`, `vquick64`) when their keys are integers or floats of 32 or 64 bits and the CPU
//! has its instructions: in place, with no buffer as large as the group.
//!
//! Trial (dev builds, variant letter `Q`): the gathered buckets of the split through slots.

use super::digits::Key;
use super::float::F32;
use super::float::F64;
#[cfg(any(test, feature = "voracious_multithread"))] use crate::cache::FRESH_BUFFER;
use crate::engines::{vquick, vquick64};
use std::any::TypeId;

/// Sorts a group: by the vectorised quicksort where the CPU runs it, the others by
/// `Key::leaf_sort`. 32-bit integers and floats: 0.90 to 0.97 of the crate's sort's time in the
/// groups of 100k to 1M keys (Ryzen 9 3950X), 0.70 to 0.90 (Core Ultra 185H). 64-bit ones: from
/// the groups for which the crate's sort takes a buffer of fresh pages (`FRESH_BUFFER`), 0.6 to
/// 0.85 of its time in the arrays of 300 000 to 2 million keys (Ryzen 9 3950X, 16 threads, fresh
/// pages); slower under it.
#[cfg(any(test, feature = "voracious_multithread"))]
pub(super) fn group<T: Key>(keys: &mut [T]) {
    let vectors = vquick::available() && narrow(T::plain(keys))
        || size_of_val(keys) >= FRESH_BUFFER && vquick64::available() && wide(T::plain(keys));
    if !vectors {
        T::leaf_sort(keys)
    }
}

/// Whether `group` sorts keys `T` by the vectorised quicksort on this CPU.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn vectorised<T: Key>() -> bool {
    let narrow = [TypeId::of::<u32>(), TypeId::of::<i32>(), TypeId::of::<F32>()];
    vquick::available() && narrow.contains(&TypeId::of::<T>())
}

/// Sorts `keys` by `vquick` if they are 32-bit integers or floats, and says so.
fn narrow<T: Key>(keys: &mut [T]) -> bool {
    let is = |other: TypeId| TypeId::of::<T>() == other;
    let flip = match (is(TypeId::of::<u32>()), is(TypeId::of::<i32>())) {
        (true, _) => Some(0),
        (_, true) => Some(1 << 31),
        _ if is(TypeId::of::<F32>()) => None,
        _ => return false,
    };
    // SAFETY: `T` is one of the three types above: transparent 32-bit integers, of which
    // every bit pattern is a value; same borrow.
    let bits = unsafe { &mut *(keys as *mut [T] as *mut [u32]) };
    match flip {
        Some(flip) => vquick::sort(bits, flip),
        None => vquick::sort_floats(bits),
    }
    true
}

/// Sorts `keys` by `vquick64` if they are 64-bit integers or floats, and says so.
fn wide<T: Key>(keys: &mut [T]) -> bool {
    let is = |other: TypeId| TypeId::of::<T>() == other;
    let flip = match (is(TypeId::of::<u64>()), is(TypeId::of::<i64>())) {
        (true, _) => Some(0),
        (_, true) => Some(1 << 63),
        _ if is(TypeId::of::<F64>()) => None,
        _ => return false,
    };
    // SAFETY: `T` is one of the three types above: transparent 64-bit integers, of which
    // every bit pattern is a value; same borrow.
    let bits = unsafe { &mut *(keys as *mut [T] as *mut [u64]) };
    match flip {
        Some(flip) => vquick64::sort(bits, flip),
        None => vquick64::sort_floats(bits),
    }
    true
}

/// Trial: sorts `keys`: by the vectorised quicksort when they are 32-bit or 64-bit integers or
/// floats (split on their magnitude or not), by `Key::leaf_sort` otherwise.
#[cfg(any(test, feature = "ab"))]
pub(super) fn sort<T: Key>(keys: &mut [T]) {
    let keys = T::plain(keys);
    if !narrow(keys) && !wide(keys) {
        T::Plain::leaf_sort(keys)
    }
}

#[cfg(test)]
mod tests {
    /// `group` and `sort` on each of the four integer types (their own order), on the floats (the
    /// total order), on keys split on their magnitude and on another key type (the
    /// crate's sort): against the standard sort.
    #[test]
    fn gargantua_quick_sorts_each_type() {
        let mut seed = 91u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed >> 11
        };
        for n in [0, 1, 300, 5000, super::FRESH_BUFFER / 8 + 1] {
            let draws: Vec<u64> =
                (0..n).map(|_| next().wrapping_mul(0x9E37_79B9_7F4A_7C15)).collect();
            macro_rules! each {
                ($($t:ty),*) => {$(
                    let mut got: Vec<$t> = draws.iter().map(|&d| d as $t).collect();
                    let (mut want, mut group) = (got.clone(), got.clone());
                    want.sort_unstable();
                    super::sort(&mut got);
                    assert!(got == want, "{} {} keys", stringify!($t), n);
                    super::group(&mut group);
                    assert!(group == want, "{} {} keys: a group", stringify!($t), n);
                )*};
            }
            each!(u32, i32, u64, i64, u16);
            // Floats of both signs (zeros, infinities and NaN among them), as plain keys
            // and as keys split on their magnitude: the `total_cmp` order.
            let special = [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN];
            let wide: Vec<f64> = draws
                .iter()
                .enumerate()
                .map(|(i, &d)| match i % 50 {
                    0 => special[i / 50 % special.len()],
                    _ => f64::from_bits(d),
                })
                .collect();
            let narrow: Vec<f32> = wide.iter().map(|&f| f as f32).collect();
            macro_rules! floats {
                ($($keys:ident, $of:ident, $t:ty);*) => {$(
                    let mut want = $keys.clone();
                    want.sort_unstable_by(|a, b| a.total_cmp(b));
                    let bits = |v: &[$t]| v.iter().map(|f| f.to_bits()).collect::<Vec<_>>();
                    let mut got = $keys.clone();
                    super::sort(super::super::float::$of(&mut got));
                    assert!(bits(&got) == bits(&want), "{} {} keys", stringify!($t), n);
                    let mut got = $keys.clone();
                    super::sort(super::super::magnitude::of(super::super::float::$of(&mut got)));
                    assert!(bits(&got) == bits(&want), "{} {} keys, split", stringify!($t), n);
                    let mut got = $keys.clone();
                    super::group(super::super::float::$of(&mut got));
                    assert!(bits(&got) == bits(&want), "{} {} keys: a group", stringify!($t), n);
                    let mut got = $keys.clone();
                    super::group(super::super::magnitude::of(super::super::float::$of(&mut got)));
                    assert!(bits(&got) == bits(&want), "{} {} split: a group", stringify!($t), n);
                )*};
            }
            floats!(narrow, of_f32, f32; wide, of_f64, f64);
            let mut got: Vec<i64> = draws.iter().map(|&d| d as i64).collect();
            let mut want = got.clone();
            want.sort_unstable();
            super::sort(super::super::magnitude::of(&mut got));
            assert!(got == want, "i64 split, {} keys", n);
        }
    }
}
