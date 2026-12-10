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

pub(crate) mod digit;
#[macro_use]
mod histogram;
#[macro_use]
mod scatter;
#[macro_use]
mod passes;
pub(crate) mod pack;
pub(crate) mod reduced;
pub(crate) mod short16;

pub(crate) use super::counter::Counter;
use std::mem::MaybeUninit;

/// Scratch space of the LSD passes: `n` writable slots. A `Vec` (grown when
/// needed, kept by the caller) or a buffer on the stack (`StackSlots`: the
/// small arrays' byte LSD, `lsd_bytes`).
pub(crate) trait Slots<T> {
    fn slots(&mut self, n: usize) -> *mut T;
}

impl<T> Slots<T> for Vec<MaybeUninit<T>> {
    #[inline(always)]
    fn slots(&mut self, n: usize) -> *mut T {
        if self.len() < n {
            self.reserve(n - self.len());
            // SAFETY: `MaybeUninit` needs no initialization.
            unsafe { self.set_len(n) };
        }
        self.as_mut_ptr() as *mut T
    }
}

/// A scratch buffer on the stack.
pub(crate) struct StackSlots<'a, T>(pub(crate) &'a mut [MaybeUninit<T>]);

impl<T> Slots<T> for StackSlots<'_, T> {
    #[inline(always)]
    fn slots(&mut self, n: usize) -> *mut T {
        assert!(n <= self.0.len());
        self.0.as_mut_ptr() as *mut T
    }
}

/// Up to this size: `sort_unstable` on the encoded keys.
const LSD_MIN: usize = 128;
/// Below this size the byte histograms take one lane on the stack.
const SHORT_MAX: usize = 4096;
/// From this size 11-bit digits may be used: at least 4 keys per bucket
/// of an 11-bit digit (2048 buckets), so the larger tables (zeroed, summed)
/// are paid by the pass they save (the same 8192 as blazing-radix). A cost
/// argument, never measured here: to measure.
const WIDE_MIN: usize = 4 << 11;

/// The 11-bit digit bound with large pages: this many times the L2 one.
const WIDE_LARGE_PAGES: usize = 16;

/// Up to this size 11-bit digits may be used on 32-bit keys whatever their
/// passes: while keys and buffer fit in half the L2 (beyond, their 2048
/// write streams leave the cache). On x86, an eighth of the L3 when larger
/// (Ryzen: Timestamps 50k-100k 0.72-0.78, Clusters 0.87-0.91, nothing
/// worse); ARM keeps the L2 bound.
fn wide_cache_max_32() -> usize {
    let base = crate::v2::cache::budget(crate::v2::cache::Budget::Lsd11) / 2 / (2 * 4);
    if cfg!(not(target_arch = "aarch64")) {
        base.max(crate::v2::cache::largest_bytes() / 8 / (2 * 4))
    } else {
        base
    }
}

/// Up to this size 11-bit digits may be used on 32-bit keys: the cache bound,
/// 16 times further with large pages. Each 16 KiB page covers four times the
/// bytes of a 4 KiB one, so the 2048 write streams of an 11-bit digit stay
/// within reach of the TLB far beyond the L2 bound. M2 (its 16 MiB L2 read),
/// cold, against the rivals, u32 / i32 lost cells at 2M / 5M / 10M keys:
/// 12-15 -> 2-5 (x4 only fixed 2M); on the 4 KiB pages of the Snapdragon X
/// the same x16 lost at 5M-10M (Unif 0.76 -> 0.96).
fn wide_max_32() -> usize {
    let base = wide_cache_max_32();
    if crate::v2::cache::large_pages() {
        base * WIDE_LARGE_PAGES
    } else {
        base
    }
}

/// x86-64 generic builds: whether the BMI2 twins of the 32-bit LSDs run (the
/// CPU has BMI2; dev switch `AB_NO_BMI2_LSD` off). Their passes shift digits
/// by run-time amounts: `shr r, cl` costs 3 uops on Intel cores, `shrx` 1
/// (the same reason as the DLSD's twin, `dlsd::bmi2`).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[inline(always)]
fn bmi2() -> bool {
    #[cfg(feature = "ab")]
    if AB_NO_BMI2_LSD.load(std::sync::atomic::Ordering::Relaxed) {
        return false;
    }
    super::dlsd::bmi2()
}

/// One LSD module per key width and codec. `twin`: the module compiled with
/// BMI2 that the entries call when the CPU has it; `tf`: the target feature
/// of a twin's functions.
macro_rules! fused_lsd {
    (
        $uint:ty, $sint:ty, $name:ident, $codec:ident
        $(; twin $twin:ident)? $(; tf $tf:literal)?
    ) => {
        pub(crate) mod $name {
            use super::digit::{Digit, Shift};
            use super::{wide_max_32, Counter, MaybeUninit, LSD_MIN, SHORT_MAX, WIDE_MIN};

            const BITS: u32 = <$uint>::BITS;

            key_codec!($codec, $uint, $sint);
            lsd_histograms!($uint $(; tf $tf)?);
            lsd_scatters!($uint);
            lsd_passes!($uint $(; twin $twin)? $(; tf $tf)?);
        }
    };
}

// Floats (total order), unsigned and signed integers.
fused_lsd!(u32, i32, w32, float; twin w32_bmi2);
fused_lsd!(u64, i64, w64, float);
fused_lsd!(u32, i32, wu32, unsigned; twin wu32_bmi2);
fused_lsd!(u64, i64, wu64, unsigned);
fused_lsd!(u32, i32, wi32, signed; twin wi32_bmi2);
fused_lsd!(u64, i64, wi64, signed);
fused_lsd!(u128, i128, wu128, unsigned);
fused_lsd!(u128, i128, wi128, signed);
// x86-64 generic builds: the 32-bit LSDs compiled with BMI2 (`bmi2`).
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
fused_lsd!(u32, i32, w32_bmi2, float; tf "bmi2");
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
fused_lsd!(u32, i32, wu32_bmi2, unsigned; tf "bmi2");
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
fused_lsd!(u32, i32, wi32_bmi2, signed; tf "bmi2");
// 8- and 16-bit integers (devour_sort): byte digits only (never wide).
// 16 bits: the chain has its own LSD (`narrow16`); kept for the tests.
#[cfg(test)]
fused_lsd!(u16, i16, wu16, unsigned);
#[cfg(test)]
fused_lsd!(u16, i16, wi16, signed);
fused_lsd!(u8, i8, wu8, unsigned);
fused_lsd!(u8, i8, wi8, signed);

#[cfg(test)] mod tests;

/// Dev only (feature `ab`): the switches and helpers of the A/B trials of this
/// module (`ab_flags.rs`), re-exported here so that their paths stay the same.
#[cfg(feature = "ab")]
mod ab_flags;
#[cfg(feature = "ab")]
#[allow(unused_imports)]
pub(crate) use ab_flags::*;
