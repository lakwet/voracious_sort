//! Non-temporal ("streaming") writes of the flushes: a flush writes whole
//! lines that nothing reads again before the next pass, so they go to RAM
//! without the line being read first (no read-for-ownership: a normal store
//! to a line not in cache reads it from RAM, a third of the traffic of a
//! scatter) and without evicting the buffers and counters from the caches.
//! A pass ends with a fence (`fence`): streaming stores are not ordered with
//! the other stores, so the next pass, on this thread or another one after
//! the barrier, would otherwise not be sure to see them.
//!
//! x86-64: 16-byte `MOVNTDQ` (SSE2, on every x86-64 CPU), `SFENCE`. ARM64:
//! `STNP` of two 16-byte registers (NEON, on every ARM64 target with std), a
//! hint only: the CPU may still allocate the line; ordered as plain stores
//! by the barriers, no fence of its own. Other targets, and ARM64 under
//! Miri: ordinary copies. x86-64 under Miri, which interprets neither the
//! streaming stores nor the fence: aligned plain stores at the same places
//! (`stream16`), so that every address and alignment is still checked.

/// A streaming store of 16 bytes at `dst`; under Miri an aligned plain store.
///
/// # Safety
/// `dst` is valid for 16 bytes and 16-byte aligned.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn stream16(dst: *mut core::arch::x86_64::__m128i, v: core::arch::x86_64::__m128i) {
    // SAFETY: the contract; SSE2 is part of x86-64.
    unsafe {
        #[cfg(not(miri))]
        core::arch::x86_64::_mm_stream_si128(dst, v);
        #[cfg(miri)]
        core::arch::x86_64::_mm_store_si128(dst, v);
    }
}

/// Copies `bytes` bytes from `src` to `dst`: the 16-byte aligned middle of
/// `dst` by streaming stores, the unaligned head and tail by plain copies.
///
/// # Safety
/// Both ranges are valid for `bytes` bytes and do not overlap.
#[cfg(target_arch = "x86_64")]
#[inline]
pub(super) unsafe fn copy(src: *const u8, dst: *mut u8, bytes: usize) {
    use core::arch::x86_64::{__m128i, _mm_loadu_si128};
    let head = ((dst as usize).wrapping_neg() & 15).min(bytes);
    // SAFETY: within both ranges (head <= bytes), disjoint by the contract.
    unsafe { std::ptr::copy_nonoverlapping(src, dst, head) };
    let mut i = head;
    // SAFETY: each 16 bytes at i lie within both ranges (i + 16 <= bytes);
    // dst + i is 16-byte aligned (dst + head is, and i - head is a multiple
    // of 16), as `stream16` needs; the loads are unaligned. SSE2 is
    // part of x86-64, so the load and the store are available on every target CPU.
    unsafe {
        while i + 64 <= bytes {
            let s = src.add(i).cast::<__m128i>();
            let (a, b) = (_mm_loadu_si128(s), _mm_loadu_si128(s.add(1)));
            let (c, d) = (_mm_loadu_si128(s.add(2)), _mm_loadu_si128(s.add(3)));
            let o = dst.add(i).cast::<__m128i>();
            stream16(o, a);
            stream16(o.add(1), b);
            stream16(o.add(2), c);
            stream16(o.add(3), d);
            i += 64;
        }
        while i + 16 <= bytes {
            stream16(dst.add(i).cast(), _mm_loadu_si128(src.add(i).cast()));
            i += 16;
        }
    }
    // SAFETY: the rest of both ranges (i <= bytes).
    unsafe { std::ptr::copy_nonoverlapping(src.add(i), dst.add(i), bytes - i) };
}

/// Copies `bytes` bytes from `src` to `dst`: whole 64-byte blocks by
/// non-temporal store pairs, the tail by a plain copy.
///
/// # Safety
/// Both ranges are valid for `bytes` bytes and do not overlap.
#[cfg(all(target_arch = "aarch64", not(miri)))]
#[inline]
pub(super) unsafe fn copy(src: *const u8, dst: *mut u8, bytes: usize) {
    let mut i = 0;
    while i + 64 <= bytes {
        // SAFETY: the 64 bytes at i lie within both ranges (i + 64 <= bytes);
        // these loads and stores need no alignment on normal memory; only
        // the four named vector registers and the 64 bytes of `dst` change.
        unsafe {
            core::arch::asm!(
                "ldp {a:q}, {b:q}, [{s}]",
                "ldp {c:q}, {d:q}, [{s}, #32]",
                "stnp {a:q}, {b:q}, [{o}]",
                "stnp {c:q}, {d:q}, [{o}, #32]",
                s = in(reg) src.add(i),
                o = in(reg) dst.add(i),
                a = out(vreg) _, b = out(vreg) _, c = out(vreg) _, d = out(vreg) _,
                options(nostack, preserves_flags),
            );
        }
        i += 64;
    }
    // SAFETY: the rest of both ranges (i <= bytes).
    unsafe { std::ptr::copy_nonoverlapping(src.add(i), dst.add(i), bytes - i) };
}

/// Copies `bytes` bytes from `src` to `dst` (no streaming store on this
/// target).
///
/// # Safety
/// Both ranges are valid for `bytes` bytes and do not overlap.
#[cfg(not(any(target_arch = "x86_64", all(target_arch = "aarch64", not(miri)))))]
#[inline]
pub(super) unsafe fn copy(src: *const u8, dst: *mut u8, bytes: usize) {
    // SAFETY: by the contract.
    unsafe { std::ptr::copy_nonoverlapping(src, dst, bytes) }
}

/// Orders the streaming stores made so far before any later store, so that
/// whatever reads after the next release (a barrier, the pass's end) sees
/// them. Nothing under Miri, which does not interpret the instruction and gives the
/// streaming stores the order of plain ones.
#[inline]
pub(super) fn fence() {
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    // SAFETY: SSE is part of x86-64; `_mm_sfence` has no other requirement.
    unsafe {
        core::arch::x86_64::_mm_sfence()
    }
}
