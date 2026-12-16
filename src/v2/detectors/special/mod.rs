//! Detectors: distributions sorted faster than by a radix sort (narrow
//! ranges counted, few distinct values, long runs of equal keys, heavy
//! hitters, dense ranges with outliers), and the cluster rule choosing the
//! engine. Each one checks a sample first, then verifies before writing.

#[macro_use]
mod dense;
#[macro_use]
mod few;
#[macro_use]
mod range;

pub(crate) mod floats;
pub(crate) mod heavy;
pub(crate) mod plateaus;

/// Spread sample shared by the integer detectors.
pub(crate) const SAMPLE: usize = 64;
/// From this size the few-distinct-values counting and the ranges are tried.
pub(crate) const FEW_MIN: usize = 129;
/// Narrow-range counting: at most this many integers spanned (2^16: the
/// whole domain of 16-bit keys, the only stage of 8- and 16-bit keys; wider
/// keys go on to the wide stage, sized from the cache)...
pub(crate) const RANGE_MAX: usize = 1 << 16;
/// ...and at most one counter per this many keys (the table is zeroed,
/// scanned and written on top of the keys; u16 random: 21 % slower than the
/// LSD at 1.5 keys per counter, 24 % faster at 3).
pub(crate) const RANGE_KEYS_PER_COUNTER: usize = 2;
/// Wide-range counting (counters within half the L2): at least this many
/// keys per counter, below which the LSD is faster.
pub(crate) const WIDE_KEYS_PER_COUNTER: usize = 4;

/// Dev only (feature `ab`, the finish trial's bit 64): `range_whole` after
/// `few` in the 64-bit chain.
#[inline(always)]
pub(crate) fn range_whole_trial() -> bool {
    #[cfg(feature = "ab")]
    {
        crate::v2::pipelines::devour::AB_FINISH.load(std::sync::atomic::Ordering::Relaxed) & 64 != 0
    }
    #[cfg(not(feature = "ab"))]
    {
        false
    }
}

/// `WIDE_KEYS_PER_COUNTER`, or (dev only, feature `ab`, the finish trial's
/// bits 8 / 16) 1 / 2 keys per counter for 64-bit keys; bit 32: 1 from the
/// size whose radix buffer comes as fresh pages.
#[inline(always)]
pub(crate) fn wide_keys_per_counter(bits: u32, n: usize) -> usize {
    #[cfg(feature = "ab")]
    if bits == 64 {
        let m = crate::v2::pipelines::devour::AB_FINISH.load(std::sync::atomic::Ordering::Relaxed);
        if m & 8 != 0 {
            return 1;
        }
        if m & 16 != 0 {
            return 2;
        }
        if m & 32 != 0 && n * 8 >= crate::v2::engines::merge::FRESH_BUFFER {
            return 1;
        }
    }
    let _ = (bits, n);
    WIDE_KEYS_PER_COUNTER
}
/// Offset sort: bytes saved at least.
pub(crate) const OFFSET_BYTES: u32 = 1;
/// Shortest array tried for a dense range with outliers or heavy hitters.
pub(crate) const DENSE_MIN: usize = 4096;
/// Most distinct values counted, and the hash table size (at most half full).
pub(crate) const FEW_MAX: usize = 256;
pub(crate) const FEW_TABLE_BITS: u32 = 9;
pub(crate) const FEW_TABLE: usize = 1 << FEW_TABLE_BITS;
/// Probes past the first slot allowed to a count of few values, per key on
/// average (plus one per slot of the table): in a table at most half full,
/// linear probing takes about 0.5 more per key found and 1.5 per key absent
/// (Knuth), so 4 is reached only when the hashes collide. Keys built for it
/// (256 values in one slot) made the count 10x slower, and 4096 values in
/// the records' wide table 300x (3.3 s for 2^20 records, Snapdragon); past
/// the budget the count gives up with nothing written, and the radix path
/// sorts.
pub(crate) const FEW_PROBES: usize = 4;

/// The probe budget of a count of `n` keys in a table of `table` slots
/// (`FEW_PROBES` per key plus one per slot), saturating: from 2^30 keys
/// the product overflows a 32-bit `usize`.
pub(crate) fn few_probe_budget(n: usize, table: usize) -> usize {
    FEW_PROBES.saturating_mul(n).saturating_add(table)
}
/// The larger table taken when the sample already shows many values (from
/// `FEW_BIG_MIN` keys): four times `FEW_TABLE`. No measure stated: to derive
/// from the L1 (2048 slots of key and count, about 16-24 KiB).
pub(crate) const FEW_TABLE_BIG: usize = 4 * FEW_TABLE;
/// Fewest keys for the 4-times larger few table (many values in the sample).
pub(crate) const FEW_BIG_MIN: usize = 16384;

