//! What keeps the record sorts sound whatever the key function does. It may
//! return another key for the same record on another call (a counter, a
//! random draw) or panic, and the engines call it more than once per record
//! (count, then scatter; compare again in the merges).
//!
//! - Scatters: every write is checked below the end of the output and,
//!   after the pass, every bucket's head at its end. Each bucket then
//!   received exactly the records counted for it: every slot was written
//!   once, every record moved once. Else the process aborts (the records
//!   are split between the array and a buffer).
//! - Merges from both ends: the fronts and backs are checked not to have
//!   crossed before the rest is merged (else abort).
//! - A panic of the key function while the array and a buffer hold bitwise
//!   copies of records (`Moving`) aborts the process: unwinding would hand
//!   the caller duplicates (dropped twice, or two `&mut` to one value).
//!   Elsewhere (the reads that choose the path, the counts, scatters that
//!   leave the array as it was) the panic propagates and the slice holds
//!   its records, in some order.

/// Prints why and aborts the process (unit tests: panics instead, see
/// `NO_ABORT`).
#[cold]
#[inline(never)]
fn abort(why: &str) -> ! {
    #[cfg(test)]
    if NO_ABORT.with(|c| c.get()) {
        ABORTED.with(|c| c.set(true));
        panic!("voracious_radix_sort: {}", why);
    }
    eprintln!("voracious_radix_sort: {}; aborting", why);
    std::process::abort()
}

/// The key function returned another key for a record than on an earlier
/// call, while records were being moved.
#[cold]
#[inline(never)]
pub(crate) fn inconsistent_key() -> ! {
    abort("the key function returned different keys for the same record")
}

/// Held while the array and a buffer hold bitwise copies of records:
/// aborts the process if a panic (of the key function, or of a nested sort)
/// unwinds through it. `done` ends the region.
pub(crate) struct Moving;

impl Moving {
    /// The records are each held once again (in the array or the buffer).
    #[inline(always)]
    pub(crate) fn done(self) { std::mem::forget(self) }
}

impl Drop for Moving {
    fn drop(&mut self) {
        // Reached only by unwinding: `done` forgets the guard.
        #[cfg(test)]
        if NO_ABORT.with(|c| c.get()) {
            ABORTED.with(|c| c.set(true));
            return;
        }
        eprintln!(
            "voracious_radix_sort: the key function panicked while records were moved; aborting"
        );
        std::process::abort()
    }
}

/// After a scatter pass: every bucket's head (its next slot) at its end,
/// `heads` and `counts` in the order of the buckets in the output (from 0).
#[inline]
pub(crate) fn check_ends(heads: &[usize], counts: &[usize]) {
    let mut end = 0;
    for (&h, &c) in heads.iter().zip(counts) {
        end += c;
        if h != end {
            inconsistent_key();
        }
    }
}

#[cfg(test)]
std::thread_local! {
    /// Unit tests: the aborts above panic instead (and a `Moving` guard
    /// lets the unwinding go on), noting it in `ABORTED`. Only for records
    /// whose copies may be dropped twice (no drop glue, or a drop that
    /// frees nothing): the tests of the abort paths in one process.
    pub(crate) static NO_ABORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static ABORTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
