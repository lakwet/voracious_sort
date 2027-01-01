//! Cache sizes, read once at run time: the thresholds of the sorts are
//! derived from them (L2: smallest level-2 data or unified cache reported;
//! page: virtual memory page size; line: the cache line). Defaults when they
//! cannot be read.

mod aliasing;
pub(crate) mod fresh;
mod os;
#[cfg(test)] mod tests;

pub(crate) use aliasing::crowded;

use std::sync::OnceLock;

/// L2 size assumed when it cannot be read: small, as on many x86 cores.
const DEFAULT_L2: usize = 1 << 20;
/// Page size assumed when it cannot be read.
const DEFAULT_PAGE: usize = 4096;
/// Values read outside these bounds are ignored (bad report).
const L2_RANGE: (usize, usize) = (128 << 10, 256 << 20);
/// The L3 sizes taken as plausible: 1 MiB to 2 GiB (the largest last-level
/// caches sold are some hundreds of MiB; outside, the L2 alone is used).
const L3_RANGE: (usize, usize) = (1 << 20, 2 << 30);
/// The same for the page size.
const PAGE_RANGE: (usize, usize) = (4096, 1 << 20);
/// Cache line assumed when it cannot be read (x86, most ARM cores).
const DEFAULT_LINE: usize = 64;
/// The same bounds for the line (powers of two only).
const LINE_RANGE: (usize, usize) = (32, 512);

#[derive(Clone, Copy, Debug)]
struct CacheSizes {
    l2: usize,
    page: usize,
    line: usize,
}

/// The decisions taken from the cache size, one budget each, so that each
/// can follow the cache level that fits it on a given CPU (with a small L2
/// and a large L3, a larger size helps some decisions and hurts others).
/// Every budget is the L2 for now; the call sites keep their own fractions
/// of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Budget {
    /// 11-bit digits for 32-bit keys while keys and buffer fit (`engines/lsd`).
    Lsd11,
    /// 32-bit integers: rollercoaster instead of the fused LSD (`devour::chain32`).
    Roller32,
    /// 64-bit keys: pantagruel instead of the DLSD (`devour::chain64`).
    Split64,
    /// 128-bit integers: rollercoaster instead of the DLSD (`wide128`).
    Roller128,
    /// DLSD on integers: the same.
    AliasInt,
    /// Counting sort: 4 counter lanes while the 4 tables fit (`engines::counting`).
    CountLanes,
    /// Wide range counted all the same while its counters fit (`special::range`).
    WideCount,
    /// Two-run merge: two-ended through a scratch while it fits (`merge/two_way`).
    MergeTwoWay,
    /// Run merges: ping-pong rounds while array and buffer fit (`merge`).
    PingPong,
    /// Records: beyond this the moves dominate (LSD on small records, Verge).
    Records,
}

/// Every budget with its name (benchmarks and the threshold test, which
/// runs with `voracious_multithread`).
#[cfg(any(all(test, feature = "voracious_multithread"), feature = "bench_api"))]
pub const BUDGETS: [(Budget, &str); 10] = [
    (Budget::Lsd11, "lsd11"),
    (Budget::Roller32, "roller32"),
    (Budget::Split64, "split64"),
    (Budget::Roller128, "roller128"),
    (Budget::AliasInt, "aliasint"),
    (Budget::CountLanes, "countlanes"),
    (Budget::WideCount, "widecount"),
    (Budget::MergeTwoWay, "mergetwoway"),
    (Budget::PingPong, "pingpong"),
    (Budget::Records, "records"),
];

/// Cache bytes a decision is taken from (see [`Budget`]).
#[inline]
pub(crate) fn budget(b: Budget) -> usize {
    #[cfg(any(test, feature = "bench_api"))]
    {
        let forced = BUDGET_OVERRIDE[b as usize].load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced;
        }
    }
    match b {
        // Measured on three machines (ARM, AMD, Intel): the 32-bit
        // rollercoaster threshold and the wide counting follow the largest
        // cache a core reaches.
        Budget::Roller32 | Budget::WideCount => largest_bytes(),
        _ => l2_bytes(),
    }
}

/// Benchmarks: one decision's budget forced (0: the default), the others
/// untouched, to find which cache level each decision should follow.
#[cfg(any(test, feature = "bench_api"))]
pub static BUDGET_OVERRIDE: [std::sync::atomic::AtomicUsize; 12] =
    [const { std::sync::atomic::AtomicUsize::new(0) }; 12];

static SIZES: OnceLock<CacheSizes> = OnceLock::new();

/// L2 size in bytes.
#[inline]
pub fn l2_bytes() -> usize {
    #[cfg(test)]
    {
        let forced = TEST_CACHE.with(|c| c.get());
        if forced != 0 {
            return forced;
        }
    }
    #[cfg(feature = "ab")]
    {
        let forced = AB_L2.load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced;
        }
    }
    #[cfg(any(test, feature = "bench_api"))]
    {
        let forced = L2_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced;
        }
    }
    sizes().l2
}

