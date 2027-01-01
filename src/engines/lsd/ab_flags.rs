//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

/// Dev only (feature `ab`): the LSD with byte digits only (no 11-bit digits),
/// for the A/B examples (`lsd8`).
pub(crate) static FORCE_BYTES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`), trial for wide cores (`lsdwN`): bit 0 the plain scatter by
/// blocks of 8 keys (4 in the library), bit 1 the 11-bit digits counted in 4 tables (2).
pub(crate) static WIDE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Whether the trial `bit` of `WIDE` is on.
#[inline]
pub(crate) fn trial_wide(bit: u8) -> bool {
    WIDE.load(std::sync::atomic::Ordering::Relaxed) & bit != 0
}

/// Dev only (feature `ab`): the packed-bits LSD trial (`pack::lsd`)
/// on keys in sort order, digits of 11 bits where the LSD would take them,
/// else bytes.
pub(crate) fn ab_packed(keys: &mut [u32]) {
    let first = keys.first().copied().unwrap_or(0);
    let mask = keys.iter().fold(0u32, |a, &k| a | (k ^ first));
    if !pack::p32::lsd(keys, mask) {
        wu32::lsd(keys);
    }
}
