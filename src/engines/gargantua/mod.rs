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
//! Plain Rust but the streaming stores (`stream`), unsigned keys (`digits::Key`); single
//! thread (`sort`) or T threads (`sort_mt_cfg`, see `mt`). The multithread form is the
//! sort of `voracious_mt()` (`pipelines::gargantua`); the trials (`Config::parse`) are
//! compiled in dev builds only.

pub(crate) mod arrays;
mod batch;
mod count;
pub(crate) mod crew;
#[cfg(feature = "ab")] pub(crate) use crew::{steps, waits};
#[cfg(feature = "ab")] pub(crate) use routes::{taken as routes, watch as watch_routes};
pub(crate) mod digits;
mod finish;
pub(crate) mod float;
pub(crate) mod gather;
mod groups;
mod known;
mod leaves;
#[cfg(feature = "voracious_multithread")] mod light;
mod magnitude;
mod mt;
mod narrow;
mod packets;
mod pairs;
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] mod permute;
#[cfg(feature = "voracious_multithread")] mod pieces;
mod place;
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] mod quick;
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))] mod records;
#[cfg(feature = "voracious_multithread")] mod regions;
pub(crate) mod routes;
pub(crate) mod scatter;
pub(crate) mod share;
#[cfg(any(test, feature = "voracious_multithread"))] pub(crate) mod sized;
pub(crate) mod slots;
mod split;
pub(crate) mod squeeze;
mod stream;
mod tight;
pub(crate) mod tuned;
mod unscramble;
mod unscramble_mt;
mod vacant;
pub(crate) mod words;

#[cfg(test)] mod tests;
#[cfg(test)] mod tests_mt;
#[cfg(test)] mod tests_records;
#[cfg(all(test, feature = "voracious_multithread"))] mod tests_regions;
#[cfg(test)] mod tests_types;

// The detectors of the multithread sort (`detectors::multithread`), under the names
// this folder's files know them by.
use crate::detectors::multithread::{apart, dense, evened, runs, top};
#[cfg(test)] use crate::detectors::multithread::{few, near, plateaus};
#[cfg(feature = "ab")] pub(crate) use crate::pipelines::gargantua::chain::STEPS_OFF;
use digits::Hist;
pub(crate) use digits::Key;
pub(crate) use digits::BUCKETS;
#[cfg(any(test, feature = "ab"))] use digits::{active_digits, histograms};
#[cfg(any(all(test, feature = "voracious_multithread"), feature = "ab"))]
pub(crate) use mt::sort_leaf;
#[cfg(feature = "voracious_multithread")]
pub(crate) use mt::{settled_by_order, sort_by_pieces, sort_mt_looked};
pub(crate) use mt::{sort_mt_cfg, Known};
#[cfg(feature = "voracious_multithread")] pub(crate) use quick::vectorised;
#[cfg(any(feature = "ab", feature = "voracious_multithread"))]
pub(crate) use records::{sort_by_key_cfg, Move};
#[cfg(any(test, feature = "ab"))] use scatter::{whole, Scatter};
use slots::Slots;
#[cfg(any(test, feature = "ab"))] use split::Chains;

/// Bytes of a slot: a multiple of every page size (4 KiB x86 / Windows ARM,
/// 16 KiB Apple) so the remapping version can move slots as whole pages; 16
/// KiB spreads the jump to the next slot (a hardware prefetch stream broken)
/// and the free stack's work over 4096 u32 keys. Slots of 4 and 8 KiB make a faster pass
/// but a slower gather: slower in all on a Ryzen 9 3950X and a Snapdragon X, not on a Core
/// Ultra 185H (`WIDE_SLOT_BYTES`: where 8 KiB do as well). Larger ones were not measured.
const SLOT_BYTES: usize = 16 << 10;