/// Largest cache a core reaches: the L2, or the L3 when one is reported
/// above it. For the decisions measured to follow it on three machines.
#[inline]
pub(crate) fn largest_bytes() -> usize {
    #[cfg(test)]
    {
        let forced = TEST_CACHE.with(|c| c.get());
        if forced != 0 {
            return forced;
        }
    }
    #[cfg(feature = "ab")]
    {
        let forced = AB_L2.load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced;
        }
    }
    #[cfg(any(test, feature = "bench_api"))]
    {
        let forced = L2_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced;
        }
    }
    static LARGEST: OnceLock<usize> = OnceLock::new();
    // The L3 as reported, kept only in a plausible range (a VM or a broken
    // sysfs can report anything), as the L2.
    *LARGEST.get_or_init(|| {
        let l3 = os::levels()[2].filter(|&v| v >= L3_RANGE.0 && v <= L3_RANGE.1);
        sizes().l2.max(l3.unwrap_or(0))
    })
}

// Tests only: a cache size forced for the current thread (0: none), read
// before `L2_OVERRIDE`, so that tests running in parallel threads do not
// change each other's cache (`testing::ForcedCache` sets and restores it).
#[cfg(test)]
thread_local! {
    pub(crate) static TEST_CACHE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An L2 under 512 KiB (Haswell to Comet Lake: 256 KiB). What does not fit
/// there: the 16-bit domain count's 256 KiB table in half the L2, the large
/// keys' two exact 11-bit digits of the DLSD, the reduced LSD's digits; on
/// such an L2 the chains take their own paths (Haswell: 16-bit counters
/// 15-38 % faster, Prefix 20b / Int 0..n 1.12-1.21 slower through the DLSD,
/// Timestamps 50k 1.06-1.18 slower through the reduced LSD). A cache size,
/// not a vendor: AMD and ARM cores with such an L2 take these paths too
/// (none measured). Tests that force a small L2 (`L2_OVERRIDE`,
/// `TEST_CACHE`) take them on any CPU.
#[inline]
pub(crate) fn small_l2() -> bool {
    // The proofs hold for both answers; the system files that tell, they would read for ever.
    #[cfg(all(kani, feature = "kani_proofs"))]
    return kani::any();
    #[cfg(not(all(kani, feature = "kani_proofs")))]
    small_l2_read()
}

/// `small_l2`, as the tests or the system say.
#[cfg(not(all(kani, feature = "kani_proofs")))]
#[inline]
fn small_l2_read() -> bool {
    #[cfg(test)]
    {
        let forced = TEST_CACHE.with(|c| c.get());
        if forced != 0 {
            return forced < SMALL_L2;
        }
    }
    #[cfg(any(test, feature = "bench_api"))]
    {
        let forced = L2_OVERRIDE.load(std::sync::atomic::Ordering::Relaxed);
        if forced != 0 {
            return forced < SMALL_L2;
        }
    }
    l2_bytes() < SMALL_L2
}

/// The L2 size under which `small_l2` holds.
const SMALL_L2: usize = 512 << 10;

/// Dev only (feature `ab`, `ab_set_l2`): L2 and largest cache forced (0:
/// detected), to trace the decisions a cache size changes.
#[cfg(feature = "ab")]
pub(crate) static AB_L2: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Benchmarks: L2 size forced (0: the detected one), to check on a machine
/// that the thresholds derived from it hold.
#[cfg(any(test, feature = "bench_api"))]
pub static L2_OVERRIDE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// The L2 size as the OS reports it (`None`: not read, the default is used).
#[cfg(feature = "bench_api")]
pub fn reported_l2() -> Option<usize> { os::query().0 }

/// L1 data, L2 and L3 sizes as the OS reports them (smallest of each level;
/// for reports: the sorts read the L2 alone).
#[cfg(feature = "bench_api")]
pub fn reported_levels() -> [Option<usize>; 3] { os::levels() }

/// Page size in bytes.
#[inline]
pub fn page_bytes() -> usize { sizes().page }

/// The threads that a sort on every core runs on: one per physical core, no more
/// than the process may use (its affinity, its container's share). A second
/// thread on a core never helped gargantua (Ryzen 3950X, 1M to 100M keys: 32
/// threads always behind 16 or fewer). Read once: what the process may use comes from system
/// calls and, on Linux, from files (about 50 microseconds, Ryzen 9 3950X: several
/// times the sort of 100k keys already in order).
// Gargantua alone calls it, built for the tests and the A/B only so far.
#[cfg_attr(not(any(test, feature = "ab")), allow(dead_code))]
pub(crate) fn core_threads() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| {
        let usable = std::thread::available_parallelism().map_or(1, |t| t.get());
        os::cores().filter(|&c| c > 0).map_or(usable, |c| c.min(usable))
    })
}

/// The threads that a sort on the fast cores only runs on: on macOS, where the system places
/// busy threads on the fast cores first, one per core of the fastest kind; `core_threads`
/// elsewhere, and where the cores are alike.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn fast_core_threads() -> usize {
    #[cfg(all(target_os = "macos", not(miri)))]
    {
        static FAST: OnceLock<Option<usize>> = OnceLock::new();
        let fast = FAST.get_or_init(os::fast_cores).filter(|&c| c > 0);
        fast.map_or(core_threads(), |c| c.min(core_threads()))
    }
    #[cfg(not(all(target_os = "macos", not(miri))))]
    core_threads()
}

