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
    let n = arr.len() as u64;
    let mut sample = [arr[0]; SAMPLE];
    for (i, slot) in sample.iter_mut().enumerate() {
        *slot = arr[((((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n) >> 32) as usize];
    }
    sample
}

/// Dev only (feature `ab`, `AB_SAMPLE_OLD`): the sample tests as before
/// (the sample of `few` read past its first `SAMPLE` distinct keys, the
/// 64-key dominant test of `detect`): the old side of their A/B. The
/// library: never.
#[inline(always)]
pub(crate) fn old_sample_tests() -> bool {
    #[cfg(feature = "ab")]
    return crate::v2::pipelines::devour::ab_sample_old();
    #[cfg(not(feature = "ab"))]
    false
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
