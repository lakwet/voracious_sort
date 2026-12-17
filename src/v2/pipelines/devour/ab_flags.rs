//! Dev only (feature `ab`): the switches and helpers of this module's A/B
//! trials (set by bench-vora's examples through `v2::dev::ab_api`), out of
//! the module's main file. Never compiled for users.

#[allow(unused_imports)] use super::*;

/// Dev only (feature `ab`): with `AB_PROF` set, the time from `t0` to mark
/// `i` summed per mark (`ab_prof_dump` prints the means and resets).
pub(crate) static AB_PROF: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

static AB_PROF_NS: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

static AB_PROF_N: [std::sync::atomic::AtomicU64; 8] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 8];

#[inline(always)]
pub(crate) fn ab_prof(i: usize, t0: std::time::Instant) {
    use std::sync::atomic::Ordering::Relaxed;
    if AB_PROF.load(Relaxed) {
        AB_PROF_NS[i].fetch_add(t0.elapsed().as_nanos() as u64, Relaxed);
        AB_PROF_N[i].fetch_add(1, Relaxed);
    }
}

pub fn ab_prof_dump() -> String {
    use std::sync::atomic::Ordering::Relaxed;
    let mut out = String::new();
    for i in 0..8 {
        let (t, c) = (AB_PROF_NS[i].swap(0, Relaxed), AB_PROF_N[i].swap(0, Relaxed));
        if c > 0 {
            out += &format!(" m{}={:.0}ns(x{})", i, t as f64 / c as f64, c);
        }
    }
    out
}

/// Dev only (feature `ab`): the DLSD's finish trial (`finN_<sort>`; 0: the
/// library). 1: the insertion finish gives up when over a quarter of the
/// keys seen were out of order (2: an eighth), the groups then sorted by
/// sorting networks up to 32 keys; 8 / 16 / 32: the wide count (see
/// `wide_keys_per_counter`); 1048576: the small 64-bit engine's few values
/// from at most 4 in its sample, each seen once is enough, the count
/// learning the values the sample missed (`few_learned`); 2097152: the small
/// 64-bit engine's count of a short span with its tables on the stack, its
/// runs written without a branch per count (`exact_count_stack`); 16777216 /
/// 33554432: on x86 too, the 64-bit chain's values counted by comparisons
/// when its sample shows at most 2 / 3 of them (`few_compare_x86`; both
/// bits: 4);
/// 134217728: the 64-bit path's repair of nearly sorted arrays only when the
/// probes' unequal pairs show a clear direction (`repair_nearly_sorted_clear`);
/// 268435456: x86, the 64-bit few values counted by SSE2 comparisons
/// (`count_equal_sse2`); 536870912: the 64-bit path merges a descending tail
/// without reversing it first (`merge_asc_desc`); 1073741824: the 64-bit
/// path's merge of its sorted head and tail without a vector of separators
/// (`merge_two`); 2147483648: the 64-bit path skips its detectors for the
/// separate sort's arrays (up to `SEPARATE_MAX` keys); 67108864: the other
/// clustered 64-bit samples by a DLSD of log2(n) + 3 prefix bits instead of
/// the whole-key LSD (`DENSE_PREFIX`).
pub(crate) static AB_FINISH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Dev only (feature `ab`): the DLSD's sample of 32-bit keys sorted by the
/// sorting network (as the 64-bit keys) when it has at most 32 keys.
pub(crate) static AB_NET_SAMPLE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 32-bit stack DLSD's prefix lengthened by the
/// constant bits inside it.
pub(crate) static AB_PREFIX_VAR: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `few4` counted in 32-bit lanes.
pub(crate) static AB_FEW4_FAST: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): chain32's `count_stack` writes blocks of 4 keys.
pub(crate) static AB_COUNT4: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Dev only (feature `ab`): the 8-bit trials of `engines::bytes` still
/// pending (the `v2eq<mask>` columns, `ab_set_bytes8`), `AB_HIST8`: 2 the
/// tables filled by byte loads, 6 / 7 the vector count of few values with
/// 2 / 4 copies of its counters; 0 the library.
pub(crate) static AB_HIST8: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
