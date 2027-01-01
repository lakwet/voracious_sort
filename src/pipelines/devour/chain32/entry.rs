// Part of the `chain32` macro body (`mod.rs`), included there: The entry: sort, the large arrays,
// the dev steps, the order steps of the head, the light chain and its gate of `few`.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else the chain.
pub(crate) fn sort(arr: &mut [Key]) {
    if arr.len() > NETWORK_MAX {
        sort_large(arr);
    } else if !tiny(arr, 0) {
        trace!("network");
        network_sort(bits_of(arr), codec, codec);
    }
}

/// The chain of the large arrays with `engine` in place of its own engines (which
/// take a buffer as large as the array): the order steps, the type's own ones, the
/// detectors, the runs merged.
#[allow(dead_code)] // the 32-bit and 64-bit types that need it only
pub(crate) fn sort_with(arr: &mut [Key], engine: &dyn Fn(&mut [Key])) {
    sort_merging(arr, usize::MAX, engine)
}

/// As `sort_with`, `engine` a sort on several threads: runs merged up to `most` levels only.
#[allow(dead_code)] // as `sort_with`
pub(crate) fn sort_merging(arr: &mut [Key], most: usize, engine: &dyn Fn(&mut [Key])) {
    let Some(known) = order_steps(arr) else { return };
    if !profile::hook(arr, false) {
        path(arr, known, &detect_beside, (false, most), engine);
    }
}

/// As `sort_with`, `engine` a sort on several threads that repeated values do not slow down:
/// only the steps that beat it on one thread are left (`detect_before_crowd`, runs merged up to
/// `most` levels).
#[cfg(any(test, feature = "voracious_multithread"))]
#[allow(dead_code)] // the 32-bit integers and floats only
pub(crate) fn sort_before_crowd(arr: &mut [Key], most: usize, engine: &dyn Fn(&mut [Key])) {
    let Some(known) = order_steps(arr) else { return };
    // Before the repair of the nearly sorted arrays, which reads them for nothing when the
    // same value comes back often.
    if !few_quick(arr) && !profile::hook(arr, false) {
        path(arr, known, &detect_before_crowd, (true, most), engine);
    }
}

/// At most `1 << blocks_log` blocks sorted by the networks, then merged (`engines::tiny`): false,
/// nothing done, when the array is not small enough.
#[inline(always)]
fn tiny(arr: &mut [Key], blocks_log: u32) -> bool {
    let sorted = crate::engines::tiny::sort32(bits_of(arr), codec(0), blocks_log);
    if sorted {
        trace!("tiny");
    }
    sorted
}

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    chain! {
        "merge_small" if MERGED_FIRST
            && n <= MERGE_MAX
            && !crate::engines::tiny::available() => do {
            merge_sort(bits_of(arr), codec, codec)
        };
    }
    let Some(known) = order_steps(arr) else {
        return;
    };
    // A rise then a fall, a quarter of the keys each at least: one merge from both ends (a shorter
    // tail goes in by itself; random keys: `ascending_prefix` is a few keys).
    if n > most_keys(0) && merge::quarters(arr, known.ascending_prefix) {
        trace!("organ");
        return;
    }
    // A sorted head of half the array: its tail first, then one
    // merge (the whole path).
    let head = known.ascending_prefix >= n / 2;
    if tiny(arr, FEW_BLOCKS_LOG) || (!head && tiny(arr, FEW_BLOCKS_LOG + 1)) {
        return;
    }
    // The type's own steps after the order steps (f32: signed
    // zeros, integer values, the split by sign).
    if profile::hook(arr, true) {
        return;
    }
    if n <= DIRECT_MAX && !head && simd::available() {
        direct(arr);
        return;
    }
    chain! {
        "std_small" if n <= SMALL && !head => do { arr.sort_unstable() };
    }
    if n <= LIGHT_MAX && !head {
        if n <= SHORT32_MAX {
            short32(arr);
            return;
        }
        if let Some(known) = light_known(arr, known) {
            light(arr, known);
            return;
        }
    }
    let buffer = std::cell::RefCell::new(Vec::new());
    let sort_chunk =
        |chunk: &mut [Key]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
    path(arr, known, &detect, (false, usize::MAX), &sort_chunk);
}

