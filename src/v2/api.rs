//! The public trait of 2.0: `voracious_sort` and its variants as methods of
//! slices (and of `Vec` through `Deref`).

use crate::v2::pipelines::famished::{
    famished_sort_by_key, famished_sort_unstable_by_key, SortKey,
};

mod sealed {
    pub trait Sealed {}
    macro_rules! sealed {
        ($($t:ty),*) => { $(impl Sealed for $t {})* };
    }
    sealed!(bool, char, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64);
}

/// The element types `voracious_sort` sorts directly: `bool`, `char`, every
/// integer type and `f32` / `f64` (floats in [`f64::total_cmp`] order).
/// Other types: [`RadixSort::voracious_sort_by_key`].
pub trait Sortable: sealed::Sealed + Copy {
    #[doc(hidden)]
    fn sort_impl(arr: &mut [Self]);

    #[doc(hidden)]
    #[cfg(feature = "voracious_multithread")]
    fn mt_sort_impl(arr: &mut [Self], thread_n: usize);
}

macro_rules! sortable {
    ($sort:path, $($t:ty),*) => {$(
        impl Sortable for $t {
            #[inline]
            fn sort_impl(arr: &mut [$t]) { $sort(arr) }

            #[cfg(feature = "voracious_multithread")]
            fn mt_sort_impl(arr: &mut [$t], thread_n: usize) {
                crate::v1::RadixSort::voracious_mt_sort(arr, thread_n)
            }
        }
    )*};
}
sortable!(
    crate::v2::pipelines::devour::devour_sort,
    bool,
    char,
    u8,
    u16,
    u32,
    u64,
    u128,
    usize,
    i8,
    i16,
    i32,
    i64,
    i128,
    isize
);
macro_rules! sortable_float {
    ($($t:ty),*) => {$(
        impl Sortable for $t {
            #[inline]
            fn sort_impl(arr: &mut [$t]) { crate::v2::pipelines::ravenous::ravenous_sort(arr) }

            #[cfg(feature = "voracious_multithread")]
            fn mt_sort_impl(arr: &mut [$t], thread_n: usize) {
                crate::v1::RadixSort::voracious_mt_sort(arr, thread_n);
                order_signed_zeros(arr);
            }
        }
    )*};
}
sortable_float!(f32, f64);

/// The 1.x multithread sort compares floats by `partial_cmp`, where -0.0 and
/// +0.0 are equal: they come out mixed in one block. The order of floats
/// the documentation promises (`total_cmp`, the same as the other sorts):
/// every -0.0 before every +0.0, written back in that block. Everything
/// else is in that order already (NaN set aside by sign).
#[cfg(feature = "voracious_multithread")]
fn order_signed_zeros<F: TotalOrder>(arr: &mut [F]) {
    let (neg, pos) = (-F::default(), F::default());
    let start = arr.partition_point(|x| x.total_lt(neg));
    let end = start + arr[start..].partition_point(|x| !pos.total_lt(*x));
    let zeros = &mut arr[start..end];
    let negatives = zeros.iter().filter(|x| x.is_negative_zero()).count();
    zeros[..negatives].fill(neg);
    zeros[negatives..].fill(pos);
}

/// `total_cmp` and the sign of zero, for `order_signed_zeros`.
#[cfg(feature = "voracious_multithread")]
trait TotalOrder: Copy + Default + std::ops::Neg<Output = Self> {
    fn total_lt(&self, other: Self) -> bool;
    fn is_negative_zero(&self) -> bool;
}

macro_rules! total_order {
    ($($t:ty),*) => {$(
        #[cfg(feature = "voracious_multithread")]
        impl TotalOrder for $t {
            fn total_lt(&self, other: $t) -> bool { self.total_cmp(&other).is_lt() }
            fn is_negative_zero(&self) -> bool { *self == 0.0 && self.is_sign_negative() }
        }
    )*};
}
total_order!(f32, f64);

