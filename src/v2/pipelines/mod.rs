//! The pipelines: the chains per key family, which order the detectors and
//! the engines: `devour` (integers, `char`, `bool`), `ravenous` (floats),
//! `famished` (records by key), `gluttonous` (argsort, feature `argsort`).
//! Here too what they share: the `chain!` macro they are written
//! with (one line per rule, the first matching one wins), and the radix path
//! every key type goes through (`path`: presorted check, near-sorted repair,
//! detectors, Verge, merges). Sizes are compared with the caches
//! (`cache::budget`); the shapes read on samples are detectors
//! (`detectors::shape`).

/// A decision chain: rules tried in order, the first one that sorts the
/// array returns from the function (or closure). A rule is a trace label,
/// an optional guard (`if ...`), then either
/// - `do { ... }`: an action that always sorts (its label noted first), or
/// - `try expr`: an attempt returning whether it sorted (the label noted
///   when it did).
///
/// `_` in place of the label: an attempt noting its own labels (a group of
/// detectors). A first line `return value;` gives the value returned (the
/// detector groups return `true`). It expands to the plain `if` chain (no
/// indirection).
macro_rules! chain {
    (@ ($($r:expr)?)) => {};
    (@ ($($r:expr)?) $label:literal $(if $cond:expr)? => do $body:block; $($rest:tt)*) => {
        if true $(&& $cond)? {
            trace!($label);
            $body;
            return $($r)?;
        }
        chain!(@ ($($r)?) $($rest)*);
    };
    (@ ($($r:expr)?) $label:literal $(if $cond:expr)? => try $e:expr; $($rest:tt)*) => {
        if true $(&& $cond)? && $crate::v2::dev::trace::hit($e, $label) {
            return $($r)?;
        }
        chain!(@ ($($r)?) $($rest)*);
    };
    (@ ($($r:expr)?) _ $(if $cond:expr)? => try $e:expr; $($rest:tt)*) => {
        if true $(&& $cond)? && $e {
            return $($r)?;
        }
        chain!(@ ($($r)?) $($rest)*);
    };
    (return $r:expr; $($rules:tt)*) => {
        chain!(@ ($r) $($rules)*);
    };
    ($($rules:tt)*) => {
        chain!(@ () $($rules)*);
    };
}

pub(crate) mod devour;
pub(crate) mod famished;
// The multithread sort (`voracious_mt`); its chain alone in the A/B builds and the tests.
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] pub(crate) mod gargantua;
#[cfg(any(feature = "argsort", test))]
#[cfg_attr(not(feature = "argsort"), allow(dead_code))]
pub(crate) mod gluttonous;
pub(crate) mod path;
#[cfg(feature = "voracious_multithread")] pub(crate) mod peeka;
pub(crate) mod ravenous;