/// Bytes of a bucket's write-combining buffer: four staging lines (256
/// bytes), a burst of whole lines per flush. The 256 buffers take 64 KiB: within
/// the L1 of the Snapdragon X and Apple M, the L2 elsewhere. Buffers of two lines or
/// one flush more often, and cost more: 6.5, 7.1 and 8.3 ns per 32-bit key with four, two
/// and one on a Ryzen 9 3950X, 5.0, 6.2 and 7.9 on a Core Ultra 185H.
const WC_BYTES: usize = 4 * super::STAGING_LINE;

/// Auxiliary slots needed by any pass. At the moment a bucket pops a slot,
/// every slot in use holds K keys except: on the input side the last slot of
/// each previous bucket's chain (256) plus the slot being read (1); on the
/// output side at most two per bucket (512): a split bucket's last slot, or
/// in the last pass the slot holding a bucket's write frontier and the one
/// holding its last position (shared with the next bucket). So the slots in
/// use stay below n / K + 769, and the array's floor(n / K) slots plus 769
/// auxiliary ones always leave one free.
#[cfg(any(test, feature = "ab"))]
const AUX_MAX: usize = 3 * BUCKETS + 1;

/// Keys of a slot for key type `T`.
fn slot_keys<T>() -> usize { keys_in::<T>(SLOT_BYTES) }

/// Keys of type `T` in `bytes` bytes, down to a power of two (keys of three words).
fn keys_in<T>(bytes: usize) -> usize { 1 << (bytes / size_of::<T>()).max(1).ilog2() }

/// The lots a pass over n keys is cut into for t threads: in the `fitted`
/// variants, no more than leave each lot a page (4 KiB) of keys per bucket on
/// average. Below that a lot costs more (its buffers, a slot begun and new
/// pages in every bucket) than it saves: 1M u32 keys take 3.9 ns per key in 8
/// lots, 2.5 in 4 (Ryzen 3950X).
fn lots<T>(cfg: Config, n: usize, t: usize) -> usize {
    let most = n * size_of::<T>() / (BUCKETS * PAGE_BYTES);
    if cfg.fitted == 0 {
        t
    } else {
        t.min(most).max(1)
    }
}

/// The smallest page of the CPUs aimed at.
const PAGE_BYTES: usize = 4 << 10;

/// Keys of a slot for n keys sorted in t lots. In the `fitted` variants,
/// at most a part (one in `fitted`) of an even share of the array per bucket
/// and lot, down to a bucket's write-combining buffer: each lot leaves a
/// slot begun in every bucket, so the begun slots take at most n / `fitted`
/// keys' room of new pages, which the system maps and zeroes at each sort.
/// Down to a page only when the buckets are gathered from their slots: new
/// memory comes by whole pages, and each slot costs that step its locks (5M
/// u32 keys, 12 threads of a Snapdragon X: 1.0 ns per key with slots of 4
/// KiB, 1.6 with 1 KiB).
fn slot_keys_mt<T>(cfg: Config, n: usize, t: usize) -> usize {
    slot_keys_in::<T>(cfg, n, t, BUCKETS)
}

/// `slot_keys_mt` for a split in `buckets`: over `BUCKETS` of them, slots of `WIDE_SLOT_BYTES`
/// at most, but on pages of a whole slot.
fn slot_keys_in<T>(cfg: Config, n: usize, t: usize, buckets: usize) -> usize {
    slot_keys_on::<T>(cfg, n, t, buckets, crate::cache::page_bytes())
}

/// Bytes of a slot of a split in more than `BUCKETS`: each lot keeps a slot in advance per
/// bucket, which with slots of 16 KiB took up to 14 % of the array (two billion 32-bit keys, 16
/// threads, 4096 buckets), twice what 256 buckets did. The time is the same with slots of
/// 8 KiB on pages of 4 KiB (four key types, 100 million to a billion keys, tie within 3 %: 3
/// cells of 102 faster and none slower on a Ryzen 3950X, 0 and 8 of 68 on a Snapdragon X);
/// on the pages of 16 KiB of an Apple M2 they cost up to 7 %.
const WIDE_SLOT_BYTES: usize = SLOT_BYTES / 2;

