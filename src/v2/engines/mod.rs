//! The radix engines: fused LSD, diverting LSD (DLSD) and the in-place
//! rollercoaster MSD, one module per key width and codec; the in-place MSD
//! (`msd`: records by a key, and the bucket permutation shared with the
//! rollercoaster); sorting networks and merges for short arrays (`small`);
//! the merges of sorted runs (`merge`: after Verge, the engines of ordered
//! data).

#[macro_use]
mod codec;
pub(crate) mod bytes;
pub(crate) mod counter;
pub(crate) mod counting;
pub(crate) mod dlsd;
pub(crate) mod lsd;
pub(crate) mod merge;
pub(crate) mod msd;
pub(crate) mod roller;
pub(crate) mod small;

/// Bytes of a staging slot of the scatter passes (LSD, DLSD): one cache line,
/// the unit the slots are flushed by. 64 bytes on x86 and the Snapdragon X;
/// Apple M has 128-byte lines (`cache::line_bytes`): the slot sizes are
/// array lengths fixed at compile time, so following the line read at run
/// time needs a choice between two instances, to measure on the M2.
pub(crate) const STAGING_LINE: usize = 64;
