//! u64: the 64-bit chain (`chain64`, instance `cu64`).

/// Sorts `arr` (see `chain64`).
pub(crate) fn sort(arr: &mut [u64]) { super::chain64::cu64::sort(arr) }

/// The detectors of the chain, for the unit tests of `special`.
#[cfg(test)]
pub(crate) use super::chain64::cu64::detectors;
