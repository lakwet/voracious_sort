// Part of the `narrow16!` macro body (`mod.rs`), included there: `chain2`, the chain of the larger arrays, and the tiny counts (ranges, high byte) and windows its detectors call.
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

/// The counting of `window256` in [`base`, `base + 255`] (keys xored with
/// `ROT`).
fn window_count256<const ROT: u16>(arr: &mut [u16], base: u16) -> bool {
    window_count256_in::<ROT, true>(arr, base)
}

/// `window_count256`; `CHECK` false: every key known inside the window
/// (exact minimum and maximum taken), no checking pass.
#[inline(always)]
fn window_count256_in<const ROT: u16, const CHECK: bool>(arr: &mut [u16], base: u16) -> bool {
    let n = arr.len();
    let mut c = Lanes::<4>::new();
    let (quads, rest) = arr.as_chunks::<4>();
    // The window checked first by its own pass (vectorized, nothing
    // counted when a key falls outside), then a counting loop with
    // nothing else in it. Idea: blazing-radix `compact_range`.
    if CHECK {
        let out = arr.iter().fold(0u16, |o, &k| o | (k ^ ROT ^ F).wrapping_sub(base));
        if out > 255 {
            return false;
        }
    }
    for q in quads {
        for l in 0..4 {
            c.add(l, ((q[l] ^ ROT ^ F).wrapping_sub(base) & 255) as usize);
        }
    }
    for &k in rest {
        c.add(0, ((k ^ ROT ^ F).wrapping_sub(base) & 255) as usize);
    }
    let counts = c.sum();
    // Rotated keys from `ROT` on are the smallest original values: written
    // first when the window crosses that point.
    let hi = base as usize + 255;
    let split = if ROT != 0 && (base as usize) < ROT as usize && hi >= ROT as usize {
        (ROT - base) as usize
    } else {
        0
    };
    // Only from the first to the last bucket used, in writing order
    // (Bimodal fills 32 of the 256).
    let at = |p: usize| (p + split) & 255;
    let first = (0..256).find(|&p| counts[at(p)] != 0).unwrap_or(0);
    let last = (0..256).rev().find(|&p| counts[at(p)] != 0).unwrap_or(0);
    let mut start = 0;
    for d in (first..=last).map(at) {
        let cnt = counts[d] as usize;
        // Empty buckets skipped (predictable: a rotated window centred on
        // the split leaves its used buckets at both ends of the writing
        // order, Bimodal: 224 empty of 256).
        if cnt == 0 {
            continue;
        }
        let v = (base.wrapping_add(d as u16)) ^ ROT ^ F;
        if cnt <= 32 && n - start >= 32 {
            arr[start..start + 32].copy_from_slice(&[v; 32]);
        } else if cnt > 32 && cnt <= 128 {
            // 33-128 keys: 32-key stores (the excess overwritten by the
            // next buckets), the last one ending at the bucket's end; a
            // `fill` call per bucket cost more (Small 10-14k keys).
            let end = start + cnt;
            let mut o = start;
            while end - o > 32 {
                arr[o..o + 32].copy_from_slice(&[v; 32]);
                o += 32;
            }
            arr[end - 32..end].copy_from_slice(&[v; 32]);
        } else {
            arr[start..start + cnt].fill(v);
        }
        start += cnt;
    }
    debug_assert_eq!(start, n);
    true
}

