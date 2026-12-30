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
use crate::pipelines::gargantua::chain::{self, Choice};

/// Free slots a thread holds at the start of a pass over n keys that writes `buckets`.
pub(super) fn a0(n: usize, buckets: usize) -> usize { 1 + buckets.min(n) }

/// Auxiliary slots of a sort of n keys on t threads.
pub(super) fn aux_mt(n: usize, t: usize) -> usize { t * a0(n, BUCKETS) + 2 * (t * BUCKETS).min(n) }

/// Auxiliary slots of a split pass over n keys in `lots`, in `buckets`, that the gather
/// on `t` threads follows. The pass takes A0 per lot. The gather needs one slot vacant
/// whenever a thread asks for one (`gather::lock_vacant`), so more than are ever in use:
///
/// - a bucket not begun: a slot per K keys, and the last one of each lot's chain, `lots`;
/// - a bucket written home: those its keys lie across, one per K keys and 2 at most, or
///   twice 2 with a gap for a value counted apart;
/// - so for a bucket either way, `max(lots, 4)` over its keys' own;
/// - a bucket written home in parts (`Source::chained_again`, one after the other in the
///   array): 2 more for the parts begun, if not all are, and 2 for each part that a thread
///   has in hand, whose bucket may count both for its chains and for its home: 4 per thread;
/// - the array's head and tail, which are no slots: 2, and the one that is vacant.
///
/// Without the threads' share and with 1 + `lots` per bucket only, keys in clusters and a few
/// far ones left no slot vacant: every thread then waited for ever.
pub(super) fn aux_gather(n: usize, lots: usize, buckets: usize, t: usize) -> usize {
    lots.max(4) * buckets.min(n) + lots + 4 * t + 5
}

/// The slots to add for `t` threads that split buckets again on their way home
/// (`Homes::split_home`): each writes its bucket at 256 places at once, and the keys written
/// at one of them lie across 2 slots more than their number fills, at most.
pub(super) fn aux_again(t: usize) -> usize { 2 * t * BUCKETS }

/// What is known of keys before their sort.
#[derive(Clone, Copy)]
pub(crate) struct Known {
    /// They are equal from this bit up.
    pub(crate) bit: u32,
    /// Their order was looked at: neither runs nor nearly sorted.
    pub(crate) looked: bool,
    /// No few values hold most of them, as far as a sample can tell (`few`).
    pub(crate) varied: bool,
    /// The form of the digit of their magnitude, if they are split on it.
    pub(crate) form: u32,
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

/// What the lots of a pass share, for a first split in `B` buckets.
struct Shared<'a, T, const B: usize = BUCKETS> {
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
    lots: Vec<Mutex<Lot<'a, T, B>>>,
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
    values: Option<Box<[T; B]>>,
    /// The buckets of the digit, if it is evened (`top::even`).
    even: Option<Box<Even>>,
    /// The slot of each output slice (`NONE` until touched).
    out: Vec<AtomicU32>,
}

/// What a lot keeps from one pass to the next.
struct Lot<'a, T, const B: usize = BUCKETS> {
    /// Its view of the slots, with its free stack.
    slots: Slots<'a, T>,
    /// Its buffers (made by its first pass, on the thread that runs it).
    sc: Option<Scatter<T, B>>,
    /// Its batch's count of the last digit.
    hist: Hist,
}

/// Dev only: `keys` sorted on the calling thread by one of the sorts given to the groups
/// and gathered buckets, with nothing around it (their own speed): `leaf0` the crate's
/// sort, `leaf1` to `leaf4` the sorts on trial (`Key::trial_leaf`), `leafq` the
/// vectorised quicksort; false (keys untouched) for another name.
#[cfg(any(all(test, feature = "voracious_multithread"), feature = "ab"))]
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
pub(super) fn sort_mt_with<T: Key>(
    keys: &mut [T],
    k: usize,
    w: usize,
    t: usize,
    cfg: Config,
    par_un: bool,
) {
    run(keys, k, w, t, cfg, par_un, None, Known::from(8 * T::BYTES as u32));
}

