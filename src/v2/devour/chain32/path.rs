// Part of the `chain32` macro body (`mod.rs`), included there: The detectors of the larger arrays, the engine of a chunk, the reduced LSD, and the path of ordered arrays (tails, Verge, merges).
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The detectors, on one spread sample (sorted once, only when the detectors
/// that need it in order are reached). `equal_pairs`: equal pairs among the
/// probes of the near-sorted repair.
fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
    let mut sample = spread(arr);
    chain! {
        return true;
        "few4" => try few4(arr, &sample);
        "range" => try detectors::range(arr, &sample);
        "plateaus" => try plateaus(arr, equal_pairs);
        // One dominant value among spread ones, short array: the std
        // partition settles the keys equal to its pivot in one pass.
        "dominant" if arr.len() < DENSE_MIN
            && dominant(&sample, |x, y| x == y)
            => do { arr.sort_unstable() };
        // `few_sampled` below 24 576 keys (above, FakeZipf's rare values
        // look like a tail: 1.15x slower at 30k on the Ryzen and
        // the Surface, 1.45x at 50k-100k).
        "few" => try if arr.len() < 24_576 {
            few_sampled(arr, &sample)
        } else {
            detectors::few(arr, &sample)
        };
    }
    // Heavy keys and dense ranges: the sample in order.
    if arr.len() < HEAVY_MIN
        || (arr.len() < DENSE_MIN && !may_be_heavy(&sample, |x, y| x == y))
    {
        return false;
    }
    sample.sort_unstable();
    chain! {
        return true;
        // Inlined here (char's extraction): cold Heavy 4 10k-10M
        // Ryzen 0.90-0.97, Haswell 0.91-1.0, Surface neutral.
        "heavy" => try heavy_sorted_inline(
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
fn sort_chunk(bits: &mut [u32], _: &mut Vec<std::mem::MaybeUninit<u32>>) {
    let n = bits.len();
    if REDUCED_KEYS.contains(&n) && reduced_lsd(bits) {
        trace!("reduced_lsd");
        return;
    }
    if profile::chunk_engine(bits) {
        return;
    }
    if n >= profile::roller_min() {
        trace!("roller_profile");
        ro_eng::roller(bits);
        return;
    }
    // Below `DLSD_MAX` keys the DLSD, except: a global trend under
    // local noise (timestamps with jitter: spread keys in order,
    // neighbours not), the DLSD 1.3-1.9x slower there (Surface
    // 20k-200k): the LSD (composite keys: the DLSD's sample).
    // Beyond the cache, the rollercoaster only on ordered keys (the
    // MSD pass then writes in few sequential streams; random keys go
    // 15 to 45 % faster through the LSD from 30M to 1G).
    if (4096..DLSD_MAX).contains(&n) && globally_ordered(bits) && !locally_ordered(bits)
    {
        trace!("lsd_trend");
        ls_eng::lsd(bits);
    } else if n < DLSD_MAX {
        trace!("dlsd");
        if n <= 2048 {
            small_dlsd(bits);
        } else {
            st_eng::dlsd(bits);
        }
    } else if n >= roller_min() && (locally_ordered(bits) || globally_ordered(bits)) {
        trace!("roller");
        ro_eng::roller(bits);
    } else if big_to_dlsd(bits) {
        trace!("big_dlsd");
    } else if st_eng::packed_big(bits) {
        trace!("pack_big");
    } else {
        trace!("lsd");
        ls_eng::lsd(bits);
    }
}

/// The reduced-buffer LSD (`engines::lsd::reduced`) when the encoded
/// keys span 17 to `REDUCED_BITS` bits and are not dense (a span of
/// at least 2n: Int 0..n and EightDup stay with the DLSD, 1.4-3.7x
/// faster there); not on older Intel cores (L2 of 256 KiB:
/// Haswell Timestamps 50k 1.06-1.18); not for 64-bit keys narrowed
/// to 32 bits (`narrow64::narrowed`). 16 spread keys decline
/// first: their span is at most the true span, so a decline only
/// gives up a gain; the full read is lost only when outliers
/// widen the span past the limit.
fn reduced_lsd(bits: &mut [u32]) -> bool {
    let n = bits.len();
    if crate::v2::cache::old_intel() || crate::v2::devour::narrow64::narrowed() {
        return false;
    }
    let step = n / 16;
    let (mut lo, mut hi) = (u32::MAX, 0u32);
    for i in 0..16 {
        let k = codec(bits[i * step]);
        lo = lo.min(k);
        hi = hi.max(k);
    }
    let fits = |s: u32| s >> REDUCED_BITS == 0 && s as usize >= 2 * n;
    if !fits(hi - lo) {
        return false;
    }
    let (min, max) =
        bits.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(codec(k)), h.max(codec(k))));
    if !fits(max - min) {
        return false;
    }
    bits.iter_mut().for_each(|k| *k = codec(*k));
    crate::v2::engines::lsd::reduced::sort_span(bits, min, max - min);
    bits.iter_mut().for_each(|k| *k = codec(*k));
    true
}

/// The radix path (as `decide::path`); the first matching rule wins.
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
        "tail_first" if tail_first(n, p) => do { tail_then_merge(arr, p, detect, sort) };
    }
    let simd_rule = merge::simd_rule_applies::<Key>(n);
    let random_runs = !simd_rule && starts_with_random_runs(arr, p);
    let (sorted, equal_pairs) = if random_runs {
        (false, known.probes.map_or(0, |p| p.equal()))
    } else {
        repair_nearly_sorted_with::<_, { profile::REPAIR_LOCAL }>(arr, known)
    };
    if random_runs {
        trace!("random_runs");
    }
    chain! {
        "repaired" if sorted => do {};
        _ => try detect(arr, equal_pairs);
        "no_verge" if random_runs || can_skip_verge(arr) => do { sort(arr) };
    }
    verge(arr, simd_rule, sort);
}

