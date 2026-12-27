//! Trial (dev builds, variant letter `Q`): the gathered buckets of 32-bit and 64-bit integer
//! or float keys sorted by the vectorised quicksort (`vquick`, `vquick64`) instead of the crate's
//! sort or two passes in cache: it sorts in place, with no buffer as large as the bucket.

use super::digits::Key;
use super::float::{F32, F64};
use crate::engines::{vquick, vquick64};
use std::any::TypeId;

/// Sorts `keys`: by the vectorised quicksort when they are 32-bit or 64-bit integers or
/// floats (split on their magnitude or not), by `Key::leaf_sort` otherwise.
pub(super) fn sort<T: Key>(keys: &mut [T]) {
    let keys = T::plain(keys);
    let is = |other: TypeId| TypeId::of::<T::Plain>() == other;
    // SAFETY: each cast is to the type the keys are (the first two) or to the unsigned
    // integer of their size and alignment, of which every bit pattern is a value (the
    // floats' keys are their transparent bits); same borrow.
    unsafe {
        if is(TypeId::of::<u32>()) {
            vquick::sort(&mut *(keys as *mut [T::Plain] as *mut [u32]), 0)
        } else if is(TypeId::of::<i32>()) {
            vquick::sort(&mut *(keys as *mut [T::Plain] as *mut [u32]), 1 << 31)
        } else if is(TypeId::of::<u64>()) {
            vquick64::sort(&mut *(keys as *mut [T::Plain] as *mut [u64]), 0)
        } else if is(TypeId::of::<i64>()) {
            vquick64::sort(&mut *(keys as *mut [T::Plain] as *mut [u64]), 1 << 63)
        } else if is(TypeId::of::<F32>()) {
            vquick::sort_floats(&mut *(keys as *mut [T::Plain] as *mut [u32]))
        } else if is(TypeId::of::<F64>()) {
            vquick64::sort_floats(&mut *(keys as *mut [T::Plain] as *mut [u64]))
        } else {
            T::Plain::leaf_sort(keys)
        }
    }
}

#[cfg(test)]
mod tests {
    /// `sort` on each of the four integer types (their own order), on the floats (the
    /// total order), on keys split on their magnitude and on another key type (the
    /// crate's sort): against the standard sort.
    #[test]
    fn gargantua_quick_sorts_each_type() {
        let mut seed = 91u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            seed >> 11
        };
        for n in [0, 1, 300, 5000] {
            let draws: Vec<u64> =
                (0..n).map(|_| next().wrapping_mul(0x9E37_79B9_7F4A_7C15)).collect();
            macro_rules! each {
                ($($t:ty),*) => {$(
                    let mut got: Vec<$t> = draws.iter().map(|&d| d as $t).collect();
                    let mut want = got.clone();
                    want.sort_unstable();
                    super::sort(&mut got);
                    assert!(got == want, "{} {} keys", stringify!($t), n);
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