/// As `sort_mt_cfg` for keys whose order and values were already looked at, by the
/// single-thread sort's detectors: those of this one that ask the same are left out.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort_mt_looked<T: Key>(keys: &mut [T], t: usize, cfg: Config) {
    let lots = super::lots::<T>(cfg, keys.len(), t);
    let k = super::slot_keys_mt::<T>(cfg, keys.len(), lots);
    let known = Known { looked: true, varied: true, ..Known::from(8 * T::BYTES as u32) };
    run(keys, k, super::wc_keys_cfg::<T>(cfg), t, cfg, true, None, known);
}

/// The detectors on the order of `keys` alone, on `t` threads of the caller's pool: whether they
/// sorted them. Otherwise the keys are all there, in some other order.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn settled_by_order<T: Key>(keys: &mut [T], t: usize, cfg: Config) -> bool {
    let lots = super::lots::<T>(cfg, keys.len(), t);
    let k = super::slot_keys_mt::<T>(cfg, keys.len(), lots);
    let (w, slot) = (super::wc_keys_cfg::<T>(cfg), super::slot_keys_cfg::<T>(cfg));
    crew::team(t, true, |crew| {
        let mut sort = |keys: &mut [T], parts, known| {
            let parts = Vec::into_iter(parts).map(|part| (part, known)).collect();
            sort_parts(keys, parts, k, w, crew, cfg, true, &mut None)
        };
        let known = Known::from(8 * T::BYTES as u32);
        chain::order(keys, crew, cfg, known, slot, &mut sort).is_none()
    })
}

/// Sorts `keys` on `t` threads of the caller's pool: a piece each, by the sort of the groups
/// (`quick::group`), then the pieces merged (`pieces::sort_one_round`). Nothing of the keys
/// is guessed. Memory: twice the array.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn sort_by_pieces<T: Key>(keys: &mut [T], t: usize) {
    crew::team(t, true, |crew| super::pieces::sort_one_round(keys, crew, &super::quick::group::<T>))
}

/// As `sort_mt_with`, the slots checked after every pass (tests): the
/// number of checks done and the errors found.
#[cfg(test)]
pub(super) fn sort_mt_audited<T: Key>(
    keys: &mut [T],
    k: usize,
    w: usize,
    t: usize,
    cfg: Config,
) -> (usize, Vec<String>) {
    let known = Known::from(8 * T::BYTES as u32);
    let a = run(keys, k, w, t, cfg, true, Some(Audit::default()), known);
    let a = a.expect("gargantua: audit");
    (a.checks, a.errors)
}

/// The sort of `sort_mt_with`, checked by `audit` if given (returned); `known`: of the keys.
#[allow(clippy::too_many_arguments)]
fn run<T: Key>(
    keys: &mut [T],
    k: usize,
    w: usize,
    t: usize,
    cfg: Config,
    par_un: bool,
    mut audit: Option<Audit>,
    known: Known,
) -> Option<Audit> {
    assert!(k.is_power_of_two() && w.is_power_of_two() && w <= k, "gargantua: k {} w {}", k, w);
    if keys.len() > 1 {
        let sort = |crew: &Crew| {
            if T::BYTES <= 2 {
                return super::narrow::sort(keys, crew);
            }
            run_crew(keys, k, w, crew, cfg, par_un, &mut audit, known)
        };
        crew::team(t, cfg.pool, sort)
    }
    audit
}