/// Spread sample of `SAMPLE` keys at the positions frac(i x golden ratio) x n.
#[inline]
pub(crate) fn spread<T: Copy>(arr: &[T]) -> [T; SAMPLE] {
    let n = arr.len();
    let mut sample = [arr[0]; SAMPLE];
    for (i, slot) in sample.iter_mut().enumerate() {
        *slot = arr[spread_at(i, n)];
    }
    sample
}

/// Values seen once in the sample from which they are read as a tail of
/// their own (`few_hopeless`). A geometric tail (each value half as
/// frequent as the one before: about log2(n) values, a count that
/// succeeds) shows 4 singletons beside at most `REPEATED_MAX` repeated
/// values in 2 to 4 % of its samples (simulated, 256 keys read of 30 000
/// to 1M); 3 or fewer in the others.
const SINGLETONS_ALONE: usize = 4;

/// Repeated values of the sample (seen twice or more) up to which they are
/// read as heavy hitters over a tail of rare values: a heavy hitter holds
/// an eighth of the sample (the share the heavy step asks for), so a
/// sample holds 8 of them at most. More repeated values: a set whose
/// values each repeat a little (integers in a small range, a Zipf law),
/// the singletons being members of the same set.
const REPEATED_MAX: usize = 8;

/// More than `FEW_MAX` distinct values foreseen in an array of `n` keys
/// from `s` sampled keys holding `distinct` values, `once` of them seen
/// once and `twice` seen twice. Two cases:
/// - at most `REPEATED_MAX` repeated values and `SINGLETONS_ALONE` or more
///   seen once: heavy hitters over a tail; the tail's values are met all
///   along the array at the sample's rate, `once (n - s) / s` more values
///   (one value for 9 keys of 10 and the others distinct: a failed count
///   read two thirds of 4096 keys, 1.6 times the sort's time on a
///   Snapdragon X);
/// - else Chao1's lower bound of the values not seen, `once (once - 1) /
///   (2 (twice + 1))`: the values seen twice temper the ones seen once (a
///   Zipf law over 200 values, a geometric tail), and the bound does not
///   grow with the array (the first case without its floor of
///   `SINGLETONS_ALONE`, the 32-bit chains' rule before, refused geometric
///   tails of a few dozen values from 30 000 keys).
#[inline(always)]
pub(crate) fn few_hopeless(distinct: usize, once: usize, twice: usize, n: usize, s: usize) -> bool {
    let tail = once >= SINGLETONS_ALONE && distinct - once <= REPEATED_MAX;
    let not_seen = if tail {
        (once as u128 * (n - s) as u128 / s as u128).min(usize::MAX as u128) as usize
    } else {
        once * once.saturating_sub(1) / (2 * (twice + 1))
    };
    distinct.saturating_add(not_seen) > FEW_MAX
}

/// The sample rule of the few-values detectors, one for every key type
/// (integers, floats, records): `key(i)` is key `i` of the spread sample
/// (`spread`'s positions, read as asked), `hash` its slot below
/// `FEW_TABLE`. `None`: a count is not worth trying, as soon as
/// - half of the sample is distinct,
/// - or its first `SAMPLE` keys are all distinct (at most `FEW_MAX` values
///   in equal shares give that with odds below exp(-64 x 63 / 512) =
///   0.04 %; the keys read after them wait for a second wave of cache
///   misses: 393 ns to 139 on 8192 random keys, Snapdragon X),
/// - or, at the end, more than `FEW_MAX` values are foreseen
///   (`few_hopeless`).
///
/// Else the distinct values of the sample and the copies of its most
/// frequent one (at most 255). Reads `few_sample_len(n)` keys.
#[inline(always)]
pub(crate) fn few_sample<K: Copy + PartialEq>(
    n: usize,
    mut key: impl FnMut(usize) -> K,
    hash: impl Fn(K) -> usize,
) -> Option<(usize, usize)> {
    let s = few_sample_len(n);
    let first = key(0);
    let mut keys = [first; FEW_TABLE];
    let mut seen = [0u8; FEW_TABLE];
    let (mut distinct, mut top) = (0usize, 0u8);
    // Values seen once and twice, kept as the sample goes without a branch
    // on each key's count (few-valued keys go through every count: the
    // branches mispredicted, 2 to 3 ns per sampled key on a Snapdragon X;
    // counting them on the table at the end cost 120 ns per call).
    let (mut once, mut twice) = (0isize, 0isize);
    for i in 0..s {
        let v = if i == 0 { first } else { key(i) };
        let mut h = hash(v);
        while seen[h] != 0 && keys[h] != v {
            h = (h + 1) & (FEW_TABLE - 1);
        }
        let copies = seen[h];
        if copies == 0 {
            keys[h] = v;
            distinct += 1;
            if distinct > s / 2 || (distinct == SAMPLE && i == SAMPLE - 1) {
                return None;
            }
        }
        once += (copies == 0) as isize - (copies == 1) as isize;
        twice += (copies == 1) as isize - (copies == 2) as isize;
        seen[h] = copies.saturating_add(1);
        top = top.max(seen[h]);
    }
    let (once, twice) = (once as usize, twice as usize);
    if few_hopeless(distinct, once, twice, n, s) {
        return None;
    }
    Some((distinct, top as usize))
}

