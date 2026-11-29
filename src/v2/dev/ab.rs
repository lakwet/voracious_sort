//! The rule under test. A change is written `if ab::new_rule() { new } else
//! { old }`; the decision trace (`TRACE_AB=1`) lists the cells whose path
//! it moves and the sentinel bench times both sides of those cells in one
//! process. Before the commit the winner stays and the switch goes.

#![allow(dead_code)] // idle between two rules under test

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Rule under test switched on (trace-ab, sentinel).
pub(crate) static NEW_RULE: AtomicBool = AtomicBool::new(false);

#[inline(always)]
/// Whether the rule under test is on.
pub(crate) fn new_rule() -> bool { NEW_RULE.load(Relaxed) }

/// A trial switch. Without the feature `ab`: the packaged choice `$kept`, a
/// constant (the code of a trial left off is compiled out). With it: `$kept`
/// too where `PACKAGED` is true (the library's chains), else the env var
/// `$env` (`1` on, `0` off, read once; unset: `$kept`), so a copy runs as
/// the library unless a switch is named. `PACKAGED` must be in scope.
macro_rules! trial {
    ($vis:vis $name:ident, $env:literal, $kept:expr) => {
        #[inline(always)]
        #[allow(dead_code)]
        $vis fn $name() -> bool {
            #[cfg(feature = "ab")]
            {
                if PACKAGED {
                    return $kept;
                }
                static S: std::sync::OnceLock<Option<bool>> = std::sync::OnceLock::new();
                S.get_or_init(|| std::env::var($env).ok().map(|v| v == "1")).unwrap_or_else(|| $kept)
            }
            #[cfg(not(feature = "ab"))]
            {
                $kept
            }
        }
    };
}

/// A numeric trial value, as `trial!`: the env var `$env` parsed (unset:
/// `$kept`) in the copies with the feature `ab`, else `$kept`.
macro_rules! trial_value {
    ($vis:vis $name:ident, $env:literal, $ty:ty, $kept:expr) => {
        #[inline(always)]
        #[allow(dead_code)]
        $vis fn $name() -> $ty {
            #[cfg(feature = "ab")]
            {
                if PACKAGED {
                    return $kept;
                }
                static S: std::sync::OnceLock<Option<$ty>> = std::sync::OnceLock::new();
                S.get_or_init(|| std::env::var($env).ok().and_then(|v| v.parse().ok()))
                    .unwrap_or_else(|| $kept)
            }
            #[cfg(not(feature = "ab"))]
            {
                $kept
            }
        }
    };
}
