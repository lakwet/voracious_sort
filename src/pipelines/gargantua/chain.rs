//! The chain of the multithread sort: the detectors (`detectors::multithread`) in the
//! order they are tried on the keys, before the engine (`engines::gargantua`) splits them.
//! The engine calls it for the whole array, then again for each part it sorts with
//! several threads (`Known` tells what was already looked at).
//!
//! 1. `order`: the keys' order: in order, reversed or all equal (`runs::plain`); a few
//!    values, when a sample falls (`by_values`, before the runs); sorted runs, or a few
//!    keys out of place (`runs::settled`).
//! 2. `digit`: the keys' values: a few values or a narrow window (`by_values`); the span
//!    read by all the threads, counted if it is narrow (`counted`); then the digit of
//!    the first pass: the lowest one that covers the span (`top::Digit`), or the digit
//!    of the keys' magnitude if a sample is far more even on it (`Key::form`).

use std::ops::Range;

use crate::detectors::multithread::dense::{self, Window};
use crate::detectors::multithread::top::{self, Digit, Span};
use crate::detectors::multithread::{apart, few, runs};
use crate::engines::gargantua::crew::{self, Crew};
use crate::engines::gargantua::routes::{self, Route};
use crate::engines::gargantua::{gather, Config, Key, Known, BUCKETS};

/// The sort of the parts of an array that a detector leaves to the engine, with what is
/// known of their keys.
pub(crate) type Parts<'a, T> = &'a mut dyn FnMut(&mut [T], Vec<Range<usize>>, Known);

#[cfg(any(test, feature = "ab"))]
thread_local! {
    /// Dev builds: the steps in front of the engine left out by the sorts this thread
    /// calls, one bit each (`Step`): to measure what each one costs and brings.
    pub(crate) static STEPS_OFF: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A step in front of the engine.
#[derive(Clone, Copy)]
pub(crate) enum Step {
    /// The look at the keys' order (`runs::plain`).
    Order = 1,
    /// The values counted before the look at the runs (`by_values`, `Turn::Before`).
    ValuesFirst = 2,
    /// The runs (`runs::settled`).
    Runs = 4,
    /// The values counted after it (`by_values`, `Turn::After` or `Turn::Once`).
    Values = 8,
    /// Every value of the span counted (`counted`).
    Span = 16,
    /// The digit of the magnitude (`Key::form`).
    Magnitude = 32,
}

impl Step {
    /// Whether it is taken (always, but in dev builds where `STEPS_OFF` leaves it out).
    #[inline(always)]
    pub(crate) fn on(self) -> bool {
        #[cfg(any(test, feature = "ab"))]
        return STEPS_OFF.with(|off| off.get()) & self as u32 == 0;
        #[cfg(not(any(test, feature = "ab")))]
        true
    }
}

/// The detectors on the keys' order: `None` once the keys are sorted, else whether
/// their values were already asked for (a sample that falls: `top::falls`).
pub(crate) fn order<T: Key>(
    keys: &mut [T],
    crew: &Crew,
    cfg: Config,
    known: Known,
    slot: usize,
    sort: Parts<'_, T>,
) -> Option<bool> {
    let (n, bit) = (keys.len(), known.bit);
    let plain = cfg.again && Step::Order.on() && !known.looked;
    if plain && routes::tried(Route::Order, n, || runs::plain(keys, crew)) {
        return None;
    }
    crew::mark("plain");
    // Before the look at the order, which such keys make long, unless they may be in
    // a few runs.
    let first = cfg.again && !known.looked && top::falls(keys);
    let first = first && Step::ValuesFirst.on();
    let before = first
        && routes::tried(Route::Values, n, || {
            by_values(keys, known, Turn::Before, crew, &mut *sort)
        });
    if before {
        return None;
    }
    if cfg.again && Step::Runs.on() && !known.looked {
        // A stretch that is the whole array (nearly in order, too many keys out of place
        // to repair it) comes back as it is: its order is not looked at again, or it
        // would come back for ever.
        let sort = |keys: &mut [T], parts: Vec<Range<usize>>| {
            let looked = parts.iter().any(|part| part.len() == keys.len());
            sort(keys, parts, Known { looked, ..Known::from(bit) })
        };
        let in_place = cfg.regions > 0;
        if routes::tried(Route::Runs, n, || runs::settled(keys, slot, in_place, crew, sort)) {
            return None;
        }
    }
    Some(first)
}

/// What the detectors on the keys' values leave to the engine.
pub(crate) enum Choice {
    /// Nothing: the keys are sorted.
    Done,
    /// A split on the digit of the keys' magnitude, in this form.
    Magnitude(u32),
    /// A split on this digit (none if the keys are all equal), the keys' span.
    Digit(Option<Digit>, Span),
}

/// The detectors on the keys' values, then the digit of the first pass. `first`: the
/// values were already asked for (`order`); `k`: the keys of a slot.
pub(crate) fn digit<T: Key>(
    keys: &mut [T],
    crew: &Crew,
    cfg: Config,
    known: Known,
    first: bool,
    k: usize,
    sort: Parts<'_, T>,
) -> Choice {
    let (n, t, bit) = (keys.len(), crew.threads(), known.bit);
    let turn = if first { Turn::After } else { Turn::Once };
    let after = Step::Values.on()
        && routes::tried(Route::Values, n, || by_values(keys, known, turn, crew, &mut *sort));
    if after {
        return Choice::Done;
    }
    crew::mark("values");
    // In disorder: all of them have work, soon.
    crew.call(crew.threads());
    let Some(span) = top::span(keys, bit, crew) else { return Choice::Done };
    let all = Window::all(span).filter(|_| Step::Span.on());
    let count = |window| routes::tried(Route::Span, n, || counted(keys, window, crew));
    if all.is_some_and(count) {
        return Choice::Done;
    }
    crew::mark("span");
    let digit = Digit::of_span(span);
    // Without the cap of the gathered buckets: the digit of the magnitude is judged on
    // the buckets it leaves far over an even share (with the cap, a few MiB, it leaves
    // as many keys over it as the plain digit on large arrays, and was never chosen).
    let most = gather::alone::<T>(n, k, t, 0, BUCKETS);
    // Judged on the keys that the pass moves, not on those it counts apart.
    let form = |digit: Digit| {
        let sample = top::sample_of(keys, top::form_sample(n));
        let moved = match cfg.again {
            true => apart::moved(sample, digit.shift),
            false => sample,
        };
        T::form(&moved, digit.shift, most, n, t)
    };
    match digit.filter(|_| Step::Magnitude.on()).and_then(form) {
        Some(form) => Choice::Magnitude(form),
        None => Choice::Digit(digit, span),
    }
}

/// When the values of the keys are asked for: before the look at their order (all but
/// a wide window, dearer than that look), after it (what is left), or once.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Turn {
    Before,
    After,
    Once,
}

