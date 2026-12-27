//! The sizes of the engine that came from measures, not from a fact the machine reports:
//! each is read through `get`, so that a dev build can give it another value for a
//! sweep on several machines (`set`, `ab_gargantua_tune`). User builds read the default.

#[cfg(any(test, feature = "ab"))]
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// A size that a dev build may override.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tuned {
    /// `gather::whole_bytes`: the largest bucket sorted whole, in bytes.
    Whole,
    /// `gather::AGAIN_BYTES`: bytes held back per value while a part is split again.
    Again,
    /// `gather::UNEVEN_SHARES`: even shares of the largest bucket gathered by default.
    Uneven,
    /// `gather::MAX_SHARES`: even shares of the largest bucket gathered at all.
    Shares,
}

/// The names of the sizes, as `set` takes them.
#[cfg(any(test, feature = "ab"))]
const NAMES: [(&str, Tuned); 4] = [("whole", Tuned::Whole), ("again", Tuned::Again),
                                   ("uneven", Tuned::Uneven), ("shares", Tuned::Shares)];

/// The values given by `set` (0: none).
#[cfg(any(test, feature = "ab"))]
static GIVEN: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

/// The size `which`: `default`, or in a dev build the value given by `set`.
#[inline]
pub(crate) fn get(which: Tuned, default: usize) -> usize {
    #[cfg(any(test, feature = "ab"))]
    match GIVEN[which as usize].load(Relaxed) {
        0 => {}
        given => return given,
    }
    let _ = which;
    default
}

/// Dev builds: gives the size named `name` the value `value` for every sort of the
/// process (0: its default again); false for another name.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn set(name: &str, value: usize) -> bool {
    let found = NAMES.iter().find(|(known, _)| *known == name);
    found.map(|&(_, which)| GIVEN[which as usize].store(value, Relaxed)).is_some()
}
