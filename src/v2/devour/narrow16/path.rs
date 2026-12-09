// Part of the `narrow16!` macro body (`mod.rs`), included there: The path of ordered arrays: the engine of a chunk, Verge, the merges of runs and of pipe organs, the tail-first decision.
// Not a module of its own: it sees the header of the macro (imports, `K`,
// `F`, `enc16`) and the other parts.

/// The engine of one chunk (the whole array, or a gap between Verge's runs).
#[inline(always)]
fn sort_chunk(bits: &mut [u16], _: &mut Vec<MaybeUninit<u16>>) {
    // Two byte passes at most, always.
    trace!("lsd");
    // The domain count from 65 536 keys (one key per counter): 7-9 %
    // faster at 100k (Zen 2, Haswell, Surface).
    if bits.len() >= 1 << 16 {
        domain_count16(bits);
    } else if bits.len() <= NETWORK_MAX {
        // Short chunks: our small engines.
        network_sort(bits, enc16, enc16);
    } else if bits.len() <= MERGE_MAX {
        merge_sort(bits, enc16, enc16);
    } else if bits.len() <= short_lsd_max() {
        crate::v2::engines::lsd::short16::lsd_short::<F>(bits);
    } else if narrow_counters() {
        lsd16_mode::<false>(bits);
    } else {
        lsd16_mode::<true>(bits);
    }
}

/// Up to this size the short LSD (`short16`: one counting table unless
/// neighbours share their high byte, less fixed cost): Zen 2 from 300 to
/// 1000 keys 5-13 % faster on the random-like distributions, won in all 6
/// code placements, nothing lost; Surface below 700 keys (beyond, this
/// LSD's two tables are faster on repeated keys); Haswell neutral.
#[inline(always)]
fn short_lsd_max() -> usize { if cfg!(target_arch = "aarch64") { 600 } else { 1024 } }

/// Directions of 32 spread adjacent pairs (copy of `probe_pairs`, without a
/// branch: random keys mispredicted half of them, ~50 ns at 1100 keys on
/// Zen 2).
fn probe_pairs16(arr: &[u16]) -> crate::v2::detectors::inspect::presorted::Probes {
    let step = (arr.len() - 1) / 32;
    let (mut ascending, mut descending) = (0, 0);
    for k in 0..32 {
        let (a, b) = (ord(arr[k * step]), ord(arr[k * step + 1]));
        ascending += (a < b) as usize;
        descending += (a > b) as usize;
    }
    crate::v2::detectors::inspect::presorted::Probes { ascending, descending }
}

/// No monotone run of n / log2 n keys (copy of `can_skip_verge`, each grid
/// window checked without a branch per pair: random keys mispredicted
/// them, ~150 ns at 5000 keys on Zen 2).
fn can_skip_verge16(arr: &[u16]) -> bool {
    const PROBE: usize = 8;
    let n = arr.len();
    let step = crate::v2::runs::verge::compute_big_enough_run(n) / 2;
    if step <= PROBE {
        return false;
    }
    let mut p = 0;
    let mut monotone = false;
    while p + PROBE < n {
        let w = &arr[p..=p + PROBE];
        let (mut up, mut down) = (true, true);
        for i in 0..PROBE {
            up &= ord(w[i]) <= ord(w[i + 1]);
            down &= ord(w[i]) >= ord(w[i + 1]);
        }
        monotone |= up | down;
        p += step;
    }
    !monotone
}

/// Two sorted runs `[..mid]` and `[mid..]` merged without the keys already
/// in place: the head of the first run not above the second's first key,
/// the tail of the second not below the first's last key (Desc Saw at 70k:
/// a run of 4464 keys and one of 65 536, of which 61 072 stay put; blazing
/// 2 times faster).
fn merge_two_trimmed(arr: &mut [u16], mid: usize) {
    let (first, last) = (ord(arr[mid]), ord(arr[mid - 1]));
    if last <= first {
        return;
    }
    let lo = arr[..mid].partition_point(|&x| ord(x) <= first);
    let hi = mid + arr[mid..].partition_point(|&x| ord(x) < last);
    merge_runs(keys_of(&mut arr[lo..hi]), &mut vec![0, mid - lo, hi - lo]);
}

