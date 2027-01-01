//! The float profile of the 32-bit chain instance `cf32` (see
//! `devour::profile32`): its choices for f32 raw bits.

/// `short32`: rule A (8 spread probes within 1024 values: the SIMD networks).
pub(crate) const NET_NARROW: bool = true;
/// `short32`, ARM: the scan skipped when the probes span at least n values.
pub(crate) const SKIP_SCAN: bool = true;
/// `short32`: the low bound clamped at 0 (saws, ranges from their minimum).
pub(crate) const BOUNDS_FIX: bool = true;
/// A dominant value set aside (the integers' choice): not measured on
/// floats, `sort_unstable` as before.
pub(crate) const DOM_ASIDE: bool = false;

/// ARM with 4 KiB pages: every chunk of at least `roller_keys` keys to the
/// rollercoaster (Surface 3M-10M: 3.65-4.16 ns per key against the LSD's
/// 4.3-6.8 and blazing's 4.7-6.5; Saw 0.60-0.64 of the time), where the LSD
/// is past its 11-bit bound. Not with large pages: the LSD keeps 11-bit
/// digits at every size there (`lsd::wide_bound_32`; M2 f32 against blazing,
/// 20M / 30M lost 16 / 19 -> 2 / 3, the rollercoaster's Saw and Int_0..n
/// cells given back). Not on x86: the MSD's key by key permutation hits the
/// TLB there (Core Ultra 185H 10M: 42/3/1 won / tied / lost against the best
/// rival without, 34/4/8 with it).
pub(crate) fn roller_min() -> usize {
    if cfg!(target_arch = "aarch64") && !crate::cache::large_pages() {
        roller_keys(crate::cache::l2_bytes(), crate::cache::page_bytes())
    } else {
        usize::MAX
    }
}

/// Keys whose 4 bytes fill two thirds of the L2, times the page's multiple of
/// 4 KiB: the LSD stays ahead while its buffer and write streams fit, longer
/// when each page covers more bytes (the TLB reaches further). Surface (12 MiB
/// L2, 4 KiB pages): 2^21, its measured best (1M-30M: 2^22, 2^23 or never no
/// better); M2 (16 MiB, 16 KiB pages): 11.2M, where the fixed 2^21 lost 5M
/// 12 -> 4 and 10M 9 -> 3 cells against the LSD.
pub(crate) fn roller_keys(l2: usize, page: usize) -> usize { l2 / 3 * 2 * (page / 4096).max(1) / 4 }

/// Not the split by blocks: `vquick` counts the values that come back over and over (sensors: a
/// thousand of them), which this one sorts key by key, in twice the time (Core Ultra 185H).
pub(crate) const BLOCKS: bool = false;

/// The nearly sorted repair without holes (Timestamps: noise at every step
/// of the values; `inspect::near_sorted::repair_ascending_from_with`).
pub(crate) const REPAIR_LOCAL: bool = true;

/// The float steps after the order steps, whatever engine follows.
#[inline(always)]
pub(crate) fn hook(a: &mut [i32], own: bool) -> bool { super::hook::float_steps(a, own) }

/// The byte LSD for signed keys of few exponents in the small arrays.
#[inline(always)]
pub(crate) fn small_engine(bits: &mut [u32]) -> bool { super::lsd_gate::small(bits) }

/// The byte LSD for signed keys of few exponents in the large arrays.
#[inline(always)]
pub(crate) fn chunk_engine(bits: &mut [u32]) -> bool { super::lsd_gate::chunk(bits) }
