//! The multithread version: every pass cut into T lots, run by the threads
//! of a crew (`crew`: a lot goes to whichever thread is there, a pass ends
//! when its lots are done). Each lot has its own write-combining buffers, its
//! own buckets' chains (sub-bucket (d, p) of the matrix: bucket d written by
//! lot p) and its own free stack, whatever thread runs it; a pass reads the
//! batch of the previous matrix given by `batch` (stable: see there).
//!
//! The free slots: each lot starts a pass with A0 free slots on its own
//! stack; after the pass, the calling thread takes the excess above A0 to a
//! global stack and gives each lot what it lacks from it.
//!
//! A0 = 1 + min(256, n) is enough for any pass. At any moment of a pass, a
//! thread has popped at most floor(f / K) + b slots, f the keys it flushed
//! and b <= min(256, n) the buckets it wrote (bucket d holds f_d keys in
//! ceil(f_d / K) slots, or fewer at the last pass, where a slot shared with
//! another range comes ready). As f is at most the keys it read, and it read
//! all of its freed slots (r pushed so far, K keys at most each) plus at
//! most K keys of the slot being read, floor(f / K) <= r + 1; so the stack
//! still holds A0 + r - (pops so far) >= 1 at each pop.
//!
//! The pool: at the start of a pass the slots hold the matrix (sub-bucket
//! (d, j) in ceil(c / K) slots: at most floor(n / K) + min(256 T, n) in
//! all, since the floors sum to at most floor(n / K)), the T A0 slots of
//! the local stacks and, at the last pass, the output slices shared by two
//! threads' ranges or more (`shared_slices`: at most one per range start,
//! min(256 T, n)), given to them before the pass. With the floor(n / K)
//! array slots, `aux_mt` = T A0 + 2 min(256 T, n) auxiliary slots always
//! cover it (one more when the array's head leaves it a slot short:
//! `short_slots`): T (3 256 + 1) for large n, the single thread bound `AUX_MAX`
//! for T = 1. During a pass a thread only uses its own stack.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, RwLock, RwLockReadGuard};

use super::apart::Bucket;
use super::batch::batch;
use super::count::count_chains;
use super::crew::{self, Crew};
use super::dense::Window;
use super::digits::{active_digits, from_first, histograms, Hist, Key, BUCKETS};
use super::place::SharedPlaces;
use super::routes::{self, Route};
use super::scatter::Even;
use super::scatter::{read_chains, Piece, Scatter};
use super::share::PARTS_PER_THREAD;
use super::slots::{Slots, Space, NONE};
use super::split::{split_pass, Chains};
use super::top::Digit;
use super::unscramble::unscramble;
use super::unscramble_mt::unscramble_mt;
use super::{timed_unscramble, Config, Workflow};

/// Free slots a thread holds at the start of a pass, for n keys.
pub(super) fn a0(n: usize) -> usize { 1 + BUCKETS.min(n) }

/// Auxiliary slots of a sort of n keys on t threads.
pub(super) fn aux_mt(n: usize, t: usize) -> usize { t * a0(n) + 2 * (t * BUCKETS).min(n) }

/// Auxiliary slots of a split pass over n keys on t threads that the gather
/// follows: A0 per thread, and the two slots at most of the loose keys, read by
/// the pass (`Slots::new`). A bucket begun takes one slot more than its keys
/// fill, 256 per thread at most, so t slots at least are vacant when the gather
/// begins: one for each thread that makes room for a bucket at home. Fewer than
/// `aux_mt`'s, which the placement pass needs: the system maps, zeroes and takes
/// back at each sort every page touched here (5M u64 keys on 8 threads of a
/// Snapdragon X: 10 % of the sort).
pub(super) fn aux_gather(n: usize, t: usize) -> usize { t * a0(n) + 2 }

/// What is known of keys before their sort.
#[derive(Clone, Copy)]
pub(super) struct Known {
    /// They are equal from this bit up.
    bit: u32,
    /// Their order was looked at: neither runs nor nearly sorted.
    looked: bool,
    /// No few values hold most of them, as far as a sample can tell (`few`).
    varied: bool,
    /// The form of the digit of their magnitude, if they are split on it.
    form: u32,
}

impl From<u32> for Known {
    fn from(bit: u32) -> Self { Self { bit, looked: false, varied: false, form: 0 } }
}

/// One thread's buckets after a pass: sub-bucket (d, p) is `chains.lists[d]`
/// holding `counts[d]` keys (one row before the first pass: the input).
pub(super) struct Rows {
    chains: Chains,
    counts: Vec<usize>,
    /// The keys counted instead of moved (`Shared::values`).
    apart: Vec<usize>,
}

impl Rows {
    /// One row: `chain` holding `count` keys.
    fn one(chain: Vec<u32>, count: usize) -> Self {
        Self { chains: Chains { lists: vec![chain] }, counts: vec![count], apart: Vec::new() }
    }
}

