//! The multithread sort's public entry (in development): `voracious_mt()`, a
//! builder over a slice, and the types it sorts.

use crate::v2::api::Sortable;
use crate::v2::engines::gargantua::arrays::of_narrow;
use crate::v2::engines::gargantua::float::{of_f32, of_f64};
use crate::v2::engines::gargantua::sized::{of_isize, of_usize};
use crate::v2::engines::gargantua::words::of_arrays;
use crate::v2::engines::gargantua::{sort_mt_cfg, Config};

mod sealed {
    pub trait Sealed {}
}

/// The element types the multithread sort takes: `bool`, `char`, every integer
/// type, `f32` / `f64` (in [`f64::total_cmp`] order), and the arrays of a fixed
/// length of `u8`, `u16`, `u32`, `u64` or `usize` words (`[u64; 2]`,
/// `[usize; 2]`, `[u8; 16]`...), in the arrays' own order: the first word first.
pub trait MtSortable: sealed::Sealed + Copy + Send + Sync {
    /// Sorts on `threads` threads (2 or more): the calling one and threads of
    /// the rayon pool it is called in; `low_memory`: see [`MtSort::low_memory`].
    #[doc(hidden)]
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool);

    /// Sorts on the calling thread.
    #[doc(hidden)]
    fn alone_sort(keys: &mut [Self]);
}


macro_rules! mt_sortable {
    ($as_keys:path: $($t:ty),*) => {$(
        impl sealed::Sealed for $t {}
        impl MtSortable for $t {
            fn crew_sort(keys: &mut [$t], threads: usize, low_memory: bool) {
                sort_mt_cfg($as_keys(keys), threads, Config::mt(low_memory), true)
            }

            fn alone_sort(keys: &mut [$t]) { <$t as Sortable>::sort_impl(keys) }
        }
    )*};
}
mt_sortable!(std::convert::identity: bool, char, u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);
mt_sortable!(of_usize: usize);
mt_sortable!(of_isize: isize);
mt_sortable!(of_f32: f32);
mt_sortable!(of_f64: f64);

impl<const N: usize> sealed::Sealed for [u64; N] {}
impl<const N: usize> MtSortable for [u64; N] {
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        sort_mt_cfg(of_arrays(keys), threads, Config::mt(low_memory), true)
    }

    fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
}

