//! The multithread version: T threads run every pass together, a barrier
//! between passes. Each thread has its own write-combining buffers, its own
//! buckets' chains (sub-bucket (d, p) of the matrix: bucket d written by
//! thread p) and its own free stack; a pass reads the batch of the previous
//! matrix given by `batch` (stable: see there). The threads are plain
//! scoped threads, one per core wanted, created per sort (the calling thread
//! is thread 0); std has no way to pin them, so they are not pinned. The
//! per-thread pass code takes everything through `Shared`, no global state.
//!
//! The free slots: each thread starts a pass with A0 free slots on its own
//! stack; at the end of the pass it gives the excess above A0 to a global
//! stack, and after the barrier takes what it lacks from it.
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

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Barrier, Mutex, RwLock, RwLockReadGuard};

use super::batch::batch;
use super::count::count_chains;
use super::digits::{active_digits, histograms, Hist, Key, BUCKETS};
use super::place::SharedPlaces;
use super::scatter::{read_chains, Piece, Scatter};
use super::slots::{Slots, Space, NONE};
use super::split::{split_pass, Chains};
use super::unscramble::unscramble;
use super::unscramble_mt::unscramble_mt;
use super::{timed_unscramble, Config, Workflow};

/// Free slots a thread holds at the start of a pass, for n keys.
pub(super) fn a0(n: usize) -> usize { 1 + BUCKETS.min(n) }

/// Auxiliary slots of a sort of n keys on t threads.
pub(super) fn aux_mt(n: usize, t: usize) -> usize { t * a0(n) + 2 * (t * BUCKETS).min(n) }

/// One thread's buckets after a pass: sub-bucket (d, p) is `chains.lists[d]`
/// holding `counts[d]` keys (one row before the first pass: the input).
pub(super) struct Rows {
    chains: Chains,
    counts: Vec<usize>,
}

impl Rows {
    /// One row: `chain` holding `count` keys.
    fn one(chain: Vec<u32>, count: usize) -> Self {
        Self { chains: Chains { lists: vec![chain] }, counts: vec![count] }
    }
}

/// What the threads share.
struct Shared<'a, T> {
    sp: Space<'a, T>,
    t: usize,
    a0: usize,
    cfg: Config,
    w_log: u32,
    /// The digits of the split passes, then the last digit.
    splits: Vec<usize>,
    last: usize,
    global: Mutex<Vec<u32>>,
    /// Each thread's buckets: one set read by a pass, the other written.
    sets: [Vec<RwLock<Rows>>; 2],
    /// Each thread's count of the last digit over its batch.
    hists: Vec<Mutex<Hist>>,
    /// Each thread's buckets' first positions in the output.
    offs: RwLock<Vec<Hist>>,
    /// The slot of each output slice (`NONE` until touched).
    out: Vec<AtomicU32>,
    barrier: Barrier,
    /// Gather mode without a count: the threads stop after the split pass if
    /// its buckets fit (`fits`, set by the leader).
    chained: bool,
    fits: AtomicBool,
    /// Tests only: checks of the slots after each pass.
    audit: Option<Audit>,
}

/// Sorts `keys` on `t` threads (0: the available parallelism) with variant
/// `cfg`, default slot and buffer sizes; the un-scramble on the threads if
/// `par_un`, else on the calling thread.
pub(crate) fn sort_mt_cfg<T: Key>(keys: &mut [T], t: usize, cfg: Config, par_un: bool) {
    let t = if t == 0 { std::thread::available_parallelism().map_or(1, |t| t.get()) } else { t };
    sort_mt_with(keys, super::slot_keys_cfg::<T>(cfg), super::wc_keys_cfg::<T>(cfg), t, cfg, par_un);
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
    let a = run(keys, k, w, t, cfg, true, Some(Audit::new(t))).expect("gargantua: audit");
    (a.checks.load(Relaxed), a.errors.into_inner().expect("gargantua: audit lock"))
}

