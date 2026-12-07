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
#[cfg(feature = "ab")] pub(crate) mod plan_ab;
pub(crate) mod reduced;
#[cfg(feature = "ab")] pub(crate) mod reduced_ab;
pub(crate) mod short16;

pub(crate) use super::counter::Counter;
use std::mem::MaybeUninit;

/// Scratch space of the LSD passes: `n` writable slots. The library passes a
/// `Vec` (grown when needed, kept by the caller); the dev builds can pass a
/// buffer on the stack (`StackSlots`).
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

/// Dev only (feature `ab`): a scratch buffer on the stack.
#[cfg(feature = "ab")]
pub(crate) struct StackSlots<'a, T>(pub(crate) &'a mut [MaybeUninit<T>]);

#[cfg(feature = "ab")]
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
/// From this size 11-bit digits may be used.
const WIDE_MIN: usize = 8192;

/// Dev only (feature `ab`): the LSD with byte digits only (no 11-bit digits),
/// for the A/B examples (`lsd8`).
#[cfg(feature = "ab")]
pub(crate) static FORCE_BYTES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): byte-digit scatter passes of arrays beyond the
/// largest cache through per-bucket lines (`lsdntN`): 1 the lines flushed
/// by non-temporal stores (software write-combining + streaming), 2 the
/// same lines flushed by ordinary stores (write-combining alone).
#[cfg(feature = "ab")]
pub(crate) static NT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): one 64-byte line copied from `src` to the
/// 64-byte aligned `dst` by non-temporal stores (`STNP` on ARM,
/// `MOVNTDQ` on x86-64; elsewhere an ordinary copy).
///
/// # Safety
/// `src` readable and `dst` writable for 64 bytes, `dst` 64-byte aligned.
#[cfg(feature = "ab")]
#[inline(always)]
pub(crate) unsafe fn stream_line(src: *const u8, dst: *mut u8) {
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!(
            "ldp {a:q}, {b:q}, [{s}]",
            "ldp {c:q}, {d:q}, [{s}, #32]",
            "stnp {a:q}, {b:q}, [{t}]",
            "stnp {c:q}, {d:q}, [{t}, #32]",
            s = in(reg) src,
            t = in(reg) dst,
            a = out(vreg) _,
            b = out(vreg) _,
            c = out(vreg) _,
            d = out(vreg) _,
            options(nostack, preserves_flags)
        );
    }
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use std::arch::x86_64::{__m128i, _mm_loadu_si128, _mm_stream_si128};
        for i in 0..4 {
            let v = _mm_loadu_si128((src as *const __m128i).add(i));
            _mm_stream_si128((dst as *mut __m128i).add(i), v);
        }
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    unsafe {
        std::ptr::copy_nonoverlapping(src, dst, 64)
    }
}

/// Dev only (feature `ab`): orders the non-temporal stores before what
/// follows (x86-64 `SFENCE`; ARM: a data barrier).
#[cfg(feature = "ab")]
#[inline(always)]
pub(crate) fn stream_fence() {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::x86_64::_mm_sfence()
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!("dmb ish", options(nostack, preserves_flags))
    };
}

/// Dev only (feature `ab`): the user's histogram idea in the LSD (`lsdvN`):
/// when the top varying digit's buckets hold at most 1 / 2 / 4 keys (`LV`
/// 1 / 2 / 3), its pass alone (exact, or followed by an insertion sort).
#[cfg(feature = "ab")]
pub(crate) static LV: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`, chain trial `AB_BIG=1`): armed by the chain, the
/// LSD gives up after its counts (nothing written, `BIG_DECLINED` set) when
/// its top varying digit holds at most 4 buckets with 3 passes or more left
/// (packs: the DLSD on `key - min` needs fewer passes).
#[cfg(feature = "ab")]
pub(crate) static BIG_ARM: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "ab")]
pub(crate) static BIG_DECLINED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// The 11-bit digit bound with large pages: this many times the L2 one.
const WIDE_LARGE_PAGES: usize = 16;

/// Up to this size 11-bit digits may be used on 32-bit keys whatever their
/// passes: while keys and buffer fit in half the L2 (beyond, their 2048
/// write streams leave the cache). On x86, an eighth of the L3 when larger
/// (Ryzen: Timestamps 50k-100k 0.72-0.78, Clusters 0.87-0.91, nothing
/// worse); ARM keeps the L2 bound.
fn wide_cache_max_32() -> usize {
    let base = crate::v2::cache::budget(crate::v2::cache::Budget::Lsd11) / 2 / (2 * 4);
    if cfg!(not(target_arch = "aarch64")) && !ab_old_on() {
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

/// Dev only (feature `ab`, `AB_OLD=1`): the old-CPU profile of the copy, on
/// older Intel cores only (L2 under 512 KiB, `cache::old_intel`): the
/// routing trial on, the balanced two-digit plan and the L3 bound of the
/// 11-bit digits off (what only the Haswell gains or loses).
#[cfg(not(feature = "ab"))]
#[inline(always)]
pub(crate) fn ab_old_on() -> bool { false }
#[cfg(feature = "ab")]
pub(crate) fn ab_old_on() -> bool {
    static O: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *O.get_or_init(|| {
        std::env::var("AB_OLD").is_ok_and(|v| v == "1") && crate::v2::cache::old_intel()
    })
}

/// Dev only (feature `ab`): the packed-bits LSD trial (`pack::lsd`)
/// on keys in sort order, digits of 11 bits where the LSD would take them,
/// else bytes.
#[cfg(feature = "ab")]
pub(crate) fn ab_packed(keys: &mut [u32]) {
    let first = keys.first().copied().unwrap_or(0);
    let mask = keys.iter().fold(0u32, |a, &k| a | (k ^ first));
    if !pack::p32::lsd(keys, mask) {
        wu32::lsd(keys);
    }
}

/// Dev only (feature `ab`): the packed-bits LSD on u64 keys in sort order.
#[cfg(feature = "ab")]
pub(crate) fn ab_packed64(keys: &mut [u64]) {
    let first = keys.first().copied().unwrap_or(0);
    let mask = keys.iter().fold(0u64, |a, &k| a | (k ^ first));
    if !pack::p64::lsd(keys, mask) {
        wu64::lsd(keys);
    }
}

macro_rules! fused_lsd {
    ($uint:ty, $sint:ty, $name:ident, $wide_bits:expr, $codec:ident) => {
        pub(crate) mod $name {
            use super::digit::{Digit, Shift};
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
