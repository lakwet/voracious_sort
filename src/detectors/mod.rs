//! Detectors: what reads the keys to find a shape sorted faster than by the
//! engine of the chain.
//!
//! - `inspect`: already sorted, reversed or constant (`presorted`), nearly
//!   sorted and its repair (`near_sorted`);
//! - `special`: distributions sorted faster than by a radix sort (narrow
//!   ranges, few values, heavy hitters, dense ranges, plateaus, floats);
//! - `shape`: ordered keys and tight clusters, read on samples;
//! - `records`: the detectors of the records sorts (by key): few keys,
//!   heavy keys, their shared sample, the order of the keys;
//! - `verge`: the run search of Verge (long sorted runs kept, the chunks
//!   between them handed to the chain's engine);
//! - `chain32`, `char`, `chain64`, `narrow16`: the detectors proper to one
//!   chain of `devour` (probes, equal and order tests, few values, a
//!   dominant value, the chain's `detect`), as macros invoked in the chain's
//!   module (they use its aliases: `Key`, `codec`...);
//! - `shared`: the detectors written identically in several chains, defined
//!   once (macros invoked by those chains' detectors).

#[macro_use]
mod chain32;
#[macro_use]
mod chain64;
#[macro_use]
pub(crate) mod char;
pub(crate) mod inspect;
// The multithread sort's (`voracious_mt`).
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] pub(crate) mod multithread;
#[macro_use]
mod narrow16;
#[macro_use]
pub(crate) mod shared;
pub(crate) mod records;
pub(crate) mod shape;
#[macro_use]
pub(crate) mod special;
pub(crate) mod verge;
