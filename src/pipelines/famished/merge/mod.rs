//! Stable merges of sorted runs of records.

mod gap;
mod kernels;
mod kway;
#[cfg(test)] mod tests;
mod two;

pub(crate) use gap::*;
pub(crate) use kernels::*;
pub(crate) use kway::*;
pub(crate) use two::*;
