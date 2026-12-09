// Part of the `chain64` macro body (`mod.rs`), included there: The engine of a chunk, the DLSD on the stack or the heap, and the path of ordered arrays.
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
    if n >= roller_from() {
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
        } else {
            trace!("lsd_clustered");
            ww::lsd(bits);
        }
    } else {
        trace!("dlsd");
        dlsd_small(bits, buffer);
    }
}

/// Up to `LIGHT_MAX` keys on ARM: the stack DLSD (a buffer on the
/// stack up to 4096 keys, 4 histogram lanes from 4096; cold
/// against the heap one, Surface 4096 keys 30 cells of 62 faster,
/// 2000 8, none slower; x86 level: Ryzen, Haswell 500 15 cells
/// faster but 2000 21 slower). Else the heap DLSD.
#[inline(always)]
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
fn stack_dlsd(n: usize) -> bool { cfg!(target_arch = "aarch64") && n <= LIGHT_MAX }

/// The DLSD below `DENSE_MIN` keys (see `stack_dlsd`).
#[inline(always)]
fn dlsd_small(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
    #[cfg(target_arch = "aarch64")]
    if stack_dlsd(bits.len()) {
        s_eng::dlsd(bits);
        return;
    }
    dd::dlsd_with(bits, buffer);
}

/// The DLSD unless its sorted sample is rejected (see
/// `stack_dlsd`).
#[inline(always)]
fn dlsd_unless(
    bits: &mut [u64],
    buffer: &mut Vec<MaybeUninit<u64>>,
    reject: impl FnOnce(&[u64]) -> bool,
) -> bool {
    #[cfg(target_arch = "aarch64")]
    if stack_dlsd(bits.len()) {
        return s_eng::dlsd_unless(bits, reject);
    }
    dd::dlsd_unless(bits, buffer, reject)
}

/// The radix path (copy of `decide::path`); the first matching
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
        // A sorted prefix of at least half the array: the tail
        // alone goes through the path, then one merge. A short
        // tail: sorted (or reversed) as it is, else the engine.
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
    // Verge: the unsorted chunks are recorded, sorted after the
    // merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
        std::cell::RefCell::new(Vec::new());
    let mut separators =
        verge_sort_preprocessing_fast::<_, false>(arr, 8, &|chunk: &mut [Key], _| {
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

/// Tails from this length go through the whole path (repair,
/// detectors); shorter ones go to the engine.
const TAIL_PATH_MIN: usize = 4096;

/// A sorted prefix of `p` keys out of `n`: the tail-first path.
fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
