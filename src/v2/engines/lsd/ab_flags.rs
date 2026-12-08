//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `v2::dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

/// Dev only (feature `ab`): the LSD with byte digits only (no 11-bit digits),
/// for the A/B examples (`lsd8`).
pub(crate) static FORCE_BYTES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): byte-digit scatter passes of arrays beyond the
/// largest cache through per-bucket lines (`lsdntN`): 1 the lines flushed
/// by non-temporal stores (software write-combining + streaming), 2 the
/// same lines flushed by ordinary stores (write-combining alone).
pub(crate) static NT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`): one 64-byte line copied from `src` to the
/// 64-byte aligned `dst` by non-temporal stores (`STNP` on ARM,
/// `MOVNTDQ` on x86-64; elsewhere an ordinary copy).
///
/// # Safety
/// `src` readable and `dst` writable for 64 bytes, `dst` 64-byte aligned.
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
pub(crate) static LV: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Dev only (feature `ab`, chain trial `AB_BIG=1`): armed by the chain, the
/// LSD gives up after its counts (nothing written, `BIG_DECLINED` set) when
/// its top varying digit holds at most 4 buckets with 3 passes or more left
/// (packs: the DLSD on `key - min` needs fewer passes).
pub(crate) static BIG_ARM: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) static BIG_DECLINED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) fn ab_old_on() -> bool {
    static O: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *O.get_or_init(|| {
        std::env::var("AB_OLD").is_ok_and(|v| v == "1") && crate::v2::cache::old_intel()
    })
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

/// Dev only (feature `ab`): the packed-bits LSD on u64 keys in sort order.
pub(crate) fn ab_packed64(keys: &mut [u64]) {
    let first = keys.first().copied().unwrap_or(0);
    let mask = keys.iter().fold(0u64, |a, &k| a | (k ^ first));
    if !pack::p64::lsd(keys, mask) {
        wu64::lsd(keys);
    }
}