/// A sorted head `arr[..p]` of at least half the array: a short
/// tail (Front, Middle) sorted, then each of its keys inserted into
/// the sorted head (binary search and one block move, no
/// allocation, as blazing's repair); a longer one through the path
/// (or the engine), then one merge.
fn tail_then_merge(
    arr: &mut [Key],
    p: usize,
    detect: &dyn Fn(&mut [Key], usize) -> bool,
    sort: &dyn Fn(&mut [Key]),
) {
    let n = arr.len();
    let tail = &mut arr[p..];
    if tail.len() <= TAIL_INSERT_MAX {
        if presorted(tail).is_err() {
            tail.sort_unstable();
        }
        insert_tail(arr, p);
        return;
    }
    if tail.len() >= TAIL_PATH_MIN {
        path(tail, Unsorted::default(), detect, sort);
    } else if presorted(tail).is_err() {
        sort(tail);
    }
    merge_runs(arr, &mut vec![0, p, n]);
}

/// Verge: long sorted runs kept, the unsorted chunks recorded and
/// sorted, then the runs merged (SIMD merges up to a few levels),
/// or the whole array sorted when the merges look unpredictable.
fn verge(arr: &mut [Key], simd_rule: bool, sort: &dyn Fn(&mut [Key])) {
    // Verge: the unsorted chunks are recorded, sorted after the merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
        std::cell::RefCell::new(Vec::new());
    let mut separators =
        verge_sort_preprocessing_runs(arr, 8, &|chunk: &mut [Key], _| {
            let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<Key>();
            chunks.borrow_mut().push((start, chunk.len()));
        });
    let chunks = chunks.into_inner();
    // SIMD merges: merging beats the radix sort up to a few merge levels.
    let segments = separators.len().saturating_sub(1);
    let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
    let max_levels = if crate::v2::runs::verge::short_runs_on() { 6 } else { merge::SIMD_LEVELS };
    let simd_merge = simd_rule && levels <= max_levels;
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
