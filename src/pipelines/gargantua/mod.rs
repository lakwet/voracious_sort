//! The multithread sort (`voracious_mt`, feature `voracious_multithread`): how many
//! threads sort an array (`threads_for`) and how (`way`), from its size:
//!
//! 1. up to `ALONE_KEYS`: the single-thread sort of its type (`api::mt`);
//! 2. up to `LOOKS_BYTES`: the detectors of that sort on the calling thread, then what is
//!    left in disorder split in place by regions; where the vectorised quicksort takes the
//!    keys, fewer detectors, then the keys sorted by pieces and merged;
//! 3. up to a share of the largest cache: the chain of the multithread detectors (`chain`,
//!    those of `detectors::multithread`) on the crew of threads, then the regions;
//! 4. over it: the same chain, then the split through slots (`engines::gargantua`), which
//!    calls the chain again for each part it sorts with several threads.
//!
//! The types without the paths of the small arrays go from 1 (up to `SPLIT_ALONE_BYTES`)
//! to 4.

pub(crate) mod chain;

#[cfg(feature = "voracious_multithread")] use crate::engines::gargantua::tuned::{self, Tuned};
#[cfg(feature = "voracious_multithread")]
use crate::engines::gargantua::{
    sort_by_pieces, sort_mt_cfg, sort_mt_looked, vectorised, Config, Key,
};

/// Keys under which one thread sorts them, on the paths of the small arrays (`Way::Looks`,
/// `Way::Regions`). Measured on three machines (Core Ultra 185H, Ryzen 9 3950X, Snapdragon
/// X), 32-bit and 64-bit keys, on the arrays in disorder: several threads take 0.65 to 0.99
/// of the time of one at 100 000 keys, 0.87 to 1.1 at 50 000.
#[cfg(feature = "voracious_multithread")]
pub(crate) const ALONE_KEYS: usize = 1 << 16;

/// Keys per thread at least there, when the caller names no number of threads: 4 to 8 threads
/// do best at 100 000 keys, 8 at 200 000, 8 to 16 at 300 000 (the same machines).
#[cfg(feature = "voracious_multithread")]
pub(crate) const THREAD_KEYS: usize = 1 << 14;

/// Keys per core at least for the small cores to join the fast ones (`cores_for`). Measured on
/// an Apple M2 (4 fast cores, 4 small ones; six key types, 13 to 15 shapes each, 6 rounds): the
/// fast ones alone take 0.88 to 1.01 of the time of all 8 up to 300 000 keys (37 500 per
/// core), 0.99 to 1.06 at 500 000 (62 500), and up to 1.11 for 32-bit keys at a million.
#[cfg(feature = "voracious_multithread")]
pub(crate) const SMALL_CORE_KEYS: usize = 3 << 14;

/// The bytes of keys for one thread and per thread of the split through slots (`Way::Split`), whose
/// threads each set up slots and buffers before the first key moves (a sweep of 1 to 22
/// threads on 250 000 to 100 million keys, Core Ultra 185H).
#[cfg(feature = "voracious_multithread")]
pub(crate) const SPLIT_ALONE_BYTES: usize = 1 << 20;
#[cfg(feature = "voracious_multithread")]
pub(crate) const SPLIT_THREAD_BYTES: usize = 1 << 19;

/// Bytes of keys up to which one thread looks for an order or a few values first. The
/// shapes these looks settle take one thread less time than several up to 2 MiB or so, and
/// more from 4 MiB on (the three machines above).
#[cfg(feature = "voracious_multithread")]
pub(crate) const LOOKS_BYTES: usize = 1 << 21;

/// The arrays split in place by regions take at most this share of the largest cache: the
/// split through slots wins over it on the three machines above, whose largest caches hold
/// 24, 16 and 12 MiB (from about 8, 5 and 4 MiB of keys on). Checked again with the first split
/// in as many packets as the caches ask for: the same on the two with an L3 (six key types,
/// every shape, 100 000 to 5 million keys).
#[cfg(feature = "voracious_multithread")]
const REGIONS_SHARE: usize = 3;

/// The same where the largest cache is an L2 that each cluster of cores has for itself: the
/// threads of the other clusters read the array from the memory or from that cluster. The
/// split wins from 700 000 keys on (Snapdragon X, 3 clusters of 12 MiB, and Apple M2, 16
/// MiB for its fast cores: at a million u32 keys the regions lose over 10 % to it on 40 and 14
/// shapes of 61, the split to them on 7 and 6). The integers only: the split of the floats, on
/// their magnitude, loses to the regions up to a third there (f32 at 700 000 keys, against the
/// best of two other sorts: 5 shapes of 69 lost with a third, 23 with a sixth).
#[cfg(feature = "voracious_multithread")]
const REGIONS_SHARE_OF_L2: usize = 6;