/// Keys read by `few_sample` in an array of `n` keys: `n / 32`, 16 to 256.
/// At most `FEW_MAX`: the half-distinct stop then refuses from 129 values
/// seen, half of what a count takes, and more keys would say nothing more
/// before it. One key in 32 and the floor of 16 are the detectors' values
/// since 2.0.0, kept as measured then (short arrays: the sample must stay
/// a small part of the sort), not derived.
#[inline(always)]
pub(crate) fn few_sample_len(n: usize) -> usize { (n / 32).clamp(16, 256) }

/// Position `i` of the spread sample in an array of `n` keys (`spread`):
/// frac(i x golden ratio) x n. In u128: the product passes 2^64 beyond 2^32
/// keys (it wrapped, the positions staying in the first 2^32 keys, and
/// panicked under overflow checks).
#[inline(always)]
pub(crate) fn spread_at(i: usize, n: usize) -> usize {
    let frac = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
    ((frac as u128 * n as u128) >> 32) as usize
}

/// One of 256 counters for a key's bits (the counters of `heavy_possible`):
/// the top byte of the golden-ratio product.
#[inline(always)]
pub(crate) fn slot8(bits: u64) -> u8 { (bits.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8 }

/// The integer detectors of one key type (`range`, `dense`, `few`), in
/// module `$m`. `$encode` / `$decode`: the key map of `$t` as `$uint`;
/// `$roller_min`: the rollercoaster size (the offset sort stays below).
macro_rules! int_detectors {
    ($m:ident, $t:ty, $uint:ty, $encode:expr, $decode:expr, $roller_min:path) => {
        pub(crate) mod $m {
            use super::*;
            use crate::v2::cache::{budget, Budget};
            use crate::v2::detectors::special::*;
            use crate::v2::engines::counting::{
                domain_count, exact_count, window_count, window_count_split,
            };

            int_range!($t, $uint, $encode, $decode, $roller_min);
            int_dense!($t, $uint, $encode, $decode);
            int_few!($t, $uint, $encode, $decode);
        }
    };
    // `runs`: keys that may come in long runs of one value (text, `char`):
    // the window and exact counts take blocks of equal keys at once on ARM.
    ($m:ident, $t:ty, $uint:ty, $encode:expr, $decode:expr, $roller_min:path, runs) => {
        pub(crate) mod $m {
            use super::*;
            use crate::v2::cache::{budget, Budget};
            use crate::v2::detectors::special::*;
            use crate::v2::engines::counting::{
                domain_count, exact_count_runs as exact_count, window_count_runs as window_count,
                window_count_split,
            };

            int_range!($t, $uint, $encode, $decode, $roller_min);
            int_dense!($t, $uint, $encode, $decode);
            int_few!($t, $uint, $encode, $decode);
        }
    };
    // `partial`: a chain that calls only some of them (the 16-bit chain:
    // `range` and `few_count`), the others left unused.
    ($m:ident, $t:ty, $uint:ty, $encode:expr, $decode:expr, $roller_min:path, partial) => {
        #[allow(dead_code)]
        pub(crate) mod $m {
            use super::*;
            use crate::v2::cache::{budget, Budget};
            use crate::v2::detectors::special::*;
            use crate::v2::engines::counting::{
                domain_count, exact_count, window_count, window_count_split,
            };

            int_range!($t, $uint, $encode, $decode, $roller_min);
            int_dense!($t, $uint, $encode, $decode);
            int_few!($t, $uint, $encode, $decode);
        }
    };
}

#[cfg(test)] mod tests;
