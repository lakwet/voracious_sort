// Part of the `chain64` macro body (`mod.rs`), included there: The engine of a chunk (its choice) and the path of ordered arrays.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The engine of one chunk (the whole array, or a gap between
/// Verge's runs).
#[inline(always)]
fn sort_chunk(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
    let n = bits.len();
    // From 2^22 keys whose span fits 32 bits: narrowed in place
    // and sorted by the u32 chain (10M keys: Haswell Int 0..n
    // 0.48, Small 4 0.58, Unif 10^9 0.57; Ryzen 1 cell lost to the
    // best rival fewer; Surface cold 0.85-0.97); 16 spread keys
    // within 2^33 before the bounds are read.
    if n >= NARROW_MIN && narrow_big(bits) {
        trace!("narrow");
        return;
    }
    // A global trend under local noise (timestamps with jitter)
    // from `TREND_MIN` keys, the span within 32 bits: narrowed, the u32
    // chain has its trend LSD (Timestamps 5000-3M: Ryzen
    // 0.55-0.88, Haswell 0.65-0.89, Surface 0.54-0.85).
    if n >= TREND_MIN && narrow_trend(bits) {
        trace!("narrow_trend");
        return;
    }
    // Keys over many orders of magnitude: their magnitude first, then the
    // DLSD on each class (`engines::magnitude`; cold, log-uniform keys
    // 1M-3M: Surface 0.53-0.61, i5-4690K 0.56).
    if n >= roller_from() && magnitude::pays(bits, enc64) {
        trace!("magnitude");
        magnitude::sort(bits, enc64, |class: &mut [u64]| dd::dlsd_with(class, buffer));
    } else if n >= roller_from() {
        trace!("roller");
        rr::roller(bits);
    } else if n >= DENSE_MIN && mid_mode() & 4 != 0 {
        // Dev only: the DLSD without its cluster check.
        trace!("dlsd");
        dd::dlsd_with(bits, buffer);
    } else if n >= DENSE_MIN {
        // The DLSD, unless its own sorted sample shows tight
        // clusters.
        if dlsd_unless(bits, buffer, |sample: &[u64]| clustered(sample)) {
            trace!("dlsd");
        } else if magnitude::pays(bits, enc64) {
            // Clustered by magnitude (log-uniform keys): each class on its
            // own (10 000-300 000: Surface 0.59-0.89, i5-4690K 0.47-0.75),
            // the other clustered samples by the whole-key LSD.
            trace!("magnitude");
            magnitude::sort(bits, enc64, |class: &mut [u64]| dd::dlsd_with(class, buffer));
        } else {
            trace!("lsd_clustered");
            ww::lsd(bits);
        }
    } else {
        trace!("dlsd");
        dlsd_small(bits, buffer);
    }
}

/// The radix path (copy of `pipelines::path`); the first matching
/// rule wins. `most`: the levels of runs merged at most, the array sorted whole over them.
fn path(
    arr: &mut [Key],
    known: Unsorted,
    detect: &dyn Fn(&mut [Key], usize) -> bool,
    most: usize,
    sort: &dyn Fn(&mut [Key]),
) {
    let n = arr.len();
    let p = known.ascending_prefix;
    chain! {
        // A sorted prefix of at least half the array: the tail
        // alone goes through the path, then one merge. A short
        // tail: sorted (or reversed) as it is, else the engine.
        "tail_first" if tail_first(n, p) => do {
            // A descending tail of a quarter of the keys or more (a balanced
            // merge; a few keys go in by block moves), where the merge takes
            // the gap merge (from `FRESH_BUFFER` bytes, in the cache; beyond
            // it the k-way merge): merged without its reversal (Surface,
            // cold, Pipe Organ 30 000-300 000 0.87-0.94). The tail at most
            // as long as the prefix (`merge_asc_desc`'s contract): `tail_first`
            // takes p from n / 2 rounded down, one key short of it at odd n.
            if 4 * (n - p) >= n
                && n - p <= p
                && std::mem::size_of_val(arr) >= crate::cache::FRESH_BUFFER
                && std::mem::size_of_val(arr)
                    <= crate::cache::budget(crate::cache::Budget::MergeTwoWay) / 2
                && crate::detectors::verge::explore_forward_desc(&arr[p..], 0) == n - p
            {
                trace!("asc_desc_merge");
                merge::merge_asc_desc(arr, p);
                return;
            }
            let tail = &mut arr[p..];
            if tail.len() >= TAIL_PATH_MIN {
                path(tail, Unsorted::default(), detect, most, sort);
            } else if presorted(tail).is_err() {
                sort(tail);
            }
            // No vector of separators (a heap allocation per call: Front /
            // Middle 500-3000 0.82-0.95 without it, Surface).
            merge::merge_two(arr, p);
        };
    }
    let simd_rule = merge::simd_rule_applies::<Key>(n);
    let random_runs = !simd_rule && starts_with_random_runs(arr, p);
    let (sorted, equal_pairs) = if random_runs {
        (false, known.probes.map_or(0, |p| p.equal()))
    } else {
        repair_nearly_sorted_clear(arr, known)
    };
    if random_runs {
        trace!("random_runs");
    }
    chain! {
        "repaired" if sorted => do {};
        _ if !detectors_skipped(arr) => try detect(arr, equal_pairs);
        "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
    }
    // Verge: the unsorted chunks are recorded, sorted after the
    // merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
        std::cell::RefCell::new(Vec::new());
    let mut separators =
        verge_sort_preprocessing_fast::<_, false>(arr, &|chunk: &mut [Key]| {
            let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<Key>();
            chunks.borrow_mut().push((start, chunk.len()));
        });
    let chunks = chunks.into_inner();
    // SIMD merges: merging beats the radix sort up to a few merge
    // levels.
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
        "verge_whole" if levels > most || unpredictable && !simd_merge => do { sort(arr) };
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

/// The separate sort's arrays (up to `SEPARATE_MAX` keys, ordered shapes)
/// whose 16 spread keys span n or more skip the detectors: their sample
/// and failed tests cost more than they save there (Ryzen, cold, two
/// placements: Asc / Desc 10 % and 1 % 500-3000 0.74-0.97); a span below
/// n stays the range count's (RootDup 1000-3000 1.12-2.01 slower without).
pub(crate) fn detectors_skipped(arr: &mut [Key]) -> bool {
    let n = arr.len();
    n <= SEPARATE_MAX && spread_span(bits_of(arr)) >= n as u64
}

/// Tails from this length go through the whole path (repair,
/// detectors); shorter ones go to the engine.
const TAIL_PATH_MIN: usize = 4096;

/// A sorted prefix of `p` keys out of `n`: the tail-first path.
fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
