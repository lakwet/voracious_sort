//! The public trait `Voracious` (`voracious()` and `voracious_mt()`, a sort set up by options
//! then started), as methods of slices (and of `Vec` through `Deref`).

use crate::pipelines::famished::{famished_sort_by_key, famished_sort_unstable_by_key, SortKey};

#[cfg(feature = "voracious_multithread")] pub mod mt;
#[cfg(feature = "voracious_multithread")] use mt::MtSort;

mod sealed {
    pub trait Sealed {}
    macro_rules! sealed {
        ($($t:ty),*) => { $(impl Sealed for $t {})* };
    }
    sealed!(bool, char, u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, f32, f64);
    impl<E: crate::engines::elements::InWords, const N: usize> Sealed for [E; N] {}
}

/// The element types [`Sort::sort`] sorts directly: `bool`, `char`, every
/// integer type, `f32` / `f64` (floats in [`f64::total_cmp`] order), and the arrays of a fixed
/// length of `u8`, `u16`, `u32`, `u64`, `usize`, `i32`, `i64`, `isize`, `f32` or `f64`
/// (`[u64; 2]`, `[i32; 4]`, `[f64; 3]`, `[u8; 16]`...), in dictionary order: the first element
/// first, each in its type's order. Those of more than 128 bits by the standard library's sort.
/// Other types: [`Sort::sort_by_key`].
pub trait Sortable: sealed::Sealed + Copy {
    #[doc(hidden)]
    fn sort_impl(arr: &mut [Self]);

    #[doc(hidden)]
    fn in_place_impl(arr: &mut [Self]);
}

macro_rules! sortable {
    ($sort:path, $in_place:expr, $($t:ty),*) => {$(
        impl Sortable for $t {
            #[inline]
            fn sort_impl(arr: &mut [$t]) { $sort(arr) }

            #[inline]
            fn in_place_impl(arr: &mut [$t]) { $in_place(arr) }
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

macro_rules! sortable_arrays {
    ($($t:ty),*) => {$(
        impl<const N: usize> Sortable for [$t; N] {
            fn sort_impl(arr: &mut [Self]) { crate::pipelines::arrays::sort_arrays(arr) }

            fn in_place_impl(arr: &mut [Self]) {
                crate::pipelines::arrays::sort_arrays_in_place(arr)
            }
        }
    )*};
}
sortable_arrays!(u8, u16, u32, u64, usize, i32, i64, isize, f32, f64);

mod slices {
    pub trait Sealed {}
    impl<T> Sealed for [T] {}
}

/// The sorts of a slice, each set up by options then started: [`Voracious::voracious`] on
/// the calling thread, [`Voracious::voracious_mt`] on several threads (feature
/// `multithread`).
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
    /// `char`, integers, `f32`, `f64`, arrays of a fixed length of some of them: [`Sortable`]) or
    /// [`Sort::sort_by_key`] (any element, by a key).
    fn voracious(&mut self) -> Sort<'_, T>;

    /// A sort of the slice on several threads, started by [`MtSort::sort`] or
    /// [`MtSort::sort_by_key`]: on the calling thread and threads of the rayon pool it
    /// is called in (the global one outside of any pool), one per physical core (fewer
    /// for slices of a few MiB; every thread of the pool for arrays of a fixed length sorted
    /// by comparing); if the pool's threads are busy, the calling thread sorts
    /// alone, then waits for one of them to be free before it returns (never call it while holding
    /// a lock that they all wait for). [`MtSort::threads`] names their number,
    /// [`MtSort::with_pool`] another pool. No thread is ever started by the sort. In development:
    /// its speed and its defaults may change from one release to the next, not its results.
    ///
    /// Memory beside the slice, per thread: a few hundred slots of 4 to 16 KiB (1 to 4 MiB; up to
    /// 16 MiB for a thread that cuts a large group alone), and a buffer as large as the largest
    /// group of keys the thread sorts apart. By default such a group is a 256th of the slice on
    /// evenly spread keys, so the buffers grow with the slice: 16 threads sorting 4 GiB of evenly
    /// spread `u32` keys take about 350 MiB more. On keys gathered around a few values a group is
    /// up to 4 / 256 of the slice, and the memory beside a slice under about 1 GiB can near its
    /// size; in larger slices the groups over twice an even one are sorted where they are. With
    /// [`MtSort::low_memory`]`(true)` a buffer is 4 MiB at most, whatever the slice and its keys;
    /// what grows with it is the list of its slots, 0.6 % of the slice: about 140 MiB more for the
    /// same 4 GiB on 16 threads; the sort is then slower on evenly spread keys from a few hundred
    /// million of them (6 to 19 % measured from 300 million to a billion keys), and as fast or
    /// faster elsewhere. Neither mode is a sort in place: the memory grows with the number of
    /// threads and the slice.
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
    /// // With less memory beside the slice.
    /// keys.reverse();
    /// keys.voracious_mt().low_memory(true).sort();
    /// assert!(keys.is_sorted());
    ///
    /// // Any element, by a key; with `stable()`, equal keys keep their order.
    /// let mut rows: Vec<(u32, u64)> = keys.iter().map(|&k| ((k % 100) as u32, k)).collect();
    /// rows.voracious_mt().stable().sort_by_key(|row| row.0);
    /// assert!(rows.windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 <= w[1].1)));
    /// ```
    #[cfg(feature = "voracious_multithread")]
    fn voracious_mt(&mut self) -> MtSort<'_, T>;

    /// The order of the elements, without moving them: an argsort, started by [`ArgSort::sort`],
    /// which returns the indices to read them in. Experimental: keys of 16 bytes for now.
    #[cfg(feature = "argsort")]
    fn voracious_arg(&self) -> ArgSort<'_, T>;
}

impl<T> Voracious<T> for [T] {
    #[inline]
    fn voracious(&mut self) -> Sort<'_, T> { Sort { keys: self } }

    #[cfg(feature = "voracious_multithread")]
    #[inline]
    fn voracious_mt(&mut self) -> MtSort<'_, T> { MtSort::new(self) }

    #[cfg(feature = "argsort")]
    #[inline]
    fn voracious_arg(&self) -> ArgSort<'_, T> { ArgSort { keys: self } }
}

/// An argsort on the calling thread being set up: see [`Voracious::voracious_arg`].
#[cfg(feature = "argsort")]
#[must_use = "nothing is sorted before `sort()` is called"]
pub struct ArgSort<'a, T> {
    keys: &'a [T],
}

#[cfg(feature = "argsort")]
impl ArgSort<'_, [u8; 16]> {
    /// The indices that put the keys (GUID / UUID columns) in order, compared as bytes.
    /// `u32::MAX` keys at most, else it panics. Equal keys may come out in any order.
    ///
    /// ```
    /// use voracious_radix_sort::Voracious;
    ///
    /// let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
    /// assert_eq!(keys.voracious_arg().sort(), [1, 2, 0]);
    /// ```
    pub fn sort(self) -> Vec<u32> {
        crate::pipelines::gluttonous::argsort(self.keys.as_flattened())
    }
}

/// A sort on the calling thread being set up: see [`Voracious::voracious`].
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct Sort<'a, T> {
    keys: &'a mut [T],
}

