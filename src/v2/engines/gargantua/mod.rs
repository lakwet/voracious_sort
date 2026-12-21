//! Gargantua: a stable LSD radix sort, 8-bit digits, in place up to a
//! constant pool (the array plus `AUX_MAX` slots, whatever n).
//! Idea: slice-scrambled LSD (Liu, Arman, Loguinov, IEEE BigData, 2025).
//!
//! The array is cut into slots of K keys; a pass reads the slots of the
//! previous pass in order and appends each key to its bucket through a small
//! write-combining buffer per bucket; a bucket is a chain of slots popped
//! from a free stack, and an input slot goes back on that stack once read,
//! so the slots in use never exceed the keys' own plus a few partial ones per
//! bucket. The last pass knows each key's final position (prefix sums) and
//! writes output slice j into whatever slot it pops on first touch; a final
//! un-scramble moves the slices home (`unscramble`, by copies in this
//! version; page remapping later).
//!
//! Plain Rust but the streaming stores and prefetches (`stream`, `prefetch`,
//! x86-64), unsigned keys (`digits::Key`); single
//! thread (`sort`) or T threads (`sort_mt_cfg`, see `mt`). Not compiled for
//! users (A/B and tests only).

mod batch;
mod count;
mod digits;
mod finish;
mod gather;
mod leaves;
mod mt;
mod place;
mod prefetch;
mod scatter;
mod share;
mod slots;
mod split;
mod stream;
mod unscramble;
mod unscramble_mt;

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_mt;

pub(crate) use digits::Key;
pub(crate) use mt::sort_mt_cfg;
use digits::{active_digits, histograms, Hist, BUCKETS};
use scatter::{whole, Scatter};
use slots::Slots;
use split::Chains;

/// Bytes of a slot: a multiple of every page size (4 KiB x86 / Windows ARM,
/// 16 KiB Apple) so the remapping version can move slots as whole pages; 16
/// KiB spreads the jump to the next slot (a hardware prefetch stream broken)
/// and the free stack's work over 4096 u32 keys. To measure from 4 to 64 KiB.
const SLOT_BYTES: usize = 16 << 10;

/// Bytes of a bucket's write-combining buffer: four staging lines (256
/// bytes), a burst of whole lines per flush. The 256 buffers take 64 KiB: within
/// the L1 of the Snapdragon X and Apple M, the L2 elsewhere. To measure
/// against one or two lines.
const WC_BYTES: usize = 4 * super::STAGING_LINE;

/// Auxiliary slots needed by any pass. At the moment a bucket pops a slot,
/// every slot in use holds K keys except: on the input side the last slot of
/// each previous bucket's chain (256) plus the slot being read (1); on the
/// output side at most two per bucket (512): a split bucket's last slot, or
/// in the last pass the slot holding a bucket's write frontier and the one
/// holding its last position (shared with the next bucket). So the slots in
/// use stay below n / K + 769, and the array's floor(n / K) slots plus 769
/// auxiliary ones always leave one free.
const AUX_MAX: usize = 3 * BUCKETS + 1;

/// Keys of a slot for key type `T` (a power of two for the primitive keys).
fn slot_keys<T>() -> usize { SLOT_BYTES / size_of::<T>() }

/// Keys of a bucket's write-combining buffer for key type `T`.
fn wc_keys<T>() -> usize { WC_BYTES / size_of::<T>() }

/// Keys of a bucket's write-combining buffer for key type `T` in variant
/// `cfg` (`Config::wc_lines` cache lines, or the default `WC_BYTES`).
fn wc_keys_cfg<T>(cfg: Config) -> usize {
    match cfg.wc_lines {
        0 => wc_keys::<T>(),
        l => l * super::STAGING_LINE / size_of::<T>(),
    }
}

