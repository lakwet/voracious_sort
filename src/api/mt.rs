//! The multithread sort's builder (in development): what `Voracious::voracious_mt` returns,
//! and the types it sorts.

use crate::api::Sortable;
use crate::engines::gargantua::float::{of_f32, of_f64};
use crate::engines::gargantua::sized::{of_isize, of_usize};
#[cfg(test)] use crate::engines::gargantua::Config;
use crate::pipelines::gargantua::{
    self as pipeline, threads_for, threads_of, Cores, Small, Way, WIDEST,
};

mod sealed {
    pub trait Sealed {}
}

/// The element types the multithread sort takes: `bool`, `char`, every integer
/// type, `f32` / `f64` (in [`f64::total_cmp`] order), and the arrays of a fixed
/// length of `u8`, `u16`, `u32`, `u64`, `usize`, `i32`, `i64`, `isize`, `f32` or `f64`
/// (`[u64; 2]`, `[i32; 4]`, `[f64; 3]`, `[u8; 16]`...), in dictionary order: the first
/// element first, each in its type's order.
///
/// The Cargo feature `multithread` has the integers of 32 and 64 bits, `char`, `f32`, `f64` and
/// the arrays; `multithread_small` adds `bool` and the integers of 8 and 16 bits,
/// `multithread_128` adds `u128` and `i128`, `multithread_all` both.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be sorted on several threads with these Cargo features",
    label = "not a type of `voracious_mt().sort()` here",
    note = "`bool` and the integers of 8 and 16 bits need the feature `multithread_small`, `u128` \
            and `i128` the feature `multithread_128`; `multithread_all` has both",
    note = "any other type is sorted by a key: `voracious_mt().sort_by_key(key)`"
)]
pub trait MtSortable: sealed::Sealed + Copy + Send + Sync {
    /// Whether the type has the paths of the small arrays (`pipelines::gargantua::way`).
    #[doc(hidden)]
    const SMALL: Small = Small::No;

    /// Sorts on `threads` threads (1 in low memory mode only): the calling one and threads of
    /// the rayon pool it is called in; `low_memory`: see [`MtSort::low_memory`].
    #[doc(hidden)]
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool);

    /// Sorts by comparing, on every thread of the pool, the arrays that are sorted faster so
    /// (`pipelines::gargantua::comparing`); false, nothing done, for the others.
    #[doc(hidden)]
    fn compared(_keys: &mut [Self], _threads: usize, _low_memory: bool) -> bool { false }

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
mt_sortable!(std::convert::identity, floats false: char, u32, u64, i32, i64);
#[cfg(any(test, feature = "multithread_small"))]
mt_sortable!(std::convert::identity, floats false: bool, u8, u16, i8, i16);
#[cfg(any(test, feature = "multithread_128"))]
mt_sortable!(std::convert::identity, floats false: u128, i128);
mt_sortable!(of_usize, floats false: usize);
mt_sortable!(of_isize, floats false: isize);
mt_sortable!(of_f32, floats true: f32);
mt_sortable!(of_f64, floats true: f64);

mod arrays;

/// A multithread sort being set up: see
/// [`Voracious::voracious_mt`](crate::Voracious::voracious_mt).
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

    /// Elements with equal keys keep their order ([`MtSort::sort_by_key`]). The elements
    /// [`MtSort::sort`] takes are identical when equal. Without it the order of equal keys may
    /// change from one version to the next, whatever this one does.
    // The sort by key is stable for now in both cases: a faster one, not stable, is to come.
    pub fn stable(self) -> Self { self }

    /// Whether to keep the memory used beside the slice low (`false` by default: the
    /// fastest sort). With `true`, [`MtSort::sort`] takes 8 to 20 MiB per thread and 0.6 %
    /// of the slice, on one thread too, and room for the keys that it sets aside when a few
    /// are out of place (about 1/8 of the slice) or merges when they are in a few sorted runs
    /// (up to half of them): see the memory of both modes in
    /// [`Voracious::voracious_mt`](crate::Voracious::voracious_mt). [`MtSort::sort_by_key`] has
    /// its own. Not a sort in place.
    pub fn low_memory(mut self, low_memory: bool) -> Self {
        self.low_memory = low_memory;
        self
    }

    /// Sorts the slice: `bool`, `char`, integers, `f32` / `f64`, and the arrays of a fixed
    /// length of words ([`MtSortable`]). Slices under 1 MiB (or of fewer than
    /// 65 536 keys, for those of 32 and 64 bits and the arrays of a fixed length), and elements
    /// of more than 64 bytes, are sorted on the calling thread, whatever was asked.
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
            1 if !(low_memory && copy_too_large(keys)) => T::alone_sort(keys),
            crew => in_pool(pool, || {
                if !(whole_pool(threads, pooled) && T::compared(keys, crew, low_memory)) {
                    T::crew_sort(keys, crew, low_memory)
                }
            }),
        }
    }

    /// Sorts the elements by `key` (`bool`, `char`, integers, `f32`, `f64`, or any type
    /// implementing [`SortKey`](crate::SortKey)). Elements with equal keys may come out in any
    /// order; with [`MtSort::stable`] they keep theirs. In development: always right, not yet
    /// as fast as it will be.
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

/// The largest slice that one thread copies in low memory mode ([`MtSort::low_memory`]): within
/// what the engine takes for a part that it sorts alone (blocks of 16 MiB, a buffer of 4), and
/// no more, since the engine is then faster than the sort of one thread, or as fast (16 MiB of
/// `u64` and of `[u64; 4]`: 0.76 and 0.54 of its time on an Apple M2; the arrays 0.52 on a Core
/// Ultra 185H).
const COPIED: usize = 8 << 20;

/// Whether the sort of one thread, which may take a buffer as large as `keys`, would take more
/// than the low memory mode allows it (`COPIED`): the multithread engine then sorts on that
/// thread alone, `keys` where they are. The elements too wide for it stay (`WIDEST`).
fn copy_too_large<T>(keys: &[T]) -> bool { size_of_val(keys) > COPIED && size_of::<T>() <= WIDEST }

/// The threads of the pool a sort runs in: `pool`, or the rayon pool it is called in.
fn pool_threads(pool: Option<&rayon::ThreadPool>) -> usize {
    pool.map_or_else(rayon::current_num_threads, |pool| pool.current_num_threads())
}

/// Whether a caller who asks for `threads` threads (0: no number) leaves the sort the whole
/// pool, of `pooled` threads: the sort by comparing takes every one of them.
fn whole_pool(threads: usize, pooled: usize) -> bool { threads == 0 || threads >= pooled }

/// Runs `sort` in `pool`, or where it is called.
fn in_pool<R: Send>(pool: Option<&rayon::ThreadPool>, sort: impl FnOnce() -> R + Send) -> R {
    match pool {
        Some(pool) => pool.install(sort),
        None => sort(),
    }
}

#[cfg(test)] mod tests;
