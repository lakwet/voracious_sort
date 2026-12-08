//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `v2::dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

/// Dev only (feature `ab`): the digit cap of the next sorts (0: the
/// library's `MAX_DIGIT_BITS`).
pub(crate) static AB_MAX_DIGIT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Dev only (feature `ab`): no gapped digits in the next sorts
/// (`ab_set_no_gapped`).
pub(crate) static AB_NO_GAPPED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the DLSD's prefix sort compiled for AVX2 + BMI2.
pub(crate) static AB_BMI2: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
