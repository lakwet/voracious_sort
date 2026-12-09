// Part of the `char` macro body (`mod.rs`), included there: The entry: sort, the large arrays, the order steps of the head, the quick count, the light chain and the direct SIMD networks.
// Not a module of its own: it sees the module header of the macro
// (imports, `Key`, the engines' aliases) and the other parts.

/// Sorts `arr`: a sorting network up to `NETWORK_MAX` keys, else the chain.
pub(crate) fn sort(arr: &mut [Key]) {
    if arr.len() <= NETWORK_MAX {
        trace!("network");
        network_sort(bits_of(arr), codec, codec);
    } else {
        sort_large(arr);
    }
}

/// Arrays beyond the sorting network.
#[inline(never)]
fn sort_large(arr: &mut [Key]) {
    let n = arr.len();
    chain! {
        "merge_small" if n <= MERGE_MAX => do { merge_sort(bits_of(arr), codec, codec) };
    }
    let Some(known) = order_steps(arr) else {
        return;
    };
    // A sorted head of half the array: its tail first, then one
    // merge (the whole path).
    let head = known.ascending_prefix >= n / 2;
    if (DIRECT_MIN..=DIRECT_MAX).contains(&n) && !head && simd::available() {
        direct(arr);
        return;
    }
    chain! {
        "std_small" if n <= SMALL => do { arr.sort_unstable() };
    }
    if n <= LIGHT_MAX && !head {
        if n <= SHORT32_MAX {
            short32(arr);
            return;
        }
        // Narrow keys counted at once up to `QUICK_MAX` (text: the
        // light chain's steps cost more than the count there).
        if n <= QUICK_MAX && quick_count(arr) {
            trace!("quick_count");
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
    path(arr, known, &detect, &sort_chunk);
}

/// The order steps of the head, in one place: constant (ARM),
/// reversed, sorted, a sorted head with a short tail, few values
/// on the spread probes. `None`: the keys are sorted; else what
/// `presorted` learnt.
#[inline(always)]
fn order_steps(arr: &mut [Key]) -> Option<Unsorted> {
    let n = arr.len();
    // A constant array, in one place for every target (`constant`):
    // ARM, the XOR scan on 16 accumulators; x86 from 4M keys, long
    // blocks; x86 below, `presorted`'s equality test (faster
    // there: the long blocks 1.1-2x slower at 100-100k keys).
    if constant(arr) {
        trace!("equal_xor");
        return None;
    }
    // An array ending lower than it starts scanned descending
    // first, reversed when sorted so (as turbosort), before the
    // spread probes of `presorted` (Surface: Desc 5k-100k 1.07-1.23
    // to a tie). Below 262 144 keys only (Surface 1M: 1.20 against
    // 0.94; the probes first avoid a long failed scan there).
    // With SIMD (ARM, x86 AVX2), the 32-bit chain's rule: the
    // check fused with the reversal from 1024 keys below 262 144,
    // and in `presorted`'s probes branch from 262 144 (cold Sorted
    // desc 10k-10M: Ryzen 0.38-0.66, Haswell 0.55-0.63, Surface
    // 0.53-0.90).
    let simd = crate::v2::detectors::inspect::presorted::simd_desc();
    if simd && (1024..262_144).contains(&n) && arr[0] > arr[n - 1]
        && crate::v2::detectors::inspect::presorted::reversed_if_desc(arr)
    {
        trace!("desc_scan");
        return None;
    }
    if n < 262_144
        && arr[0] > arr[n - 1]
        && crate::v2::runs::verge::explore_forward_desc(arr, 0) == n
    {
        arr.reverse();
        trace!("desc_scan");
        return None;
    }
    // x86, ends in order: one ascending scan comparing the code
    // points as i32 (below 2^31: SSE2 has a signed compare, no
    // unsigned one), blocks of 64 pairs. Cold, Sorted text
    // 1k-10M: Ryzen 0.73-0.89, Haswell 0.65-0.90; constant arrays
    // keep `presorted`'s equality test (1.04-1.6x slower here).
    let asc_i32 = cfg!(not(target_arch = "aarch64")) && n >= 1000 && arr[0] < arr[n - 1];
    if asc_i32 {
        let prefix = asc_len_i32(bits_of(arr));
        if prefix == n {
            trace!("presorted");
            return None;
        }
        return Some(Unsorted { ascending_prefix: prefix, probes: None });
    }
    let checked = if simd && n >= 262_144 {
        crate::v2::detectors::inspect::presorted::presorted_by::<32, 3, Key>(arr)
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
    if probes && n > 128 && n <= SHORT32_MAX && few_probes(bits_of(arr)) && probe8(arr) {
        return None;
    }
    Some(known)
}

/// From `SHORT32_MAX` to this many keys, `quick_count` before the light
/// chain. Cold, text (Charset, ASCII, Latin, Digits, Hex, DNA):
/// 601-1000 keys 0.59-0.88 on the Ryzen, Haswell and Surface, 2000
/// 0.80-1.04; 5000-8192 1.16-1.24 on the Ryzen (the light chain's
/// count on 4 lanes wins there).
const QUICK_MAX: usize = 2048;

/// Counts the keys when 8 spread keys hold more than two values
/// (two: `few4` of the light chain, 1.1-3.4x faster on Yes / No)
/// within n integers, and the exact bounds too (a stack table up
/// to 256 values).
fn quick_count(arr: &mut [Key]) -> bool {
    let n = arr.len();
    let bits = bits_of(arr);
    let probe: [u32; 8] = std::array::from_fn(|i| codec(bits[i * (n / 8)]));
    let other = probe.iter().copied().find(|&v| v != probe[0]).unwrap_or(probe[0]);
    if probe.iter().all(|&v| v == probe[0] || v == other) {
        return false;
    }
    let (sl, sh) = probe.iter().fold((u32::MAX, 0u32), |(l, h), &e| (l.min(e), h.max(e)));
    if (sh - sl) as usize >= n {
        return false;
    }
    let (lo, hi) =
        bits.iter().fold((u32::MAX, 0u32), |(l, h), &b| (l.min(codec(b)), h.max(codec(b))));
    if (hi - lo) as usize >= n {
        return false;
    }
    if hi - lo < 256 {
        count_stack(bits, lo, (hi - lo) as usize + 1);
    } else {
        exact_count(bits, lo, (hi - lo) as usize + 1, codec, codec);
    }
    true
}

/// Whether at least 8 of the first 32 pairs of neighbours are equal
/// (Yes / No about 18, text about 2).
#[inline(always)]
fn repeats_near(bits: &[u32]) -> bool {
    let m = bits.len().min(33);
    bits[..m].windows(2).filter(|w| w[0] == w[1]).count() >= 8
}

/// `count_stack` beyond 4 values on 4 lanes, only `width` counters of
/// each zeroed. Cold, 100-600 keys: Yes / No 0.63-0.91, Padded 90 %
/// 0.82-0.98, Plateaus 0.86-0.97 (Ryzen, Haswell, Surface); text of
/// many values 1.03-1.18 on the Ryzen, hence `repeats_near`.
fn count_stack4(bits: &mut [u32], lo: u32, width: usize) {
    let mut t = [std::mem::MaybeUninit::<[u32; 256]>::uninit(); 4];
    for l in t.iter_mut() {
        // SAFETY: the first `width` counters of each lane are
        // zeroed here and only those are read or written.
        unsafe { (l.as_mut_ptr() as *mut u32).write_bytes(0, width) };
    }
    let p: [*mut u32; 4] = std::array::from_fn(|i| t[i].as_mut_ptr() as *mut u32);
    let off = |k: u32| (codec(k).wrapping_sub(lo) & 255) as usize;
    let (quads, tail) = bits.as_chunks::<4>();
    // SAFETY: offsets are below `width` (the keys lie in lo..lo + width).
    unsafe {
        for q in quads {
            *p[0].add(off(q[0])) += 1;
            *p[1].add(off(q[1])) += 1;
            *p[2].add(off(q[2])) += 1;
            *p[3].add(off(q[3])) += 1;
        }
        for &k in tail {
            *p[0].add(off(k)) += 1;
        }
    }
    let n = bits.len();
    let mut at = 0;
    for d in 0..width {
        // SAFETY: d < width.
        let c = unsafe {
            (*p[0].add(d) + *p[1].add(d) + *p[2].add(d) + *p[3].add(d)) as usize
        };
        if c != 0 {
            let v = codec(lo + d as u32);
            let end = at + c;
            if c <= 64 && end + 16 <= n {
                let block = [v; 16];
                let mut q = at;
                while q < end {
                    bits[q..q + 16].copy_from_slice(&block);
                    q += 16;
                }
            } else {
                bits[at..end].fill(v);
            }
            at = end;
        }
    }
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

/// The direct SIMD networks: up to 128 keys the range is checked in
/// the registers (ARM beyond 128: a min / max pass first); within n
/// values, counted instead.
fn direct(arr: &mut [Key]) {
    let n = arr.len();
    let r = if cfg!(target_arch = "aarch64") && n > 128 {
        let (lo, hi) = bits_of(arr)
            .iter()
            .fold((u32::MAX, 0u32), |(l, h), &b| (l.min(codec(b)), h.max(codec(b))));
        if ((hi - lo) as usize) < n {
            Some((lo, hi))
        } else {
            simd::sort(bits_of(arr), codec(0));
            None
        }
    } else {
        simd::sort_or_range(bits_of(arr), codec(0), n)
    };
    match r {
        None => {
            trace!("simd32_direct");
        },
        Some((lo, hi)) if hi - lo < 256 => {
            trace!("simd32_count");
            count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
        },
        Some((lo, hi)) => {
            trace!("simd32_count");
            exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, codec, codec);
        },
    }
}

/// The light chain (`SHORT32_MAX` to `LIGHT_MAX` keys): the
/// near-sorted repair when nearly all spread pairs go one way, then
/// few4, range, a dominant value, few, dense on the spread sample;
/// then the engine (no plateaus, heavy, Verge).
fn light(arr: &mut [Key], known: Unsorted) {
    let n = arr.len();
    let probes = known.probes.unwrap_or_else(|| probe_pairs(arr));
    // Nearly all pairs in one direction (30 of 32: saw teeth show
    // about 28): the near-sorted repair alone (no Verge: saw teeth
    // and runs cost 1.2-3x on the whole path).
    if (probes.ascending >= 30 || probes.descending >= 30)
        && repair_nearly_sorted(arr, known).0
    {
        trace!("light_repaired");
        return;
    }
    let sample = spread(arr);
    if few4(arr, &sample) {
        trace!("light_few4");
        return;
    }
    if detectors::range(arr, &sample) {
        trace!("light_range");
        return;
    }
    // 1 to 4 heavy values (a quarter of the sample; at most 12
    // values in its first 16 keys: Heavy 4 shows about 10, Sparse
    // 3, wide uniform keys 16) extracted, only the other keys
    // sorted. Cold, 601-5000 keys, Ryzen / Haswell / Surface:
    // Wide heavy 4 0.40-0.64, Wide sparse 0.66-0.97 (now ahead of
    // std); 300-600 keys lost (Digits CSV 1.2-2.1).
    if distinct16(&sample) <= 12 && heavy_try(arr, sample) {
        trace!("light_heavy");
        return;
    }
    // One dominant value (Sparse): the std partition (as `detect`).
    if dominant16(&sample[..16]) {
        trace!("light_dominant");
        arr.sort_unstable();
        return;
    }
    // Below 512 keys `few` only when the first 16 sample keys hold
    // at most 6 values (Heavy 4 shows about 10: few sorts its ~120
    // values at 300 keys, 1.5x slower than the DLSD).
    if (distinct16(&sample) <= 6 || n >= 512) && few_sampled(arr, &sample) {
        trace!("light_few");
        return;
    }
    // From `DENSE_MIN` keys a dense range with outliers (Int late
    // out: 2.3x slower without it at 5000 keys), on the sorted
    // sample as `detect`.
    if n >= DENSE_MIN {
        let mut sorted = sample;
        sorted.sort_unstable();
        if detectors::dense(arr, &sorted) {
            trace!("light_dense");
            return;
        }
    }
    sort_chunk(bits_of(arr), &mut Vec::new());
}
