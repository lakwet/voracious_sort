// The body of the 8-bit integer chains (u8.rs, i8.rs): included after the
// type's aliases (`Key`, the key codec `codec8`, the byte count's sign flip
// `FLIP8`, the byte LSD `lsd8`). Not a module of its own.

use std::mem::MaybeUninit;

use crate::v2::detectors::inspect::presorted::{presorted, repair_nearly_sorted, Unsorted};
use crate::v2::detectors::special::heavy::{
    dominant, heavy_sorted_by, sample_in_order_pays, HEAVY_MIN,
};
use crate::v2::detectors::special::plateaus::plateaus;
use crate::v2::detectors::special::{spread, DENSE_MIN, SAMPLE};
use crate::v2::detectors::verge::verge_sort_preprocessing_fast;
use crate::v2::engines::bytes;
use crate::v2::engines::merge::{self, merge_runs};
use crate::v2::engines::small::rank::{rank_max, rank_sort, RANK_MIN};
use crate::v2::engines::small::{merge_sort, network_sort, MERGE_MAX, NETWORK_MAX};
use crate::v2::pipelines::devour::keys::*;
use crate::v2::pipelines::devour::DevourSort;
use crate::v2::pipelines::path::{can_skip_verge, merges_unpredictable, starts_with_random_runs};

/// The rollercoaster from this size (never: 8 and 16 bits).
fn roller_min() -> usize { usize::MAX }

// The range, dense and few detectors of this type, in module `detectors`.
int_detectors!(detectors, Key, u8, codec8, codec8, super::roller_min);

/// Sorts `arr`: the rank sort from `RANK_MIN` keys up to what this CPU
/// takes (`rank_max`), a sorting network below and up to `NETWORK_MAX`
/// keys, else the chain.
pub(crate) fn sort(arr: &mut [Key]) {
    let n = arr.len();
    if (RANK_MIN..=rank_max()).contains(&n) {
        trace!("rank8");
        rank_sort(bits_of(arr), FLIP8);
    } else if n <= NETWORK_MAX {
        trace!("network");
        network_sort(bits_of(arr), codec8, codec8);
    } else {
        sort_large(arr);
    }
}

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    // Up to `MERGE_MAX` keys where the rank sort stops earlier (x86-64
    // without AVX2): the small merge (the byte count from 33 keys lost 36-48
    // keys on the Ryzen 9 3950X).
    chain! {
        "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), codec8, codec8) };
    }
    // Beyond the small merge: the order check that writes nothing unless
    // reversed; a sorted prefix with a short tail (`merge::short_tail`: one
    // key out of place, Front / Middle): the tail inserted; else the byte
    // counting sort (`engines::bytes`, u32 counters), which reads every key.
    if n <= u32::MAX as usize {
        match bytes::sorted_or_prefix(arr) {
            Ok(()) => {
                trace!("presorted");
            },
            Err(p) if merge::short_tail(n, p) => {
                trace!("short_tail");
                merge::insert_tail(arr, p);
            },
            Err(_) => {
                trace!("count8");
                bytes::count::<FLIP8>(bits_of(arr));
            },
        }
        return;
    }
    let known = match presorted(arr) {
        Ok(()) => {
            trace!("presorted");
            return;
        },
        Err(known) => known,
    };
    // Beyond 2^32 keys (counters too narrow): the radix path.
    let buffer = std::cell::RefCell::new(Vec::new());
    let sort_chunk = |chunk: &mut [Key]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
    path(arr, known, &detect, &sort_chunk);
}