/// Auxiliary slots for n keys in slots of k: `AUX_MAX`, or fewer for small
/// arrays: every slot in use holds a key (but the one being read), so
/// n + 1 slots in all always suffice.
fn aux_slots(n: usize, k: usize) -> usize { AUX_MAX.min(n + 1 - n / k) }

/// How the digits are counted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Workflow {
    /// Every digit's histogram in one read up front; the digits the keys
    /// all share are skipped.
    Upfront,
    /// The published workflow: no count before the split passes. Every
    /// digit but the most significant one is split without counting (a
    /// chain's length is its bucket's last write position), then the most
    /// significant digit is counted in one read-only pass over the chains,
    /// then the placement pass.
    Authors,
}

/// A variant of the engine (the ideas measured one by one).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Config {
    pub(crate) workflow: Workflow,
    /// Two keys per step of the scatter, both buckets' positions read
    /// before either is written (`scatter::scatter2`).
    pub(crate) pair: bool,
    /// Each bucket's buffer rotated so that the write points sweep the L1
    /// sets (`scatter::stagger`).
    pub(crate) stagger: bool,
    /// The most significant digit counted into four interleaved histograms
    /// (`count::count4`; the `Authors` workflow only).
    pub(crate) four_hists: bool,
    /// The scatter's buffer writes without bounds checks.
    pub(crate) unchecked: bool,
    /// The flushes written by streaming stores (`stream`).
    pub(crate) stream: bool,
    /// The next input slot requested near the end of each slot (`prefetch`).
    pub(crate) prefetch: bool,
    /// Lines of a bucket's write-combining buffer (0: `WC_BYTES`): 256
    /// buffers of 2 lines (128 bytes) fill 32 KiB, an L1 of Haswell to
    /// Skylake (Typhoon tunes this per CPU and picks 128 bytes there).
    pub(crate) wc_lines: usize,
    /// Whole-buffer flushes as fixed-size copies (`slots::copy_fixed`).
    pub(crate) fixed: bool,
    /// The digit's shift a constant of the per-key loop (`Scatter::const_shift`).
    pub(crate) const_shift: bool,
    /// Diverting mode (`finish`): the passes on the top digits only (log2 n
    /// + 3 bits), then one pass finishes the groups sharing that prefix.
    pub(crate) divert: bool,
    /// The lean per-key loop (`scatter::Lean`): one pointer per bucket into
    /// its buffer (pair mode without stagger; the shift a constant).
    pub(crate) lean: bool,
    /// Partition mode (`leaves`): one pass on the top digit, then each bucket
    /// sorted by the crate's single-thread sort (overrides `divert`).
    pub(crate) partition: bool,
    /// Partition by size (`leaves::depth`, the rollercoaster's rule): the
    /// passes on the fewest top digits that leave cache-sized groups, then
    /// each group sorted by the crate's single-thread sort (overrides
    /// `partition` and `divert`).
    pub(crate) by_size: bool,
    /// The partition mode's un-scramble merged with its bucket sorts
    /// (`gather`): each bucket gathered from its slots into a private
    /// buffer, sorted there, written home.
    pub(crate) gather: bool,
    /// The gathered buckets split on the bits below the top digit on their
    /// way to the private buffer, so that what is left to sort fits in L2
    /// (`gather::split_bits`).
    pub(crate) split: bool,
}

impl Config {
    /// The first version: counts up front, one key per step.
    pub(crate) const V0: Self = Self {
        workflow: Workflow::Upfront,
        pair: false,
        stagger: false,
        four_hists: false,
        unchecked: false,
        stream: false,
        prefetch: false,
        wc_lines: 0,
        fixed: false,
        const_shift: false,
        divert: false,
        lean: false,
        partition: false,
        by_size: false,
        gather: false,
        split: false,
    };

    /// The default of `sort`.
    pub(crate) const DEFAULT: Self = Self::V0;

