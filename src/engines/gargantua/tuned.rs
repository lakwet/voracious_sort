//! The sizes of the engine that came from measures, not from a fact the machine reports:
//! each is read through `get`, so that a dev build can give it another value for a
//! sweep on several machines (`set`, `ab_gargantua_tune`). User builds read the default.

#[cfg(any(test, feature = "ab"))] use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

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
    /// `pipelines::gargantua::way`: the way of every array (1 looks, 2 regions, 3 split), to
    /// compare them at each size; 0, the default, the one of its size.
    #[cfg_attr(not(feature = "voracious_multithread"), allow(dead_code))]
    Way,
    /// `runs::most_runs`: the most sorted runs that the threads merge.
    Runs,
    /// The levels of runs that one thread merges before a sort on several
    /// (`pipelines::devour`: `crowd_levels`), one more than them.
    #[cfg_attr(not(feature = "voracious_multithread"), allow(dead_code))]
    Levels,
}

/// The names of the sizes, as `set` takes them.
#[cfg(any(test, feature = "ab"))]
const NAMES: [(&str, Tuned); 7] = [
    ("whole", Tuned::Whole),
    ("again", Tuned::Again),
    ("uneven", Tuned::Uneven),
    ("shares", Tuned::Shares),
    ("way", Tuned::Way),
    ("runs", Tuned::Runs),
    ("levels", Tuned::Levels),
];

/// The values given by `set` (0: none).
#[cfg(any(test, feature = "ab"))]
static GIVEN: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

/// The size `which`: `default`, or in a dev build the value given by `set`.
#[inline]
pub(crate) fn get(which: Tuned, default: usize) -> usize {
    #[cfg(any(test, feature = "ab"))]
    match GIVEN[which as usize].load(Relaxed) {
        0 => {},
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
