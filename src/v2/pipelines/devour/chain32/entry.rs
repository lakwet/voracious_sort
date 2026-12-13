// Part of the `chain32` macro body (`mod.rs`), included there: The entry: sort, the large arrays, the dev steps, the order steps of the head, the light chain and its gate of `few`.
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
    // The type's own steps after the order steps (f32: signed
    // zeros, integer values, the split by sign).
    if profile::hook(arr) {
        return;
    }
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
        #[cfg(feature = "ab")]
        if crate::v2::pipelines::devour::AB_LIGHT_SHARED.load(std::sync::atomic::Ordering::Relaxed)
        {
            if light_shared(arr, known) {
                return;
            }
        } else if let Some(known) = light_known(arr, known) {
            light(arr, known);
            return;
        }
        #[cfg(not(feature = "ab"))]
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

/// Dev only (feature `ab`): one test of the chain alone on `arr`
/// (the cost inventory of the detectors: each timed on inputs
/// where it does not fire); a test that fires may sort `arr`.
#[cfg(feature = "ab")]
pub(crate) fn ab_step(step: &str, arr: &mut [Key]) {
    use std::hint::black_box;
    match step {
        "eqxor" => {
            black_box(all_equal_xor(bits_of(arr)));
        },
        "presorted" => {
            black_box(presorted(arr).is_ok());
        },
        "order" => {
            black_box(order_steps(arr).is_some());
        },
        "scan" => {
            black_box(short_scan(bits_of(arr)));
        },
        "probe8" => {
            black_box(probe8(arr));
        },
        "pairs" => {
            black_box(probe_pairs(arr).ascending);
        },
        "spread" => {
            black_box(spread(arr));
        },
        "few4" => {
            let sample = spread(arr);
            black_box(few4(arr, &sample));
        },
        "range" => {
            let sample = spread(arr);
            black_box(detectors::range(arr, &sample));
        },
        "few" => {
            let sample = spread(arr);
            black_box(distinct16(&sample) <= 6 && few_sampled(arr, &sample));
        },
        // `few_sampled` as the light chain calls it from 512 keys
        // (no distinct16 gate).
        "fewalways" => {
            let sample = spread(arr);
            black_box(few_sampled(arr, &sample));
        },
        "dominant16" => {
            let sample = spread(arr);
            black_box(dominant16(&sample[..16]));
        },
        // The spread sample's statistics, printed (choosing the
        // network / DLSD switch from data): distinct values, distinct
        // high halves, distinct top bytes, span bits, sorted-sample
        // gaps above the mean span.
        "sstat" => {
            let s = spread(arr);
            // SAFETY: the 32-bit key types are plain 32-bit integers.
            let raw = unsafe {
                std::slice::from_raw_parts(s.as_ptr().cast::<u32>(), s.len())
            };
            let mut e: Vec<u32> = raw.iter().map(|&b| codec(b)).collect();
            e.sort_unstable();
            let distinct = |f: &dyn Fn(u32) -> u32| {
                let mut v: Vec<u32> = e.iter().map(|&x| f(x)).collect();
                v.dedup();
                v.len()
            };
            let span = e[e.len() - 1] - e[0];
            let mean = span / (e.len() as u32 - 1).max(1);
            let big_gaps = e.windows(2).filter(|w| w[1] - w[0] > 4 * mean.max(1)).count();
            eprintln!(
                "SSTAT {} distinct {} hi16 {} top8 {} spanbits {} biggaps {}",
                arr.len(),
                distinct(&|x| x),
                distinct(&|x| x >> 16),
                distinct(&|x| x >> 24),
                32 - span.leading_zeros(),
                big_gaps
            );
            black_box(&e);
        },
        // The two small-array engines alone (they sort): the
        // direct SIMD networks, and `short32` (its switches as
        // the profile sets).
        "direct" => direct(arr),
        "short32" => short32(arr),
        "lightall" => {
            // The light chain's tests without the sort at the end.
            let sample = spread(arr);
            black_box(probe_pairs(arr).ascending);
            black_box(few4(arr, &sample));
            black_box(detectors::range(arr, &sample));
            black_box(dominant16(&sample[..16]));
            black_box(few_sampled(arr, &sample));
        },
        _ => {},
    }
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
    // An array ending lower than it starts scanned descending
    // first, reversed when sorted so (as turbosort), before the
    // spread probes of `presorted` (Surface: Desc 5k-100k 1.07-1.23
    // to a tie). Below 262 144 keys only (Surface 1M: 1.20 against
    // 0.94; the probes first avoid a long failed scan there).
    // With SIMD (ARM, x86 AVX2) the check fused with the reversal,
    // in one pass: from `SIMD_DESC_MIN` keys below 262 144 (cold
    // Desc 1k-100k: Ryzen 0.53-0.77, Haswell 0.52-0.80, Surface
    // 0.74-0.94), and in `presorted`'s probes branch from 262 144
    // (0.43-0.73).
    let simd = crate::v2::detectors::inspect::presorted::simd_desc();
    if n < 262_144 && arr[0] > arr[n - 1] {
        if simd && n >= SIMD_DESC_MIN {
            if crate::v2::detectors::inspect::presorted::reversed_if_desc(arr) {
                trace!("desc_scan");
                return None;
            }
        } else if crate::v2::detectors::verge::explore_forward_desc(arr, 0) == n {
            arr.reverse();
            trace!("desc_scan");
            return None;
        }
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

/// Dev only (feature `ab`): 16 spread keys span less than the counting
/// limit (one counter per `RANGE_KEYS_PER_COUNTER` keys): wide keys (Almost
/// Asc: the early sample and tests cost 4-6 % there) skip the early range.
#[cfg(feature = "ab")]
fn narrow16(arr: &[Key]) -> bool {
    use crate::v2::detectors::special::{RANGE_KEYS_PER_COUNTER, RANGE_MAX};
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

/// The light chain (`SHORT32_MAX` to `LIGHT_MAX` keys): the
/// near-sorted repair when nearly all spread pairs go one way, then
/// few4, range, a dominant value, few, dense on the spread sample;
/// then the engine (no plateaus, heavy, Verge).
fn light(arr: &mut [Key], known: Unsorted) {
    let n = arr.len();
    // Dev only (feature `ab`, `AB_LIGHT_RANGE_FIRST`, 2.1.10 trial): few4 and a
    // narrow range before the near-sorted repair (saw teeth: the repair is
    // tried and fails, 0.11-0.17 ns per key at 1000 keys, then the range;
    // few4 first as in the chain: Binary counted as a range 1.4-1.6x slower).
    #[allow(unused_mut)]
    let mut early = None;
    #[cfg(feature = "ab")]
    if crate::v2::pipelines::devour::AB_LIGHT_RANGE_FIRST.load(std::sync::atomic::Ordering::Relaxed)
        && narrow16(arr)
    {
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
    if few_gate(n, distinct16(&sample)) && few_sampled(arr, &sample) {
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
    if profile::small_engine(bits_of(arr)) {
        return;
    }
    sort_chunk(bits_of(arr), &mut Vec::new());
}

/// Dev only (feature `ab`, `AB_LIGHT_SHARED`, 2.1.10 trial): `light_known` and
/// `light` with their reads shared: one scattered read gives the spread
/// sample and the 32 spread pairs (at the sample's first 32 positions); the
/// sample's bounds read once (the early range test and `range_by`); the
/// first 16 sample keys sorted once give `few`'s gate and the dominant
/// value. The early few4 / range of `AB_LIGHT_RANGE_FIRST` included (the
/// latest version). `false`: the whole path.
#[cfg(feature = "ab")]
fn light_shared(arr: &mut [Key], known: Unsorted) -> bool {
    use crate::v2::detectors::inspect::presorted::Probes;
    use crate::v2::detectors::special::{RANGE_KEYS_PER_COUNTER, RANGE_MAX, SAMPLE};
    let n = arr.len();
    let at = |i: usize| ((((i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize;
    let mut sample = [arr[0]; SAMPLE];
    let (mut ascending, mut descending) = (0, 0);
    for (i, slot) in sample.iter_mut().enumerate() {
        let p = at(i);
        *slot = arr[p];
        if i < 32 {
            let q = (p + 1).min(n - 1);
            ascending += (arr[p] < arr[q]) as usize;
            descending += (arr[p] > arr[q]) as usize;
        }
    }
    let probes = known.probes.unwrap_or(Probes { ascending, descending });
    let runs = cfg!(not(target_arch = "aarch64")) && n >= 4096 && probes.ascending >= 30;
    if (n >= 2000 && probes.equal() >= 24) || runs {
        return false;
    }
    let known = Unsorted { probes: Some(probes), ..known };
    let b = detectors::sample_bounds(arr[0], &sample);
    let limit = RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER);
    let narrow = ((b.hi as i128 - b.lo as i128) as usize) < limit;
    if narrow {
        if few4(arr, &sample) {
            trace!("light_few4_first");
            return true;
        }
        if detectors::range_by(arr, &sample, Some(&b)) {
            trace!("light_range_first");
            return true;
        }
    }
    if (probes.ascending >= 30 || probes.descending >= 30)
        && repair_nearly_sorted_with::<_, { profile::REPAIR_LOCAL }>(arr, known).0
    {
        trace!("light_repaired");
        return true;
    }
    if !narrow && few4(arr, &sample) {
        trace!("light_few4");
        return true;
    }
    if !narrow && detectors::range_by(arr, &sample, Some(&b)) {
        trace!("light_range");
        return true;
    }
    let (distinct, dominant) = stats16(&sample[..16]);
    if let Some(v) = dominant {
        trace!("light_dominant");
        if profile::DOM_ASIDE {
            dominant_aside(arr, v);
            return true;
        }
        arr.sort_unstable();
        return true;
    }
    if few_gate(n, distinct) && few_sampled(arr, &sample) {
        trace!("light_few");
        return true;
    }
    if n >= DENSE_MIN {
        let mut sorted = sample;
        sorted.sort_unstable();
        if detectors::dense(arr, &sorted) {
            trace!("light_dense");
            return true;
        }
    }
    if profile::small_engine(bits_of(arr)) {
        return true;
    }
    sort_chunk(bits_of(arr), &mut Vec::new());
    true
}

/// Dev only: the distinct values of 16 keys and their dominant value (as
/// `dominant16` / `vote16`: one value 8 times or more, every other at most
/// twice), from the keys sorted once.
#[cfg(feature = "ab")]
fn stats16(s16: &[Key]) -> (usize, Option<Key>) {
    let mut s: [Key; 16] = std::array::from_fn(|i| s16[i]);
    s.sort_unstable();
    let (mut distinct, mut best, mut best_c, mut second_c, mut run) = (1, s[0], 1, 0, 1);
    for i in 1..16 {
        if s[i] == s[i - 1] {
            run += 1;
        } else {
            distinct += 1;
            run = 1;
        }
        if run > best_c {
            if s[i] != best {
                second_c = second_c.max(best_c);
            }
            best = s[i];
            best_c = run;
        } else if s[i] != best {
            second_c = second_c.max(run);
        }
    }
    (distinct, (best_c >= 8 && second_c < 3).then_some(best))
}

/// Whether the light chain tries `few`: below 512 keys when the
/// first 16 sample keys hold at most 6 values, from 512 always.
#[inline(always)]
fn few_gate(n: usize, distinct: usize) -> bool {
    distinct <= 6 || n >= 512
}