    /// A variant by name: `u` (`Upfront`) or `a` (`Authors`), then any of
    /// `2` (`pair`), `3` (`stagger`), `4` (`four_hists`), `x` (`unchecked`),
    /// `s` (`stream`), `p` (`prefetch`), `h` / `q` (buffers of 2 / 1 lines,
    /// `wc_lines`), `f` (`fixed`), `c` (`const_shift`), `d` (`divert`), `l`
    /// (`lean`), `m` (`partition`), `r` (`by_size`), `g` (`gather`), `b`
    /// (`split`); e.g. `a234`.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let workflow = match name.as_bytes().first()? {
            b'u' => Workflow::Upfront,
            b'a' => Workflow::Authors,
            _ => return None,
        };
        let rest = &name[1..];
        if !rest.bytes().all(|c| b"234xsphqfcdlmrgb".contains(&c)) {
            return None;
        }
        let has = |c| rest.contains(c);
        let (pair, stagger, four_hists, unchecked) = (has('2'), has('3'), has('4'), has('x'));
        let (stream, prefetch) = (has('s'), has('p'));
        let wc_lines = if has('q') { 1 } else if has('h') { 2 } else { 0 };
        let (fixed, const_shift, divert, lean) = (has('f'), has('c'), has('d'), has('l'));
        let (partition, by_size) = (has('m'), has('r'));
        Some(Self {
            workflow, pair, stagger, four_hists, unchecked, stream, prefetch, wc_lines, fixed,
            const_shift, divert, lean, partition, by_size,
            gather: has('g'), split: has('b'),
        })
    }
}

/// Sorts `keys` (stable LSD; default slot and buffer sizes, `Config::DEFAULT`).
pub(crate) fn sort<T: Key>(keys: &mut [T]) { sort_cfg(keys, Config::DEFAULT) }

/// Sorts `keys` with variant `cfg` (default slot and buffer sizes).
pub(crate) fn sort_cfg<T: Key>(keys: &mut [T], cfg: Config) {
    sort_with(keys, slot_keys::<T>(), wc_keys_cfg::<T>(cfg), cfg)
}

/// Sorts `keys` with slots of `k` keys and buffers of `w` keys (powers of
/// two, w <= k: a flush then never crosses a slot), variant `cfg`.
fn sort_with<T: Key>(keys: &mut [T], k: usize, w: usize, cfg: Config) {
    assert!(k.is_power_of_two() && w.is_power_of_two() && w <= k, "gargantua: k {} w {}", k, w);
    let n = keys.len();
    if n < 2 {
        return;
    }
    assert!(n / k + AUX_MAX < u32::MAX as usize, "gargantua: too many slots");
    let (digits, upfront) = match cfg.workflow {
        Workflow::Upfront => {
            let hist = histograms(keys);
            (active_digits(&hist, n), Some(hist))
        }
        Workflow::Authors => ((0..T::BYTES).collect(), None),
    };
    let (digits, finish_at) = diverted(digits, n, cfg);
    let Some((&last, splits)) = digits.split_last() else { return };
    let mut slots = Slots::new(keys, k.trailing_zeros(), aux_slots(n, k));
    slots.set_stream(cfg.stream);
    slots.set_fixed(cfg.fixed);
    let mut sc = Scatter::new(w.trailing_zeros(), cfg.pair, cfg.stagger);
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
    let (chains, counts) = split_all(splits, &mut sc, &mut slots);
    let pieces = whole(&chains.lists, &counts);
    let shift = 8 * last as u32;
    let hist: Hist = match upfront {
        Some(h) => h[last],
        None => count::count_chains(&pieces, shift, &slots, cfg.four_hists),
    };
    let mut src = place::place_pass(&pieces, shift, &hist, &mut sc, &mut slots);
    if gathered(cfg, finish_at, &slots, &src, &[hist], 1) {
        return;
    }
    timed_unscramble(|| unscramble::unscramble(&mut slots, &mut src));
    drop(slots);
    match finish_at {
        Some(Finish::Prefix(at)) => finish::finish(keys, at),
        Some(Finish::Buckets(at)) => leaves::sort_buckets(keys, at, 1),
        Some(Finish::Groups(at)) => leaves::sort_groups(keys, at, 1, 1),
        None => {}
    }
}