/// `slot_keys_in` on pages of `page` bytes.
fn slot_keys_on<T>(cfg: Config, n: usize, t: usize, buckets: usize, page: usize) -> usize {
    let wide = buckets > BUCKETS && page < SLOT_BYTES;
    let k = if wide { keys_in::<T>(WIDE_SLOT_BYTES) } else { slot_keys::<T>() };
    if cfg.fitted == 0 {
        return k;
    }
    let share = (n / (buckets * t * cfg.fitted)).max(1);
    let least = if cfg.gather { keys_in::<T>(PAGE_BYTES) } else { wc_keys_cfg::<T>(cfg) };
    (1 << share.ilog2()).clamp(least.min(k), k)
}

/// Keys of a bucket's write-combining buffer for key type `T`.
fn wc_keys<T>() -> usize { keys_in::<T>(WC_BYTES) }

/// Keys of a bucket's write-combining buffer for key type `T` in variant
/// `cfg` (`Config::wc_lines` cache lines, or the default `WC_BYTES`).
fn wc_keys_cfg<T>(cfg: Config) -> usize {
    match cfg.wc_lines {
        0 => wc_keys::<T>(),
        l => keys_in::<T>(l * super::STAGING_LINE),
    }
}

/// Auxiliary slots for n keys in slots of k: `AUX_MAX`, or fewer for small
/// arrays: every slot in use holds a key (but the one being read), so
/// n + 1 slots in all always suffice.
#[cfg(any(test, feature = "ab"))]
fn aux_slots(n: usize, k: usize) -> usize { AUX_MAX.min(n + 1 - n / k) }

/// The keys before the array's first slot, for slots of `k` keys: those up
/// to the next line boundary (`slots::to_line`), so that every flush of a
/// buffer of whole lines writes whole lines. An allocator rarely gives an
/// array on a line boundary (glibc: 16 bytes past a page for a large one);
/// without this, each flush ends on two partial lines (one thread, u32: 8 %
/// of the sort on the i5-4690K, 4 threads 20 %).
pub(crate) fn line_head<T>(keys: &[T], k: usize) -> usize {
    let head = slots::to_line(keys.as_ptr());
    if head < k.min(keys.len()) {
        head
    } else {
        0
    }
}