/// The sort of `sort_mt_with`, checked by `audit` if given (returned).
fn run<T: Key>(keys: &mut [T], k: usize, w: usize, t: usize, cfg: Config, par_un: bool,
               audit: Option<Audit>) -> Option<Audit> {
    assert!(k.is_power_of_two() && w.is_power_of_two() && w <= k, "gargantua: k {} w {}", k, w);
    let (n, t) = (keys.len(), t.max(1));
    if n < 2 {
        return audit;
    }
    let digits = match cfg.workflow {
        Workflow::Upfront => active_digits(&par_histograms(keys, t), n),
        Workflow::Authors => (0..T::BYTES).collect(),
    };
    let (digits, finish_at) = super::diverted(digits, n, cfg);
    let Some((&last, splits)) = digits.split_last() else { return audit };
    // Gather mode without a count: a split pass on the top digit, gathered
    // from its chains; the placement only if a bucket is too large for that.
    let chained = matches!(finish_at, Some(super::Finish::Buckets(_))) && cfg.gather && cfg.early;
    let splits = if chained { std::slice::from_ref(&last) } else { splits };
    let head = super::line_head(keys, k);
    let aux = aux_mt(n, t) + super::short_slots(n, head, k);
    assert!(n / k + aux < u32::MAX as usize, "gargantua: too many slots");
    let mut slots = Slots::new(keys, head, k.trailing_zeros(), aux);
    slots.set_stream(cfg.stream);
    slots.set_wide(cfg.wide);
    slots.set_ahead(cfg.prefetch);
    slots.set_fixed(cfg.fixed);
    if cfg.huge {
        slots.ask_huge();
    }
    let mut global = slots.take_free();
    let a0 = a0(n);
    let locals: Vec<Vec<u32>> = (0..t).map(|_| global.split_off(global.len() - a0)).collect();
    let mut input = Some(Rows::one(slots.first_chain(), n));
    let set0 = (0..t).map(|_| RwLock::new(input.take().unwrap_or(Rows::one(Vec::new(), 0))));
    let set1 = (0..t).map(|_| RwLock::new(Rows::one(Vec::new(), 0)));
    let (src, hists, rows, audit) = {
        let sh = Shared {
            sp: slots.space(),
            t,
            a0,
            cfg,
            w_log: w.trailing_zeros(),
            splits: splits.to_vec(),
            last,
            global: Mutex::new(global),
            sets: [set0.collect(), set1.collect()],
            hists: (0..t).map(|_| Mutex::new([0; BUCKETS])).collect(),
            offs: RwLock::new(Vec::new()),
            out: (0..slots.out_slots()).map(|_| AtomicU32::new(NONE)).collect(),
            barrier: Barrier::new(t),
            chained,
            fits: AtomicBool::new(false),
            audit,
        };
        std::thread::scope(|s| {
            let mut locals = locals.into_iter();
            let first = locals.next().expect("gargantua: one thread at least");
            for (p, free) in locals.enumerate() {
                let sh = &sh;
                s.spawn(move || thread(sh, p + 1, free));
            }
            thread(&sh, 0, first);
        });
        let src: Vec<u32> = sh.out.into_iter().map(AtomicU32::into_inner).collect();
        let hists: Vec<Hist> =
            sh.hists.into_iter().map(|h| h.into_inner().expect("gargantua: lock")).collect();
        let [_, set1] = sh.sets;
        let rows = set1.into_iter().map(|r| r.into_inner().expect("gargantua: lock"));
        let rows = sh.fits.into_inner().then(|| rows.collect::<Vec<_>>());
        (src, hists, rows, sh.audit)
    };
    if let Some(rows) = rows {
        let rows: Vec<_> =
            rows.iter().map(|r| (r.chains.lists.as_slice(), r.counts.as_slice())).collect();
        let source = || super::gather::Source::chained(&slots.space(), &rows);
        super::gather_home(cfg, slots.space(), 8 * last as u32, t, source);
        return audit;
    }
    if super::gathered(cfg, finish_at, &slots, &src, &hists, t) {
        return audit;
    }
    timed_unscramble(|| {
        if par_un {
            unscramble_mt(&mut slots, &src, t)
        } else {
            unscramble(&mut slots, &src)
        }
    });
    drop(slots);
    let parts = t * super::share::PARTS_PER_THREAD;
    match finish_at {
        Some(super::Finish::Prefix(at)) => super::finish::par_finish(keys, at, t, parts),
        Some(super::Finish::Buckets(at)) => super::leaves::sort_buckets(keys, at, t),
        Some(super::Finish::Groups(at)) => super::leaves::sort_groups(keys, at, t, parts),
        None => {}
    }
    audit
}