/// Bytes of the largest array split by regions; `clusters`: integers, and the largest cache, of
/// `largest` bytes, is an L2 shared by some of the cores only. The limit then stays over the
/// arrays that one thread looks at first (`LOOKS_BYTES`), if a third of the cache does: under
/// them the split through slots leaves a small array to one thread.
#[cfg(feature = "voracious_multithread")]
fn regions_max(largest: usize, clusters: bool) -> usize {
    let third = largest / REGIONS_SHARE;
    match clusters {
        true => (largest / REGIONS_SHARE_OF_L2).max(LOOKS_BYTES).min(third),
        false => third,
    }
}

/// How several threads sort an array.
#[cfg(feature = "voracious_multithread")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    /// The single-thread sort's detectors on the calling thread, then the regions for what
    /// they leave in disorder.
    Looks,
    /// The chain of the multithread detectors (`chain`), then the regions: the keys split
    /// in place, a group of successive values per thread (`Config::small`).
    Regions,
    /// The same chain, then the split through slots, the buckets gathered (`Config::mt`).
    Split,
}

/// Whether a type has the paths of the small arrays: the 32-bit and 64-bit keys, the ones they
/// are measured on, and whose single-thread sort has the detectors they rely on.
#[cfg(feature = "voracious_multithread")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Small {
    No,
    Integers,
    Floats,
}

#[cfg(feature = "voracious_multithread")]
impl Small {
    /// For keys of `bytes` bytes.
    pub(crate) const fn of(bytes: usize, floats: bool) -> Self {
        match (bytes, floats) {
            (4 | 8, false) => Self::Integers,
            (4 | 8, true) => Self::Floats,
            _ => Self::No,
        }
    }
}

/// The way for `bytes` of keys of a type that has the paths `small`; `low_memory`: the regions,
/// in place, up to a third of the largest cache for the integers of any CPU.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn way(bytes: usize, small: Small, low_memory: bool) -> Way {
    let paths = small != Small::No;
    match tuned::get(Tuned::Way, 0) {
        1 if paths => return Way::Looks,
        2 if paths => return Way::Regions,
        3 => return Way::Split,
        _ => {},
    }
    let largest = crate::cache::largest_bytes();
    let clusters = crate::cache::l2_cores() > 1 && largest == crate::cache::l2_bytes();
    let sooner = clusters && small == Small::Integers && !low_memory;
    if !paths || bytes > regions_max(largest, sooner) {
        Way::Split
    } else if bytes <= LOOKS_BYTES {
        Way::Looks
    } else {
        Way::Regions
    }
}

/// The threads that every core, and the fast cores alone, run.
#[cfg(feature = "voracious_multithread")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct Cores {
    pub(crate) all: usize,
    pub(crate) fast: usize,
}

#[cfg(feature = "voracious_multithread")]
impl Cores {
    /// This machine's.
    pub(crate) fn here() -> Self {
        Self { all: crate::cache::core_threads(), fast: crate::cache::fast_core_threads() }
    }
}

/// The cores that sort `keys` keys by `way`: the fast ones alone for a small array, whose
/// threads would wait for the small cores.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn cores_for(keys: usize, way: Way, cores: Cores) -> usize {
    match way != Way::Split && keys < cores.all * SMALL_CORE_KEYS {
        true => cores.fast,
        false => cores.all,
    }
}

/// The threads for `keys` keys of `size` bytes sorted by `way` in a pool of `pool` threads on
/// `cores` physical cores: one under `ALONE_KEYS`; else `asked`, no more than the pool has;
/// with no number asked (0), one per core (the pool's threads at most), and no more than one
/// per `THREAD_KEYS` (`SPLIT_ALONE_BYTES`, `SPLIT_THREAD_BYTES` for the split).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn threads_for(
    keys: usize,
    size: usize,
    way: Way,
    asked: usize,
    pool: usize,
    cores: usize,
) -> usize {
    let (amount, alone, each) = match way {
        Way::Split => (keys * size, SPLIT_ALONE_BYTES, SPLIT_THREAD_BYTES),
        Way::Looks | Way::Regions => (keys, ALONE_KEYS, THREAD_KEYS),
    };
    if amount < alone {
        return 1;
    }
    match asked {
        0 => cores.min(pool).min(amount / each),
        _ => asked.min(pool),
    }
    .max(1)
}