/// What the lots of a pass share.
struct Shared<'a, T> {
    sp: Space<'a, T>,
    t: usize,
    a0: usize,
    cfg: Config,
    w_log: u32,
    /// The last digit's shift (the split passes come before it).
    last: u32,
    /// No count of the last digit in a pass of its own on one thread: the
    /// first split pass does it.
    ahead: bool,
    lots: Vec<Mutex<Lot<'a, T>>>,
    /// Each lot's buckets: one set read by a pass, the other written.
    sets: [Vec<RwLock<Rows>>; 2],
    /// The batches of the first pass begun, when the lots take them as they
    /// go (the gather mode): a thread that starts late or runs on a slower
    /// core reads fewer, and nobody waits for it. The keys of a bucket are
    /// then in no order; the sort by whole keys that follows does not tell.
    taken: Option<AtomicUsize>,
    /// Each lot's buckets' first positions in the output.
    offs: Vec<Hist>,
    /// The values the pass counts instead of moving them (`apart`).
    values: Option<[T; BUCKETS]>,
    /// The buckets of the digit, if it is evened (`top::even`).
    even: Option<Even>,
    /// The slot of each output slice (`NONE` until touched).
    out: Vec<AtomicU32>,
}

/// What a lot keeps from one pass to the next.
struct Lot<'a, T> {
    /// Its view of the slots, with its free stack.
    slots: Slots<'a, T>,
    /// Its buffers (made by its first pass, on the thread that runs it).
    sc: Option<Scatter<T>>,
    /// Its batch's count of the last digit.
    hist: Hist,
}

/// Dev only: `keys` sorted on the calling thread by one of the sorts given to the groups
/// and gathered buckets, with nothing around it (their own speed): `leaf0` the crate's
/// sort, `leaf1` to `leaf4` the sorts on trial (`Key::trial_leaf`), `leafq` the
/// vectorised quicksort; false (keys untouched) for another name.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn sort_leaf<T: Key>(keys: &mut [T], name: &str) -> bool {
    match name {
        "leaf0" => T::leaf_sort(keys),
        "leaf1" => T::trial_leaf(keys, 1),
        "leaf2" => T::trial_leaf(keys, 2),
        "leaf3" => T::trial_leaf(keys, 3),
        "leaf4" => T::trial_leaf(keys, 4),
        "leafq" => super::quick::sort(keys),
        _ => return false,
    }
    true
}

/// Sorts `keys` on `t` threads (0: one per physical core) with variant
/// `cfg`, default slot and buffer sizes; the un-scramble on the threads if
/// `par_un`, else on the calling thread.
pub(crate) fn sort_mt_cfg<T: Key>(keys: &mut [T], t: usize, cfg: Config, par_un: bool) {
    let t = if t == 0 { crew::default_threads(cfg.pool) } else { t };
    let lots = super::lots::<T>(cfg, keys.len(), t);
    let k = super::slot_keys_mt::<T>(cfg, keys.len(), lots);
    sort_mt_with(keys, k, super::wc_keys_cfg::<T>(cfg), t, cfg, par_un);
}

/// Sorts `keys` on `t` threads, slots of `k` keys and buffers of `w` keys
/// (powers of two, w <= k), variant `cfg`.
pub(super) fn sort_mt_with<T: Key>(keys: &mut [T], k: usize, w: usize, t: usize, cfg: Config,
                                   par_un: bool) {
    run(keys, k, w, t, cfg, par_un, None);
}

/// As `sort_mt_with`, the slots checked after every pass (tests): the
/// number of checks done and the errors found.
#[cfg(test)]
pub(super) fn sort_mt_audited<T: Key>(keys: &mut [T], k: usize, w: usize, t: usize, cfg: Config)
-> (usize, Vec<String>) {
    let a = run(keys, k, w, t, cfg, true, Some(Audit::default())).expect("gargantua: audit");
    (a.checks, a.errors)
}

/// The sort of `sort_mt_with`, checked by `audit` if given (returned).
fn run<T: Key>(keys: &mut [T], k: usize, w: usize, t: usize, cfg: Config, par_un: bool,
               mut audit: Option<Audit>) -> Option<Audit> {
    assert!(k.is_power_of_two() && w.is_power_of_two() && w <= k, "gargantua: k {} w {}", k, w);
    if keys.len() > 1 {
        let sort = |crew: &Crew| {
            if T::BYTES <= 2 {
                return super::narrow::sort(keys, crew);
            }
            run_crew(keys, k, w, crew, cfg, par_un, &mut audit, Known::from(8 * T::BYTES as u32))
        };
        if cfg.pool { crew::with_pool(t, sort) } else { crew::with(t, sort) }
    }
    audit
}