/// The histograms of every digit, the keys cut into t parts counted on t
/// threads.
fn par_histograms<T: Key>(keys: &[T], t: usize) -> Vec<Hist> {
    let size = keys.len().div_ceil(t).max(1);
    let parts: Vec<Vec<Hist>> = std::thread::scope(|s| {
        let hs: Vec<_> = keys.chunks(size).map(|c| s.spawn(move || histograms(c))).collect();
        hs.into_iter().map(|h| h.join().expect("gargantua: histogram thread")).collect()
    });
    let mut sum = vec![[0usize; BUCKETS]; T::BYTES];
    for part in parts {
        for (s, h) in sum.iter_mut().zip(part) {
            s.iter_mut().zip(h).for_each(|(a, b)| *a += b);
        }
    }
    sum
}

/// Thread p: the split passes, the count of the last digit, the last pass.
fn thread<T: Key>(sh: &Shared<'_, T>, p: usize, free: Vec<u32>) {
    // SAFETY: one view per thread, each popping from its own stack. A pass
    // reads the matrix of the previous pass (written before the barrier
    // that ends it) in this thread's batch only, batches being disjoint
    // runs of slots; it writes the slots it pops (popped from its stack, so
    // free: read by nobody now) and, at the last pass, the output slices
    // given before the pass, only at the positions of its own buckets'
    // ranges (disjoint from the other threads'). A slot goes on a stack
    // once its reader is done with it, and moves between stacks only
    // between passes. The owner is not used until the threads are joined.
    let mut slots = unsafe { Slots::view(sh.sp, free) };
    let cfg = sh.cfg;
    let mut sc = Scatter::new(sh.w_log, cfg.pair, cfg.stagger);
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
    let shift = 8 * sh.last as u32;
    if cfg.early && !sh.chained && sh.t == 1 && !sh.splits.is_empty() {
        sc.count_ahead(shift);
    }
    let mut cur = 0;
    for &b in &sh.splits {
        split_level(sh, p, cur, 8 * b as u32, &mut sc, &mut slots);
        cur ^= 1;
        balance(sh, p, cur, &mut slots);
    }
    if sh.chained && gather_fits(sh) {
        return;
    }
    let src = read_set(sh, cur);
    let pieces = my_batch(sh, &src, p);
    *sh.hists[p].lock().expect("gargantua: lock") =
        sc.counted().unwrap_or_else(|| count_chains(&pieces, shift, &slots, cfg.four_hists));
    if sh.barrier.wait().is_leader() {
        prepare_place(sh);
    }
    sh.barrier.wait();
    sc.start(&sh.offs.read().expect("gargantua: lock")[p]);
    let mut tg = SharedPlaces { out: &sh.out };
    read_chains(&pieces, shift, &mut sc, &mut slots, &mut tg);
    sc.drain(&mut slots, &mut tg);
    drop(src);
    audit(sh, p, None, &mut slots);
}

/// Whether the buckets of the split pass (every thread's row) can be
/// gathered (`gather::fits`): decided by one thread, the same for all.
fn gather_fits<T: Copy>(sh: &Shared<'_, T>) -> bool {
    if sh.barrier.wait().is_leader() {
        let rows = read_set(sh, 1);
        let mut sum = 0;
        let ends: Vec<usize> = (0..BUCKETS)
            .map(|d| { sum += rows.iter().map(|r| r.counts[d]).sum::<usize>(); sum })
            .collect();
        sh.fits.store(super::gather::fits(&ends, sh.sp.slot_keys()), Relaxed);
    }
    sh.barrier.wait();
    sh.fits.load(Relaxed)
}

/// Every thread's buckets of set `cur`, read-locked.
fn read_set<'s, T>(sh: &'s Shared<'_, T>, cur: usize) -> Vec<RwLockReadGuard<'s, Rows>> {
    sh.sets[cur].iter().map(|r| r.read().expect("gargantua: lock")).collect()
}

/// Thread p's batch of the matrix `src`.
fn my_batch<'c, T: Copy>(sh: &Shared<'_, T>, src: &'c [RwLockReadGuard<'_, Rows>], p: usize)
-> Vec<Piece<'c>> {
    let chains: Vec<&[Vec<u32>]> = src.iter().map(|r| r.chains.lists.as_slice()).collect();
    let counts: Vec<&[usize]> = src.iter().map(|r| r.counts.as_slice()).collect();
    batch(&chains, &counts, sh.t, p, sh.sp.k_log())
}

