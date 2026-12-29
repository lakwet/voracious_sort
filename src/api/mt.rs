//! The multithread sort's builder (in development): what `Voracious::voracious_mt` returns,
//! and the types it sorts.

use crate::api::Sortable;
use crate::engines::gargantua::arrays::of_narrow;
use crate::engines::gargantua::float::{of_f32, of_f64};
use crate::engines::gargantua::sized::{of_isize, of_usize};
use crate::engines::gargantua::words::of_arrays;
#[cfg(test)] use crate::engines::gargantua::Config;
use crate::pipelines::gargantua::{self as pipeline, threads_for, threads_of, Cores, Small, Way};

mod sealed {
    pub trait Sealed {}
}

/// The element types the multithread sort takes: `bool`, `char`, every integer
/// type, `f32` / `f64` (in [`f64::total_cmp`] order), and the arrays of a fixed
/// length of `u8`, `u16`, `u32`, `u64` or `usize` words (`[u64; 2]`,
/// `[usize; 2]`, `[u8; 16]`...), in the arrays' own order: the first word first.
pub trait MtSortable: sealed::Sealed + Copy + Send + Sync {
    /// Whether the type has the paths of the small arrays (`pipelines::gargantua::way`).
    #[doc(hidden)]
    const SMALL: Small = Small::No;

    /// Sorts on `threads` threads (2 or more): the calling one and threads of
    /// the rayon pool it is called in; `low_memory`: see [`MtSort::low_memory`].
    #[doc(hidden)]
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool);

    /// Sorts on the calling thread.
    #[doc(hidden)]
    fn alone_sort(keys: &mut [Self]);
}

macro_rules! mt_sortable {
    ($as_keys:path, floats $floats:literal: $($t:ty),*) => {$(
        impl sealed::Sealed for $t {}
        impl MtSortable for $t {
            const SMALL: Small = Small::of(size_of::<$t>(), $floats);

            fn crew_sort(keys: &mut [$t], threads: usize, low_memory: bool) {
                pipeline::sort($as_keys(keys), Self::SMALL, threads, low_memory)
            }

            fn alone_sort(keys: &mut [$t]) { <$t as Sortable>::sort_impl(keys) }
        }
    )*};
}
mt_sortable!(std::convert::identity, floats false: bool, char, u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);
mt_sortable!(of_usize, floats false: usize);
mt_sortable!(of_isize, floats false: isize);
mt_sortable!(of_f32, floats true: f32);
mt_sortable!(of_f64, floats true: f64);

impl<const N: usize> sealed::Sealed for [u64; N] {}
impl<const N: usize> MtSortable for [u64; N] {
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        pipeline::sort(of_arrays(keys), Self::SMALL, threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
}

macro_rules! mt_sortable_arrays {
    ($($w:ty),*) => {$(
        impl<const N: usize> sealed::Sealed for [$w; N] {}
        impl<const N: usize> MtSortable for [$w; N] {
            fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
                pipeline::sort(of_narrow(keys), Self::SMALL, threads, low_memory)
            }

            fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
        }
    )*};
}
mt_sortable_arrays!(u8, u16, u32);

/// The arrays of `usize` as arrays of the words of that width.
#[cfg(target_pointer_width = "64")]
type SizedWord = u64;
#[cfg(target_pointer_width = "32")]
type SizedWord = u32;
#[cfg(target_pointer_width = "16")]
type SizedWord = u16;

impl<const N: usize> sealed::Sealed for [usize; N] {}
impl<const N: usize> MtSortable for [usize; N] {
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        // SAFETY: `usize` has the size, the alignment and the values of `SizedWord` on
        // this target, so the arrays have those of the arrays of it; same borrow.
        let words = unsafe { &mut *(keys as *mut [Self] as *mut [[SizedWord; N]]) };
        <[SizedWord; N]>::crew_sort(words, threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
}

/// `RadixSort::voracious_mt_sort`: `keys` on `threads` threads (0: one per core), with
/// a low memory: the sort it replaced worked in place.
pub(super) fn sort_on<T: MtSortable>(keys: &mut [T], threads: usize) {
    MtSort { keys, threads, pool: None, low_memory: true }.sort()
}

/// A multithread sort being set up: see [`Voracious::voracious_mt`](crate::Voracious::voracious_mt).
#[must_use = "nothing is sorted before `sort()` or `sort_by_key()` is called"]
pub struct MtSort<'a, T> {
    keys: &'a mut [T],
    threads: usize,
    pool: Option<&'a rayon::ThreadPool>,
    low_memory: bool,
}

