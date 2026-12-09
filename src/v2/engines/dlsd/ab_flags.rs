//! Dev only (feature `ab`): the DLSD's A/B switches.

use std::sync::atomic::AtomicBool;

/// x86 generic builds: the BMI2 twin of the 32-bit stack DLSD not taken
/// (`bmi2` false), its trial (2026-12-09).
pub(crate) static AB_NO_BMI2: AtomicBool = AtomicBool::new(false);