thread_local! {
    /// The levels of `run_crew` this thread is in (`Level`).
    static LEVELS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The levels of `run_crew` a thread may be in at once: as many as a 64-bit key has bytes.
/// `run_crew` calls itself for each part too large for one thread, a level down the key
/// at each call, and a level takes 30 to 40 KiB of stack: keys that share a byte, most of
/// them the next one too and so on down the key, took one level per byte (keys of 32
/// bytes overflowed a 1 MiB stack, keys of 16 bytes a stack of 512 KiB). Deeper, a part
/// goes to the sort of its type, on the thread that has it: the keys of such a part are
/// equal on 8 bytes that the levels above could not tell apart with all the threads.
const LEVEL_MAX: usize = size_of::<u64>();

/// One level of `run_crew` on this thread, until dropped.
struct Level;

impl Level {
    /// A level more, unless the thread is `LEVEL_MAX` deep.
    fn enter() -> Option<Self> {
        LEVELS.with(|levels| (levels.get() < LEVEL_MAX).then(|| levels.set(levels.get() + 1)))?;
        Some(Self)
    }
}

impl Drop for Level {
    fn drop(&mut self) { LEVELS.with(|levels| levels.set(levels.get() - 1)) }
}

/// The keys of the largest group of `n` keys that one of `t` threads sorts alone
/// (`light::sort_grouped`): `GROUP_SHARES` even shares of them, `LARGE_KEYS` at least;
/// `uneven`: on cores of two kinds.
#[cfg(feature = "voracious_multithread")]
pub(super) fn largest_group(n: usize, t: usize, uneven: bool) -> usize {
    let least = if uneven { UNEVEN * LARGE_KEYS } else { LARGE_KEYS };
    (GROUP_SHARES * n.div_ceil(t)).max(least)
}

/// Even shares of the largest group that one thread sorts. Two groups that hold all the keys
/// (values around two centres): 0.37 to 0.7 of the time that one thread for each takes, 300 000
/// to 2 million keys (Ryzen 9 3950X, Core Ultra 185H), as much with 2 shares; no other of the
/// ten shapes measured is slower.
#[cfg(feature = "voracious_multithread")]
const GROUP_SHARES: usize = 3;

/// The keys from which a group is worth all the threads: two of them at least have what makes
/// them worth calling (`pipelines::gargantua::THREAD_KEYS`).
#[cfg(feature = "voracious_multithread")]
const LARGE_KEYS: usize = 1 << 15;

/// How many times `LARGE_KEYS` on cores of two kinds, whose threads wait for the slowest one:
/// groups of 50 000 to 100 000 keys of 64 bits take 1.1 to 1.5 times as long on all of them as on
/// one (Core Ultra 185H, 16 threads), those of 250 000 keys 0.7 to 0.95.
#[cfg(feature = "voracious_multithread")]
const UNEVEN: usize = 4;

/// `run` for 2 keys or more, what is `known` of them, on the threads of `crew`.
#[allow(clippy::too_many_arguments)]
fn run_crew<T: Key>(
    keys: &mut [T],
    k: usize,
    w: usize,
    crew: &Crew,
    cfg: Config,
    par_un: bool,
    audit: &mut Option<Audit>,
    known: Known,
) {
    let bit = known.bit;
    if bit == 0 {
        return; // all equal
    }
    let Some(_level) = Level::enter() else { return T::leaf_sort(keys) };
    let slot = super::slot_keys_cfg::<T>(cfg);
    let mut sort = |keys: &mut [T], parts, known| {
        let parts = Vec::into_iter(parts).map(|part| (part, known)).collect();
        sort_parts(keys, parts, k, w, crew, cfg, par_un, audit)
    };
    crew::mark("start");

    // The detectors on the keys' order, in the pipeline's order (`pipelines::gargantua`).
    let Some(first) = chain::order(keys, crew, cfg, known, slot, &mut sort) else { return };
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
        // The detectors on the keys' values, then the digit of the split pass.
        match chain::digit(keys, crew, cfg, known, first, k, &mut sort) {
            Choice::Done => return,
            Choice::Magnitude(form) => {
                let known = Known { bit, looked: true, varied: true, form };
                return run_crew(T::split(keys), k, w, crew, cfg, par_un, audit, known);
            },
            Choice::Digit(digit, span) => {
                top = digit;
                spanned = Some(span);
            },
        }
    }
    crew::mark("form");
    let Some(top) = top else { return };
    // Small arrays, in place by regions. Keys split on their magnitude go by groups only
    // (a bucket's keys are equal from a bit that depends on the bucket, which the sort of
    // a bucket by `known`'s passes cannot take; a group is sorted whole).
    #[cfg(feature = "voracious_multithread")]
    if cfg.regions > 0
        && chained
        && cfg.again
        && (cfg.grouped || !T::MAGNITUDE)
        && size_of_val(keys) <= super::light::max_bytes()
    {
        // A group of the digit's values per thread, sorted whole by `quick::group` unless it
        // is too large; on trial, by the vectorised quicksort at both widths (`Q`), or by
        // another sort of the type (`W`).
        if cfg.grouped {
            use super::light::sort_grouped;
            let most = largest_group(n, t.min(BUCKETS), crate::engines::uneven_cores());
            let large = match cfg.by_word {
                #[cfg(any(test, feature = "ab"))]
                0 if cfg.quick => sort_grouped(keys, top, crew, most, &super::quick::sort::<T>),
                0 => sort_grouped(keys, top, crew, most, &super::quick::group::<T>),
                _ => sort_grouped(keys, top, crew, most, &trial_leaf::<T>(cfg)),
            };
            crew::mark("groups sorted");
            // The others by all the threads, a level down the key, since each is one bucket: its
            // order is lost, what its values are is asked again.
            for (part, digit) in large {
                let bit = digit.map_or(bit, |d| match T::MAGNITUDE {
                    true => T::equal_from(d, top.shift, BUCKETS),
                    false => top.shift,
                });
                let known = Known { looked: true, ..Known::from(bit) };
                run_crew(T::plain(&mut keys[part]), k, w, crew, cfg, par_un, audit, known);
            }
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
    // Trial `K`: pieces sorted by a thread each, then merged (`Q`: by the vectorised
    // quicksort), for the arrays that fit the largest cache with their buffer.
    #[cfg(all(feature = "voracious_multithread", any(test, feature = "ab")))]
    if cfg.pieces > 0 && size_of_val(keys) <= super::light::max_bytes() {
        let sort = |keys: &mut [T], leaf: &(dyn Fn(&mut [T]) + Sync)| match cfg.pieces {
            1 => super::pieces::sort(keys, crew, &leaf),
            2 => super::pieces::sort_merged_alone(keys, crew, &leaf),
            _ => super::pieces::sort_one_round(keys, crew, &leaf),
        };
        match cfg.quick {
            true => sort(keys, &super::quick::sort::<T>),
            false => sort(keys, &T::leaf_sort),
        }
        return crew::mark("pieces");
    }
    if const { T::BYTES > 1 } && chained && cfg.again {
        let first = First { k, w, lots, cfg, par_un, bit, top, spanned };
        // A wider digit: drawn from the span if it was read, or from the magnitude's form.
        let wider = match T::MAGNITUDE {
            true => T::wide_form(top.shift, BUCKETS).is_some(),
            false => spanned.is_some(),
        };
        // Keys of two bytes never come here (`narrow::sort`): one width compiled for them.
        if const { T::BYTES < 3 } {
            let left = split_home::<T, BUCKETS>(keys, first, crew, audit);
            return sort_left(keys, left, k, w, crew, cfg, par_un, audit);
        }
        let left = match super::packets::buckets(cfg, keys, top.shift, wider) {
            512 => split_home::<T, 512>(keys, first, crew, audit),
            1024 => split_home::<T, 1024>(keys, first, crew, audit),
            2048 => split_home::<T, 2048>(keys, first, crew, audit),
            4096 => split_home::<T, 4096>(keys, first, crew, audit),
            _ => split_home::<T, BUCKETS>(keys, first, crew, audit),
        };
        return sort_left(keys, left, k, w, crew, cfg, par_un, audit);
    }
    // No published variant (`Config::mt`, `Config::small`) comes here: what follows is compiled
    // for keys of one digit only.
    #[cfg(not(any(test, feature = "ab")))]
    if const { T::BYTES > 1 } {
        return T::leaf_sort(keys);
    }
    let last = top.shift;
    let finish_at = if chained { Some(super::Finish::Buckets(last)) } else { finish_at };
    let splits = splits.iter().map(|&b| 8 * b as u32);
    let splits: Vec<u32> = if chained { vec![last] } else { splits.collect() };
    let mut slots = slots_of(keys, k, aux_mt(n, lots), cfg);
    let (mut sh, mut global) = Shared::<T>::new(&mut slots, lots, cfg, w, last);
    sh.ahead = cfg.early && !chained && t == 1 && !splits.is_empty();
    sh.taken = chained.then(Default::default);
    let cur = split_passes(&mut sh, crew, &splits, &mut global, audit);
    crew::mark("split");
    if chained && gather_fits(&sh, cur) {
        let first = First { k, w, lots, cfg, par_un, bit, top, spanned };
        let left = gather_split(&sh, cur, first, crew, None, usize::MAX);
        drop(sh);
        drop(slots);
        return sort_left(keys, left, k, w, crew, cfg, par_un, audit);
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
        None => {},
    }
}

/// A first split to do: slots of `k` keys, buffers of `w`, the `lots`, the variant, the
/// digit of `BUCKETS` values, the bit from which the keys are equal and, if it was read,
/// their span.
#[derive(Clone, Copy)]
struct First {
    k: usize,
    w: usize,
    lots: usize,
    cfg: Config,
    par_un: bool,
    bit: u32,
    top: Digit,
    spanned: Option<super::top::Span>,
}

/// What the gather leaves: its buckets, those of more than `most` keys not sorted yet, each
/// with the bit from which its keys are equal.
struct Left<T> {
    buckets: Vec<Bucket<T>>,
    most: usize,
    large: Vec<(std::ops::Range<usize>, u32)>,
}

/// The slots of `k` keys over `keys` and `aux` more (and those of a short head), as the
/// variant wants them.
fn slots_of<T: Key>(keys: &mut [T], k: usize, aux: usize, cfg: Config) -> Slots<'_, T> {
    let (n, head) = (keys.len(), super::line_head(keys, k));
    let aux = aux + super::short_slots(n, head, k);
    assert!(n / k + aux < u32::MAX as usize, "gargantua: too many slots");
    let mut slots = Slots::new(keys, head, k.trailing_zeros(), aux);
    slots.set_stream(cfg.stream);
    slots.set_wide(cfg.wide);
    slots.set_ahead(cfg.prefetch);
    slots.set_fixed(cfg.fixed);
    if cfg.huge {
        slots.ask_huge();
    }
    slots
}

/// Whether the first split of keys `T` may be evened (`evened::even_wide`): wide keys, but those
/// split on their magnitude.
fn chained_wide<T: Key>(cfg: Config) -> bool {
    cfg.again && T::BYTES > size_of::<u64>() && !T::MAGNITUDE
}

/// The keys split in `B` buckets (a power of two) on their top digit, each bucket then
/// gathered from its chains, sorted and written home (`gather`); what is left to sort.
/// Never inlined: one copy per number of buckets, each with its own tables, would add up
/// in the frame of `run_crew`, which calls itself.
#[inline(never)]
fn split_home<T: Key, const B: usize>(
    keys: &mut [T],
    first: First,
    crew: &Crew,
    audit: &mut Option<Audit>,
) -> Left<T> {
    let First { w, lots, cfg, bit, spanned, .. } = first;
    let (n, t, whole) = (keys.len(), crew.threads(), B == BUCKETS);
    let of_form = || T::wide_form(first.top.shift, B).map(|shift| Digit { shift, ..first.top });
    let wide = match T::MAGNITUDE {
        true => of_form(),
        false => spanned.and_then(|span| Digit::of_span_in(span, B)),
    };
    let mut top = wide.filter(|_| !whole).unwrap_or(first.top);
    let k = if whole { first.k } else { super::slot_keys_in::<T>(cfg, n, lots, B) };
    let k = k.min(first.k).max(w);
    let mut values = super::apart::values::<T, B>(super::top::sample(keys), top.shift);
    // Buckets evened, when no value is counted apart: their order starts at 0.
    let capped = super::gather::gathered_max::<T>(cfg.capped, cfg.uneven, n, B);
    let most = super::gather::alone::<T>(n, k, t, capped, B);
    let evened = spanned.filter(|_| whole && cfg.even && values.is_none());
    let even = |_| super::top::even(keys, top, bit, most, cfg.cut, cfg.even_large);
    let evened = evened.and_then(even);
    // Wide keys: evened before anything is counted apart, which later splits do.
    let evened = evened.or_else(|| {
        let span = spanned.filter(|_| chained_wide::<T>(cfg))?;
        super::evened::even_wide(keys, top, span, bit, most, B)
    });
    if evened.is_some() {
        values = None;
    }
    if evened.is_some() {
        top.first = 0;
        crew::mark("evened");
    }
    crew::mark("frequent");
    let aux = aux_gather(n, lots, B, t) + if cfg.resplit { aux_again(t) } else { 0 };
    let mut slots = slots_of(keys, k, aux, cfg);
    crew::mark("slots");
    let (mut sh, mut global) = Shared::<T, B>::new(&mut slots, lots, cfg, w, top.shift);
    sh.taken = Some(Default::default());
    sh.values = values;
    sh.even = evened.as_ref().map(|e| e.even.clone());
    crew::mark("shared");
    let cur = split_passes(&mut sh, crew, &[top.shift], &mut global, audit);
    crew::mark("split");
    let bits = evened.as_ref().map(|e| &e.bits[..]);
    gather_split(&sh, cur, First { k, top, ..first }, crew, bits, most)
}

/// The buckets of set `cur` gathered from their chains, those of `most` keys at most sorted;
/// `bits`: the bit from which the keys of each one are equal, if they are evened.
fn gather_split<T: Key, const B: usize>(
    sh: &Shared<'_, T, B>,
    cur: usize,
    first: First,
    crew: &Crew,
    bits: Option<&[u32]>,
    most: usize,
) -> Left<T> {
    let First { k, w, cfg, par_un, top, .. } = first;
    let t = crew.threads();
    let locked = read_set(sh, cur);
    let rows: Vec<_> =
        locked.iter().map(|r| (r.chains.lists.as_slice(), r.counts.as_slice())).collect();
    let buckets = buckets(&locked, sh.values.as_deref(), top.first);
    // Split again on their way home: the buckets over `most` that one thread
    // would sort (`sort_parts`), but those of keys split on their magnitude.
    let work: usize = buckets.iter().map(|b| b.moved).filter(|&m| m > most).sum();
    let again =
        |m: usize| cfg.resplit && !T::MAGNITUDE && m > most && !by_all::<T>(cfg, m, work, t);
    let source =
        || super::gather::Source::chained_again(&sh.sp, &rows, &buckets, top, most, bits, &again);
    crew::mark("buckets");
    let alone = |part: &mut [T], bit: u32| {
        let lots = super::lots::<T>(cfg, part.len(), 1);
        let k = k.min(super::slot_keys_mt::<T>(cfg, part.len(), lots)).max(w);
        sort_alone(T::plain(part), k, w, cfg, par_un, Known::from(bit));
    };
    super::gather_home_again(cfg, sh.sp, top.shift, &buckets, crew, &source, &alone);
    crew::mark("gather");
    // The large buckets, each with the bit from which its keys are equal: the digit's shift, but
    // for evened buckets and for keys split on their magnitude.
    let left = |b: &Bucket<T>| b.moved > most && !again(b.moved);
    let digits = from_first(top.first, B);
    let bit = |i: usize, d: usize| match T::MAGNITUDE {
        true => T::equal_from(d, top.shift, B),
        false => bits.map_or(top.shift, |bits| bits[i]),
    };
    let large = digits.zip(&buckets).enumerate().filter(|(_, (_, b))| left(b));
    let large = large.map(|(i, (d, b))| (b.home..b.home + b.moved, bit(i, d))).collect();
    Left { buckets, most, large }
}

/// Sorts the large buckets that the gather left (none of keys all equal), then writes the
/// keys counted apart in their gaps.
#[allow(clippy::too_many_arguments)]
fn sort_left<T: Key>(
    keys: &mut [T],
    left: Left<T>,
    k: usize,
    w: usize,
    crew: &Crew,
    cfg: Config,
    par_un: bool,
    audit: &mut Option<Audit>,
) {
    let large = left.large.into_iter().filter(|&(_, bit)| bit > 0);
    let large = large.map(|(part, bit)| (part, Known::from(bit))).collect();
    sort_parts(keys, large, k, w, crew, cfg, par_un, audit);
    super::apart::fill(keys, &left.buckets, left.most, crew)
}

/// Sorts the parts of `keys`, each given with what is known of its keys: by one thread each,
/// from one list for all of them, or the largest by all the threads (`by_all`).
#[allow(clippy::too_many_arguments)]
fn sort_parts<T: Key>(
    keys: &mut [T],
    parts: Vec<(std::ops::Range<usize>, Known)>,
    k: usize,
    w: usize,
    crew: &Crew,
    cfg: Config,
    par_un: bool,
    audit: &mut Option<Audit>,
) {
    let t = crew.threads();
    let work: usize = parts.iter().map(|(part, _)| part.len()).sum();
    let slot = |n, t| k.min(super::slot_keys_mt::<T>(cfg, n, super::lots::<T>(cfg, n, t))).max(w);
    let (large, medium): (Vec<_>, Vec<_>) =
        parts.into_iter().partition(|(part, _)| by_all::<T>(cfg, part.len(), work, t));
    super::leaves::sort_ranges(keys, &medium, crew, |part, known| {
        let k = slot(part.len(), 1);
        let len = part.len();
        routes::on(Route::Alone, len, || sort_alone(T::plain(part), k, w, cfg, par_un, known));
    });
    for (part, known) in large {
        let (k, part) = (slot(part.len(), t), &mut keys[part]);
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
fn sort_alone<T: Key>(keys: &mut [T], k: usize, w: usize, cfg: Config, par_un: bool, known: Known) {
    let known = Known { looked: true, ..known };
    T::chain_with(keys, &|piece| match size_of_val(piece) <= super::gather::whole_bytes() {
        true => trial_leaf::<T>(cfg)(piece),
        false => crew::beside(|one| run_crew(piece, k, w, one, cfg, par_un, &mut None, known)),
    });
}

/// Whether all of the `t` threads sort a part of `m` keys together, not one of them: it is more
/// than a thread's even share of the `work` left (one alone would keep the others waiting), and
/// large enough for two lots. Against an even share of the whole array, or half of the work
/// (Core Ultra 185H, 16 threads, 100 and 268 million keys, 7 shapes): down to 0.8 of the time
/// where a few parts hold most of what is left, the same elsewhere.
pub(super) fn by_all<T>(cfg: Config, m: usize, work: usize, t: usize) -> bool {
    t > 1 && m > work / t && super::lots::<T>(cfg, m, t) > 1
}

/// The buckets of the split pass that wrote `rows`, in the output's order (from
/// that of the digit's value `first`); `values`: `Shared::values`.
fn buckets<T: Key, const B: usize>(
    rows: &[RwLockReadGuard<'_, Rows>],
    values: Option<&[T; B]>,
    first: usize,
) -> Vec<Bucket<T>> {
    let mut end = 0;
    from_first(first, B)
        .map(|d| {
            let sum = |of: fn(&Rows) -> &[usize]| rows.iter().map(|r| of(r)[d]).sum::<usize>();
            let (moved, counted) = (sum(|r| &r.counts), sum(|r| &r.apart));
            let home = end;
            end += moved + counted;
            Bucket::new(home, moved, values.map_or(T::default(), |v| v[d]), counted)
        })
        .collect()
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

impl<'a, T: Key, const B: usize> Shared<'a, T, B> {
    /// The input in set 0's first row, `t` lots with A0 free slots each; and
    /// the other free slots, the global stack.
    fn new(
        slots: &'a mut Slots<'_, T>,
        t: usize,
        cfg: Config,
        w: usize,
        last: u32,
    ) -> (Self, Vec<u32>) {
        let mut global = slots.take_free();
        let slots = &*slots;
        let sp = slots.space();
        let (n, a0) = (sp.len(), a0(sp.len(), B));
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
        let sh = Self {
            sp,
            t,
            a0,
            cfg,
            w_log: w.trailing_zeros(),
            last,
            ahead: false,
            lots,
            sets: [set0.collect(), set1.collect()],
            taken: None,
            offs: Vec::new(),
            values: None,
            even: None,
            out,
        };
        (sh, global)
    }

    /// The scatter of the variant.
    fn scatter(&self) -> Scatter<T, B> {
        let cfg = self.cfg;
        let mut sc = Scatter::<T, B>::new(self.w_log, cfg.pair, cfg.stagger);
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
        if let Some(values) = &self.values {
            sc.count_values(values);
        }
        if let Some(even) = &self.even {
            sc.even_by(even.clone());
        }
        sc
    }

    /// Runs `work` for each lot: its number, its buffers, its slots and the
    /// place of its count.
    fn each_lot(
        &self,
        crew: &Crew,
        work: impl Fn(usize, &mut Scatter<T, B>, &mut Slots<'a, T>, &mut Hist) + Sync,
    ) {
        crew.run(self.t, &|p| {
            let mut lot = self.lots[p].lock().expect("gargantua: lock");
            let Lot { slots, sc, hist } = &mut *lot;
            work(p, sc.get_or_insert_with(|| self.scatter()), slots, hist)
        });
    }
}

/// The split passes on the digits at `splits`; the set they end in.
fn split_passes<T: Key, const B: usize>(
    sh: &mut Shared<'_, T, B>,
    crew: &Crew,
    splits: &[u32],
    global: &mut Vec<u32>,
    audit: &mut Option<Audit>,
) -> usize {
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
fn last_pass<T: Key>(
    mut sh: Shared<'_, T>,
    crew: &Crew,
    cur: usize,
    global: &mut Vec<u32>,
    audit: &mut Option<Audit>,
) -> (Vec<u32>, Vec<Hist>) {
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
        .map(|d| {
            sum += rows.iter().map(|r| r.counts[d]).sum::<usize>();
            sum
        })
        .collect();
    super::gather::fits(&ends, sh.sp.slot_keys())
}

/// Every lot's buckets of set `cur`, read-locked.
fn read_set<'s, T, const B: usize>(
    sh: &'s Shared<'_, T, B>,
    cur: usize,
) -> Vec<RwLockReadGuard<'s, Rows>> {
    sh.sets[cur].iter().map(|r| r.read().expect("gargantua: lock")).collect()
}

/// Batch p of the t batches of the matrix `src`.
fn my_batch<'c, T: Copy, const B: usize>(
    sh: &Shared<'_, T, B>,
    src: &'c [RwLockReadGuard<'_, Rows>],
    t: usize,
    p: usize,
) -> Vec<Piece<'c>> {
    let chains: Vec<&[Vec<u32>]> = src.iter().map(|r| r.chains.lists.as_slice()).collect();
    let counts: Vec<&[usize]> = src.iter().map(|r| r.counts.as_slice()).collect();
    batch(&chains, &counts, t, p, sh.sp.k_log())
}

/// A split pass of lot p on the digit at `shift`: its batch of set `cur` (or
/// those it takes, `Shared::taken`), its buckets into set `cur ^ 1`.
fn split_level<T: Key, const B: usize>(
    sh: &Shared<'_, T, B>,
    p: usize,
    cur: usize,
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
) {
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
    rows.counts.extend_from_slice(&sc.pos[..]);
    rows.apart.clear();
    rows.apart.extend_from_slice(&sc.with_value[..]);
}

/// After a pass that wrote set `cur`: the lots' excess above A0 to the
/// global stack, then to each what it lacks from it.
fn balance<T: Key, const B: usize>(
    sh: &mut Shared<'_, T, B>,
    cur: usize,
    global: &mut Vec<u32>,
    audit: &mut Option<Audit>,
) {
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
fn check_slots<T: Copy, const B: usize>(
    sh: &mut Shared<'_, T, B>,
    set: Option<usize>,
    global: &[u32],
    audit: &mut Option<Audit>,
) {
    let Some(a) = audit else { return };
    a.checks += 1;
    a.errors.extend(find_error(sh, set, global).err());
}

/// The check of `check_slots`.
fn find_error<T: Copy, const B: usize>(
    sh: &mut Shared<'_, T, B>,
    set: Option<usize>,
    global: &[u32],
) -> Result<(), String> {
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
        },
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
