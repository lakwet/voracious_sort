//! The multithread sort (`voracious_mt`, feature `voracious_multithread`): how many
//! threads sort an array (`threads_for`), then, on the crew of these threads, the chain of
//! detectors (`chain`, those of `detectors::multithread`) in front of the engine
//! (`engines::gargantua`), which calls the chain again for each part it sorts with
//! several threads. An array too small for threads goes to the single-thread sort of
//! its type (`api::mt`).

pub(crate) mod chain;

#[cfg(feature = "voracious_multithread")]
use crate::v2::engines::gargantua::{sort_mt_cfg, Config, Key};

/// Bytes of keys under which one thread sorts them: the threads cost more than
/// they bring (a sweep of 1 to 22 threads on 250 000 to 100 million keys, Core
/// Ultra 185H: the single-thread sort ahead under about 1 MiB of keys).
/// Provisional: one machine, to be measured on others.
#[cfg(feature = "voracious_multithread")]
pub(crate) const ALONE_BYTES: usize = 1 << 20;

/// Bytes of keys per thread at least, when the caller names no number of
/// threads (the same sweep: about one thread per 512 KiB of keys does best
/// between `ALONE_BYTES` and the arrays that every core serves). Provisional.
#[cfg(feature = "voracious_multithread")]
pub(crate) const THREAD_BYTES: usize = 1 << 19;

/// The threads for `bytes` of keys in a pool of `pool` threads on `cores`
/// physical cores: one under `ALONE_BYTES`; else `asked`, no more than the
/// pool has; with no number asked (0), one per core (the pool's threads at
/// most), and no more than one per `THREAD_BYTES`.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn threads_for(bytes: usize, asked: usize, pool: usize, cores: usize) -> usize {
    if bytes < ALONE_BYTES {
        return 1;
    }
    match asked {
        0 => cores.min(pool).min(bytes / THREAD_BYTES),
        _ => asked.min(pool),
    }
    .max(1)
}

/// Sorts `keys` on `threads` threads (2 or more: the calling one and threads of the rayon
/// pool it is called in), with a memory beside them that stays low if `low_memory`
/// (`Config::mt`).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort<T: Key>(keys: &mut [T], threads: usize, low_memory: bool) {
    sort_mt_cfg(keys, threads, Config::mt(low_memory), true)
}
