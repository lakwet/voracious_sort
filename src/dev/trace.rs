//! Decision trace (feature `v2_trace`, for the tests and the A/B tools):
//! each decision point of the sorts notes a short label; the trace test
//! reads them back per input, so a rule change shows which (type, size,
//! distribution) cells change path, without timing anything. The labels are
//! recorded only where they are read back (tests, feature `ab`): with
//! `v2_trace` alone, as without it, `trace!` expands to nothing (a list
//! nobody empties would grow at every sort).

/// Notes `$step` (a `&'static str`) when the trace is recorded.
macro_rules! trace {
    ($step:expr) => {
        #[cfg(all(any(test, feature = "ab"), feature = "v2_trace"))]
        $crate::dev::trace::note($step);
    };
}

#[cfg(all(any(test, feature = "ab"), feature = "v2_trace"))]
thread_local! {
    static STEPS: std::cell::RefCell<Vec<&'static str>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Records one decision step of the current sort.
#[cfg(all(any(test, feature = "ab"), feature = "v2_trace"))]
pub(crate) fn note(step: &'static str) { STEPS.with(|s| s.borrow_mut().push(step)); }

/// The labels noted since the last call, each once, in order of first note
/// (read by the trace tool, a test built with `voracious_multithread`, and by
/// the A/B examples).
#[cfg(all(
    any(all(test, feature = "voracious_multithread"), feature = "ab"),
    feature = "v2_trace"
))]
pub(crate) fn take() -> Vec<&'static str> {
    let steps = STEPS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let mut seen = Vec::new();
    for s in steps {
        if !seen.contains(&s) {
            seen.push(s);
        }
    }
    seen
}

/// `fired`, noting `step` when true (detectors).
#[inline(always)]
pub(crate) fn hit(fired: bool, _step: &'static str) -> bool {
    if fired {
        trace!(_step);
    }
    fired
}
