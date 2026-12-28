//! The public traits: `Voracious` (since 2.2: `voracious()` and `voracious_mt()`, a sort set
//! up by options then started) and `RadixSort` (2.0: `voracious_sort` and its variants,
//! deprecated since 2.2), as methods of slices (and of `Vec` through `Deref`).

use crate::pipelines::famished::{famished_sort_by_key, famished_sort_unstable_by_key, SortKey};

#[cfg(feature = "voracious_multithread")] pub mod mt;
#[cfg(feature = "voracious_multithread")] use mt::MtSort;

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
    fn in_place_impl(arr: &mut [Self]);

    #[doc(hidden)]
    #[cfg(feature = "voracious_multithread")]
    fn mt_sort_impl(arr: &mut [Self], thread_n: usize);
}

macro_rules! sortable {
    ($sort:path, $in_place:expr, $($t:ty),*) => {$(
        impl Sortable for $t {
            #[inline]
            fn sort_impl(arr: &mut [$t]) { $sort(arr) }

            #[inline]
            fn in_place_impl(arr: &mut [$t]) { $in_place(arr) }

            #[cfg(feature = "voracious_multithread")]
            fn mt_sort_impl(arr: &mut [$t], thread_n: usize) { mt::sort_on(arr, thread_n) }
        }
    )*};
}
// In place: the standard library's unstable sort for now (no buffer; a radix sort in place
// is to come).
sortable!(
    crate::pipelines::devour::devour_sort,
    |arr: &mut [_]| arr.sort_unstable(),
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
sortable!(
    crate::pipelines::ravenous::ravenous_sort,
    |arr: &mut [f32]| arr.sort_unstable_by(f32::total_cmp),
    f32
);
sortable!(
    crate::pipelines::ravenous::ravenous_sort,
    |arr: &mut [f64]| arr.sort_unstable_by(f64::total_cmp),
    f64
);

mod slices {
    pub trait Sealed {}
    impl<T> Sealed for [T] {}
}

/// The sorts of a slice, each set up by options then started: [`Voracious::voracious`] on
/// the calling thread, [`Voracious::voracious_mt`] on several threads (feature
/// `voracious_multithread`).
///
/// ```
/// use voracious_radix_sort::Voracious;
///
/// let mut v = vec![5u32, 3, 12, 0, 40];
/// v.voracious().sort();
/// assert_eq!(v, vec![0, 3, 5, 12, 40]);
///
/// #[derive(Clone, Copy, Debug, PartialEq)]
/// struct Event { time: i64, id: u32 }
/// let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
/// events.voracious().stable().sort_by_key(|e| e.time);
/// assert_eq!(events[0].id, 2);
///
/// // With no buffer (in development: slower for now).
/// v.reverse();
/// v.voracious().in_place().sort();
/// assert_eq!(v, vec![0, 3, 5, 12, 40]);
/// ```
pub trait Voracious<T>: slices::Sealed {
    /// A sort of the slice on the calling thread, started by [`Sort::sort`] (`bool`,
    /// `char`, integers, `f32`, `f64`) or [`Sort::sort_by_key`] (any element, by a key).
    fn voracious(&mut self) -> Sort<'_, T>;

    /// A sort of the slice on several threads, started by [`MtSort::sort`] or
    /// [`MtSort::sort_by_key`]: on the calling thread and threads of the rayon pool it
    /// is called in (the global one outside of any pool), one per physical core (fewer
    /// for arrays of a few MiB); if the pool's threads are busy, the calling thread sorts
    /// alone. [`MtSort::threads`] names their number, [`MtSort::with_pool`] another
    /// pool. No thread is ever started by the sort. In development: its speed and its
    /// defaults may change from one release to the next, not its results.
    ///
    /// Memory beside the slice, per thread: a few hundred slots of 4 to
    /// 16 KiB (1 to 4 MiB), and a buffer as large as the largest group of
    /// keys the thread sorts apart. By default such a group is a 256th of the
    /// slice on evenly spread keys, so the buffers grow with the slice: 16
    /// threads sorting 4 GiB of evenly spread `u32` keys take about 350 MiB
    /// more. On keys gathered around a few values a group is up to 4 / 256 of
    /// the slice, and the memory beside a slice under about 1 GiB can near
    /// its size; in larger slices the groups over twice an even one are
    /// sorted where they are. With [`MtSort::low_memory`]`(true)` a buffer is
    /// 4 MiB at most, whatever the slice and its keys: about 90 MiB more for
    /// the same 4 GiB on 16 threads; the sort is then slower on evenly spread
    /// keys from a few hundred million of them (6 to 19 % measured from 300
    /// million to a billion keys), and as fast or faster elsewhere. Neither mode is a
    /// sort in place: the memory grows with the number of threads.
    ///
    /// ```
    /// use voracious_radix_sort::Voracious;
    ///
    /// let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    /// let mut keys: Vec<u64> = (0..300_000).map(mix).collect();
    /// keys.voracious_mt().sort();
    /// assert!(keys.is_sorted());
    ///
    /// // Pairs of words, on 4 threads.
    /// let mut pairs: Vec<[u64; 2]> = keys.iter().map(|&k| [k >> 60, k]).collect();
    /// pairs.voracious_mt().threads(4).sort();
    /// assert!(pairs.is_sorted());
    ///
    /// // In a rayon pool of the caller's.
    /// let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
    /// keys.reverse();
    /// keys.voracious_mt().with_pool(&pool).sort();
    /// assert!(keys.is_sorted());
    ///
    /// // With a memory beside the slice that does not grow with it.
    /// keys.reverse();
    /// keys.voracious_mt().low_memory(true).sort();
    /// assert!(keys.is_sorted());
    ///
    /// // Any element, by a key: equal keys keep their order.
    /// let mut rows: Vec<(u32, u64)> = keys.iter().map(|&k| ((k % 100) as u32, k)).collect();
    /// rows.voracious_mt().sort_by_key(|row| row.0);
    /// assert!(rows.windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 <= w[1].1)));
    /// ```
    #[cfg(feature = "voracious_multithread")]
    fn voracious_mt(&mut self) -> MtSort<'_, T>;
}

impl<T> Voracious<T> for [T] {
    #[inline]
    fn voracious(&mut self) -> Sort<'_, T> { Sort { keys: self, stable: false } }

    #[cfg(feature = "voracious_multithread")]
    #[inline]
    fn voracious_mt(&mut self) -> MtSort<'_, T> { MtSort::new(self) }
}

/// A sort on the calling thread being set up: see [`Voracious::voracious`].
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct Sort<'a, T> {
    keys: &'a mut [T],
    stable: bool,
}