/// Keys within 256 values once xored with `ROT` (0, or half the domain for
/// values near both ends), exact min / max first: counted on 2 lanes of
/// 16-bit counters, then written in the order of the original values, each
/// bucket by one 32-key store when it fits (overwritten by the next buckets:
/// no branch on the count, empty buckets included), else `fill`. Nothing
/// written when the range is wider.
fn tiny_range<const ROT: u16, C: Count16>(arr: &mut [u16]) -> bool {
    let n = arr.len();
    debug_assert!(n <= u32::MAX as usize);
    let (lo, hi) =
        arr.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(v ^ ROT ^ F), h.max(v ^ ROT ^ F)));
    let span = (hi - lo) as usize;
    if span > 255 {
        return false;
    }
    let mut c = [[C::ZERO; 256]; 2];
    // Digits masked by 255 (the span is checked): no bounds check per key,
    // 10-20 % faster at 500-1000 keys (Surface, Bimodal, Range 16, Small).
    // From 768 keys 4 lanes of 32-bit counters. Idea: blazing-radix
    // `compact_range`.
    if n >= 768 {
        let mut q = Lanes::<4>::new();
        let (quads, rest) = arr.as_chunks::<4>();
        for k in quads {
            for l in 0..4 {
                q.add(l, ((k[l] ^ ROT ^ F).wrapping_sub(lo) & 255) as usize);
            }
        }
        for &v in rest {
            q.add(0, ((v ^ ROT ^ F).wrapping_sub(lo) & 255) as usize);
        }
        let q = q.sum();
        for d in 0..=span {
            c[0][d].put(q[d] as usize);
        }
    } else {
        let (pairs, rest) = arr.as_chunks::<2>();
        for p in pairs {
            c[0][((p[0] ^ ROT ^ F).wrapping_sub(lo) & 255) as usize].inc();
            c[1][((p[1] ^ ROT ^ F).wrapping_sub(lo) & 255) as usize].inc();
        }
        for &v in rest {
            c[0][((v ^ ROT ^ F).wrapping_sub(lo) & 255) as usize].inc();
        }
        for d in 0..=span {
            c[0][d].put(c[0][d].get() + c[1][d].get());
        }
    }
    // Rotated keys from `ROT` on are the smallest original values: written
    // first when the range crosses that point.
    let split = if ROT != 0 && lo < ROT && hi >= ROT { (ROT - lo) as usize } else { 0 };
    tiny_write(
        arr,
        &c[0],
        (split..=span).chain(0..split),
        |d| (lo + d as u16) ^ ROT ^ F,
        |v| ((v ^ ROT ^ F).wrapping_sub(lo) & 255) as usize,
    );
    true
}

/// Keys equal outside their high byte (checked on every key while counting
/// it, on 2 lanes): written from the counts of the high byte. Nothing
/// written when a low byte differs.
fn tiny_high(arr: &mut [u16]) -> bool {
    let low = arr[0] & 0xFF;
    let mut c = [[0u16; 256]; 2];
    let mut diff = [0u16; 2];
    let (pairs, rest) = arr.as_chunks::<2>();
    for p in pairs {
        diff[0] |= p[0] ^ low;
        diff[1] |= p[1] ^ low;
        c[0][(ord(p[0]) >> 8) as usize] += 1;
        c[1][(ord(p[1]) >> 8) as usize] += 1;
    }
    for &v in rest {
        diff[0] |= v ^ low;
        c[0][(ord(v) >> 8) as usize] += 1;
    }
    if (diff[0] | diff[1]) & 0xFF != 0 {
        return false;
    }
    for d in 0..256 {
        c[0][d] += c[1][d];
    }
    tiny_write(arr, &c[0], 0..256, |d| (((d as u16) << 8) | low) ^ F, |v| (ord(v) >> 8) as usize);
    true
}

/// Writes counted keys in the order of `order` (bucket `d` holds the value
/// `value(d)`; `digit` is the bucket of a key). Fewer keys than buckets:
/// every key placed at its position in a stack buffer, then copied back
/// (idea: blazing-radix `compact_scatter`; a walk over the buckets would
/// cost more than the keys); else each bucket by one 32-key store when it
/// fits (overwritten by the next buckets: no branch on the count, empty
/// buckets included), else `fill`.
#[inline(always)]
fn tiny_write<C: Count16>(
    arr: &mut [u16],
    counts: &[C; 256],
    order: impl Iterator<Item = usize> + Clone,
    value: impl Fn(usize) -> u16,
    digit: impl Fn(u16) -> usize,
) {
    let n = arr.len();
    let buckets = order.clone().count();
    if n < buckets {
        let mut pos = [0u16; 256];
        let mut s = 0u16;
        for d in order {
            pos[d] = s;
            s += counts[d].get() as u16;
        }
        let mut buf = [0u16; 256];
        for &k in arr.iter() {
            let d = digit(k);
            buf[pos[d] as usize] = k;
            pos[d] += 1;
        }
        arr.copy_from_slice(&buf[..n]);
        return;
    }
    let mut start = 0;
    for d in order {
        let cnt = counts[d].get();
        let v = value(d);
        if cnt <= 32 && n - start >= 32 {
            arr[start..start + 32].copy_from_slice(&[v; 32]);
        } else {
            arr[start..start + cnt].fill(v);
        }
        start += cnt;
    }
    debug_assert_eq!(start, n);
}

#[inline(always)]
fn small_chain(n: usize) -> bool { n <= LSD_STACK }