impl<'a, T> Sort<'a, T> {
    /// Elements with equal keys keep their order: see [`StableSort`]. Not with
    /// [`Sort::in_place`], which would not keep it: the two do not compile together.
    ///
    /// ```compile_fail,E0599
    /// use voracious_radix_sort::Voracious;
    /// vec![3u32, 1, 2].voracious().stable().in_place().sort();
    /// ```
    ///
    /// ```compile_fail,E0599
    /// use voracious_radix_sort::Voracious;
    /// vec![3u32, 1, 2].voracious().in_place().stable().sort();
    /// ```
    pub fn stable(self) -> StableSort<'a, T> { StableSort { keys: self.keys } }

    /// No buffer: the slice is sorted where it is, with a constant memory beside it.
    /// In development: for now the standard library's unstable sort, slower than the
    /// default on most inputs. Not with [`Sort::stable`]: a sort by key in place may
    /// change the order of elements with equal keys.
    pub fn in_place(self) -> InPlaceSort<'a, T> { InPlaceSort { keys: self.keys } }

    /// Sorts the slice (`bool`, `char`, integers, `f32`, `f64`, arrays of a fixed length:
    /// [`Sortable`]; floats in [`f64::total_cmp`] order).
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
        famished_sort_unstable_by_key(self.keys, key)
    }
}

// `StableSort` and `InPlaceSort` are types of their own so that both cannot be asked for, whatever
// comes between: an option added to one of them returns that same type, never a `Sort`. If the
// sorts on several threads get an `in_place()`, theirs go the same way.

/// A stable sort on the calling thread being set up: see [`Sort::stable`].
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct StableSort<'a, T> {
    keys: &'a mut [T],
}

impl<T> StableSort<'_, T> {
    /// The same as [`Sort::sort`]: the elements it takes are identical when equal.
    pub fn sort(self)
    where
        T: Sortable,
    {
        T::sort_impl(self.keys)
    }

    /// Sorts the elements by `key`; elements with equal keys keep their order. The keys and
    /// the key function: as for [`Sort::sort_by_key`].
    pub fn sort_by_key<K: SortKey, F: Fn(&T) -> K>(self, key: F) {
        famished_sort_by_key(self.keys, key)
    }
}

/// A sort in place on the calling thread being set up: see [`Sort::in_place`].
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct InPlaceSort<'a, T> {
    keys: &'a mut [T],
}

impl<T> InPlaceSort<'_, T> {
    /// Sorts the slice with no buffer (the types of [`Sort::sort`]; floats in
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

#[cfg(all(test, feature = "voracious_multithread"))] mod tests;
