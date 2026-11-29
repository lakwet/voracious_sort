//! Fused LSD radix sort: the key encoding is fused into the first scatter
//! pass and the decoding into the last one. Ideas from blazing-radix (MIT
//! License, Copyright (c) 2026 Max Tikhomirov): all histograms in one read on
//! several lanes; `u32` counters up to `u32::MAX` keys; 11-bit digits when
//! they save a pass; digits equal in every key skipped; 4 keys read before
//! being written, branch-free positions on the top digit; the scratch buffer
//! left uninitialized (fully written by the first pass).
//!
//! One module per key width and codec (`w32`, `wu64`, `wi16`...), made by
//! the `fused_lsd!` macro from the parts in `histogram.rs`, `scatter.rs` and
//! `passes.rs`.

#[macro_use]
mod histogram;
#[macro_use]
mod scatter;
#[macro_use]
mod passes;
pub(crate) mod short16;
#[cfg(feature = "ab")]
pub(crate) mod plan_ab;
#[cfg(feature = "ab")]
pub(crate) mod pack_ab;

pub(crate) use super::counter::Counter;
use std::mem::MaybeUninit;

/// Up to this size: `sort_unstable` on the encoded keys.
const LSD_MIN: usize = 128;
/// Below this size the byte histograms take one lane on the stack.
const SHORT_MAX: usize = 4096;
/// From this size 11-bit digits may be used.
const WIDE_MIN: usize = 8192;

/// Dev only (feature `ab`): the LSD with byte digits only (no 11-bit digits),
/// for the A/B examples (`lsd8`).
#[cfg(feature = "ab")]
pub(crate) static FORCE_BYTES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Up to this size 11-bit digits may be used on 32-bit keys: while keys and
/// buffer fit in half the L2 (beyond, their 2048 write streams leave the
/// cache).
fn wide_max_32() -> usize {
    // Dev only (feature `ab`): `AB_WIDE_MAX` replaces the bound.
    #[cfg(feature = "ab")]
    {
        static W: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
        if let Some(w) = *W.get_or_init(|| std::env::var("AB_WIDE_MAX").ok().and_then(|v| v.parse().ok())) {
            return w;
        }
    }
    let base = crate::v2::cache::budget(crate::v2::cache::Budget::Lsd11) / 2 / (2 * 4);
    // Dev only (feature `ab`, `AB_WIDE_L3=1`): keys and buffer within an
    // eighth of the L3 when one is reported (Ryzen: 8x the L2 bound, Haswell
    // 6x; measured best 8x and 4x); without an L3 the L2 bound stays.
    #[cfg(feature = "ab")]
    let base = {
        static L: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *L.get_or_init(|| std::env::var("AB_WIDE_L3").is_ok_and(|v| v == "1")) && !ab_old_on() {
            base.max(crate::v2::cache::largest_bytes() / 8 / (2 * 4))
        } else {
            base
        }
    };
    // Dev only (feature `ab`): `AB_WIDE_MUL` multiplies the bound.
    #[cfg(feature = "ab")]
    {
        static M: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        return base
            * *M.get_or_init(|| {
                std::env::var("AB_WIDE_MUL").ok().and_then(|v| v.parse().ok()).unwrap_or(1)
            });
    }
    #[allow(unreachable_code)]
    base
}

/// Dev only (feature `ab`, `AB_OLD=1`): the old-CPU profile of the copy, on
/// older Intel cores only (L2 under 512 KiB, `cache::old_intel`): the
/// routing trial on, the balanced two-digit plan and the L3 bound of the
/// 11-bit digits off (what only the Haswell gains or loses).
#[cfg(feature = "ab")]
pub(crate) fn ab_old_on() -> bool {
    static O: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *O.get_or_init(|| {
        std::env::var("AB_OLD").is_ok_and(|v| v == "1") && crate::v2::cache::old_intel()
    })
}

/// Dev only (feature `ab`): the packed-bits LSD trial (`plan_ab::lsd_packed`)
/// on keys in sort order, digits of 11 bits where the LSD would take them,
/// else bytes.
#[cfg(feature = "ab")]
pub(crate) fn ab_packed(keys: &mut [u32]) {
    let first = keys.first().copied().unwrap_or(0);
    let mask = keys.iter().fold(0u32, |a, &k| a | (k ^ first));
    pack_ab::pu32::lsd(keys, mask)
}

/// Dev only (feature `ab`): the histogram-first trial (`plan_ab::hist_msd`),
/// `AB_HOCC` occupied buckets per 1024 keys at most (default 16).
#[cfg(feature = "ab")]
pub(crate) fn ab_hist_msd(keys: &mut [u32]) {
    static O: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let o = *O.get_or_init(|| std::env::var("AB_HOCC").ok().and_then(|v| v.parse().ok()).unwrap_or(16));
    plan_ab::hist_msd(keys, o)
}

/// Dev only (feature `ab`): digit width of the packed LSD for `n` keys.
#[cfg(feature = "ab")]
pub(crate) fn ab_pack_width(n: usize) -> u32 {
    if (WIDE_MIN..=wide_max_32()).contains(&n) { 11 } else { 8 }
}

macro_rules! fused_lsd {
    ($uint:ty, $sint:ty, $name:ident, $wide_bits:expr, $codec:ident) => {
        pub(crate) mod $name {
            use super::{wide_max_32, Counter, MaybeUninit, LSD_MIN, SHORT_MAX, WIDE_MIN};

            const BITS: u32 = <$uint>::BITS;
            /// Varying bits (on a sample) from which 11-bit digits pay off.
            const WIDE_BITS: u32 = $wide_bits;

            key_codec!($codec, $uint, $sint);
            lsd_histograms!($uint);
            lsd_scatters!($uint);
            lsd_passes!($uint);
        }
    };
}

// Floats (total order), unsigned and signed integers.
fused_lsd!(u32, i32, w32, 20, float);
fused_lsd!(u64, i64, w64, 44, float);
fused_lsd!(u32, i32, wu32, 20, unsigned);
fused_lsd!(u64, i64, wu64, 44, unsigned);
fused_lsd!(u32, i32, wi32, 20, signed);
fused_lsd!(u64, i64, wi64, 44, signed);
fused_lsd!(u128, i128, wu128, 88, unsigned);
fused_lsd!(u128, i128, wi128, 88, signed);
// 8- and 16-bit integers (devour_sort): byte digits only (never wide).
// 16 bits: the chain has its own LSD (`narrow16`); kept for the tests.
#[cfg(test)]
fused_lsd!(u16, i16, wu16, 17, unsigned);
#[cfg(test)]
fused_lsd!(u16, i16, wi16, 17, signed);
fused_lsd!(u8, i8, wu8, 9, unsigned);
fused_lsd!(u8, i8, wi8, 9, signed);

#[cfg(test)] mod tests;
