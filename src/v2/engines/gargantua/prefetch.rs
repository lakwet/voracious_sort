//! Prefetch across the slot jumps: a pass reads its input slot after slot,
//! the next slot of a chain lies anywhere in the array, and the hardware
//! prefetchers follow sequential streams inside a 4 KiB page only: they lose
//! their stream at each jump, then at each page of the slot. So while a slot
//! is read, the next one is requested into L2 at the same pace, line for
//! line (`STEP_BYTES` at a time): one slot ahead at every moment.
//!
//! x86-64: `PREFETCHT1` (SSE, on every x86-64 CPU); ARM64: `PRFM PLDL2STRM`.
//! Other targets, and under Miri: nothing (a hint only, the sort is the same
//! without it).

/// Bytes read, then requested ahead, at a time: 16 lines of 64 bytes, few
/// enough to be queued at once by a core's L2, enough for the call around
/// each step to cost nothing next to its 128 to 256 keys.
pub(super) const STEP_BYTES: usize = 1 << 10;

/// Requests the `bytes` bytes from `p` into L2 (one hint per 64-byte line;
/// the address is never dereferenced).
#[inline]
pub(super) fn lines(p: *const u8, bytes: usize) {
    for i in (0..bytes).step_by(64) {
        line(p.wrapping_add(i));
    }
}

/// Requests the line of `p` into L2.
#[inline(always)]
fn line(p: *const u8) {
    // SAFETY: a prefetch is a hint: it never faults, whatever the address;
    // SSE is part of x86-64.
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T1 }>(p.cast())
    };
    // SAFETY: as above; `PRFM` is part of the ARM64 baseline and changes no
    // register and no memory.
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    unsafe {
        core::arch::asm!("prfm pldl2strm, [{p}]", p = in(reg) p,
                         options(nostack, preserves_flags, readonly))
    };
    #[cfg(any(miri, not(any(target_arch = "x86_64", target_arch = "aarch64"))))]
    let _ = p;
}
