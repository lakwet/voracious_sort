//! Dev only (feature `ab`): the f32 gate's LSD with its own digit choice on
//! x86 (written in for ARM on 2026-12-09; x86 pending the Core Ultra 185H:
//! the Ryzen gains at 20k-200k, the Haswell loses at 10k-50k).

use std::sync::atomic::AtomicUsize;

/// 1: the gate's LSD with its own digit choice beyond the stack buffer
/// (`wi32::lsd`) instead of byte digits (`lsd_bytes`).
pub(crate) static AB_LSD_AUTO: AtomicUsize = AtomicUsize::new(0);

/// 1: no `across_zero` step (its trial, 2026-12-09).
pub(crate) static AB_NO_ACROSS: AtomicUsize = AtomicUsize::new(0);
