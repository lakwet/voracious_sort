//! Dev builds: where the keys of a sort go and what it costs them. Each key is counted
//! on the route that sorts it (in order, counted by its values, gathered whole or split,
//! split again on its way home, sent back to all the threads or to one), with the
//! nanoseconds the threads spent there: the multithread sort's decision trace. Nothing
//! in the other builds, and nothing in a dev build until `watch(true)`: the clock and
//! the counters every thread writes would cost the sorts whose parts are many and small.

/// A route of the keys.
#[derive(Clone, Copy)]
pub(super) enum Route {
    /// Found in order, or put in order by the look at their order (`runs::plain`).
    Order,
    /// Sorted by their runs (`runs::settled`).
    Runs,
    /// Counted by their values (`by_values`: a window, or a few values).
    Values,
    /// Every value of their span counted (`counted`).
    Span,
    /// Gathered and sorted whole in a buffer (`Homes::sort_part`).
    Whole,
    /// Gathered, split in groups and sorted group by group (`Homes::sort_split`).
    Split,
    /// Split again on their way home (`Homes::split_home`).
    Again,
    /// Written home as they came (`Homes::move_part`), to be sorted after.
    Moved,
    /// A part sorted again by all the threads (`sort_parts`: its whole sort, the routes
    /// of its keys counted once more inside).
    Crew,
    /// A part sorted by one thread, by the crate's sort in the caches (`sort_ranges`).
    Leaf,
    /// A part sorted by one thread over the caches (`sort_alone`).
    Alone,
}

/// The routes' names, in the order of `Route`.
#[cfg(any(test, feature = "ab"))]
const NAMES: [&str; 11] = ["order", "runs", "values", "span", "whole", "split", "again",
                           "moved", "crew", "leaf", "alone"];

#[cfg(any(test, feature = "ab"))]
mod counted {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

    /// Whether the routes are counted (`super::watch`).
    pub(super) static WATCHED: AtomicBool = AtomicBool::new(false);

    /// Keys and nanoseconds per route since the last `super::taken`.
    pub(super) static KEYS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
    pub(super) static NANOS: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];

    pub(super) fn add(route: usize, keys: usize, nanos: u64) {
        KEYS[route].fetch_add(keys as u64, Relaxed);
        NANOS[route].fetch_add(nanos, Relaxed);
    }
}

/// Runs `work` on `keys` keys of `route`; dev builds count them and the time it takes
/// the calling thread.
#[inline(always)]
pub(super) fn on<R>(_route: Route, _keys: usize, work: impl FnOnce() -> R) -> R {
    #[cfg(any(test, feature = "ab"))]
    {
        if !watched() {
            return work();
        }
        let start = std::time::Instant::now();
        let out = work();
        counted::add(_route as usize, _keys, start.elapsed().as_nanos() as u64);
        out
    }
    #[cfg(not(any(test, feature = "ab")))]
    work()
}

/// `on`, the keys counted only if `work` says it sorted them (the steps that may give up).
#[inline(always)]
pub(super) fn tried(route: Route, keys: usize, work: impl FnOnce() -> bool) -> bool {
    #[cfg(any(test, feature = "ab"))]
    {
        if !watched() {
            return work();
        }
        let start = std::time::Instant::now();
        let done = work();
        let nanos = start.elapsed().as_nanos() as u64;
        counted::add(route as usize, if done { keys } else { 0 }, nanos);
        done
    }
    #[cfg(not(any(test, feature = "ab")))]
    {
        let _ = (route, keys);
        work()
    }
}

/// Dev builds: whether the routes are counted.
#[cfg(any(test, feature = "ab"))]
fn watched() -> bool { counted::WATCHED.load(std::sync::atomic::Ordering::Relaxed) }

/// Dev builds: starts (`true`) or stops counting the routes of the sorts.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn watch(on: bool) { counted::WATCHED.store(on, std::sync::atomic::Ordering::Relaxed) }

/// Dev builds: each route's name, keys and thread nanoseconds since the last call, those
/// taken by no key left out; the counts set back to zero.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn taken() -> Vec<(&'static str, u64, u64)> {
    use std::sync::atomic::Ordering::Relaxed;
    let (keys, nanos) = (&counted::KEYS, &counted::NANOS);
    let read = |i: usize| (NAMES[i], keys[i].swap(0, Relaxed), nanos[i].swap(0, Relaxed));
    (0..NAMES.len()).map(read).filter(|&(_, keys, nanos)| keys > 0 || nanos > 0).collect()
}
