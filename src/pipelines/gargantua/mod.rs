//! The multithread sort (`voracious_mt`, feature `voracious_multithread`): how many
//! threads sort an array (`threads_for`) and how (`way`), from its size:
//!
//! 1. up to `ALONE_KEYS`: the single-thread sort of its type (`api::mt`);
//! 2. up to `LOOKS_BYTES`: the detectors of that sort on the calling thread, then what is
//!    left in disorder split in place by regions; where the vectorised quicksort takes the
//!    keys, fewer detectors, and keys mostly repeated sorted by pieces and merged;
//! 3. up to a share of the largest caches: the chain of the multithread detectors (`chain`,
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

/// The keys of `size` bytes per thread at least there: `THREAD_KEYS`, fewer for keys so wide that
/// the buffer of an even group, three quarters of `FRESH_BUFFER` at most, would come fresh from the
/// system (100 000 `u64` keys, Ryzen 9 3950X, fresh pages: 8 threads take 0.6 of the time of 6,
/// whose groups are just over `FRESH_BUFFER`).
#[cfg(feature = "voracious_multithread")]
fn thread_keys(size: usize) -> usize {
    THREAD_KEYS.min(crate::cache::FRESH_BUFFER / 4 * 3 / size.max(1)).max(1)
}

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

/// The arrays split in place by regions take at most this share of the largest caches of the
/// machine, all of them together, and no more than one of them: over it the split through slots
/// wins. An L2 (Snapdragon X, 12 MiB): from about 4 MiB of keys on. One L3 of 24 MiB (Core
/// Ultra 185H): from 8 MiB on (64-bit keys, 16 to 24 MiB: 0.7 to 0.9 of the regions' time).
/// Four L3 of 16 MiB (Ryzen 9 3950X): the regions take 0.65 to 0.85 of the split's time from
/// 5 to 16 MiB, as much at 20 (16 threads, every shape, the buffers on fresh pages, which the
/// split needs and they do not).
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

/// Bytes of the largest array split by regions: the largest caches hold `largest` bytes each,
/// `l3s` of them (0: they are L2). `clusters`: integers, and an L2 shared by some of the cores
/// only. The limit then stays over the arrays that one thread looks at first (`LOOKS_BYTES`), if
/// a third of the cache does: under them the split through slots leaves a small array to one
/// thread.
#[cfg(feature = "voracious_multithread")]
fn regions_max(largest: usize, l3s: usize, clusters: bool) -> usize {
    let third = largest / REGIONS_SHARE;
    match (l3s, clusters) {
        (0, true) => (largest / REGIONS_SHARE_OF_L2).max(LOOKS_BYTES).min(third),
        (0, false) => third,
        _ => largest.saturating_mul(l3s) / REGIONS_SHARE,
    }
    .min(largest)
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

/// Whether a type has the paths of the small arrays: the 32-bit and 64-bit keys, whose
/// single-thread sort has the detectors that `Way::Looks` relies on; the arrays of a fixed length,
/// whose has none: the regions alone.
#[cfg(feature = "voracious_multithread")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Small {
    No,
    Integers,
    Floats,
    Arrays,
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
/// in place, up to a third of an L2 for the integers of any CPU.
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
    let l3s = crate::cache::l3_count();
    let clusters = crate::cache::l2_cores() > 1 && l3s == 0;
    let sooner = clusters && small == Small::Integers && !low_memory;
    if !paths || bytes > regions_max(largest, l3s, sooner) {
        Way::Split
    } else if bytes <= LOOKS_BYTES && small != Small::Arrays {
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
/// `cores` physical cores: one under `ALONE_KEYS` (`SPLIT_ALONE_BYTES` of wider ones); else
/// `asked`, no more than the pool has;
/// with no number asked (0), one per core (the pool's threads at most), and no more than one
/// per `thread_keys` (`SPLIT_ALONE_BYTES`, `SPLIT_THREAD_BYTES` for the split).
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
        Way::Looks | Way::Regions => {
            (keys, ALONE_KEYS.min(SPLIT_ALONE_BYTES / size.max(1)), thread_keys(size))
        },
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

/// Whether the keys left in disorder may be sorted by pieces then merged (`repeated`): the keys
/// that the vectorised quicksort takes, but for a low memory.
#[cfg(feature = "voracious_multithread")]
fn by_pieces<T: Key>(low_memory: bool) -> bool { !low_memory && vectorised::<T>() }

/// Whether most of `keys` are copies of one another, on a sample: at least `COPIES` quarters of it.
/// Their pieces are then sorted by the vectorised quicksort and merged value by value, which
/// takes 0.15 to 0.5 of the time of the regions (one random key in 40 or in 20, 4 or 16 values;
/// Ryzen 9 3950X, 100 000 to 300 000 keys of 32 bits, fresh pages). On other keys the pieces
/// take twice the time of the regions: their buffers, twice the array, come fresh from the
/// system. No bet: both sort any keys.
#[cfg(feature = "voracious_multithread")]
fn repeated<T: Key>(keys: &[T]) -> bool {
    let mut sample = crate::detectors::multithread::top::sample(keys);
    sample.sort_unstable();
    let copies = sample.windows(2).filter(|pair| pair[0] == pair[1]).count();
    4 * copies >= COPIES * sample.len()
}

/// Quarters of the sample of `repeated`: with half of the keys copies of a few values and the
/// others random, the regions win again.
#[cfg(feature = "voracious_multithread")]
const COPIES: usize = 3;

/// How many times `ALONE_KEYS` the sort by pieces keeps on one thread on a CPU with cores of two
/// kinds: its threads wait for the slowest one. There (Core Ultra 185H, a pool of 16 threads,
/// 130 shapes of 32-bit keys, 4 rounds) the vectorised quicksort alone takes 0.62 to 0.94 of the
/// time of the threads at 100 000 keys and 0.89 to 0.97 at 200 000; at 300 000 the threads, as
/// many as elsewhere, beat it and beat fewer of them (1.08 to 1.36 with a quarter).
#[cfg(feature = "voracious_multithread")]
const UNEVEN: usize = 4;

/// Whether `keys` keys stay on one thread, where the vectorised quicksort sorts them; `uneven`: on
/// cores of two kinds. There (Core Ultra 185H, 16 threads, fresh pages, 8 shapes, 6 rounds) the
/// regions take 1.1 to 1.6 times as long on 70 000 to 200 000 floats of 32 bits, as long on
/// 260 000, half on 400 000; on integers they win from 100 000 on (0.6 to 0.9).
#[cfg(feature = "voracious_multithread")]
fn alone<T: Key>(keys: usize, uneven: bool) -> bool {
    T::FLOATS && uneven && keys < UNEVEN * ALONE_KEYS
}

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
    let few = alone::<T>(piece.len(), uneven_cores());
    if by_pieces::<T>(low_memory) && (few || repeated(piece)) {
        return sort_by_pieces(piece, piece_threads(piece.len(), threads, uneven_cores()));
    }
    match threads_for(piece.len(), size_of::<T>(), Way::Looks, 0, threads, threads) {
        1 => T::leaf_sort(piece),
        threads => sort_mt_looked(piece, threads, Config::small(low_memory)),
    }
}

#[cfg(all(test, feature = "voracious_multithread"))] mod tests;
