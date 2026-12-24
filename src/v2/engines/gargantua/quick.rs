//! Trial (dev builds, variant letter `Q`): the gathered buckets of 32-bit and 64-bit integer
//! keys sorted by the vectorised quicksort (`vquick`, `vquick64`) instead of the crate's
//! sort or two passes in cache: it sorts in place, with no buffer as large as the bucket.

use super::digits::Key;
use crate::v2::engines::{vquick, vquick64};
use std::any::TypeId;

/// Sorts `keys`: by the vectorised quicksort when they are `u32`, `i32`, `u64` or `i64`,
/// by `Key::leaf_sort` otherwise.
pub(super) fn sort<T: Key>(keys: &mut [T]) {
    let id = TypeId::of::<T>();
    let is = |other: TypeId| id == other;
    // SAFETY: each cast is to the type `T` is (the first two) or to the unsigned integer of
    // its size and alignment, of which every bit pattern is a value; same borrow.
    unsafe {
        if is(TypeId::of::<u32>()) {
            vquick::sort(&mut *(keys as *mut [T] as *mut [u32]), 0)
        } else if is(TypeId::of::<i32>()) {
            vquick::sort(&mut *(keys as *mut [T] as *mut [u32]), 1 << 31)
        } else if is(TypeId::of::<u64>()) {
            vquick64::sort(&mut *(keys as *mut [T] as *mut [u64]), 0)
        } else if is(TypeId::of::<i64>()) {
            vquick64::sort(&mut *(keys as *mut [T] as *mut [u64]), 1 << 63)
        } else {
            T::leaf_sort(keys)
        }
    }
}

#[cfg(test)]
mod tests {
    /// `sort` on each of the four integer types (their own order) and on another key type
    /// (the crate's sort): against the standard sort.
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
        }
    }
}