/// The full slots an array of n keys loses to its head (0 or 1), given back
/// as auxiliary ones: the bounds above count floor(n / k) array slots.
fn short_slots(n: usize, head: usize, k: usize) -> usize { n / k - (n - head) / k }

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
    /// The most significant digit counted into four interleaved histograms
    /// (`count::count4`; the `Authors` workflow only).
    pub(crate) four_hists: bool,
    /// The flushes written by streaming stores (`stream`).
    pub(crate) stream: bool,
    /// Lines of a bucket's write-combining buffer (0: `WC_BYTES`).
    pub(crate) wc_lines: usize,
    /// The lean per-key loop (`scatter::Lean`): one pointer per bucket into
    /// its buffer (pair mode; the shift a constant).
    pub(crate) lean: bool,
    /// Partition mode (`leaves`): one pass on the top digit, then each bucket
    /// sorted by the crate's single-thread sort.
    pub(crate) partition: bool,
    /// The partition mode's un-scramble merged with its bucket sorts
    /// (`gather`): each bucket gathered from its slots into a private
    /// buffer, sorted there, written home.
    pub(crate) gather: bool,
    /// The gathered buckets split on the bits below the top digit on their
    /// way to the private buffer, so that what is left to sort fits in L2
    /// (`gather::split_bits`).
    pub(crate) split: bool,
    /// Those groups sorted by two passes on the bits right under the known
    /// ones and a finish (`known`), not by the crate's sort.
    pub(crate) known: bool,
    /// The buckets of the first split, as a power of two (0: as many as the size asks for,
    /// `packets::buckets`).
    pub(crate) packets: u32,
    /// No read of the array for the last digit's count: counted during the
    /// first split pass (one thread), or not at all in the gather mode, whose
    /// buckets are gathered from the chains of a split pass.
    pub(crate) early: bool,
    /// Slots no larger than one part in `fitted` of a thread's share of a
    /// bucket (`slot_keys_mt`; the multithread version; 0: no such limit).
    pub(crate) fitted: usize,
    /// The threads of the caller's rayon pool instead of new ones
    /// (`crew::with_pool`; the multithread version).
    pub(crate) pool: bool,
    /// Whatever the keys' distribution (the multithread version, gather mode
    /// without a count): arrays in order, nearly, or made of few runs are settled
    /// after one look (`runs`), keys of a narrow span counted (`dense`). Else
    /// the split pass is on the digit that covers the keys (`top`), not on the
    /// most significant byte, it counts the frequent values (`apart`), and the
    /// buckets too large for one part, first written home as they are, are
    /// sorted there: each by one thread, or by all the threads.
    pub(crate) again: bool,
    /// Trial: the arrays that fit the largest cache are sorted by pieces, a thread each,
    /// then merged in one round, a part of the output per thread (`pieces`).
    pub(crate) pieces: bool,
    /// With `again`: the arrays that fit the largest cache are split in place by each
    /// thread into as many groups of the digit's values as threads, their regions exchanged,
    /// each group sorted whole by a thread (`light::sort_grouped`), or by all of them if it
    /// is too large (`mt::largest_group`).
    pub(crate) regions: bool,
    /// With `again`: no bucket over this many bytes is gathered (`gather::GATHER_MAX` with
    /// the letter; 0: no cap); the larger ones are written home and sorted there, so that
    /// the threads' buffers do not grow with the array.
    pub(crate) capped: usize,
    /// With `again` and no cap: the buckets far over an even share of a large array are
    /// not gathered either (`gather::gathered_max`), which takes no more memory.
    pub(crate) uneven: bool,
}

impl Config {
    /// The first version: counts up front, one key per step.
    pub(crate) const V0: Self = Self {
        workflow: Workflow::Upfront,
        pair: false,
        four_hists: false,
        stream: false,
        wc_lines: 0,
        lean: false,
        partition: false,
        gather: false,
        split: false,
        known: false,
        early: false,
        fitted: 0,
        pool: false,
        again: false,
        pieces: false,
        regions: false,
        capped: 0,
        uneven: false,
        packets: 0,
    };

    /// The default of `sort`.
    #[cfg(any(test, feature = "ab"))]
    pub(crate) const DEFAULT: Self = Self::V0;

    /// The multithread sort's variant (`a24slmgbonewARU`): the published workflow, two keys
    /// per step, four histograms, streamed lean buffers of 8 lines, buckets gathered
    /// (but those of uneven keys in large arrays), split and sorted on their known bits,
    /// fitted lots, the steps in front of the engine, in the caller's rayon pool.
    #[cfg(any(test, feature = "voracious_multithread"))]
    pub(crate) const MT: Self = Self {
        pool: true,
        capped: 0,
        uneven: true,
        workflow: Workflow::Authors,
        pair: true,
        four_hists: true,
        stream: true,
        wc_lines: 8,
        lean: true,
        partition: true,
        gather: true,
        split: true,
        known: true,
        early: true,
        fitted: 4,
        again: true,
        ..Self::V0
    };

    /// The multithread sort's variant for a caller who asks for a low memory or not: `MT`,
    /// or, for a low memory, the same with every gathered bucket capped at
    /// `gather::GATHER_MAX` (`a24slmgbonewARM`), so that the threads' buffers do not
    /// grow with the array.
    #[cfg(any(test, feature = "voracious_multithread"))]
    pub(crate) const fn mt(low_memory: bool) -> Self {
        match low_memory {
            true => Self { capped: gather::GATHER_MAX, uneven: false, ..Self::MT },
            false => Self::MT,
        }
    }

