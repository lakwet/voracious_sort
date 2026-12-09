//! Dev only (feature `ab`): the f32 ARM thresholds' trial (2026-12-09: tuned
//! on the Surface, the M2 lost 20k-200k and 5M-30M cells): the size from
//! which the signed-key LSD takes a chunk on ARM, the size from which the
//! rollercoaster takes it; 0 = the library's value.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub(crate) static AB_CHUNK_MIN: AtomicUsize = AtomicUsize::new(0);
pub(crate) static AB_ROLLER_MIN: AtomicUsize = AtomicUsize::new(0);
/// 1: the gate's LSD with its own digit choice (`lsd`: 11-bit digits where
/// they pay, e.g. 16 KiB pages) instead of byte digits (`lsd_bytes`).
pub(crate) static AB_LSD_AUTO: AtomicUsize = AtomicUsize::new(0);

/// `library`, or the trial's value when set.
#[inline(always)]
pub(crate) fn or(v: &AtomicUsize, library: usize) -> usize {
    match v.load(Relaxed) {
        0 => library,
        x => x,
    }
}