/// The detectors, on one spread sample (sorted once, only when the detectors
/// that need it in order are reached). `equal_pairs`: equal pairs among the
/// probes of the near-sorted repair.
// `x as u8`: a cast for i8, none for u8.
#[allow(clippy::unnecessary_cast)]
pub(crate) fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
    let mut sample = spread(arr);
    chain! {
        return true;
        "range" => try detectors::range(arr, &sample);
        "plateaus" => try plateaus(arr, equal_pairs);
        // One dominant value among spread ones, short array: the std
        // partition settles the keys equal to its pivot in one pass.
        "dominant" if arr.len() < DENSE_MIN
            && dominant(&sample, |x, y| x == y)
            => do { arr.sort_unstable() };
        "few" => try detectors::few(arr, &sample);
    }
    // Heavy keys and dense ranges: the sample in order.
    // One counter per byte value: the heavy refusal is exact.
    let n = arr.len();
    if !sample_in_order_pays(n, &sample, || detectors::dense_possible(n, &sample), |x| x as u8) {
        return false;
    }
    sample.sort_unstable();
    chain! {
        return true;
        "heavy" => try heavy_sorted_by(
            arr,
            &sample,
            HEAVY_MIN,
            &|r: &mut [Key]| sort(r),
            |x, y| x == y,
            |x, y| x < y,
        );
        "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
    }
    false
}

/// The engine of one chunk (the whole array, or a gap between Verge's runs).
#[inline(always)]
fn sort_chunk(bits: &mut [u8], _: &mut Vec<MaybeUninit<u8>>) {
    // 8 and 16 bits: the fused LSD (two passes at most), always.
    trace!("lsd");
    lsd8::lsd(bits);
}

/// The radix path (copy of `pipelines::path`); the first matching
/// rule wins.
fn path(
    arr: &mut [Key],
    known: Unsorted,
    detect: &dyn Fn(&mut [Key], usize) -> bool,
    sort: &dyn Fn(&mut [Key]),
) {
    let n = arr.len();
    let p = known.ascending_prefix;
    chain! {
        // A sorted prefix of at least half the array: the tail alone goes
        // through the path, then one merge. A short tail: sorted (or
        // reversed) as it is, else the engine.
        "tail_first" if tail_first(n, p) => do {
            let tail = &mut arr[p..];
            if tail.len() >= TAIL_PATH_MIN {
                path(tail, Unsorted::default(), detect, sort);
            } else if presorted(tail).is_err() {
                sort(tail);
            }
            merge_runs(arr, &mut vec![0, p, n]);
        };
    }
    let simd_rule = merge::simd_rule_applies::<Key>(n);
    let random_runs = !simd_rule && starts_with_random_runs(arr, p);
    let (sorted, equal_pairs) = if random_runs {
        (false, known.probes.map_or(0, |p| p.equal()))
    } else {
        repair_nearly_sorted(arr, known)
    };
    if random_runs {
        trace!("random_runs");
    }
    chain! {
        "repaired" if sorted => do {};
        _ => try detect(arr, equal_pairs);
        "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
    }
    // Verge: the unsorted chunks are recorded, sorted after the merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> = std::cell::RefCell::new(Vec::new());
    let mut separators = verge_sort_preprocessing_fast::<_, false>(arr, &|chunk: &mut [Key]| {
        let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<Key>();
        chunks.borrow_mut().push((start, chunk.len()));
    });
    let chunks = chunks.into_inner();
    // SIMD merges: merging beats the radix sort up to a few merge levels.
    let segments = separators.len().saturating_sub(1);
    let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
    let simd_merge = simd_rule && levels <= merge::SIMD_LEVELS;
    let unpredictable = merges_unpredictable(arr, &separators, &chunks, levels);
    let sort_chunks = |arr: &mut [Key]| {
        for &(start, len) in chunks.iter() {
            sort(&mut arr[start..start + len]);
        }
    };
    chain! {
        "verge_whole" if unpredictable && !simd_merge => do { sort(arr) };
        "verge_simd_merge" if unpredictable => do {
            sort_chunks(arr);
            merge::merge_runs_simd(arr, &mut separators);
        };
        "verge_merge" => do {
            sort_chunks(arr);
            merge_runs(arr, &mut separators);
        };
    }
}

/// Tails from this length go through the whole path (repair, detectors);
/// shorter ones go to the engine.
const TAIL_PATH_MIN: usize = 4096;

/// A sorted prefix of `p` keys out of `n`: the tail-first path.
fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
