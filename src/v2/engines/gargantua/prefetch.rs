//! Prefetch across a slot jump: a pass reads its input slot after slot, and
//! the next slot of a chain lies anywhere in the array, so the hardware
//! prefetcher (which follows sequential streams) loses a few hundred cycles
//! at each jump before it locks onto the new stream. Near the end of a slot
//! the first lines of the next one are requested, so the jump finds them on
//! their way.
//!
//! x86-64: `PREFETCHT0` (SSE, on every x86-64 CPU). Other targets, and under
//! Miri: nothing (a hint only, the sort is the same without it).

/// Lines of the next slot requested near the end of the current one: the
/// first kilobyte (16 lines of 64 bytes), enough to cover the hardware
/// prefetcher's start on the new stream. To measure.
pub(super) const PREFETCH_BYTES: usize = 1 << 10;

/// The part of a slot read before the next slot is requested: all but its
/// last eighth (2 KiB of a 16 KiB slot), so the requests have about that
/// much reading to arrive. To measure.
pub(super) fn split_at(len: usize) -> usize { len - len / 8 }

/// Requests the `bytes` bytes from `p` into the caches (one hint per 64-byte
/// line; the address is never dereferenced).
#[inline]
pub(super) fn lines(p: *const u8, bytes: usize) {
    #[cfg(all(target_arch = "x86_64", not(miri)))]
    {
        use core::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
        let mut i = 0;
        while i < bytes {
            // SAFETY: a prefetch is a hint: it never faults, whatever the
            // address; SSE is part of x86-64.
            unsafe { _mm_prefetch::<_MM_HINT_T0>(p.wrapping_add(i).cast()) };
            i += 64;
        }
    }
    #[cfg(not(all(target_arch = "x86_64", not(miri))))]
    let _ = (p, bytes);
}