macro_rules! mt_sortable_arrays {
    ($($w:ty),*) => {$(
        impl<const N: usize> sealed::Sealed for [$w; N] {}
        impl<const N: usize> MtSortable for [$w; N] {
            fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
                sort_mt_cfg(of_narrow(keys), threads, Config::mt(low_memory), true)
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

/// Bytes of keys under which one thread sorts them: the threads cost more than
/// they bring (a sweep of 1 to 22 threads on 250 000 to 100 million keys, Core
/// Ultra 185H: the single-thread sort ahead under about 1 MiB of keys).
/// Provisional: one machine, to be measured on others.
pub(super) const ALONE_BYTES: usize = 1 << 20;

/// Bytes of keys per thread at least, when the caller names no number of
/// threads (the same sweep: about one thread per 512 KiB of keys does best
/// between `ALONE_BYTES` and the arrays that every core serves). Provisional.
pub(super) const THREAD_BYTES: usize = 1 << 19;

/// The threads for `bytes` of keys in a pool of `pool` threads on `cores`
/// physical cores: one under `ALONE_BYTES`; else `asked`, no more than the
/// pool has; with no number asked (0), one per core (the pool's threads at
/// most), and no more than one per `THREAD_BYTES`.
pub(super) fn threads_for(bytes: usize, asked: usize, pool: usize, cores: usize) -> usize {
    if bytes < ALONE_BYTES {
        return 1;
    }
    match asked {
        0 => cores.min(pool).min(bytes / THREAD_BYTES),
        _ => asked.min(pool),
    }
    .max(1)
}

/// `RadixSort::voracious_mt_sort`: `keys` on `threads` threads (0: one per core), with
/// a low memory: the sort it replaced worked in place.
pub(super) fn sort_on<T: MtSortable>(keys: &mut [T], threads: usize) {
    MtSort { keys, threads, pool: None, low_memory: true }.sort()
}

/// A multithread sort being set up: see [`RadixSortMt::voracious_mt`].
#[must_use = "nothing is sorted before `sort()` is called"]
pub struct MtSort<'a, T: MtSortable> {
    keys: &'a mut [T],
    threads: usize,
    pool: Option<&'a rayon::ThreadPool>,
    low_memory: bool,
}

impl<'a, T: MtSortable> MtSort<'a, T> {
    /// Sorts on `threads` threads (no more than the pool has) rather than on
    /// one per physical core; `0`: the default again.
    pub fn threads(mut self, threads: usize) -> Self {
        self.threads = threads;
        self
    }

    /// Sorts in `pool` rather than in the rayon pool this is called in.
    pub fn pool(mut self, pool: &'a rayon::ThreadPool) -> Self {
        self.pool = Some(pool);
        self
    }

    /// Whether to keep the memory used beside the slice low (`false` by default: the
    /// fastest sort). With `true`, no buffer grows with the slice: see the memory of
    /// both modes in [`RadixSortMt::voracious_mt`].
    pub fn low_memory(mut self, low_memory: bool) -> Self {
        self.low_memory = low_memory;
        self
    }

    /// Sorts the slice. Arrays under about 1 MiB of keys are sorted on the
    /// calling thread, whatever was asked.
    pub fn sort(self) {
        // Arrays of no word: nothing to order.
        if size_of::<T>() == 0 {
            return;
        }
        let Self { keys, threads, pool, low_memory } = self;
        match pool {
            Some(pool) => pool.install(|| sort_here(keys, threads, low_memory)),
            None => sort_here(keys, threads, low_memory),
        }
    }
}

/// Sorts `keys` in the rayon pool this is called in, on `asked` threads (0: the default).
fn sort_here<T: MtSortable>(keys: &mut [T], asked: usize, low_memory: bool) {
    let cores = crate::v2::cache::core_threads();
    match threads_for(size_of_val(keys), asked, rayon::current_num_threads(), cores) {
        1 => T::alone_sort(keys),
        threads => T::crew_sort(keys, threads, low_memory),
    }
}

/// The multithread radix sort of a slice (in development: its speed and its
/// defaults may change from one release to the next, not its results).
///
/// ```
/// use voracious_radix_sort::RadixSortMt;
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
/// keys.voracious_mt().pool(&pool).sort();
/// assert!(keys.is_sorted());
///
/// // With a memory beside the slice that does not grow with it.
/// keys.reverse();
/// keys.voracious_mt().low_memory(true).sort();
/// assert!(keys.is_sorted());
/// ```
pub trait RadixSortMt<T> {
    /// A multithread sort of the slice, started by [`MtSort::sort`]: on the
    /// calling thread and threads of the rayon pool it is called in (the
    /// global one outside of any pool), one per physical core (fewer for
    /// arrays of a few MiB); if the pool's threads are busy, the calling
    /// thread sorts alone. [`MtSort::threads`] names their number,
    /// [`MtSort::pool`] another pool. No thread is ever started by the sort.
    ///
    /// Unstable for the arrays of words (equal arrays are indistinguishable,
    /// as equal integers are).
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
    /// million to a billion keys), and as fast or faster elsewhere.
    fn voracious_mt(&mut self) -> MtSort<'_, T>
    where
        T: MtSortable;
}

impl<T> RadixSortMt<T> for [T] {
    fn voracious_mt(&mut self) -> MtSort<'_, T>
    where
        T: MtSortable,
    {
        MtSort { keys: self, threads: 0, pool: None, low_memory: false }
    }
}

#[cfg(test)] mod tests;