    /// The variant of the small arrays (`a24slmgbonewARUEG`): split in place by regions, a
    /// group of the digit's values per thread.
    #[cfg(feature = "voracious_multithread")]
    pub(crate) const fn small(low_memory: bool) -> Self {
        Self { regions: true, ..Self::mt(low_memory) }
    }

    /// A variant by name: `u` (`Upfront`) or `a` (`Authors`), then any of
    /// `2` (`pair`), `4` (`four_hists`), `s` (`stream`), `o` (buffers of 8 lines, `wc_lines`),
    /// `l` (`lean`), `m` (`partition`), `g` (`gather`), `b` (`split`), `n` (`known`), `e`
    /// (`early`), `t` / `w` (one part, a quarter, `fitted`), `R` (`pool`), `A` (`again`), `M`
    /// (`capped`), `U` (`uneven`), `EG` (`regions`, by groups: both letters), `KKK` (`pieces`:
    /// merged in one round), `T` (a first split in 256 buckets; `TT` to `TTTTT`: in 512 to
    /// 4096; `packets`); e.g. `a24`.
    #[cfg(any(test, feature = "ab"))]
    pub(crate) fn parse(name: &str) -> Option<Self> {
        let workflow = match name.as_bytes().first()? {
            b'u' => Workflow::Upfront,
            b'a' => Workflow::Authors,
            _ => return None,
        };
        let rest = &name[1..];
        if !rest.bytes().all(|c| b"24slmgbonetwRAMUEGKT".contains(&c)) {
            return None;
        }
        let has = |c| rest.contains(c);
        if has('E') != has('G') {
            return None;
        }
        let pieces = match rest.matches('K').count() {
            0 => false,
            3 => true,
            _ => return None,
        };
        Some(Self {
            workflow,
            pair: has('2'),
            four_hists: has('4'),
            stream: has('s'),
            wc_lines: if has('o') { 8 } else { 0 },
            lean: has('l'),
            partition: has('m'),
            gather: has('g'),
            split: has('b'),
            known: has('n'),
            early: has('e'),
            fitted: if has('w') { 4 } else { has('t') as usize },
            pool: has('R'),
            again: has('A'),
            pieces,
            regions: has('E'),
            packets: match rest.matches('T').count() {
                0 => 0,
                times => 7 + times.min(5) as u32,
            },
            capped: if has('M') { gather::GATHER_MAX } else { 0 },
            uneven: has('U'),
        })
    }
}

/// Sorts `keys` (stable LSD; default slot and buffer sizes, `Config::DEFAULT`).
#[cfg(any(test, feature = "ab"))]
pub(crate) fn sort<T: Key>(keys: &mut [T]) { sort_cfg(keys, Config::DEFAULT) }

/// Sorts `keys` with variant `cfg` (default slot and buffer sizes).
#[cfg(any(test, feature = "ab"))]
pub(crate) fn sort_cfg<T: Key>(keys: &mut [T], cfg: Config) {
    sort_with(keys, slot_keys::<T>(), wc_keys_cfg::<T>(cfg), cfg)
}