/// A split pass of thread p on the digit at `shift`: its batch of set
/// `cur`, its buckets into set `cur ^ 1`.
fn split_level<T: Key>(sh: &Shared<'_, T>, p: usize, cur: usize, shift: u32, sc: &mut Scatter<T>,
                       slots: &mut Slots<'_, T>) {
    let src = read_set(sh, cur);
    let pieces = my_batch(sh, &src, p);
    let mut rows = sh.sets[cur ^ 1][p].write().expect("gargantua: lock");
    split_pass(&pieces, shift, sc, slots, &mut rows.chains);
    rows.counts.clear();
    rows.counts.extend_from_slice(&sc.pos);
}

/// The end of a pass: the excess above A0 to the global stack, the
/// barrier, then what this thread lacks from it (`cur`: the set written).
fn balance<T: Key>(sh: &Shared<'_, T>, p: usize, cur: usize, slots: &mut Slots<'_, T>) {
    let extra = slots.free_len().saturating_sub(sh.a0);
    if extra > 0 {
        sh.global.lock().expect("gargantua: lock").extend(slots.free_mut().drain(..extra));
    }
    sh.barrier.wait();
    audit(sh, p, Some(cur), slots);
    let lack = sh.a0.saturating_sub(slots.free_len());
    if lack > 0 {
        let mut g = sh.global.lock().expect("gargantua: lock");
        let at = g.len().checked_sub(lack).expect("gargantua: global stack short (pool bound)");
        slots.free_mut().extend(g.drain(at..));
    }
}

/// The leader between the count and the last pass: the threads' bucket
/// offsets, and a slot for each output slice shared by several ranges.
fn prepare_place<T: Copy>(sh: &Shared<'_, T>) {
    let hists: Vec<Hist> = sh.hists.iter().map(|h| *h.lock().expect("gargantua: lock")).collect();
    let mut g = sh.global.lock().expect("gargantua: lock");
    for j in shared_slices(&hists, sh.sp.first(), sh.sp.k_log()) {
        let s = g.pop().expect("gargantua: global stack short (pool bound)");
        sh.out[j].store(s, Relaxed);
    }
    *sh.offs.write().expect("gargantua: lock") = matrix_offsets(&hists, sh.sp.first());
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

/// Tests only: each thread's free stack at the check, the checks done, the
/// errors found (a panic would leave the other threads at the barrier).
#[cfg_attr(not(test), allow(dead_code))]
struct Audit {
    locals: Vec<Mutex<Vec<u32>>>,
    checks: AtomicUsize,
    errors: Mutex<Vec<String>>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl Audit {
    fn new(t: usize) -> Self {
        let locals = (0..t).map(|_| Mutex::new(Vec::new())).collect();
        Self { locals, checks: AtomicUsize::new(0), errors: Mutex::new(Vec::new()) }
    }
}

/// Tests only (`sh.audit` set): after a pass (`set`: the matrix written;
/// `None`: the last pass, the output slices), every slot is in exactly one
/// place among the matrix (or the output), the local stacks and the global
/// stack, and the matrix holds the n keys in ceil(count / K) slots each.
fn audit<T: Copy>(sh: &Shared<'_, T>, p: usize, set: Option<usize>, slots: &mut Slots<'_, T>) {
    let Some(a) = &sh.audit else { return };
    *a.locals[p].lock().expect("gargantua: lock") = slots.free_mut().clone();
    if sh.barrier.wait().is_leader() {
        if let Err(e) = check(sh, a, set) {
            a.errors.lock().expect("gargantua: lock").push(e);
        }
        a.checks.fetch_add(1, Relaxed);
    }
    sh.barrier.wait();
}

/// The check of `audit`.
fn check<T: Copy>(sh: &Shared<'_, T>, a: &Audit, set: Option<usize>) -> Result<(), String> {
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
            }
            if keys != n {
                return Err(format!("matrix of {} keys, not {}", keys, n));
            }
        }
        None => ids.extend(sh.out.iter().map(|s| s.load(Relaxed))),
    }
    for l in &a.locals {
        ids.extend_from_slice(&l.lock().expect("gargantua: lock"));
    }
    ids.extend_from_slice(&sh.global.lock().expect("gargantua: lock"));
    for s in ids {
        *seen.get_mut(s as usize).ok_or(format!("slot {} out of the pool", s))? += 1;
    }
    match seen.iter().position(|&c| c != 1) {
        Some(s) => Err(format!("slot {} held {} times (set {:?})", s, seen[s], set)),
        None => Ok(()),
    }
}
