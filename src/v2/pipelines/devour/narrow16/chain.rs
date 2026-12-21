// Part of the `narrow16!` macro body (`mod.rs`), included there: `chain2`, the chain of the larger arrays, and its size thresholds (domain count, u64 counters).
// Not a module of its own: it sees the header of the macro (imports, `K`,
// `F`, `enc16`) and the other parts.

/// One chain for every size, the questions in order of
/// cost: one inspection (`presorted`); the detectors that read a sample
/// (18 keys below `TINY_MAX`, else the spread sample of 64); from
/// `domain_min()` the domain count; the detectors that read the whole array
/// (`few` from `SHORT_FEW_MIN`, heavy keys only when the sample shows one);
/// then what writes (sorted head, repair, Verge) and the engine.
fn chain2(arr: &mut [u16]) {
    let n = arr.len();
    // More keys than a u32 counter holds (8 GiB of u16): every count below
    // has u32 counters; one exact count with u64 counters instead.
    if n > huge16() {
        trace!("count_huge16");
        count_all16(arr);
        return;
    }
    let mut known = match if blocks16_scan() { presorted16(arr) } else { presorted(keys_of(arr)) } {
        Ok(()) => {
            trace!("presorted");
            return;
        },
        Err(known) => known,
    };
    // A first key above the last made the scan go descending and fail at
    // once, the ascending head left unknown (Pipe organ: half the array
    // sorted, then the tail): measured (it stops at the first inversion,
    // nothing on random keys). Pipe organ 20-26 % faster (Zen 2, Surface).
    if known.ascending_prefix == 0 {
        known.ascending_prefix = scan16::<false>(arr);
    }
    if short_tail16(arr, known.ascending_prefix) {
        return;
    }
    if n < TINY_MAX {
        if tiny_probe(arr) {
            return;
        }
    } else {
        let sample = spread(arr);
        if few_compare(arr, &sample) {
            trace!("few_cmp");
            return;
        }
        // The window before the domain count (a 256-value window costs less
        // than 65 536 counters: Range 16, Bimodal from 131 072 keys) while
        // the array fits in the L2 (2 n bytes): its second read is free
        // (Zen 2, 512 KiB: the 262 144 keys measured, beyond them the domain
        // count's single read is faster; the Surface's 12 MiB L2: the window
        // won at every size measured, Range 16 0.49 to 0.31 ns per key at
        // 200k, 0.41 to 0.33 at 1M-5M).
        let window_first = 2 * n <= crate::v2::cache::l2_bytes();
        if window_first && window256(arr, &sample) {
            trace!("window256");
            return;
        }
        if n >= domain_min() {
            // Few values, then one value holding half of the sample, before
            // the domain count, whose counter of a frequent value waits on
            // its own previous increment: on ARM (Surface from 131 072
            // keys: FakeZipf 1.33-1.48 to 0.50-0.62 ns per key, std ~1.0;
            // Sparse 1.2-1.6 to 0.44-0.54; Clusters 2 times faster; Few 16
            // 0.40 to 0.51-0.66); x86 keeps the domain count first (Zen 2:
            // Few 16 0.37 to 0.79, Clusters 0.34 to 0.84 at 1M, only
            // FakeZipf faster).
            if cfg!(target_arch = "aarch64") {
                // Only when one value holds a quarter of the sample
                // (FakeZipf, Sparse); values spread evenly (Clusters, Few 16)
                // count faster in the domain (i16 Clusters 0.31 to 0.46-0.70
                // ns per key with `few` first, Few 16 0.41 to 0.51-0.66).
                let mut sorted = sample;
                merge_sort(&mut sorted[..], enc16, enc16);
                let top = sorted.chunk_by(|a, b| a == b).map(|r| r.len()).max().unwrap_or(0);
                if top >= SAMPLE / 4 {
                    if few16(arr, &sample) {
                        trace!("few");
                        return;
                    }
                    if top >= SAMPLE / 2
                        && heavy_sorted_by(
                            arr,
                            &sorted,
                            HEAVY_MIN,
                            &|r: &mut [u16]| sort(r),
                            |x, y| x == y,
                            |x, y| ord(x) < ord(y),
                        )
                    {
                        trace!("heavy_first");
                        return;
                    }
                }
            }
            if flat_byte16::<u32, true>(arr) {
                trace!("flat_byte");
            } else {
                trace!("domain16");
                domain_count16(arr);
            }
            return;
        }
        if !window_first && window256(arr, &sample) {
            trace!("window256");
            return;
        }
        // One low byte on the sample (Aligned): only the high byte counted,
        // checked on every key (`flat_byte16`).
        if sample.iter().all(|&v| v & 255 == sample[0] & 255)
            && flat_byte16::<u32, true>(arr)
        {
            trace!("flat_byte");
            return;
        }
        // A sample that looks random (`looks_random`) goes straight to the
        // engine: `few`, heavy keys and `range` would all fail on it, and the
        // repair and Verge checks find nothing (Zen 2: Unif, Gaussian,
        // Normal 13, Sensor 3-6 % faster at 1100-10k, Runs 8 4-11 %;
        // FakeZipf, Few 16 ~4 % slower below 2000, still far ahead of
        // blazing).
        if looks_random(arr, &sample) {
            trace!("random_sample");
            // On ARM the LSD below 131 072 keys: random keys hold about one
            // key per counter of the domain count (Surface, Unif 65k-100k:
            // 1.27-1.71 to 1.15-1.18 ns per key, = blazing; Spread 4k, few
            // values, is not caught here).
            if cfg!(target_arch = "aarch64") && (1 << 16..1 << 17).contains(&n) {
                lsd16_mode::<true>(arr);
            } else {
                sort_chunk(bits_of(arr), &mut Vec::new());
            }
            return;
        }
        if detectors::range(keys_of(arr), &sample.map(|v| v as K)) {
            trace!("range");
            return;
        }
        // One value holding half of the sample (Sparse) extracted before
        // `few`, which counts until `FEW_MAX` and fails (Zen 2 at 5k: Sparse
        // 2.13 to 1.18 ns per key, FakeZipf 0.97 to 1.50, blazing 3.3-3.6:
        // both kept well ahead, more evenly).
        // Below `HEAVY_MIN` only one dominant value (`dominant`: Sparse at
        // 1100-2047 keys went to `few`, whose counter of that value waits on
        // its own increment: Surface 3.1-3.3 to 0.9-1.2 ns per key; FakeZipf,
        // several heavy values, keeps `few`).
        if may_be_heavy(&sample, |x, y| x == y)
            && (n >= HEAVY_MIN || dominant(&sample, |x: u16, y: u16| x == y))
        {
            let mut sorted = sample;
            merge_sort(&mut sorted[..], enc16, enc16);
            let top = sorted.chunk_by(|a, b| a == b).map(|r| r.len()).max().unwrap_or(0);
            if top >= SAMPLE / 2
                && heavy_sorted_by(
                    arr,
                    &sorted,
                    TINY_MAX,
                    &|r: &mut [u16]| sort(r),
                    |x, y| x == y,
                    |x, y| ord(x) < ord(y),
                )
            {
                trace!("heavy_first");
                return;
            }
        }
        if n >= SHORT_FEW_MIN && few16(arr, &sample) {
            trace!("few");
            return;
        }
        if n >= HEAVY_MIN && may_be_heavy(&sample, |x, y| x == y) {
            let mut sorted = sample;
            merge_sort(&mut sorted[..], enc16, enc16);
            // The extraction only when one value holds half of the sample
            // (Sparse); several heavy values go to the LSD (Heavy 4 5k-65k:
            // 1.62-1.20 of blazing down to 1.30-0.94 on Zen 2).
            let top = sorted
                .chunk_by(|a, b| a == b)
                .map(|r| r.len())
                .max()
                .unwrap_or(0);
            if top < SAMPLE / 2 {
                trace!("heavy_skipped");
            } else if heavy_sorted_by(
                arr,
                &sorted,
                HEAVY_MIN,
                &|r: &mut [u16]| sort(r),
                |x, y| x == y,
                |x, y| ord(x) < ord(y),
            ) {
                trace!("heavy");
                return;
            }
        }
    }
    let buffer = std::cell::RefCell::new(Vec::new());
    let sort_chunk = |chunk: &mut [u16]| sort_chunk(bits_of(chunk), &mut buffer.borrow_mut());
    path(arr, known, &|_: &mut [u16], _: usize| false, &sort_chunk);
}

#[inline(always)]
fn small_chain(n: usize) -> bool { n <= LSD_STACK }

/// From this size the whole domain is counted (`range_domain`): two keys per
/// counter of the 65536.
const DOMAIN_MIN: usize = 1 << 17;

/// From this size the domain count.
#[inline(always)]
fn domain_min() -> usize { DOMAIN_MIN }

/// Keys from which `chain2` counts with u64 counters: beyond `u32::MAX`
/// (tests may lower it: `HUGE16_TEST`, so that small arrays take that path).
#[inline(always)]
fn huge16() -> usize {
    #[cfg(test)]
    {
        let forced = super::HUGE16_TEST.with(|c| c.get());
        if forced != 0 {
            return forced;
        }
    }
    u32::MAX as usize
}