#[cfg(any(test, feature = "ab"))]
thread_local! {
    /// Dev builds: the steps in front of the engine left out by the sorts this thread
    /// calls, one bit each (`Step`): to measure what each one costs and brings.
    pub(crate) static STEPS_OFF: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A step in front of the engine.
#[derive(Clone, Copy)]
enum Step {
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
    fn on(self) -> bool {
        #[cfg(any(test, feature = "ab"))]
        return STEPS_OFF.with(|off| off.get()) & self as u32 == 0;
        #[cfg(not(any(test, feature = "ab")))]
        true
    }
}

/// `run` for 2 keys or more, what is `known` of them, on the threads of `crew`.
#[allow(clippy::too_many_arguments)]
fn run_crew<T: Key>(keys: &mut [T], k: usize, w: usize, crew: &Crew, cfg: Config, par_un: bool,
                    audit: &mut Option<Audit>, known: Known) {
    let bit = known.bit;
    if bit == 0 {
        return; // all equal
    }
    let slot = super::slot_keys_cfg::<T>(cfg);
    let mut sort = |keys: &mut [T], parts, known| {
        sort_parts(keys, parts, k, w, crew, cfg, par_un, audit, known)
    };
    crew::mark("start");

    let n = keys.len();
    let plain = cfg.again && Step::Order.on() && !known.looked;
    if plain && routes::tried(Route::Order, n, || super::runs::plain(keys, crew)) {
        return;
    }
    crew::mark("plain");
    // Before the look at the order, which such keys make long, unless they may be in
    // a few runs.
    let first = cfg.again && !known.looked && super::top::falls(keys);
    let first = first && Step::ValuesFirst.on();
    let before = first && routes::tried(Route::Values, n, || {
        by_values(keys, known, Turn::Before, crew, &mut sort)
    });
    if before {
        return;
    }
    if cfg.again && Step::Runs.on() && !known.looked {
        // A stretch that is the whole array (nearly in order, too many keys out of place
        // to repair it) comes back as it is: its order is not looked at again, or it
        // would come back for ever.
        let sort = |keys: &mut [T], parts: Vec<std::ops::Range<usize>>| {
            let looked = parts.iter().any(|part| part.len() == keys.len());
            sort(keys, parts, Known { looked, ..Known::from(bit) })
        };
        if routes::tried(Route::Runs, n, || super::runs::settled(keys, slot, crew, sort)) {
            return;
        }
    }
    crew::mark("order");
    let (n, t) = (keys.len(), crew.threads());
    let lots = super::lots::<T>(cfg, n, t);
    let digits = match cfg.workflow {
        Workflow::Upfront => active_digits(&par_histograms(keys, crew), n),
        Workflow::Authors => (0..T::BYTES).collect(),
    };
    let (digits, finish_at) = super::diverted(digits, n, cfg);
    let Some((&last, splits)) = digits.split_last() else { return };
    // Gather mode without a count: a split pass on the top digit, gathered
    // from its chains; the placement only if a bucket is too large for that.
    let chained = matches!(finish_at, Some(super::Finish::Buckets(_))) && cfg.gather && cfg.early;
    let mut top = Some(Digit { shift: 8 * last as u32, first: 0 });
    // The keys' span, if it was read.
    let mut spanned = None;
    if T::MAGNITUDE {
        top = Some(Digit { shift: known.form, first: 0 });
    } else if chained && cfg.again {
        let turn = if first { Turn::After } else { Turn::Once };
        let after = Step::Values.on() && routes::tried(Route::Values, n, || {
            by_values(keys, known, turn, crew, &mut sort)
        });
        if after {
            return;
        }
        crew::mark("values");
        // In disorder: all of them have work, soon.
        crew.call(crew.threads());
        let Some(span) = super::top::span(keys, bit, crew) else { return };
        let all = Window::all(span).filter(|_| Step::Span.on());
        let count = |window| routes::tried(Route::Span, n, || counted(keys, window, crew));
        if all.is_some_and(count) {
            return;
        }
        crew::mark("span");
        top = Digit::of_span(span);
        // Without the cap of the gathered buckets: the digit of the magnitude is judged on
        // the buckets it leaves far over an even share (with the cap, a few MiB, it leaves
        // as many keys over it as the plain digit on large arrays, and was never chosen).
        let most = super::gather::alone::<T>(n, k, t, 0);
        // Judged on the keys that the pass moves, not on those it counts apart.
        let form = |top: Digit| {
            let sample = super::top::sample_of(keys, super::top::form_sample(n, cfg.form_sample));
            let moved = match cfg.again {
                true => super::apart::moved(sample, top.shift),
                false => sample,
            };
            T::form(&moved, top.shift, most, n, t)
        };
        if let Some(form) = top.filter(|_| Step::Magnitude.on()).and_then(form) {
            let known = Known { bit, looked: true, varied: true, form };
            return run_crew(T::split(keys), k, w, crew, cfg, par_un, audit, known);
        }
        spanned = Some(span);
    }
    crew::mark("form");
    let Some(mut top) = top else { return };
    // Small arrays, in place by regions. Keys split on their magnitude go by groups only
    // (a bucket's keys are equal from a bit that depends on the bucket, which the sort of
    // a bucket by `known`'s passes cannot take; a group is sorted whole).
    #[cfg(feature = "voracious_multithread")]
    if cfg.regions > 0 && chained && cfg.again && (cfg.grouped || !T::MAGNITUDE)
        && size_of_val(keys) <= super::light::max_bytes()
    {
        // Trial `G`: a group of the digit's values per thread, sorted whole: by the
        // vectorised quicksort (`Q`), or by the type's sort on trial (`W`).
        if cfg.grouped {
            #[cfg(any(test, feature = "ab"))]
            if cfg.quick {
                super::light::sort_grouped(keys, top, crew, &super::quick::sort::<T>);
                return crew::mark("grouped");
            }
            super::light::sort_grouped(keys, top, crew, &trial_leaf::<T>(cfg));
            return crew::mark("grouped");
        }
        let least = if cfg.regions == 1 { 0 } else { cfg.regions };
        let how = super::light::InPlace { least, known: cfg.known };
        // Trial `Q`: the buckets sorted where they are by the vectorised quicksort.
        #[cfg(any(test, feature = "ab"))]
        if cfg.quick {
            let how = super::light::InPlace { known: false, ..how };
            let leaf = &super::quick::sort::<T>;
            super::light::sort_in_place(keys, top, bit, how, crew, leaf);
            return crew::mark("regions");
        }
        super::light::sort_in_place(keys, top, bit, how, crew, &T::leaf_sort);
        return crew::mark("regions");
    }
    let frequent = || super::apart::values(super::top::sample(keys), top.shift);
    let values = (chained && cfg.again).then(frequent).flatten();
    // Buckets evened, when no value is counted apart: their order starts at 0.
    let capped = super::gather::gathered_max::<T>(cfg.capped, cfg.uneven, n);
    let most = super::gather::alone::<T>(n, k, t, capped);
    let evened = spanned.filter(|_| cfg.even && values.is_none());
    let even = |_| super::top::even(keys, top, bit, most, cfg.cut, cfg.even_large);
    let evened = evened.and_then(even);
    if evened.is_some() {
        top.first = 0;
        crew::mark("evened");
    }
    let Digit { shift: last, first } = top;
    let finish_at = if chained { Some(super::Finish::Buckets(last)) } else { finish_at };
    let splits = splits.iter().map(|&b| 8 * b as u32);
    let splits: Vec<u32> = if chained { vec![last] } else { splits.collect() };
    let head = super::line_head(keys, k);
    let aux = if chained && cfg.again { aux_gather(n, lots) } else { aux_mt(n, lots) };
    // A bucket split again writes 256 sub-buckets at once: as many homes claimed before
    // the slots of their keys are all read, per thread at work.
    let aux = aux + if cfg.resplit { t * BUCKETS } else { 0 };
    let aux = aux + super::short_slots(n, head, k);
    assert!(n / k + aux < u32::MAX as usize, "gargantua: too many slots");
    crew::mark("frequent");
    let per = if cfg.aux_parts { a0(n) } else { aux };
    let mut slots = Slots::in_parts(keys, head, k.trailing_zeros(), aux, per);
    crew::mark("slots");
    slots.set_stream(cfg.stream);
    slots.set_wide(cfg.wide);
    slots.set_ahead(cfg.prefetch);
    slots.set_fixed(cfg.fixed);
    if cfg.huge {
        slots.ask_huge();
    }
    let (mut sh, mut global) = Shared::new(&mut slots, lots, cfg, w, last);
    sh.ahead = cfg.early && !chained && t == 1 && !splits.is_empty();
    sh.taken = chained.then(Default::default);
    sh.values = values;
    sh.even = evened.as_ref().map(|e| e.even.clone());
    crew::mark("shared");
    let cur = split_passes(&mut sh, crew, &splits, &mut global, audit);
    crew::mark("split");
    if chained && (cfg.again || gather_fits(&sh, cur)) {
        let most = match cfg.again {
            true => super::gather::alone::<T>(n, k, t, capped),
            false => usize::MAX,
        };
        let locked = read_set(&sh, cur);
        let rows: Vec<_> =
            locked.iter().map(|r| (r.chains.lists.as_slice(), r.counts.as_slice())).collect();
        let buckets = buckets(&locked, sh.values.as_ref(), first);
        let bits = evened.as_ref().map(|e| &e.bits);
        // Split again on their way home: the buckets over `most` that one thread
        // would sort (`sort_parts`), but those of keys split on their magnitude.
        let work: usize = buckets.iter().map(|b| b.moved).filter(|&m| m > most).sum();
        let again = |m: usize| {
            cfg.resplit && !T::MAGNITUDE && m > most && !by_all::<T>(cfg, m, n, work, t)
        };
        let source = || {
            super::gather::Source::chained_again(&sh.sp, &rows, &buckets, top, most, bits, again)
        };
        crew::mark("buckets");
        let alone = |part: &mut [T], bit: u32| {
            let lots = super::lots::<T>(cfg, part.len(), 1);
            let k = k.min(super::slot_keys_mt::<T>(cfg, part.len(), lots)).max(w);
            sort_alone(T::plain(part), k, w, cfg, par_un, Known::from(bit));
        };
        super::gather_home_again(cfg, sh.sp, last, &buckets, crew, source, &alone);
        crew::mark("gather");
        // The large buckets, by the bit from which their keys are equal (one bit for
        // all of them but with evened buckets); none of keys all equal.
        let mut large = std::collections::BTreeMap::<u32, Vec<_>>::new();
        let left = |b: &&Bucket<T>| b.moved > most && !again(b.moved);
        for (i, b) in buckets.iter().enumerate().filter(|(_, b)| left(b)) {
            let bit = bits.map_or(last, |bits| bits[i]);
            large.entry(bit).or_default().push(b.home..b.home + b.moved);
        }
        // The array's borrows, over before its large buckets are sorted.
        drop(rows);
        drop(locked);
        drop(sh);
        slots.release(crew.threads(), |tasks, work| crew.run(tasks, work));
        drop(slots);
        for (bit, parts) in large.into_iter().filter(|&(bit, _)| bit > 0) {
            sort_parts(keys, parts, k, w, crew, cfg, par_un, audit, Known::from(bit));
        }
        return super::apart::fill(keys, &buckets, most, crew);
    }
    let (src, hists) = last_pass(sh, crew, cur, &mut global, audit);
    if super::gathered(cfg, finish_at, &slots, &src, &hists, crew) {
        return;
    }
    timed_unscramble(|| {
        if par_un {
            unscramble_mt(&mut slots, &src, crew)
        } else {
            unscramble(&mut slots, &src)
        }
    });
    drop(slots);
    let parts = t * PARTS_PER_THREAD;
    match finish_at {
        Some(super::Finish::Prefix(at)) => super::finish::par_finish(keys, at, crew, parts),
        Some(super::Finish::Buckets(at)) => super::leaves::sort_buckets(keys, at, crew),
        Some(super::Finish::Groups(at)) => super::leaves::sort_groups(keys, at, crew, parts),
        None => {}
    }
}

/// When the values of the keys are asked for: before the look at their order (all but
/// a wide window, dearer than that look), after it (what is left), or once.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    Before,
    After,
    Once,
}

