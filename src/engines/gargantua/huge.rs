//! Large pages asked for gargantua's own buffers (`Config::huge`): the
//! auxiliary slots and the gather's bucket buffers come fresh from the
//! system, one page fault per 4 KiB written; with 2 MiB pages, one per 512
//! times as many, and 256 write streams over few TLB entries. Linux: a hint
//! (`madvise`, the default policy of most distributions being to give large
//! pages on demand), ignored where it cannot be met. Nothing elsewhere:
//! Windows wants a privilege, macOS has no such call. The caller's array is
//! left as it is.

/// Asks for large pages under the `n` keys from `p`, not written yet (a page
/// already mapped stays small).
pub(super) fn hint<T>(p: *const T, n: usize) {
    if let Some((addr, len)) = inside(p as usize, n * size_of::<T>()) {
        advise(addr, len);
    }
}

/// The smallest system page: the range hinted starts on one.
const PAGE: usize = 4096;

/// The smallest large page (x86-64, ARM64 with 4 KiB pages): under it the
/// hint cannot serve.
const LARGE: usize = 2 << 20;

/// The whole pages inside the `bytes` bytes from `addr` (start, length), if
/// a large one may fit.
pub(super) fn inside(addr: usize, bytes: usize) -> Option<(usize, usize)> {
    let start = addr.next_multiple_of(PAGE);
    let len = (addr + bytes).saturating_sub(start) / PAGE * PAGE;
    (len >= LARGE).then_some((start, len))
}

#[cfg(all(target_os = "linux", not(miri)))]
fn advise(addr: usize, len: usize) {
    use std::ffi::{c_int, c_void};
    extern "C" {
        fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    }
    /// `MADV_HUGEPAGE` (the same value on every Linux architecture).
    const HUGE: c_int = 14;
    // SAFETY: a range of whole pages inside memory owned by the caller's
    // allocation; this advice changes neither its contents nor its
    // protection, and an error (a kernel without it, pages of another size)
    // changes nothing.
    let _ = unsafe { madvise(addr as *mut c_void, len, HUGE) };
}

#[cfg(not(all(target_os = "linux", not(miri))))]
fn advise(_addr: usize, _len: usize) {}