/// The physical cores that share an L2 of `l2_bytes` (1 when each core has its own, or
/// when it is not known): 4 on a Snapdragon X or an Apple M2, whose L2 is a cluster's.
/// The sorts on one thread take the whole of it (an idle machine); threads working side
/// by side each have their share. 1 while a test forces the cache size.
// Gargantua alone calls it, as `core_threads`.
#[cfg_attr(not(any(test, feature = "ab", feature = "voracious_multithread")), allow(dead_code))]
pub(crate) fn l2_cores() -> usize {
    static SHARED: OnceLock<Option<usize>> = OnceLock::new();
    #[cfg(test)]
    if TEST_CACHE.with(|c| c.get()) != 0 {
        return 1;
    }
    SHARED.get_or_init(|| os::sharing(2)).filter(|&c| c > 0).unwrap_or(1)
}

/// The largest bucket that one thread sorts at once, in bytes: a third of an L2 that is the last
/// cache (Snapdragon X, 12 MiB: 4), an eighth of an L3, further away (Ryzen 9 3950X, 16 MiB: 2;
/// Core Ultra 185H, 24 MiB: 3); 1 MiB at least.
pub(crate) fn bucket_bytes() -> usize {
    let (l2, largest) = (l2_bytes(), largest_bytes());
    let share = if largest > l2 { (largest / 8).max(l2 / 3) } else { l2 / 3 };
    share.max(1 << 20)
}

/// A core's share of the largest cache it reaches, in bytes, when every core works: the L3 or
/// the L2, over the physical cores that share it (all of the L2 where it is larger than the
/// core's share of the L3).
#[cfg_attr(not(any(test, feature = "ab", feature = "voracious_multithread")), allow(dead_code))]
pub(crate) fn core_share() -> usize {
    let (l2, largest) = (l2_bytes() / l2_cores(), largest_bytes());
    // An L3 whose cores are not told is taken for one that all of them share.
    match largest > l2_bytes() {
        true => l2.max(largest / l3_cores().unwrap_or_else(core_threads)),
        false => l2,
    }
}

/// The L3 caches of the machine: its cores over those that share one of them, 1 at least; 0
/// where the largest cache is an L2. An L3 whose cores are not told is taken for the only one.
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
pub(crate) fn l3_count() -> usize {
    match largest_bytes() > l2_bytes() {
        true => caches_of(core_threads(), l3_cores()),
        false => 0,
    }
}

/// The caches of `cores` cores of which `sharing` share one: 1 at least, 1 if it is not told.
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
pub(super) fn caches_of(cores: usize, sharing: Option<usize>) -> usize {
    (cores / sharing.unwrap_or(usize::MAX)).max(1)
}

/// The physical cores that share an L3, if the system tells them.
fn l3_cores() -> Option<usize> {
    static SHARED: OnceLock<Option<usize>> = OnceLock::new();
    SHARED.get_or_init(|| os::sharing(3)).filter(|&c| c > 0)
}

/// Cache line size in bytes (Apple Silicon: 128; x86 and the Snapdragon X:
/// 64).
#[inline]
pub(crate) fn line_bytes() -> usize { sizes().line }

/// A buffer of this many bytes or more comes from the system as fresh pages
/// in an isolated sort (no buffer kept between calls): a page fault per page
/// written. 128 KiB is glibc's default mmap threshold, and the bound from
/// which the benchmarks give fresh pages on every machine; on a Snapdragon X
/// a copy into a new buffer costs 0.2-0.34 ns per 8-byte key below it and
/// 1.5-2.0 from 17 000 keys (136 KiB). A step whose buffer reaches it pays
/// those faults, one that needs less memory saves them.
pub(crate) const FRESH_BUFFER: usize = 128 << 10;

/// Pages from this size count as large (Apple Silicon: 16 KiB).
const LARGE_PAGE_BYTES: usize = 16 << 10;

/// Whether the pages are large: each covers four times the bytes of a 4 KiB
/// page, so wide digits (2048-4096 write streams) stay within reach of the
/// TLB far beyond the cache.
#[inline]
pub(crate) fn large_pages() -> bool { page_bytes() >= LARGE_PAGE_BYTES }

fn sizes() -> CacheSizes { *SIZES.get_or_init(detect) }

fn detect() -> CacheSizes {
    let (l2, page) = os::query();
    let l2 = l2.filter(|&v| v >= L2_RANGE.0 && v <= L2_RANGE.1);
    let page = page.filter(|&v| v >= PAGE_RANGE.0 && v <= PAGE_RANGE.1 && v.is_power_of_two());
    let line = os::line();
    let line = line.filter(|&v| v >= LINE_RANGE.0 && v <= LINE_RANGE.1 && v.is_power_of_two());
    CacheSizes {
        l2: l2.unwrap_or(DEFAULT_L2),
        page: page.unwrap_or(DEFAULT_PAGE),
        line: line.unwrap_or(DEFAULT_LINE),
    }
}
