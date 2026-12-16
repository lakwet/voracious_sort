//! Records of at most 8 bytes, every key type: the whole decision chain
//! (the keys arrive encoded as u128 by `SortKey`, in the same order).
//!
//! Records of at most 8 bytes: runs at both ends, many repeats (unstable),
//! few keys, heavy keys, Verge on locally sorted keys, then their own path
//! (`small_path`: one read with the byte histograms, the LSD on the records).

use crate::v2::detectors::records::few::few_keys;
use crate::v2::detectors::records::heavy::{heavy_keys, HEAVY_MIN};
use crate::v2::detectors::records::{locally_sorted, sample_distinct, Sample};
use crate::v2::pipelines::famished::small::lsd::lsd;
use crate::v2::pipelines::famished::small::verge::verge;
use crate::v2::pipelines::famished::small::{scan, Scan};
use crate::v2::pipelines::famished::verge::verge_if;
use crate::v2::pipelines::famished::{self as bk, packed::sort_in_place, Unstable};

/// Runs at both ends tried from this length.
const ENDS_MIN_N: usize = 64;
/// A sample of 512 keys holds at least this many distinct: far more than
/// 4096 distinct keys in the array (about 481 expected for 4096 random keys).
const MANY_DISTINCT: usize = 500;
/// Shortest array tried for Verge on the records.
const VERGE_MIN: usize = 4096;
use super::UNSTABLE_STD_MIN;
/// Shortest array tried for Verge in the small path.
const SMALL_VERGE_MIN: usize = 4096;

/// Sorts `arr` by its encoded keys (`enc`), stably.
pub(crate) fn sort_stable<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E) {
    let _stable = Unstable::stable();
    chain(arr, enc);
}

/// Sorts `arr` by its encoded keys, unstably (equal keys in any order):
/// the same chain with its unstable steps on.
pub(crate) fn sort_unstable<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E) {
    let _unstable = Unstable::enter();
    chain(arr, enc);
}

/// The chain (first matching rule wins).
fn chain<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E) {
    let n = arr.len();
    if n < 2 {
        return;
    }
    let sample = Sample::new();
    // The pieces left by `ends`, `heavy` and Verge: this chain again.
    let again = |a: &mut [T]| chain(a, enc);
    let mut start = (0, false);
    chain! {
        "ends" if n >= ENDS_MIN_N => try bk::ends(arr, enc, &mut start, &again);
        "std_unstable_dups" if bk::unstable()
            && n >= UNSTABLE_STD_MIN
            && sample_distinct(arr, enc, &sample) < MANY_DISTINCT
            => do { arr.sort_unstable_by_key(|x| enc(x)) };
        // Few keys counted before the heavy step, as the larger records do
        // (stable sort, 16 keys or a Zipf law, Ryzen 9 3950X: 1.4 to 2 times
        // faster than heavy, the scan, then the count). After "many
        // repeats": from `UNSTABLE_STD_MIN` records the unstable standard
        // sort beats the count (2.7 times, same machine).
        // One key for two thirds of the sample: left to the heavy step
        // (from its minimum size).
        "few_first" if !crate::v2::detectors::special::old_values_rule()
            => try few_keys(arr, enc, &sample, n >= HEAVY_MIN);
        "heavy" => try heavy_keys(arr, enc, &sample, &again);
        "verge_runs" if n >= VERGE_MIN && locally_sorted(arr, enc)
            => try verge_if(arr, enc, true, &again);
        "small_path" => do {
            small_path(arr, enc, &sample, crate::v2::detectors::special::old_values_rule())
        };
    }
}

/// The small records' own path, after one read of the keys. `sample`: the
/// key sample of the chain (same array, nothing moved since). `try_few`:
/// the few-keys count not yet tried on this array (the gaps of Verge).
fn small_path<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E, sample: &Sample, try_few: bool) {
    let n = arr.len();
    if n < 2 {
        return;
    }
    // Beyond half the L2 the moves of the records dominate: the LSD on the
    // records, Verge on the records (both fed by the first read).
    let size = std::mem::size_of::<T>();
    let records = crate::v2::cache::budget(crate::v2::cache::Budget::Records);
    let beyond_cache = n.saturating_mul(size) > records / 2;
    let mut hist = if beyond_cache { vec![[0usize; 256]; 8] } else { Vec::new() };
    let s: Scan = if beyond_cache {
        scan::<T, E, true, true>(arr, enc, &mut hist)
    } else {
        scan::<T, E, false, false>(arr, enc, &mut hist)
    };
    let key_bits = u128::BITS - (s.hi - s.lo).leading_zeros();
    // Verge's gaps: this path again (fresh sample: the array moved).
    let again = |a: &mut [T]| small_path(a, enc, &Sample::new(), true);
    chain! {
        "presorted" if s.ascending => do {};
        "reversed" if s.strictly_descending => do { arr.reverse() };
        "few" if try_few => try few_keys(arr, enc, sample, false);
        // Few turns: long runs likely.
        "verge" if beyond_cache && n >= SMALL_VERGE_MIN && s.turns <= n / 8
            => try verge(arr, enc, &again);
        "lsd" if beyond_cache && s.hi <= u64::MAX as u128 => do { lsd(arr, enc, &hist) };
        // Beyond the cache the permutation applied in place; in it, the
        // gather through a buffer (cheaper than scanning the permutation).
        "packed_in_place" if beyond_cache => do {
            if !sort_in_place(arr, enc, s.lo, key_bits) {
                bk::std_fallback(arr, enc);
            }
        };
        "packed" => do { bk::packed_buffer(arr, enc, s.lo, key_bits) };
    }
}
