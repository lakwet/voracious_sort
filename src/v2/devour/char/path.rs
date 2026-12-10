// Part of the `char` macro body (`mod.rs`), included there: The detectors of the larger arrays, the engine of a chunk, the range first, and the path of ordered arrays (tails, Verge, merges).
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The detectors, on one spread sample (sorted once, only when the detectors
/// that need it in order are reached).
fn detect(arr: &mut [Key]) -> bool {
    let mut sample = spread(arr);
    chain! {
        return true;
        "few4" => try few4(arr, &sample);
        "range" => try detectors::range(arr, &sample);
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
    // Below `DLSD_MAX` keys the DLSD, except: a global trend under
    // local noise (timestamps with jitter: spread keys in order,
    // neighbours not), the DLSD 1.3-1.9x slower there (Surface
    // 20k-200k): the LSD (composite keys: the DLSD's sample).
    // Beyond the cache, the rollercoaster only on ordered keys (the
    // MSD pass then writes in few sequential streams; random keys go
    // 15 to 45 % faster through the LSD from 30M to 1G).
    if (4096..DLSD_MAX).contains(&n) && globally_ordered(bits) && !locally_ordered(bits)
    {
        // x86: through the half buffer too (Ryzen cold, Wide jitter
        // 16k-50k 0.61-0.78, 100k-200k 0.93-0.95; Surface 1.11-1.20
        // at 100k-200k: ARM keeps the LSD).
        if cfg!(not(target_arch = "aarch64")) && n >= HALF_MIN {
            trace!("lsd_trend_half");
            super::half_buffer_lsd(bits);
            return;
        }
        trace!("lsd_trend");
        ls_eng::lsd(bits);
    } else if (HALF_MIN..DLSD_MAX).contains(&n) {
        trace!("half_lsd");
        super::half_buffer_lsd(bits);
    } else if n < DLSD_MAX {
        trace!("dlsd");
        st_eng::dlsd(bits);
    } else if n >= roller_min() && (locally_ordered(bits) || globally_ordered(bits)) {
        trace!("roller");
        ro_eng::roller(bits);
    } else if half_up_to(n) && !arm_trend(bits) {
        trace!("half_lsd");
        super::half_buffer_lsd(bits);
    } else if big_to_dlsd(bits) {
        trace!("big_dlsd");
    } else {
        trace!("lsd");
        ls_eng::lsd(bits);
    }
}

/// The narrow-range count on the spread sample, before the repair,
/// when the sample holds more than two values within fewer than n
/// integers.
#[inline(always)]
fn range_first(arr: &mut [Key]) -> bool {
    let sample = spread(arr);
    // One or two values: `few4` (two tests per key) beats the count
    // (Yes / No).
    let first = sample[0];
    let second = sample.iter().copied().find(|&v| v != first).unwrap_or(first);
    if sample.iter().all(|&v| v == first || v == second) {
        return false;
    }
    // A sample spanning n values or more: no full read for a count
    // that would fail or lose (Wide pipe organ 1.04-1.37 on the Ryzen
    // with it: its repair is a reversal).
    let (lo, hi) = sample.iter().fold((u32::MAX, 0), |(l, h), &v| {
        let e = codec(v as u32);
        (l.min(e), h.max(e))
    });
    if (hi - lo) as usize >= arr.len() {
        return false;
    }
    // A sample within one block of 256 values (text): the keys counted
    // on their low byte (`byte_count`), unless they come in long runs
    // of one value (Plateaus, Near sorted: the run count) or one value
    // dominates the sample (Padded: the window count). Cold, text
    // 10k-1M: Ryzen 0.92-0.97, Haswell 0.78-0.82, Surface 0.56-0.97;
    // Late emoji (one late outlier) 0.26-0.40.
    if (lo >> 8) == (hi >> 8)
        && !super::runs_of_equal(bits_of(arr))
        && !dominant(&sample, |x, y| x == y)
        && super::byte_count(bits_of(arr), lo & !255)
    {
        trace!("byte_count");
        return true;
    }
    // One value dominating wide keys (Wide sparse): extracted at once
    // (one pass sets the other keys aside, only those sorted); one
    // counter would take 90 % of the increments, each waiting on the
    // previous one (Surface 10M 0.28 of the count). Narrow keys
    // (Padded) stay counted (x86: extracted 1.4-1.7x slower).
    if (hi - lo) as usize >= 1 << 16
        && arr.len() >= HEAVY_MIN
        && dominant(&sample, |x, y| x == y)
        && heavy_try(arr, sample)
    {
        trace!("dominant_heavy");
        return true;
    }
    // No count whose table leaves the L2, unless one value dominates
    // the sample (Wide sparse: counted well anyway). Wide keys at
    // 10M span 1.1M integers (a 4.4 MB table): Wide pipe organ 10M
    // 0.47-0.55 on the Ryzen / Haswell; the Surface's 12 MB L2 keeps
    // its tables, the rule never fires there.
    if (hi - lo) as usize * 4 > crate::v2::cache::l2_bytes()
        && !dominant(&sample, |x, y| x == y)
    {
        return false;
    }
    detectors::range(arr, &sample)
}

/// The radix path (as `decide::path`); the first matching rule wins.
fn path(
    arr: &mut [Key],
    known: Unsorted,
    detect: &dyn Fn(&mut [Key]) -> bool,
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
    // A narrow range counted before the near-sorted repair: text
    // nearly sorted costs more repaired than counted, or the repair
    // fails after its tries (Near sorted 2k-600k cold: Ryzen
    // 0.39-0.66, Surface 0.35-0.56; Plateaus 0.85-0.96). Wide keys
    // fail on the sample at once.
    if range_first(arr) {
        trace!("range_first");
        return;
    }
    let (sorted, _) = repair_nearly_sorted(arr, known);
    chain! {
        "repaired" if sorted => do {};
        _ => try detect(arr);
        "no_verge" if can_skip_verge(arr) => do { sort(arr) };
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
    detect: &dyn Fn(&mut [Key]) -> bool,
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
        // The tail scanned first: a descending one (Wide pipe organ)
        // reversed at once, not counted (Surface 5M-30M: 0.14-0.16).
        if let Err(known) = presorted(tail) {
            path(tail, known, detect, sort);
        }
    } else if presorted(tail).is_err() {
        sort(tail);
    }
    merge_runs(arr, &mut vec![0, p, n]);
}

/// Verge: long sorted runs kept, the unsorted chunks recorded and
/// sorted, then the runs merged (SIMD merges up to a few levels
/// when the merges look unpredictable).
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
    let unpredictable =
        simd_merge && merges_unpredictable(arr, &separators, &chunks, levels);
    let sort_chunks = |arr: &mut [Key]| {
        for &(start, len) in chunks.iter() {
            sort(&mut arr[start..start + len]);
        }
    };
    chain! {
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
