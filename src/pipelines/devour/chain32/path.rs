// Part of the `chain32` macro body (`mod.rs`), included there: The engine of a chunk (its choice)
// and the path of ordered arrays (tails, Verge, merges).
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// The engine of one chunk (the whole array, or a gap between Verge's runs).
#[inline(always)]
fn sort_chunk(bits: &mut [u32], _: &mut Vec<std::mem::MaybeUninit<u32>>) {
    let n = bits.len();
    if profile::BLOCKS && n >= blocks_from() {
        trace!("pantagruel");
        // SAFETY: `Key` is `u32`, or `i32`, whose bits these are; same borrow.
        let keys = unsafe { &mut *(bits as *mut [u32] as *mut [Key]) };
        crate::engines::pantagruel::sort(keys, crate::cache::bucket_bytes());
        return;
    }
    if crate::engines::vquick::available() && !(TWO_DIGITS.contains(&n) && two_digits(bits)) {
        trace!("vquick");
        crate::engines::vquick::sort(bits, codec(0));
        return;
    }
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
        if n <= SMALL_DLSD_MAX {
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

/// Where the integers go to the split by blocks (`pantagruel`).
fn blocks_from() -> usize {
    use crate::cache::{large_pages, largest_bytes, small_l2};
    crate::engines::pantagruel::from_32(largest_bytes(), small_l2(), large_pages())
}

/// Whether two digits seem to hold all that tells `bits` apart, on a sample of them: at most
/// `REDUCED_BITS` of the bits differ from one key to another, or the keys lie within as many. A
/// key that the sample misses costs passes of the radix sort, nothing else.
#[inline(never)]
pub(crate) fn two_digits(bits: &[u32]) -> bool {
    const SAMPLE: usize = 64;
    if bits.is_empty() {
        return true;
    }
    let keys = (0..SAMPLE).map(|i| bits[spread_at(i, bits.len())]);
    let (mut or, mut and, mut lo, mut hi) = (0, u32::MAX, u32::MAX, 0);
    for b in keys {
        let key = b ^ codec(0);
        (or, and, lo, hi) = (or | b, and & b, key.min(lo), key.max(hi));
    }
    (or & !and).count_ones() <= REDUCED_BITS || hi - lo < 1 << REDUCED_BITS
}

/// The radix path (as `pipelines::path`); the first matching rule wins. `crowd`: whether
/// `sort` is a sort on several threads that leaves less for this one to repair
/// (`sort_before_crowd`), the most levels of runs merged here.
fn path(
    arr: &mut [Key],
    known: Unsorted,
    detect: &dyn Fn(&mut [Key], usize) -> bool,
    crowd: (bool, usize),
    sort: &dyn Fn(&mut [Key]),
) {
    let n = arr.len();
    let p = known.ascending_prefix;
    chain! {
        // A sorted prefix of at least half the array: the tail alone goes
        // through the path, then one merge. A short tail: sorted (or
        // reversed) as it is, else the engine.
        "tail_first" if tail_first(n, p) => do { tail_then_merge(arr, p, detect, crowd, sort) };
    }
    let simd_rule = merge::simd_rule_applies::<Key>(n);
    let random_runs = !simd_rule && starts_with_random_runs(arr, p);
    let (sorted, equal_pairs) = if random_runs {
        (false, known.probes.map_or(0, |p| p.equal()))
    } else if crowd.0 {
        // Local noise put right in place takes one thread up to 7 ns per key (f32).
        repair_nearly_sorted_with::<_, false>(arr, known)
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
    verge(arr, simd_rule, crowd.1, sort);
}

/// A sorted head `arr[..p]` of at least half the array: a short
/// tail (Front, Middle) sorted, then each of its keys inserted into
/// the sorted head (binary search and one block move, no
/// allocation); a longer one through the path
/// (or the engine), then one merge.
fn tail_then_merge(
    arr: &mut [Key],
    p: usize,
    detect: &dyn Fn(&mut [Key], usize) -> bool,
    crowd: (bool, usize),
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
        path(tail, Unsorted::default(), detect, crowd, sort);
    } else if presorted(tail).is_err() {
        sort(tail);
    }
    merge_runs(arr, &mut vec![0, p, n]);
}

/// Verge: long sorted runs kept, the unsorted chunks recorded and
/// sorted, then the runs merged (SIMD merges up to a few levels),
/// or the whole array sorted when the merges look unpredictable, or take more than `most`
/// levels.
fn verge(arr: &mut [Key], simd_rule: bool, most: usize, sort: &dyn Fn(&mut [Key])) {
    // Verge: the unsorted chunks are recorded, sorted after the merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> =
        std::cell::RefCell::new(Vec::new());
    let mut separators =
        verge_sort_preprocessing_runs(arr, &|chunk: &mut [Key]| {
            let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<Key>();
            chunks.borrow_mut().push((start, chunk.len()));
        });
    let chunks = chunks.into_inner();
    // SIMD merges: merging beats the radix sort up to a few merge levels.
    let segments = separators.len().saturating_sub(1);
    let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
    let max_levels = if crate::detectors::verge::short_runs_on() { 6 } else { merge::SIMD_LEVELS };
    let simd_merge = simd_rule && levels <= max_levels;
    let unpredictable = merges_unpredictable(arr, &separators, &chunks, levels);
    let sort_chunks = |arr: &mut [Key]| {
        for &(start, len) in chunks.iter() {
            sort(&mut arr[start..start + len]);
        }
    };
    chain! {
        "verge_whole" if levels > most
            || (unpredictable && !simd_merge) => do { sort(arr) };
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