/// The widest key the crew sorts, in bytes: a cache line. A wider one no longer fits
/// several times in a bucket's buffer of the split pass (8 lines), and the engine's tables
/// of one key per bucket (256 keys each, several per level of its recursion, on the
/// stack) grow with it: 200 elements of 8 KiB overflowed a 1 MiB stack. Wider elements
/// are records: the calling thread sorts them, or `sort_by_key` on several.
#[cfg(feature = "voracious_multithread")]
pub(crate) const WIDEST: usize = crate::engines::STAGING_LINE;

/// The threads that sort `keys` (`small`: see `way`): `threads_for` their bytes, one for
/// keys over `WIDEST`.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn threads_of<T>(
    keys: &[T],
    small: Small,
    low_memory: bool,
    asked: usize,
    pool: usize,
    cores: Cores,
) -> usize {
    let (size, way) = (size_of::<T>(), way(size_of_val(keys), small, low_memory));
    match size > WIDEST {
        true => 1,
        false => threads_for(keys.len(), size, way, asked, pool, cores_for(keys.len(), way, cores)),
    }
}

/// Sorts `keys` on `threads` threads (2 or more: the calling one and threads of the rayon
/// pool it is called in), by their `way`; `low_memory`: with a memory beside them that
/// stays low (`Config::mt`; the regions are in place in both modes).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort<T: Key>(keys: &mut [T], small: Small, threads: usize, low_memory: bool) {
    match way(size_of_val(keys), small, low_memory) {
        Way::Looks => T::looks_with(keys, by_pieces::<T>(low_memory), &|piece| {
            in_disorder(piece, threads, low_memory)
        }),
        Way::Regions => sort_mt_cfg(keys, threads, Config::small(low_memory), true),
        Way::Split => sort_mt_cfg(keys, threads, Config::mt(low_memory), true),
    }
}

/// Whether the arrays of `Way::Looks` are sorted by pieces then merged rather than split by
/// regions: their pieces sorted by the vectorised quicksort, 0.72 to 0.88 of the time of the
/// regions at 100 000 to 300 000 keys (Ryzen 9 3950X, random keys), and no value or range slows
/// them down. At a million keys the regions do as well there and better on cores of two kinds
/// (0.6 of their time, Core Ultra 185H). They take twice the memory of the array: the regions
/// for a low memory.
#[cfg(feature = "voracious_multithread")]
fn by_pieces<T: Key>(low_memory: bool) -> bool { !low_memory && vectorised::<T>() }

/// How many times `ALONE_KEYS` the sort by pieces keeps on one thread on a CPU with cores of two
/// kinds: its threads wait for the slowest one. There (Core Ultra 185H, a pool of 16 threads,
/// 130 shapes of 32-bit keys, 4 rounds) the vectorised quicksort alone takes 0.62 to 0.94 of the
/// time of the threads at 100 000 keys and 0.89 to 0.97 at 200 000; at 300 000 the threads, as
/// many as elsewhere, beat it and beat fewer of them (1.08 to 1.36 with a quarter).
#[cfg(feature = "voracious_multithread")]
const UNEVEN: usize = 4;

/// The threads that sort `keys` keys by pieces, `threads` at most; `uneven`: on cores of two
/// kinds.
#[cfg(feature = "voracious_multithread")]
fn piece_threads(keys: usize, threads: usize, uneven: bool) -> usize {
    match uneven && keys < UNEVEN * ALONE_KEYS {
        true => 1,
        false => threads_for(keys, size_of::<u32>(), Way::Looks, 0, threads, threads),
    }
}

/// Whether the CPU has cores of two kinds.
#[cfg(feature = "voracious_multithread")]
fn uneven_cores() -> bool {
    #[cfg(target_arch = "x86_64")]
    return crate::engines::vendor::uneven_cores();
    #[cfg(not(target_arch = "x86_64"))]
    false // the sort by pieces is not taken there
}

/// Sorts a piece that the single-thread detectors leave in disorder, on fewer threads than
/// `threads` if it is small, or on the calling thread.
#[cfg(feature = "voracious_multithread")]
fn in_disorder<T: Key>(piece: &mut [T], threads: usize, low_memory: bool) {
    if by_pieces::<T>(low_memory) {
        return sort_by_pieces(piece, piece_threads(piece.len(), threads, uneven_cores()));
    }
    match threads_for(piece.len(), size_of::<T>(), Way::Looks, 0, threads, threads) {
        1 => T::leaf_sort(piece),
        threads => sort_mt_looked(piece, threads, Config::small(low_memory)),
    }
}

#[cfg(all(test, feature = "voracious_multithread"))] mod tests;