/// Radix sorts of a slice.
///
/// ```
/// use voracious_radix_sort::RadixSort;
///
/// let mut v = vec![5u32, 3, 12, 0, 40];
/// v.voracious_sort();
/// assert_eq!(v, vec![0, 3, 5, 12, 40]);
///
/// #[derive(Clone, Copy, Debug, PartialEq)]
/// struct Event { time: i64, id: u32 }
/// let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
/// events.voracious_sort_by_key(|e| e.time);
/// assert_eq!(events[0].id, 2);
/// ```
pub trait RadixSort<T> {
    /// Sorts the slice (`bool`, `char`, integers, `f32`, `f64`). For these
    /// types equal elements are indistinguishable, so the sort is also
    /// stable; floats are put in [`f64::total_cmp`] order.
    fn voracious_sort(&mut self)
    where
        T: Sortable;

    /// The same as [`RadixSort::voracious_sort`] (kept from 1.x).
    fn voracious_stable_sort(&mut self)
    where
        T: Sortable;

    /// Sorts the slice on `thread_n` threads (`0`: rayon's default;
    /// the 1.x multithread sort, peeka sort, not reworked yet in 2.0). Below
    /// a size that depends on the type, and for `bool`, it sorts on one
    /// thread; some steps run on rayon's global pool, whatever `thread_n`.
    #[cfg(feature = "voracious_multithread")]
    fn voracious_mt_sort(&mut self, thread_n: usize)
    where
        T: Sortable;

    /// Sorts the elements by `key`, stably: elements with equal keys keep
    /// their order. Keys: `bool`, `char`, integers, `f32`, `f64` (or any
    /// type implementing [`SortKey`]).
    ///
    /// **⚠ Keys whose range (largest − smallest) needs more than 128 − log2(n)
    /// bits, such as random `u128` / `i128` (UUIDs, hashes), are sorted by the
    /// standard library's `sort_by_key`, not by a radix sort.**
    ///
    /// The key function is called several times per element: it should
    /// return the same key for the same element every time and not panic.
    /// If it panics, the panic propagates and the slice still holds all its
    /// elements, in some order, unless elements were being moved at that
    /// moment: then the process aborts. If it returns different keys for the
    /// same element, the order is unspecified, or the sort panics (the slice
    /// still holds its elements), or the process aborts with a message.
    /// Never undefined behaviour.
    fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F);

    /// Sorts the elements by `key`; elements with equal keys may come out
    /// in any order (faster on some inputs).
    ///
    /// **⚠ Keys whose range (largest − smallest) needs more than 128 − log2(n)
    /// bits, such as random `u128` / `i128` (UUIDs, hashes), are sorted by the
    /// standard library's `sort_by_key`, not by a radix sort.**
    ///
    /// The key function is called several times per element: it should
    /// return the same key for the same element every time and not panic.
    /// If it panics, the panic propagates and the slice still holds all its
    /// elements, in some order, unless elements were being moved at that
    /// moment: then the process aborts. If it returns different keys for the
    /// same element, the order is unspecified, or the sort panics (the slice
    /// still holds its elements), or the process aborts with a message.
    /// Never undefined behaviour.
    fn voracious_sort_unstable_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F);
}

impl<T> RadixSort<T> for [T] {
    #[inline]
    fn voracious_sort(&mut self)
    where
        T: Sortable,
    {
        T::sort_impl(self)
    }

    #[inline]
    fn voracious_stable_sort(&mut self)
    where
        T: Sortable,
    {
        T::sort_impl(self)
    }

    #[cfg(feature = "voracious_multithread")]
    fn voracious_mt_sort(&mut self, thread_n: usize)
    where
        T: Sortable,
    {
        T::mt_sort_impl(self, thread_n)
    }

    #[inline]
    fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F) {
        famished_sort_by_key(self, key)
    }

    #[inline]
    fn voracious_sort_unstable_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F) {
        famished_sort_unstable_by_key(self, key)
    }
}

#[cfg(all(test, feature = "voracious_multithread"))] mod tests;
