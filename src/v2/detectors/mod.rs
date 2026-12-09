//! Detectors: what reads the keys to find a shape sorted faster than by the
//! engine of the chain.
//!
//! - `inspect`: already sorted, reversed or constant (`presorted`), nearly
//!   sorted and its repair (`near_sorted`);
//! - `special`: distributions sorted faster than by a radix sort (narrow
//!   ranges, few values, heavy hitters, dense ranges, plateaus, floats).

pub(crate) mod inspect;
#[macro_use]
pub(crate) mod special;