impl<'a, T> Sort<'a, T> {
    /// Elements with equal keys keep their order ([`Sort::sort_by_key`]; the elements
    /// [`Sort::sort`] takes are indistinguishable when equal, so it is stable anyway).
    pub fn stable(mut self) -> Self {
        self.stable = true;
        self
    }

    /// No buffer: the slice is sorted where it is, with a constant memory beside it.
    /// In development: for now the standard library's unstable sort, slower than the
    /// default on most inputs. Not with [`Sort::stable`]: a sort by key in place may
    /// change the order of elements with equal keys.
    pub fn in_place(self) -> InPlaceSort<'a, T> { InPlaceSort { keys: self.keys } }

    /// Sorts the slice (`bool`, `char`, integers, `f32`, `f64`; floats in
    /// [`f64::total_cmp`] order).
    pub fn sort(self)
    where
        T: Sortable,
    {
        T::sort_impl(self.keys)
    }

    /// Sorts the elements by `key` (`bool`, `char`, integers, `f32`, `f64`, or any type
    /// implementing [`SortKey`]); with [`Sort::stable`], elements with equal keys keep
    /// their order, else they may come out in any order (faster on some inputs).
    ///
    /// **⚠ Keys whose range (largest − smallest) needs more than 128 − log2(n)
    /// bits, such as random `u128` / `i128` (UUIDs, hashes), are sorted by the
    /// standard library's sort by key, not by a radix sort.**
    ///
    /// The key function is called several times per element: it should
    /// return the same key for the same element every time and not panic.
    /// If it panics, the panic propagates and the slice still holds all its
    /// elements, in some order, unless elements were being moved at that
    /// moment: then the process aborts. If it returns different keys for the
    /// same element, the order is unspecified, or the sort panics (the slice
    /// still holds its elements), or the process aborts with a message.
    /// Never undefined behaviour.
    pub fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F) {
        match self.stable {
            true => famished_sort_by_key(self.keys, key),
            false => famished_sort_unstable_by_key(self.keys, key),
        }
    }
}

/// A sort in place on the calling thread being set up: see [`Sort::in_place`].
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct InPlaceSort<'a, T> {
    keys: &'a mut [T],
}

impl<T> InPlaceSort<'_, T> {
    /// Sorts the slice with no buffer (`bool`, `char`, integers, `f32`, `f64`; floats in
    /// [`f64::total_cmp`] order).
    pub fn sort(self)
    where
        T: Sortable,
    {
        T::in_place_impl(self.keys)
    }

    /// Sorts the elements by `key` with no buffer; elements with equal keys may come out
    /// in any order. The key function is called several times per element, as for
    /// [`Sort::sort_by_key`].
    pub fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F) {
        self.keys.sort_unstable_by_key(|element| key(element).encode())
    }
}

/// The radix sorts of a slice as 2.0 named them, all deprecated since 2.2: use
/// [`Voracious`], whose sorts are set up by options.
///
/// ```
/// # #![allow(deprecated)]
/// use voracious_radix_sort::RadixSort;
///
/// let mut v = vec![5u32, 3, 12, 0, 40];
/// v.voracious_sort();
/// assert_eq!(v, vec![0, 3, 5, 12, 40]);
/// ```
pub trait RadixSort<T> {
    /// Sorts the slice (`bool`, `char`, integers, `f32`, `f64`). For these
    /// types equal elements are indistinguishable, so the sort is also
    /// stable; floats are put in [`f64::total_cmp`] order.
    #[deprecated(since = "2.2.0", note = "use `voracious().sort()` (trait `Voracious`)")]
    fn voracious_sort(&mut self)
    where
        T: Sortable;

    /// The same as [`RadixSort::voracious_sort`] (kept from 1.x).
    #[deprecated(since = "2.2.0", note = "use `voracious().sort()` (trait `Voracious`)")]
    fn voracious_stable_sort(&mut self)
    where
        T: Sortable;

    /// Sorts the slice on `thread_n` threads (`0`: one per physical core): the
    /// same sort as `voracious_mt().threads(thread_n).low_memory(true).sort()`
    /// ([`Voracious::voracious_mt`], which
    /// also takes arrays of words and the caller's rayon pool), with its
    /// low memory mode (`low_memory(true)`), as this sort has always worked in
    /// place. Arrays under 1 MiB of keys (65 536 keys of 32 or 64 bits) are
    /// sorted on the calling thread.
    #[cfg(feature = "voracious_multithread")]
    #[deprecated(
        since = "2.2.0",
        note = "use `voracious_mt().threads(thread_n).low_memory(true).sort()` (trait `Voracious`)"
    )]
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
    #[deprecated(
        since = "2.2.0",
        note = "use `voracious().stable().sort_by_key(key)` (trait `Voracious`)"
    )]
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
    #[deprecated(since = "2.2.0", note = "use `voracious().sort_by_key(key)` (trait `Voracious`)")]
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
