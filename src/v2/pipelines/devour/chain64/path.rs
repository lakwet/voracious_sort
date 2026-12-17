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
    if n >= roller_from() && magnitude_trial() && magnitude_pays(bits) {
        trace!("magnitude");
        magnitude_sort(bits, buffer);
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
        } else if magnitude_trial() && magnitude_pays(bits) {
            trace!("magnitude");
            magnitude_sort(bits, buffer);
        } else {
            trace!("lsd_clustered");
            ww::lsd(bits);
        }
    } else {
        trace!("dlsd");
        dlsd_small(bits, buffer);
    }
}

/// Dev only (feature `ab`; trial 67108864 of the finish switch): the
/// clustered arrays sorted by magnitude first (0 in the library).
#[inline(always)]
fn magnitude_trial() -> bool {
    #[cfg(feature = "ab")]
    {
        crate::v2::pipelines::devour::AB_FINISH.load(std::sync::atomic::Ordering::Relaxed)
            & 67108864
            != 0
    }
    #[cfg(not(feature = "ab"))]
    {
        false
    }
}

/// Dev only (trial 67108864): whether the magnitude classes split the
/// keys as a digit of at least 3 bits would: on 64 spread keys (encoded,
/// `key - min` of theirs), no bit length holds more than an eighth of them
/// (tight clusters over the whole range put half of them in the top class,
/// a half-normal a third).
#[allow(dead_code)]
fn magnitude_pays(bits: &[u64]) -> bool {
    let n = bits.len();
    let s: [u64; 64] = std::array::from_fn(|i| enc64(bits[i * n / 64]));
    let min = s.iter().fold(u64::MAX, |m, &x| m.min(x));
    let mut classes = [0u8; 65];
    for &x in &s {
        classes[(64 - (x - min).leading_zeros()) as usize] += 1;
    }
    classes.iter().all(|&c| (c as usize) * 8 <= s.len())
}

/// Dev only (trial 67108864): keys spread over many orders of magnitude
/// (log-uniform, heavy tails) sorted by their magnitude first: one pass
/// puts each key in the class of the bit length of `key - min` (65
/// classes, the classes in order), then each class, spanning one power of
/// two, by the DLSD (its range is one magnitude: its prefix no longer
/// sized by the pairs of the widest class).
#[allow(dead_code)]
fn magnitude_sort(bits: &mut [u64], buffer: &mut Vec<MaybeUninit<u64>>) {
    let n = bits.len();
    let min = bits.iter().fold(u64::MAX, |m, &x| m.min(enc64(x)));
    let class = |x: u64| (64 - (enc64(x) - min).leading_zeros()) as usize;
    let mut counts = [[0usize; 65]; 4];
    let (quads, tail) = bits.as_chunks::<4>();
    for q in quads {
        for l in 0..4 {
            counts[l][class(q[l])] += 1;
        }
    }
    for &x in tail {
        counts[0][class(x)] += 1;
    }
    let mut starts = [0usize; 66];
    for c in 0..65 {
        starts[c + 1] = starts[c] + counts[0][c] + counts[1][c] + counts[2][c] + counts[3][c];
    }
    let mut out: Vec<u64> = vec![0; n];
    let mut heads = starts;
    for &x in bits.iter() {
        let c = class(x);
        out[heads[c]] = x;
        heads[c] += 1;
    }
    for c in 0..65 {
        let class_keys = &mut out[starts[c]..starts[c + 1]];
        if class_keys.len() > 1 {
            dd::dlsd_with(class_keys, buffer);
        }
    }
    bits.copy_from_slice(&out);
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
