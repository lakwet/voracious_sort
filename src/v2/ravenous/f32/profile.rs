//! The float profile of the 32-bit chain instance `cf32` (see
//! `devour::profile32`): its choices for f32 raw bits.

/// `short32`: rule A (8 spread probes within 1024 values: the SIMD networks).
pub(crate) const NET_NARROW: bool = true;
/// `short32`, ARM: the scan skipped when the probes span at least n values.
pub(crate) const SKIP_SCAN: bool = true;
/// `short32`: the low bound clamped at 0 (saws, ranges from their minimum).
pub(crate) const BOUNDS_FIX: bool = true;

/// ARM: every chunk of at least this many keys to the rollercoaster
/// (Surface 3M-10M: 3.65-4.16 ns per key against the LSD's 4.3-6.8 and
/// blazing's 4.7-6.5; Saw 0.60-0.64 of the time). Not on x86: the MSD's key
/// by key permutation hits the TLB there (Core Ultra 185H 10M: 42/3/1 won /
/// tied / lost against the best rival without, 34/4/8 with it).
pub(crate) const ROLLER_MIN: usize =
    if cfg!(target_arch = "aarch64") { 1 << 21 } else { usize::MAX };

/// `ROLLER_MIN` (dev builds: the ARM thresholds' trial).
#[inline(always)]
pub(crate) fn roller_min() -> usize {
    #[cfg(feature = "ab")]
    return super::ab_flags::or(&super::ab_flags::AB_ROLLER_MIN, ROLLER_MIN);
    #[cfg(not(feature = "ab"))]
    ROLLER_MIN
}

/// The nearly sorted repair without holes (Timestamps: noise at every step
/// of the values; `inspect::near_sorted::repair_ascending_from_with`).
pub(crate) const REPAIR_LOCAL: bool = true;

/// The float steps after the order steps.
#[inline(always)]
pub(crate) fn hook(a: &mut [i32]) -> bool { super::hook::float_steps(a) }

/// The byte LSD for signed keys of few exponents in the small arrays.
#[inline(always)]
pub(crate) fn small_engine(bits: &mut [u32]) -> bool { super::lsd_gate::small(bits) }

/// The byte LSD for signed keys of few exponents in the large arrays.
#[inline(always)]
pub(crate) fn chunk_engine(bits: &mut [u32]) -> bool { super::lsd_gate::chunk(bits) }