/// The order steps of the head, in one place: constant (ARM),
/// reversed, sorted, a sorted head with a short tail, few values
/// on the spread probes. `None`: the keys are sorted; else what
/// `presorted` learnt.
#[inline(always)]
fn order_steps(arr: &mut [Key]) -> Option<Unsorted> {
    let n = arr.len();
    // ARM: a constant array found by the OR of the XORs with the
    // first key (blocks of 256, an exit between blocks) before the
    // comparisons of `presorted` (Surface: Equal 500 0.79-0.81;
    // Ryzen: Equal 2k-20k 1.14-1.21, so not on x86).
    if cfg!(target_arch = "aarch64") && all_equal_xor(bits_of(arr)) {
        trace!("equal_xor");
        return None;
    }
    // An array ending lower than it starts scanned descending first, reversed when sorted so,
    // before the spread probes of `presorted`; below 262 144 keys only (beyond, the probes first
    // avoid a long failed scan). With SIMD (ARM, x86 AVX2) the check is fused with the reversal,
    // in one pass: from `SIMD_DESC_MIN` keys here, and in `presorted`'s probes branch from 262 144
    // (0.43-0.94 of the time on sorted descending keys, three machines).
    let simd = crate::detectors::inspect::presorted::simd_desc();
    if n < 262_144 && arr[0] > arr[n - 1] {
        if simd && n >= SIMD_DESC_MIN {
            if crate::detectors::inspect::presorted::reversed_if_desc(arr) {
                trace!("desc_scan");
                return None;
            }
        } else if crate::detectors::verge::explore_forward_desc(arr, 0) == n {
            arr.reverse();
            trace!("desc_scan");
            return None;
        }
    }
    let checked = if simd && n >= 262_144 {
        crate::detectors::inspect::presorted::presorted_by::<32, true, Key>(arr)
    } else {
        presorted(arr)
    };
    let known = match checked {
        Ok(()) => {
            trace!("presorted");
            return None;
        },
        Err(known) => known,
    };
    // A sorted head of at least half the array with a short tail:
    // the tail inserted at once (Front / Middle 500-2k 0.61-0.92).
    if order_tail(arr, known) {
        return None;
    }
    // The values of 8 spread probes before the networks and the
    // scan of `short32` (Few 4 at 500 0.49-0.52, Sparse 0.79-0.84);
    // values within a range narrower than n (Binary) left to the
    // range count (Ryzen: Binary 500 1.23-1.27 through few4).
    let probes = cfg!(target_arch = "aarch64") || n >= PROBES_X86_MIN;
    let few_from = most_keys(FEW_BLOCKS_LOG).max(128);
    if probes && n > few_from && n <= SHORT32_MAX && few_probes(bits_of(arr)) && probe8(arr) {
        return None;
    }
    Some(known)
}

/// The light chain takes the array (the spread pairs compared,
/// returned in `known`) unless they show plateaus or, on x86,
/// sorted runs; `None`: the whole path.
#[inline(always)]
fn light_known(arr: &mut [Key], known: Unsorted) -> Option<Unsorted> {
    let n = arr.len();
        // Mostly equal spread pairs from 2000 keys (plateaus): the
        // whole path. The pairs are compared here when `presorted`
        // did not (it does only when the first key is the larger).
        let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
        // x86: nearly all spread pairs ascending from 4096 keys
        // (sorted runs): the whole path (Runs 8 5k-8k 0.63-0.78 on
        // the Ryzen and the Haswell; from 2000 keys 1.19-1.33 on
        // the Ryzen; ARM 2000-3000 keys 1.3-2x).
        let runs = cfg!(not(target_arch = "aarch64"))
            && n >= 4096
            && probes.ascending >= 30;
        if (n >= 2000 && probes.equal() >= 24) || runs {
            return None;
        }
        Some(Unsorted { probes: Some(probes), ..known })
}

