//! i64: the 64-bit chain (`chain64`, instance `ci64`).

/// Sorts `arr` (see `chain64`).
pub(crate) fn sort(arr: &mut [i64]) { super::chain64::ci64::sort(arr) }

/// The detectors of the chain, for the unit tests of `special`.
#[cfg(test)]
pub(crate) use super::chain64::ci64::detectors;