/// The radix path (copy of `decide::path`); the first matching
/// rule wins.
fn path(
    arr: &mut [u16],
    known: Unsorted,
    detect: &dyn Fn(&mut [u16], usize) -> bool,
    sort: &dyn Fn(&mut [u16]),
) {
    let n = arr.len();
    let p = known.ascending_prefix;
    chain! {
        // A sorted prefix of at least half the array: the tail alone goes
        // through the path, then one merge. A short tail: sorted (or
        // reversed) as it is, else the engine.
        "pipe" if pipe_direct() && tail_first(n, p) && pipe_merge(arr, p) => do {};
        "tail_first" if tail_first(n, p) => do {
            let tail = &mut arr[p..];
            if tail.len() >= TAIL_PATH_MIN {
                path(tail, Unsorted::default(), detect, sort);
            } else if presorted(keys_of(tail)).is_err() {
                sort(tail);
            }
            merge_runs(keys_of(arr), &mut vec![0, p, n]);
        };
    }
    let simd_rule = merge::simd_rule_applies::<K>(n);
    let random_runs = !simd_rule && starts_with_random_runs(&*keys_of(arr), p);
    let mut known = known;
    if known.probes.is_none() {
        known.probes = Some(probe_pairs16(arr));
    }
    // Mostly descending probes: no repair (it reverses the whole array,
    // inserts, gives up, and Verge redoes the work: Desc Saw at 70-100k
    // 0.24-0.45 to 0.14-0.39 ns per key on the Surface, = blazing; neutral
    // on Zen 2).
    let mostly_descending = known.probes.is_some_and(|p| {
        p.ascending <= 8 && (p.descending > p.ascending || (p.descending == p.ascending && ord(arr[0]) > ord(arr[n - 1])))
    });
    let (sorted, equal_pairs) = if random_runs || mostly_descending {
        (false, known.probes.map_or(0, |p| p.equal()))
    } else {
        repair_nearly_sorted(keys_of(arr), known)
    };
    if random_runs {
        trace!("random_runs");
    }
    chain! {
        "repaired" if sorted => do {};
        _ => try detect(arr, equal_pairs);
        "no_verge" if small_chain(n)
            || random_runs
            || can_skip_verge16(arr) => do {
            sort(arr)
        };
    }
    // Verge: the unsorted chunks are recorded, sorted after the merge rule.
    let base = arr.as_ptr() as usize;
    let chunks: std::cell::RefCell<Vec<(usize, usize)>> = std::cell::RefCell::new(Vec::new());
    let mut separators =
        verge_sort_preprocessing_fast::<_, false>(keys_of(arr), &|chunk: &mut [K]| {
            let start = (chunk.as_ptr() as usize - base) / std::mem::size_of::<K>();
            chunks.borrow_mut().push((start, chunk.len()));
        });
    let chunks = chunks.into_inner();
    // SIMD merges: merging beats the radix sort up to a few merge levels.
    let segments = separators.len().saturating_sub(1);
    let levels = (usize::BITS - segments.saturating_sub(1).leading_zeros()) as usize;
    let simd_merge = simd_rule && levels <= merge::SIMD_LEVELS;
    let unpredictable = merges_unpredictable(&*keys_of(arr), &separators, &chunks, levels);
    let sort_chunks = |arr: &mut [u16]| {
        for &(start, len) in chunks.iter() {
            sort(&mut arr[start..start + len]);
        }
    };
    chain! {
        "verge_whole" if unpredictable && !simd_merge => do { sort(arr) };
        "verge_simd_merge" if unpredictable => do {
            sort_chunks(arr);
            merge::merge_runs_simd(keys_of(arr), &mut separators);
        };
        "verge_merge" => do {
            sort_chunks(arr);
            if separators.len() == 3 {
                merge_two_trimmed(arr, separators[1]);
            } else {
                merge_runs(keys_of(arr), &mut separators);
            }
        };
    }
}

/// The direct merge of `pipe_merge` on x86 (Zen 2: Pipe organ 10-25 %
/// faster below 1000 keys, 2 % beyond); ARM keeps the vector merges of
/// `merge_runs` (3 times faster there).
#[inline(always)]
fn pipe_direct() -> bool { cfg!(not(target_arch = "aarch64")) }

/// An ascending run of `p` keys followed by a
/// descending one to the end (Pipe organ): merged straight into a buffer,
/// the descending run read from its end (no reversal), from both ends at
/// once (smallest keys from the front, largest from the back: two
/// independent chains), then copied back. `false`, nothing changed, when
/// the tail is not descending.
fn pipe_merge(arr: &mut [u16], p: usize) -> bool {
    let n = arr.len();
    if p == 0 || p >= n || scan16::<true>(&arr[p..]) != n - p {
        return false;
    }
    let mut buf: Vec<MaybeUninit<u16>> = Vec::with_capacity(n);
    // SAFETY: MaybeUninit needs no initialization; every slot is written
    // below before the copy back.
    unsafe { buf.set_len(n) };
    let (a, b) = arr.split_at(p);
    // Front: a[i] ascending, b[j] descending read from its end.
    let (mut i, mut j) = (0usize, b.len());
    // Back: a[ie - 1] its largest left, b[jb] the largest left of b.
    let (mut ie, mut jb) = (a.len(), 0usize);
    let half = n / 2;
    let (ap, bp, out) = (a.as_ptr(), b.as_ptr(), buf.as_mut_ptr() as *mut u16);
    let (al, bl) = (a.len(), b.len());
    // Compared as order keys (`ord`), written back as bits (`^ F`).
    // SAFETY: each read is guarded by its index test (i < al, j > 0,
    // ie > 0, jb < bl); k < half and n - 1 - k >= half, both below n.
    unsafe {
        for k in 0..half {
            let x = if i < al { ord(*ap.add(i)) } else { u16::MAX };
            let y = if j > 0 { ord(*bp.add(j - 1)) } else { u16::MAX };
            let take_a = x <= y;
            *out.add(k) = (if take_a { x } else { y }) ^ F;
            i += take_a as usize;
            j -= (!take_a) as usize;
            let xa = if ie > 0 { ord(*ap.add(ie - 1)) } else { 0 };
            let yb = if jb < bl { ord(*bp.add(jb)) } else { 0 };
            let take_ab = xa > yb;
            *out.add(n - 1 - k) = (if take_ab { xa } else { yb }) ^ F;
            ie -= take_ab as usize;
            jb += (!take_ab) as usize;
        }
    }
    if n % 2 == 1 {
        let x = if i < al { ord(a[i]) } else { u16::MAX };
        let y = if j > 0 { ord(b[j - 1]) } else { u16::MAX };
        // SAFETY: half < n.
        unsafe { *out.add(half) = x.min(y) ^ F };
    }
    // SAFETY: the n slots of `buf` are written; `buf` and `arr` are distinct.
    unsafe { std::ptr::copy_nonoverlapping(out, arr.as_mut_ptr(), n) };
    true
}

/// Tails from this length go through the whole path (repair, detectors);
/// shorter ones go to the engine.
const TAIL_PATH_MIN: usize = 4096;

/// A sorted prefix of `p` keys out of `n`: the tail-first path.
fn tail_first(n: usize, p: usize) -> bool { p >= n / 2 && p < n }