/// Sorts `keys` if they take few values, as a sample shows, and says so: counted in
/// the window it spans, or those of the values that hold most of them (`few`),
/// the others left to `sort`. A wide window comes last: its table costs more a key.
pub(super) fn by_values<T: Key>(keys: &mut [T], known: Known, turn: Turn, crew: &Crew,
    sort: &mut dyn FnMut(&mut [T], Vec<std::ops::Range<usize>>, Known)) -> bool {
    let mut sample = super::top::sample(keys);
    let wide = Window::around(&sample).is_some_and(Window::wide);
    if !wide && turn != Turn::After && in_window(keys, &sample, known.bit, crew) {
        return true;
    }
    let asked = known.varied || turn == Turn::After;
    if let Some(values) = (!asked).then(|| super::few::Values::of(&mut sample)).flatten() {
        super::few::sort(keys, &values, crew, |others, enough| {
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
pub(super) fn in_window<T: Key>(keys: &mut [T], sample: &[T], bit: u32, crew: &Crew) -> bool {
    let Some(window) = Window::around(sample) else { return false };
    if tables(keys, window, crew) == 0 {
        return false;
    }
    let exact = |keys: &[T]| super::top::span(keys, bit, crew);
    counted(keys, window, crew)
        || exact(keys).is_some_and(|span| counted(keys, window.spanning::<T>(span), crew))
}

/// Counts `keys` in `window` if that costs less than their sort, and says so.
pub(super) fn counted<T: Key>(keys: &mut [T], window: Window, crew: &Crew) -> bool {
    let tables = tables(keys, window, crew);
    tables > 0 && super::dense::count_sort(keys, window, tables, crew)
}

/// The threads that count `keys` in `window`, 0 when it is not worth it.
fn tables<T: Key>(keys: &[T], window: Window, crew: &Crew) -> usize {
    // A narrow key costs a counter as a 32-bit one does.
    let threads = crew.light(keys.len() * size_of::<T>().max(size_of::<u32>()));
    let least = super::dense::least(crew.threads(), size_of::<T>());
    super::dense::tables(window.last, keys.len(), threads, least, crew.beside())
}

/// Sorts the `parts` of `keys`, what is `known` of theirs (a split on the magnitude:
/// told by their digit): by one thread each, or the largest by all of them
/// (`by_all`).
#[allow(clippy::too_many_arguments)]
fn sort_parts<T: Key>(keys: &mut [T], parts: Vec<std::ops::Range<usize>>, k: usize, w: usize,
                      crew: &Crew, cfg: Config, par_un: bool, audit: &mut Option<Audit>,
                      known: Known) {
    let (n, t) = (keys.len(), crew.threads());
    let work: usize = parts.iter().map(|p| p.len()).sum();
    // What is known of the keys of one part.
    let known = |part: &[T]| match T::MAGNITUDE {
        true => Known::from(T::equal_from(part[0].digit(known.bit), known.bit)),
        false => known,
    };
    let slot = |n, t| {
        k.min(super::slot_keys_mt::<T>(cfg, n, super::lots::<T>(cfg, n, t))).max(w)
    };
    let (large, medium): (Vec<_>, Vec<_>) =
        parts.into_iter().partition(|p| by_all::<T>(cfg, p.len(), n, work, t));
    super::leaves::sort_ranges(keys, &medium, crew, |part| {
        let (known, k) = (known(part), slot(part.len(), 1));
        let len = part.len();
        routes::on(Route::Alone, len, || sort_alone(T::plain(part), k, w, cfg, par_un, known));
    });
    for part in large {
        let (k, part) = (slot(part.len(), t), &mut keys[part]);
        let known = known(part);
        let len = part.len();
        let again = || run_crew(T::plain(part), k, w, crew, cfg, par_un, audit, known);
        routes::on(Route::Crew, len, again);
    }
}

/// The sort of keys in cache on one thread: the type's, or one of its sorts on trial
/// (`Config::by_word`).
fn trial_leaf<T: Key>(cfg: Config) -> impl Fn(&mut [T]) + Sync {
    move |keys| match cfg.by_word {
        0 => T::leaf_sort(keys),
        which => T::trial_leaf(keys, which),
    }
}

/// Sorts a part over the caches on the calling thread, without a buffer as large
/// as it is: the detectors of the crate's sort, then this one for what is
/// left in disorder.
fn sort_alone<T: Key>(keys: &mut [T], k: usize, w: usize, cfg: Config, par_un: bool,
                      known: Known) {
    let known = Known { looked: true, ..known };
    T::chain_with(keys, &|piece| match size_of_val(piece) <= super::gather::whole_bytes() {
        true => trial_leaf::<T>(cfg)(piece),
        false => crew::beside(|one| {
            run_crew(piece, k, w, one, cfg, par_un, &mut None, known)
        }),
    });
}

/// Whether all of the `t` threads sort a part of `m` of the `n` keys together,
/// not one of them: it is more than a thread's even share, or half of the `work`
/// left (one alone would keep the others waiting), and large enough for two
/// lots.
pub(super) fn by_all<T>(cfg: Config, m: usize, n: usize, work: usize, t: usize) -> bool {
    (m > n / t || t > 1 && m > work / 2) && super::lots::<T>(cfg, m, t) > 1
}

/// The buckets of the split pass that wrote `rows`, in the output's order (from
/// that of the digit's value `first`); `values`: `Shared::values`.
fn buckets<T: Key>(rows: &[RwLockReadGuard<'_, Rows>], values: Option<&[T; BUCKETS]>,
                   first: usize) -> Vec<Bucket<T>> {
    let mut end = 0;
    from_first(first).map(|d| {
        let sum = |of: fn(&Rows) -> &[usize]| rows.iter().map(|r| of(r)[d]).sum::<usize>();
        let (moved, counted) = (sum(|r| &r.counts), sum(|r| &r.apart));
        let home = end;
        end += moved + counted;
        Bucket::new(home, moved, values.map_or(T::default(), |v| v[d]), counted)
    }).collect()
}

/// The histograms of every digit, the keys counted in one part per thread.
fn par_histograms<T: Key>(keys: &[T], crew: &Crew) -> Vec<Hist> {
    let parts: Vec<&[T]> = keys.chunks(keys.len().div_ceil(crew.threads()).max(1)).collect();
    let sum = Mutex::new(vec![[0usize; BUCKETS]; T::BYTES]);
    crew.run(parts.len(), &|p| {
        let part = histograms(parts[p]);
        for (s, h) in sum.lock().expect("gargantua: lock").iter_mut().zip(part) {
            s.iter_mut().zip(h).for_each(|(a, b)| *a += b);
        }
    });
    sum.into_inner().expect("gargantua: lock")
}

impl<'a, T: Key> Shared<'a, T> {
    /// The input in set 0's first row, `t` lots with A0 free slots each; and
    /// the other free slots, the global stack.
    fn new(slots: &'a mut Slots<'_, T>, t: usize, cfg: Config, w: usize, last: u32)
    -> (Self, Vec<u32>) {
        let mut global = slots.take_free();
        let slots = &*slots;
        let sp = slots.space();
        let (n, a0) = (sp.len(), a0(sp.len()));
        let lots = (0..t).map(|_| {
            let free = global.split_off(global.len() - a0);
            // SAFETY: one view per lot, each popping from its own stack, a lot
            // run by one thread at a time (its lock). A pass reads the matrix
            // of the previous pass (written before the end of that pass) in
            // the lot's batch only, batches being disjoint runs of slots; it
            // writes the slots it pops (popped from its stack, so free: read
            // by nobody now) and, at the last pass, the output slices given
            // before the pass, only at the positions of its own buckets'
            // ranges (disjoint from the other lots'). A slot goes on a stack
            // once its reader is done with it, and moves between stacks only
            // between passes. The owner is not used until the passes end.
            let slots = unsafe { Slots::view(sp, free) };
            Mutex::new(Lot { slots, sc: None, hist: [0; BUCKETS] })
        });
        let lots = lots.collect();
        let mut input = Some(Rows::one(slots.first_chain(), n));
        let set0 = (0..t).map(|_| RwLock::new(input.take().unwrap_or(Rows::one(Vec::new(), 0))));
        let set1 = (0..t).map(|_| RwLock::new(Rows::one(Vec::new(), 0)));
        let out = (0..slots.out_slots()).map(|_| AtomicU32::new(NONE)).collect();
        let sh = Self { sp, t, a0, cfg, w_log: w.trailing_zeros(), last, ahead: false, lots,
                        sets: [set0.collect(), set1.collect()], taken: None, offs: Vec::new(),
                        values: None, even: None, out };
        (sh, global)
    }

    /// The scatter of the variant.
    fn scatter(&self) -> Scatter<T> {
        let cfg = self.cfg;
        let mut sc = Scatter::new(self.w_log, cfg.pair, cfg.stagger);
        if cfg.unchecked {
            sc = sc.unchecked();
        }
        if cfg.prefetch {
            sc = sc.prefetching();
        }
        if cfg.const_shift {
            sc = sc.const_shift();
        }
        if cfg.lean {
            sc = sc.lean();
        }
        if self.ahead {
            sc.count_ahead(self.last);
        }
        if let Some(values) = self.values {
            sc.count_values(values);
        }
        if let Some(even) = &self.even {
            sc.even_by(even.clone());
        }
        sc
    }

    /// Runs `work` for each lot: its number, its buffers, its slots and the
    /// place of its count.
    fn each_lot(&self, crew: &Crew,
                work: impl Fn(usize, &mut Scatter<T>, &mut Slots<'a, T>, &mut Hist) + Sync) {
        crew.run(self.t, &|p| {
            let mut lot = self.lots[p].lock().expect("gargantua: lock");
            let Lot { slots, sc, hist } = &mut *lot;
            work(p, sc.get_or_insert_with(|| self.scatter()), slots, hist)
        });
    }
}

/// The split passes on the digits at `splits`; the set they end in.
fn split_passes<T: Key>(sh: &mut Shared<'_, T>, crew: &Crew, splits: &[u32],
                        global: &mut Vec<u32>, audit: &mut Option<Audit>) -> usize {
    let mut cur = 0;
    for &shift in splits {
        sh.each_lot(crew, |p, sc, slots, _| split_level(sh, p, cur, shift, sc, slots));
        cur ^= 1;
        if sh.taken.is_some() {
            // Gathered next, from slots vacant on any stack.
            check_slots(sh, Some(cur), global, audit);
        } else {
            balance(sh, cur, global, audit);
        }
    }
    cur
}

/// The count of the last digit, then the last pass, from set `cur`: the slot
/// of each output slice and the lots' counts.
fn last_pass<T: Key>(mut sh: Shared<'_, T>, crew: &Crew, cur: usize, global: &mut Vec<u32>,
                     audit: &mut Option<Audit>) -> (Vec<u32>, Vec<Hist>) {
    let shift = sh.last;
    sh.each_lot(crew, |p, sc, slots, hist| {
        let src = read_set(&sh, cur);
        let count = || count_chains(&my_batch(&sh, &src, sh.t, p), shift, slots, sh.cfg.four_hists);
        *hist = sc.counted().unwrap_or_else(count);
    });
    let hists: Vec<Hist> =
        sh.lots.iter_mut().map(|l| l.get_mut().expect("gargantua: lock").hist).collect();
    for j in shared_slices(&hists, sh.sp.first(), sh.sp.k_log()) {
        let s = global.pop().expect("gargantua: global stack short (pool bound)");
        sh.out[j].store(s, Relaxed);
    }
    sh.offs = matrix_offsets(&hists, sh.sp.first());
    sh.each_lot(crew, |p, sc, slots, _| {
        let src = read_set(&sh, cur);
        sc.start(&sh.offs[p]);
        let mut tg = SharedPlaces { out: &sh.out };
        read_chains(&my_batch(&sh, &src, sh.t, p), shift, sc, slots, &mut tg);
        sc.drain(slots, &mut tg);
    });
    check_slots(&mut sh, None, global, audit);
    (sh.out.into_iter().map(AtomicU32::into_inner).collect(), hists)
}

/// Whether the buckets of set `cur` can be gathered (`gather::fits`).
fn gather_fits<T: Copy>(sh: &Shared<'_, T>, cur: usize) -> bool {
    let rows = read_set(sh, cur);
    let mut sum = 0;
    let ends: Vec<usize> = (0..BUCKETS)
        .map(|d| { sum += rows.iter().map(|r| r.counts[d]).sum::<usize>(); sum })
        .collect();
    super::gather::fits(&ends, sh.sp.slot_keys())
}

/// Every lot's buckets of set `cur`, read-locked.
fn read_set<'s, T>(sh: &'s Shared<'_, T>, cur: usize) -> Vec<RwLockReadGuard<'s, Rows>> {
    sh.sets[cur].iter().map(|r| r.read().expect("gargantua: lock")).collect()
}

/// Batch p of the t batches of the matrix `src`.
fn my_batch<'c, T: Copy>(sh: &Shared<'_, T>, src: &'c [RwLockReadGuard<'_, Rows>], t: usize,
                         p: usize) -> Vec<Piece<'c>> {
    let chains: Vec<&[Vec<u32>]> = src.iter().map(|r| r.chains.lists.as_slice()).collect();
    let counts: Vec<&[usize]> = src.iter().map(|r| r.counts.as_slice()).collect();
    batch(&chains, &counts, t, p, sh.sp.k_log())
}

/// A split pass of lot p on the digit at `shift`: its batch of set `cur` (or
/// those it takes, `Shared::taken`), its buckets into set `cur ^ 1`.
fn split_level<T: Key>(sh: &Shared<'_, T>, p: usize, cur: usize, shift: u32, sc: &mut Scatter<T>,
                       slots: &mut Slots<'_, T>) {
    let src = read_set(sh, cur);
    let mut rows = sh.sets[cur ^ 1][p].write().expect("gargantua: lock");
    if let Some(taken) = &sh.taken {
        let all = sh.t * PARTS_PER_THREAD;
        let batches = std::iter::from_fn(|| Some(taken.fetch_add(1, Relaxed)).filter(|&i| i < all))
            .map(|i| my_batch(sh, &src, all, i));
        split_pass(batches, shift, sc, slots, &mut rows.chains);
    } else {
        let mine = std::iter::once(my_batch(sh, &src, sh.t, p));
        split_pass(mine, shift, sc, slots, &mut rows.chains);
    }
    rows.counts.clear();
    rows.counts.extend_from_slice(&sc.pos);
    rows.apart.clear();
    rows.apart.extend_from_slice(&sc.with_value);
}

/// After a pass that wrote set `cur`: the lots' excess above A0 to the
/// global stack, then to each what it lacks from it.
fn balance<T: Key>(sh: &mut Shared<'_, T>, cur: usize, global: &mut Vec<u32>,
                   audit: &mut Option<Audit>) {
    let a0 = sh.a0;
    for lot in &mut sh.lots {
        let free = lot.get_mut().expect("gargantua: lock").slots.free_mut();
        let extra = free.len().saturating_sub(a0);
        global.extend(free.drain(..extra));
    }
    check_slots(sh, Some(cur), global, audit);
    for lot in &mut sh.lots {
        let free = lot.get_mut().expect("gargantua: lock").slots.free_mut();
        let lack = a0.saturating_sub(free.len());
        let at = global.len().checked_sub(lack);
        let at = at.expect("gargantua: global stack short (pool bound)");
        free.extend(global.drain(at..));
    }
}

/// Each thread's buckets' first positions in the output (`hists[p]`:
/// thread p's counts), from `first`: sub-bucket (d, p) after every one before
/// it in row-major order.
pub(super) fn matrix_offsets(hists: &[Hist], first: usize) -> Vec<Hist> {
    let mut offs = vec![[0; BUCKETS]; hists.len()];
    let mut sum = first;
    for d in 0..BUCKETS {
        for (o, h) in offs.iter_mut().zip(hists) {
            o[d] = sum;
            sum += h[d];
        }
    }
    offs
}

/// The output slices (slots of 2^`k_log` keys) holding keys of two
/// sub-buckets or more, in order: those where a non-empty sub-bucket starts
/// past the slice's start (the head's slice too, whose first position is
/// `first`).
pub(super) fn shared_slices(hists: &[Hist], first: usize, k_log: u32) -> Vec<usize> {
    let mask = (1 << k_log) - 1;
    let mut out: Vec<usize> = Vec::new();
    let mut sum = first;
    for d in 0..BUCKETS {
        for h in hists {
            if h[d] > 0 && sum & mask != 0 && out.last() != Some(&(sum >> k_log)) {
                out.push(sum >> k_log);
            }
            sum += h[d];
        }
    }
    out
}

/// Tests only: the checks of the slots done, the errors found.
#[derive(Default)]
struct Audit {
    checks: usize,
    errors: Vec<String>,
}

/// Tests only (`audit` given): after a pass (`set`: the matrix written;
/// `None`: the last pass, the output slices), every slot is in exactly one
/// place among the matrix (or the output), the lots' stacks and the global
/// stack, and the matrix holds the n keys in ceil(count / K) slots each.
fn check_slots<T: Copy>(sh: &mut Shared<'_, T>, set: Option<usize>, global: &[u32],
                        audit: &mut Option<Audit>) {
    let Some(a) = audit else { return };
    a.checks += 1;
    a.errors.extend(find_error(sh, set, global).err());
}

/// The check of `check_slots`.
fn find_error<T: Copy>(sh: &mut Shared<'_, T>, set: Option<usize>, global: &[u32])
-> Result<(), String> {
    let (k, n) = (sh.sp.slot_keys(), sh.sp.len());
    let mut seen = vec![0usize; sh.sp.total()];
    let mut ids: Vec<u32> = Vec::new();
    match set {
        Some(c) => {
            let mut keys = 0;
            for rows in &sh.sets[c] {
                let r = rows.read().expect("gargantua: lock");
                for (chain, &count) in r.chains.lists.iter().zip(&r.counts) {
                    if chain.len() != count.div_ceil(k) {
                        return Err(format!("{} slots for {} keys", chain.len(), count));
                    }
                    keys += count;
                    ids.extend_from_slice(chain);
                }
                keys += r.apart.iter().sum::<usize>();
            }
            if keys != n {
                return Err(format!("matrix of {} keys, not {}", keys, n));
            }
        }
        None => ids.extend(sh.out.iter().map(|s| s.load(Relaxed))),
    }
    for lot in &mut sh.lots {
        ids.extend_from_slice(lot.get_mut().expect("gargantua: lock").slots.free_mut());
    }
    ids.extend_from_slice(global);
    for s in ids {
        *seen.get_mut(s as usize).ok_or(format!("slot {} out of the pool", s))? += 1;
    }
    match seen.iter().position(|&c| c != 1) {
        Some(s) => Err(format!("slot {} held {} times (set {:?})", s, seen[s], set)),
        None => Ok(()),
    }
}
