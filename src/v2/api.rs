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
    ($sort:path, $($t:ty => $mt:ident),*) => {$(
        impl Sortable for $t {
            #[inline]
            fn sort_impl(arr: &mut [$t]) { $sort(arr) }

            #[cfg(feature = "voracious_multithread")]
            fn mt_sort_impl(arr: &mut [$t], thread_n: usize) {
                crate::v2::pipelines::peeka::$mt(arr, thread_n)
            }
        }
    )*};
}
sortable!(
    crate::v2::pipelines::devour::devour_sort,
    bool => sort_bool,
    char => sort_char,
    u8 => sort_unsigned,
    u16 => sort_unsigned,
    u32 => sort_unsigned,
    u64 => sort_unsigned,
    u128 => sort_unsigned,
    usize => sort_usize,
    i8 => sort_i8,
    i16 => sort_i16,
    i32 => sort_i32,
    i64 => sort_i64,
    i128 => sort_i128,
    isize => sort_isize
);
sortable!(
    crate::v2::pipelines::ravenous::ravenous_sort,
    f32 => sort_f32,
    f64 => sort_f64
);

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