impl<'a, T> MtSort<'a, T> {
    /// The sort of `keys` with its defaults: one thread per physical core, the rayon pool
    /// it is called in, the fastest mode.
    pub(crate) fn new(keys: &'a mut [T]) -> Self {
        Self { keys, threads: 0, pool: None, low_memory: false }
    }

    /// Sorts on `threads` threads (no more than the pool has) rather than on
    /// one per physical core; `0`: the default again.
    pub fn threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }

    /// Sorts in `pool`, on its threads, rather than in the rayon pool this is called in.
    pub fn with_pool(mut self, pool: &'a rayon::ThreadPool) -> Self {
        self.pool = Some(pool);
        self
    }

    /// Elements with equal keys keep their order. Both sorts already do: the elements
    /// [`MtSort::sort`] takes are indistinguishable when equal, and
    /// [`MtSort::sort_by_key`] is stable.
    pub fn stable(self) -> Self { self }

    /// Whether to keep the memory used beside the slice low (`false` by default: the
    /// fastest sort). With `true`, no buffer grows with the slice: see the memory of
    /// both modes in [`Voracious::voracious_mt`](crate::Voracious::voracious_mt). Not a
    /// sort in place: the memory still grows with the number of threads.
    pub fn low_memory(mut self, low_memory: bool) -> Self {
        self.low_memory = low_memory;
        self
    }

    /// Sorts the slice: `bool`, `char`, integers, `f32` / `f64`, and the arrays of a fixed
    /// length of words ([`MtSortable`]). Arrays under 1 MiB of keys (65 536 keys
    /// for the 32-bit and 64-bit ones), and elements of more than 64 bytes, are sorted on the
    /// calling thread, whatever was asked.
    pub fn sort(self)
    where
        T: MtSortable,
    {
        // Arrays of no word: nothing to order.
        if size_of::<T>() == 0 {
            return;
        }
        let Self { keys, threads, pool, low_memory } = self;
        let (pooled, cores) = (pool_threads(pool), Cores::here());
        match threads_of(keys, T::SMALL, low_memory, threads, pooled, cores) {
            1 => T::alone_sort(keys),
            threads => in_pool(pool, || T::crew_sort(keys, threads, low_memory)),
        }
    }

    /// Sorts the elements by `key` (`bool`, `char`, integers, `f32`, `f64`, or any type
    /// implementing [`SortKey`](crate::SortKey)), stably: elements with equal keys keep
    /// their order. In development: always right, not yet as fast as it will be.
    ///
    /// Memory beside the slice: 8 or 16 bytes per element, and by default a room as
    /// large as the slice to move the elements through; with [`MtSort::low_memory`]`(true)`
    /// 8 more bytes per element instead of that room. Slices under about 1 MiB, and keys
    /// whose range needs more than 128 − log2(n) bits (random `u128` / `i128`: UUIDs,
    /// hashes), are sorted on the calling thread as [`Sort::sort_by_key`](crate::Sort::sort_by_key)
    /// does with [`Sort::stable`](crate::Sort::stable).
    ///
    /// The key function is called several times per element, from several threads: it
    /// should return the same key for the same element every time and not panic. If it
    /// panics, the panic propagates and the slice still holds all its elements. If it
    /// returns different keys for the same element, the order is unspecified. Never
    /// undefined behaviour.
    pub fn sort_by_key<K, F>(self, key: F)
    where
        T: Send + Sync,
        K: crate::SortKey,
        F: Fn(&T) -> K + Sync,
    {
        use crate::engines::gargantua::{sort_by_key_cfg, Config, Move};
        let Self { keys, threads, pool, low_memory } = self;
        let cores = crate::cache::core_threads();
        let threads =
            threads_for(keys.len(), size_of::<T>(), Way::Split, threads, pool_threads(pool), cores);
        let how = if low_memory { Move::Dealt } else { Move::Room };
        let enc = |element: &T| key(element).encode();
        let sorted = threads > 1
            && in_pool(pool, || sort_by_key_cfg(keys, &enc, threads, Config::mt(low_memory), how));
        // One thread, or keys that do not fit with an index in 128 bits: the calling
        // thread's stable sort by key.
        if !sorted {
            crate::pipelines::famished::famished_sort_by_key(keys, &key)
        }
    }
}

/// The threads of the pool a sort runs in: `pool`, or the rayon pool it is called in.
fn pool_threads(pool: Option<&rayon::ThreadPool>) -> usize {
    pool.map_or_else(rayon::current_num_threads, |pool| pool.current_num_threads())
}

/// Runs `sort` in `pool`, or where it is called.
fn in_pool<R: Send>(pool: Option<&rayon::ThreadPool>, sort: impl FnOnce() -> R + Send) -> R {
    match pool {
        Some(pool) => pool.install(sort),
        None => sort(),
    }
}

#[cfg(test)] mod tests;
