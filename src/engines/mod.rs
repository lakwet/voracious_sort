//! The radix engines: fused LSD, diverting LSD (DLSD) and the in-place
//! rollercoaster MSD, one module per key width and codec; the in-place MSD
//! (`msd`: records by a key, and the bucket permutation shared with the
//! rollercoaster); the split by blocks of the large arrays (`pantagruel`);
//! the quicksort by registers (`vquick`, `vquick64`); sorting networks and
//! merges for short arrays (`small`; in registers, `tiny` with the networks
//! of `micro`);
//! the merges of sorted runs (`merge`: after Verge, the engines of ordered
//! data); the engines proper to one chain of `devour` (`chain32`, `char`,
//! `chain64`, `narrow16`: the counting on the stack, the short radix sort,
//! the reduced-buffer LSD, the 16-bit LSD and domain count...), as macros
//! invoked in the chain's module (they use its aliases: `Key`, `codec`...),
//! the identical ones once in `shared`.

#[macro_use]
mod codec;
pub(crate) mod bytes;
#[macro_use]
mod chain32;
#[macro_use]
mod chain64;
#[macro_use]
pub(crate) mod char;
pub(crate) mod counter;
pub(crate) mod counting;
pub(crate) mod dlsd;
pub(crate) mod elements;
// The multithread engine (`voracious_mt`); alone in the A/B builds and the tests.
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] pub(crate) mod gargantua;
pub(crate) mod lsd;
pub(crate) mod magnitude;
pub(crate) mod merge;
pub(crate) mod micro;
pub(crate) mod msd;
#[macro_use]
mod narrow16;
mod nets;
pub(crate) mod pantagruel;
pub(crate) mod roller;
#[macro_use]
mod shared;
pub(crate) mod simd32;
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] pub(crate) mod simd64;
pub(crate) mod small;
pub(crate) mod tiny;
#[cfg(target_arch = "x86_64")] pub(crate) mod vendor;
pub(crate) mod vquick;
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] pub(crate) mod vquick64;

/// Whether the CPU has cores of two kinds and equal shares of the work wait for the slow ones:
/// asked on x86-64 (`vendor::uneven_cores`), taken for false elsewhere (Apple M2: the
/// groups of `gargantua::mt::largest_group` shared from the same size on as on even cores).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn uneven_cores() -> bool {
    #[cfg(target_arch = "x86_64")]
    return vendor::uneven_cores();
    #[cfg(not(target_arch = "x86_64"))]
    false
}

/// Bytes of a staging slot of the scatter passes (LSD, DLSD): one cache line,
/// the unit the slots are flushed by. 64 bytes on x86 and the Snapdragon X;
/// Apple M has 128-byte lines (`cache::line_bytes`): the slot sizes are
/// array lengths fixed at compile time, so following the line read at run
/// time needs a choice between two instances, to measure on the M2.
pub(crate) const STAGING_LINE: usize = 64;

/// Bytes of an engine's scratch buffer kept on the stack (the LSD's, the
/// 16-bit short LSD's): a stack array has a size fixed at compile time, so
/// it is a structural budget, not a cache read. 16 KiB stays within the L1
/// data cache of every CPU measured (32-128 KiB) and far below a thread's
/// stack. A stack buffer beat a heap one by 2-4 % at 500-1k keys (Surface,
/// u32); the sizes beyond were never measured: to measure.
pub(crate) const STACK_BUDGET: usize = 16 << 10;