/// Sorts `keys` if they take few values, as a sample shows, and says so: counted in
/// the window it spans, or those of the values that hold most of them (`few`),
/// the others left to `sort`. A wide window comes last: its table costs more a key.
pub(crate) fn by_values<T: Key>(
    keys: &mut [T],
    known: Known,
    turn: Turn,
    crew: &Crew,
    sort: &mut dyn FnMut(&mut [T], Vec<std::ops::Range<usize>>, Known),
) -> bool {
    let mut sample = top::sample(keys);
    let wide = Window::around(&sample).is_some_and(Window::wide);
    if !wide && turn != Turn::After && in_window(keys, &sample, known.bit, crew) {
        return true;
    }
    let asked = known.varied || turn == Turn::After;
    if let Some(values) = (!asked).then(|| few::Values::of(&mut sample)).flatten() {
        few::sort(keys, &values, crew, |others, enough| {
            let known = Known { varied: !enough, ..Known::from(known.bit) };
            let all = 0..others.len();
            sort(others, if all.is_empty() { Vec::new() } else { vec![all] }, known);
        });
        return true;
    }
    wide && turn != Turn::Before && in_window(keys, &sample, known.bit, crew)
}

/// Counts `keys`, equal from `bit` up, in the window that `sample` spans; when too
/// many are out of it (a sample at the same places in each array may miss
/// the ends of keys that come back periodically), from the smallest to the largest.
pub(crate) fn in_window<T: Key>(keys: &mut [T], sample: &[T], bit: u32, crew: &Crew) -> bool {
    let Some(window) = Window::around(sample) else { return false };
    if tables(keys, window, crew) == 0 {
        return false;
    }
    let exact = |keys: &[T]| top::span(keys, bit, crew);
    counted(keys, window, crew)
        || exact(keys).is_some_and(|span| counted(keys, window.spanning::<T>(span), crew))
}

/// Counts `keys` in `window` if that costs less than their sort, and says so.
pub(crate) fn counted<T: Key>(keys: &mut [T], window: Window, crew: &Crew) -> bool {
    let tables = tables(keys, window, crew);
    tables > 0 && dense::count_sort(keys, window, tables, crew)
}

/// What it costs to count a key in a table, in bytes read once (`Crew::light`). On x86, four reads
/// of the key, of 32 bits at least: a million `f32` of a few tens of thousands of values took 2.2 ns
/// each with the threads of one read, 1.2 with these, and 0.8 by one thread's own sort (Core Ultra
/// 185H, 16 threads). On ARM, one read of 8 bytes at least: with four, the slow cores of an Apple
/// M2 were called from a million 64-bit keys on, and took 1.1 to 1.3 times as long as without them.
pub(crate) fn count_bytes<T>() -> usize {
    match cfg!(target_arch = "aarch64") {
        true => size_of::<T>().max(size_of::<u64>()),
        false => 4 * size_of::<T>().max(size_of::<u32>()),
    }
}

/// What a table of `values` counters costs its thread, in bytes read once (`Crew::light_with`). On
/// x86 eight times its size: new pages, zeros written, counters of its own L2, added to the
/// others' after. With 65 536 values, a million to 10 million keys took 1.2 to 1.5 times as long
/// with the threads chosen on the keys alone (Ryzen 9 3950X, Core Ultra 185H); not on ARM (Apple
/// M2, whose cores share a large L2).
pub(crate) fn table_bytes(values: u64) -> usize {
    let size = (values as usize).saturating_mul(size_of::<u32>());
    match cfg!(target_arch = "aarch64") {
        true => 0,
        false => size.saturating_mul(8),
    }
}

/// The threads that count `keys` in `window`, 0 when it is not worth it: as many as read them once,
/// more when the tables cost less than the counting, but within the cores that share an L3: the
/// tables are added from one core to the other (3 million `u32` of 100 values, Ryzen 9 3950X, 4
/// cores per L3: 0.25 ns per key on 9 threads, 0.18 on 4).
pub(crate) fn tables<T: Key>(keys: &[T], window: Window, crew: &Crew) -> usize {
    let bytes = |key: usize| keys.len().saturating_mul(key);
    let table = table_bytes(window.last.saturating_add(1));
    let more = crew.light_with(bytes(count_bytes::<T>()), table);
    let near = match crate::cache::l3_count() {
        0 => usize::MAX,
        l3s => crate::cache::core_threads().div_ceil(l3s),
    };
    let threads = more.min(near).max(crew.light(bytes(size_of::<T>().max(size_of::<u32>()))));
    let least = dense::least(crew.threads(), size_of::<T>());
    dense::tables(window.last, keys.len(), threads, least, crew.beside())
}