/// Whether 16 spread keys span less than the counting limit (one counter per
/// `RANGE_KEYS_PER_COUNTER` keys): wide keys (Almost Asc: the early sample and
/// tests cost 4-6 % there) skip the early range.
fn narrow16(arr: &[Key]) -> bool {
    use crate::detectors::special::{RANGE_KEYS_PER_COUNTER, RANGE_MAX};
    let n = arr.len();
    let step = (n - 1) / 15;
    let (mut lo, mut hi) = (arr[0], arr[0]);
    for k in 1..16 {
        let v = arr[k * step];
        lo = if v < lo { v } else { lo };
        hi = if v > hi { v } else { hi };
    }
    ((hi as i128 - lo as i128) as usize) < RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER)
}

/// The light chain (`SHORT32_MAX` to `LIGHT_MAX` keys): few4 and range first
/// when 16 spread keys show a narrow span, the near-sorted repair when nearly
/// all spread pairs go one way, long runs of one key, then few4, range, a
/// dominant value, few, dense on the spread sample; then the engine (no heavy,
/// no Verge).
pub(crate) fn light(arr: &mut [Key], known: Unsorted) {
    let n = arr.len();
    // few4 and a narrow range before the near-sorted repair (saw teeth: the
    // repair was tried and failed, 0.11-0.17 ns per key at 1000 keys, then the
    // range; Saw / RootDup 1000 keys 0.76-0.85 of the time on the Snapdragon X,
    // the M2 and the Ryzen; few4 first as in the chain: Binary counted as a
    // range 1.4-1.6x slower).
    let mut early = None;
    if narrow16(arr) {
        let sample = spread(arr);
        if few4(arr, &sample) {
            trace!("light_few4_first");
            return;
        }
        if detectors::range(arr, &sample) {
            trace!("light_range_first");
            return;
        }
        early = Some(sample);
    }
    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
    if plateaus(arr, probes.equal()) {
        trace!("light_plateaus");
        return;
    }
    // Nearly all pairs in one direction (30 of 32: saw teeth show
    // about 28): the near-sorted repair alone (no Verge: saw teeth
    // and runs cost 1.2-3x on the whole path).
    if (probes.ascending >= 30 || probes.descending >= 30)
        && repair_nearly_sorted_with::<_, { profile::REPAIR_LOCAL }>(arr, known).0
    {
        trace!("light_repaired");
        return;
    }
    let range_tried = early.is_some();
    let sample = early.unwrap_or_else(|| spread(arr));
    if !range_tried && few4(arr, &sample) {
        trace!("light_few4");
        return;
    }
    if !range_tried && detectors::range(arr, &sample) {
        trace!("light_range");
        return;
    }
    // One dominant value (Sparse): the std partition (as `detect`).
    if dominant16(&sample[..16]) {
        trace!("light_dominant");
        if profile::DOM_ASIDE {
            dominant_aside(arr, vote16(&sample[..16]));
            return;
        }
        arr.sort_unstable();
        return;
    }
    // Below 512 keys `few` only when the first 16 sample keys hold
    // at most 6 values (Heavy 4 shows about 10: few sorts its ~120
    // values at 300 keys, 1.5x slower than the DLSD).
    if few_gate(n, distinct16(&sample)) && detectors::few(arr, &sample) {
        trace!("light_few");
        return;
    }
    // From `DENSE_MIN` keys a dense range with outliers (Int late
    // out: 2.3x slower without it at 5000 keys), on the sorted
    // sample as `detect`, sorted only when `dense` can take it.
    if n >= DENSE_MIN && detectors::dense_possible(n, &sample) {
        let mut sorted = sample;
        sorted.sort_unstable();
        if detectors::dense(arr, &sorted) {
            trace!("light_dense");
            return;
        }
    }
    // The type's own engine where the CPU has no vectorised quicksort, which takes less time (`f32`
    // of both signs, 2000 to 8000 keys: 0.57 to 0.70, i5-4690K; 0.46, Core Ultra 185H).
    let quick = crate::engines::vquick::available();
    if tiny(arr, BLOCKS_LOG) || (!quick && profile::small_engine(bits_of(arr))) {
        return;
    }
    sort_chunk(bits_of(arr), &mut Vec::new());
}

/// Whether the light chain tries `few`: below 512 keys when the
/// first 16 sample keys hold at most 6 values, from 512 always.
#[inline(always)]
fn few_gate(n: usize, distinct: usize) -> bool {
    distinct <= 6 || n >= 512
}