/// The un-scramble and the bucket sorts in one (`Config::gather`, the
/// partition mode, buckets small enough), on `t` threads: whether it was
/// done. `hists`: the last digit's counts, one histogram per thread.
fn gathered<T: Key>(cfg: Config, finish_at: Option<Finish>, slots: &Slots<'_, T>, src: &[u32],
                    hists: &[Hist], t: usize) -> bool {
    let Some(Finish::Buckets(at)) = finish_at.filter(|_| cfg.gather) else { return false };
    let mut sum = 0;
    let ends: Vec<usize> = (0..BUCKETS)
        .map(|d| { sum += hists.iter().map(|h| h[d]).sum::<usize>(); sum })
        .collect();
    let ok = gather::fits(&ends, slots.slot_keys());
    if ok {
        timed_unscramble(|| ());
        let below = cfg.split.then_some(at);
        gather::sort_home(slots.space(), src, &ends, t, below, T::leaf_sort);
    }
    ok
}

/// What follows the passes: the diverting mode's finish of the groups
/// sharing a prefix (its shift), or the partition mode's sort of each bucket
/// of the top digit (its shift).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Finish {
    Prefix(u32),
    Buckets(u32),
    Groups(u32),
}

/// The digits the passes sort (least significant first) and what follows
/// them: in the partition mode the top digit alone, then its buckets sorted;
/// in the diverting mode, when it leaves digits out, the top digits then the
/// finish of the groups sharing them.
fn diverted(digits: Vec<usize>, n: usize, cfg: Config) -> (Vec<usize>, Option<Finish>) {
    if cfg.by_size {
        return match leaves::depth(n, digits.len()) {
            Some(p) => {
                let top = digits[digits.len() - p..].to_vec();
                let at = 8 * top[0] as u32;
                (top, Some(Finish::Groups(at)))
            }
            None => (digits, None),
        };
    }
    if cfg.partition {
        return match digits.last() {
            Some(&top) if digits.len() > 1 => (vec![top], Some(Finish::Buckets(8 * top as u32))),
            _ => (digits, None),
        };
    }
    if !cfg.divert {
        return (digits, None);
    }
    let top = finish::prefix_digits(&digits, n);
    match top.first() {
        Some(&low) if top.len() < digits.len() => {
            (top.to_vec(), Some(Finish::Prefix(8 * low as u32)))
        }
        _ => (digits, None),
    }
}

/// Runs the un-scramble `f`, its time kept in `UNSCRAMBLE_NS` (feature `ab`).
fn timed_unscramble(f: impl FnOnce()) {
    #[cfg(feature = "ab")]
    let t = std::time::Instant::now();
    f();
    #[cfg(feature = "ab")]
    UNSCRAMBLE_NS.store(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
}

/// The split passes on digits `splits` (least significant first) from the
/// input's chain; returns the last pass's chains and their key counts.
fn split_all<T: Key>(splits: &[usize], sc: &mut Scatter<T>, slots: &mut Slots<'_, T>)
-> (Chains, Vec<usize>) {
    let mut cur = Chains { lists: vec![slots.first_chain()] };
    let mut counts = vec![slots.len()];
    let mut next = Chains::new();
    for &b in splits {
        split::split_pass(&whole(&cur.lists, &counts), 8 * b as u32, sc, slots, &mut next);
        std::mem::swap(&mut cur, &mut next);
        counts = sc.pos.to_vec();
    }
    (cur, counts)
}

/// Dev only (feature `ab`): the time of the last sort's un-scramble, in ns (the part the page
/// remapping is meant to remove), read by `ab_gargantua_unscramble_ns`.
#[cfg(feature = "ab")]
pub(crate) static UNSCRAMBLE_NS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);