/// Sorts `keys` with slots of `k` keys and buffers of `w` keys (powers of
/// two, w <= k: a flush then never crosses a slot), variant `cfg`.
#[cfg(any(test, feature = "ab"))]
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
        },
        Workflow::Authors => ((0..T::BYTES).collect(), None),
    };
    let (digits, buckets_at) = partitioned(digits, cfg);
    let Some((&last, splits)) = digits.split_last() else { return };
    let head = line_head(keys, k);
    let aux = aux_slots(n, k) + short_slots(n, head, k);
    let mut slots = Slots::new(keys, head, k.trailing_zeros(), aux);
    slots.set_stream(cfg.stream);
    let mut sc = Scatter::new(w.trailing_zeros(), cfg.pair);
    if cfg.lean {
        sc = sc.lean();
    }
    if cfg.early && !splits.is_empty() {
        sc.count_ahead(8 * last as u32);
    }
    let (chains, counts) = split_all(splits, &mut sc, &mut slots);
    let pieces = whole(&chains.lists, &counts);
    let shift = 8 * last as u32;
    let hist: Hist = match upfront.map(|h| h[last]).or_else(|| sc.counted()) {
        Some(h) => h,
        None => count::count_chains(&pieces, shift, &slots, cfg.four_hists),
    };
    let src = place::place_pass(&pieces, shift, &hist, &mut sc, &mut slots);
    if crew::with(1, |alone| gathered(cfg, buckets_at, &slots, &src, &[hist], alone)) {
        return;
    }
    timed_unscramble(|| unscramble::unscramble(&mut slots, &src));
    drop(slots);
    if let Some(at) = buckets_at {
        crew::with(1, |alone| leaves::sort_buckets(keys, at, alone))
    }
}

/// The un-scramble and the bucket sorts in one (`Config::gather`, the
/// partition mode, buckets small enough), on the threads of `crew`: whether it was
/// done. `hists`: the last digit's counts, one histogram per thread.
fn gathered<T: Key>(
    cfg: Config,
    buckets_at: Option<u32>,
    slots: &Slots<'_, T>,
    src: &[u32],
    hists: &[Hist],
    crew: &crew::Crew,
) -> bool {
    let Some(at) = buckets_at.filter(|_| cfg.gather) else { return false };
    let mut sum = 0;
    let ends: Vec<usize> = (0..BUCKETS)
        .map(|d| {
            sum += hists.iter().map(|h| h[d]).sum::<usize>();
            sum
        })
        .collect();
    let ok = gather::fits(&ends, slots.slot_keys());
    if ok {
        let source = || gather::Source::placed(&slots.space(), src, &ends);
        gather_home(cfg, slots.space(), at, &[], crew, &source);
    }
    ok
}

/// The gather's sorts and copies home (`gather::sort_home`) of the parts of
/// `source`, whose keys are equal from bit `at` up.
fn gather_home<T: Key>(
    cfg: Config,
    sp: slots::Space<'_, T>,
    at: u32,
    buckets: &[apart::Bucket<T>],
    crew: &crew::Crew,
    source: &dyn Fn() -> gather::Source,
) {
    let below = gather::Below { bit: at, split: cfg.split, known: cfg.known };
    timed_unscramble(|| gather::sort_home(sp, source(), buckets, crew, below, T::leaf_sort));
}

/// The digits the passes sort (least significant first) and, in the partition mode, the
/// shift of the top one, whose buckets are then sorted: that digit alone.
fn partitioned(digits: Vec<usize>, cfg: Config) -> (Vec<usize>, Option<u32>) {
    match digits.last() {
        Some(&top) if cfg.partition && digits.len() > 1 => (vec![top], Some(8 * top as u32)),
        _ => (digits, None),
    }
}

/// Runs the un-scramble (or the gather) `f`, its time kept in `UNSCRAMBLE_NS` (feature `ab`).
fn timed_unscramble(f: impl FnOnce()) {
    #[cfg(feature = "ab")]
    let t = std::time::Instant::now();
    f();
    #[cfg(feature = "ab")]
    UNSCRAMBLE_NS.store(t.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
}

/// The split passes on digits `splits` (least significant first) from the
/// input's chain; returns the last pass's chains and their key counts.
#[cfg(any(test, feature = "ab"))]
fn split_all<T: Key>(
    splits: &[usize],
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
) -> (Chains, Vec<usize>) {
    let mut cur = Chains { lists: vec![slots.first_chain()] };
    let mut counts = vec![slots.len()];
    let mut next = Chains::new();
    for &b in splits {
        split::split_pass(Some(whole(&cur.lists, &counts)), 8 * b as u32, sc, slots, &mut next);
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
