// Part of the `narrow16!` macro body (`mod.rs`), included there: The order scan and `chain2` (the chain of the larger arrays) with its detectors: random look, few values, dominant value, windows of 256 values, tiny ranges, few compared values.
// Not a module of its own: it sees the header of the macro (imports, `K`,
// `F`, `enc16`) and the other parts.

/// `presorted` for u16 (on ARM, see `blocks16_scan`; on x86: 3-5 % slower on
/// Zen 2 and Haswell, Sorted desc / Desc Saw 1.2-1.3; faster only on the
/// Surface) (idea: blazing-radix's
/// `ordered_scan`): blocks of 16 keys compared without branches, the last
/// key of a block carried to the next (no overlapping windows, no slice to
/// array conversion); a descending array is scanned descending, then
/// reversed (no spread pairs, no second scan).
fn presorted16(arr: &mut [u16]) -> Result<(), Unsorted> {
    let n = arr.len();
    let (first, last) = (arr[0], arr[n - 1]);
    if first == last && first == arr[n / 2] && arr.iter().fold(0, |d, &v| d | (v ^ first)) == 0 {
        return Ok(());
    }
    if ord(first) <= ord(last) {
        let p = scan16::<false>(arr);
        return if p == n { Ok(()) } else { Err(Unsorted { ascending_prefix: p, probes: None }) };
    }
    if scan16::<true>(arr) == n {
        arr.reverse();
        return Ok(());
    }
    Err(Unsorted::default())
}

/// Length of the run in order (ascending, or descending with `DESC`) from
/// the start: blocks of 16, the exact position searched in the failing one.
#[inline(always)]
fn scan16<const DESC: bool>(arr: &[u16]) -> usize {
    let ok = |a: u16, b: u16| if DESC { ord(a) >= ord(b) } else { ord(a) <= ord(b) };
    let n = arr.len();
    let mut prev = arr[0];
    let (blocks, _) = arr.as_chunks::<16>();
    let mut i = 0;
    for b in blocks {
        let mut good = ok(prev, b[0]);
        for j in 0..15 {
            good &= ok(b[j], b[j + 1]);
        }
        if !good {
            break;
        }
        prev = b[15];
        i += 16;
    }
    let mut j = i.max(1);
    while j < n && ok(arr[j - 1], arr[j]) {
        j += 1;
    }
    j
}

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

/// A random array, cheapest test first (see its use in `chain2`): the
/// spread sample spans beyond what `range` counts; 16 evenly spaced keys
/// change direction at least 5 times (random: ~9; Pipe organ, Near sorted,
/// a sorted head: 0-2); the sample holds at most 2 repeats in 4096 hashed
/// bits (random keys: ~0.5 by chance; Clusters, 256 values: ~7 true ones).
fn looks_random(arr: &[u16], sample: &[u16; SAMPLE]) -> bool {
    let n = arr.len();
    let (lo, hi) =
        sample.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(ord(v)), h.max(ord(v))));
    if ((hi - lo) as usize) < n / crate::v2::detectors::special::RANGE_KEYS_PER_COUNTER {
        return false;
    }
    let step = n / 16;
    let mut turns = 0usize;
    for k in 1..15 {
        let (a, b, c) = (ord(arr[(k - 1) * step]), ord(arr[k * step]), ord(arr[(k + 1) * step]));
        turns += ((a < b) != (b < c)) as usize;
    }
    if turns < 5 {
        return false;
    }
    let mut bits = [0u64; 64];
    let mut repeats = 0u32;
    for &v in sample.iter() {
        let h = ((v as u32).wrapping_mul(0x9E37_79B1) >> 20) as usize;
        repeats += ((bits[h >> 6] >> (h & 63)) & 1) as u32;
        bits[h >> 6] |= 1 << (h & 63);
    }
    repeats <= 2
}

/// Few distinct values (at most `FEW_MAX`): the sample of the shared `few`
/// (at least 64 keys) with an estimate of the distinct values (Chao1: seen +
/// f1 (f1 - 1) / (2 (f2 + 1)), f1 and f2 the values seen once and twice):
/// beyond `FEW_MAX` nothing is counted, else the shared counting. Heavy 4
/// (4 values for 60 % of the keys, the rest random) passed the
/// half-distinct rule and counted until `FEW_MAX`, 1.6 times the LSD at
/// 2000 keys.
#[inline(always)]
fn few16(values: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
    few16_under(values, sample, crate::v2::detectors::special::FEW_MAX)
}

/// `few16` with the estimate held under `limit`.
#[inline(never)]
fn few16_under(values: &mut [u16], sample: &[u16; SAMPLE], limit: usize) -> bool {
    use crate::v2::detectors::special::{FEW_BIG_MIN, FEW_MAX, FEW_TABLE, FEW_TABLE_BITS};
    let n = values.len();
    let hash = |v: u16| {
        ((v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - FEW_TABLE_BITS)) as usize
    };
    // At least the 64 keys of the spread sample (Heavy 4 at 1100-1500 keys
    // 18-24 % faster than 16 as the shared `few`).
    let s = (n / 32).clamp(64, 256);
    let mut keys = [0u16; FEW_TABLE];
    let mut seen = [0u16; FEW_TABLE];
    let (mut distinct, mut f1, mut f2) = (0, 0usize, 0usize);
    for i in 0..s as u64 {
        let v = if (i as usize) < SAMPLE {
            sample[i as usize]
        } else {
            values[(((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32) as usize]
        };
        let mut h = hash(v);
        while seen[h] != 0 && keys[h] != v {
            h = (h + 1) & (FEW_TABLE - 1);
        }
        if seen[h] == 0 {
            keys[h] = v;
            distinct += 1;
            if distinct > s / 2 {
                return false;
            }
        }
        // Values seen once (f1) and twice (f2), kept as the sample goes
        // (without a branch: a match mispredicted on repeated values).
        let c = seen[h];
        f1 = f1 + (c == 0) as usize - (c == 1) as usize;
        f2 = f2 + (c == 1) as usize - (c == 2) as usize;
        seen[h] = c + 1;
    }
    let _ = FEW_MAX;
    if distinct + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > limit {
        trace!("few_estimate");
        return false;
    }
    if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
        detectors::few_count::<{ crate::v2::detectors::special::FEW_TABLE_BIG }>(keys_of(values))
    } else {
        detectors::few_count::<FEW_TABLE>(keys_of(values))
    }
}

/// One value holding at least 7 of 18 sampled keys
/// (Sparse, FakeZipf): its keys counted, the others gathered in a stack
/// buffer and sorted by the small engines or the LSD, then written: the
/// smaller ones, the value, the larger ones. Equal keys chain the counters
/// of a radix pass; here they are only counted.
fn tiny_dominant(arr: &mut [u16]) -> bool {
    let n = arr.len();
    debug_assert!(n < TINY_MAX);
    // Majority vote (Boyer-Moore) on the 18 keys, then its count.
    let sample = arr[..16].iter().chain([&arr[n / 2], &arr[n - 1]]);
    let (mut best, mut votes) = (arr[0], 0i32);
    for &v in sample.clone() {
        if votes == 0 {
            best = v;
        }
        votes += if v == best { 1 } else { -1 };
    }
    if sample.filter(|&&v| v == best).count() < 7 {
        return false;
    }
    let mut buf = [0u16; TINY_MAX];
    let mut m = 0;
    for &k in arr.iter() {
        buf[m] = k;
        m += (k != best) as usize;
    }
    let c = n - m;
    let others = &mut buf[..m];
    if m <= NETWORK_MAX {
        network_sort(others, enc16, enc16);
    } else if m <= MERGE_MAX {
        merge_sort(others, enc16, enc16);
    } else if tiny_probe(others) {
        // The other keys asked again (FakeZipf: the next value holds half of
        // them, and so on).
    } else {
        lsd16_mode::<true>(others);
    }
    let p = others.partition_point(|&k| ord(k) < ord(best));
    arr[..p].copy_from_slice(&others[..p]);
    arr[p..p + c].fill(best);
    arr[p + c..].copy_from_slice(&others[p..]);
    true
}

/// Keys within a window of 256 values around the spread sample's range when
/// the sample spans at most 64 values (Range 16: 0.95-1.00 of blazing down
/// to 0.81-0.91; a range nearly full, Small, stays faster in `range`):
/// straight, or rotated by half the domain (values near both ends, Bimodal;
/// The window checked by its own pass (an OR of the
/// offsets' high bits), then 4 lanes of 32-bit counters; nothing written
/// when a key falls outside. Then the used buckets written from the counts
/// by 32-key stores, the empty ones skipped (Bimodal 1100-5000 keys 10-28 %
/// faster on the Surface; rotated on Zen 2: 0.60 to 0.48 at 10k, = blazing).
/// Idea: blazing-radix `compact_range`.
fn window256(arr: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
    const R: u16 = 1 << 15;
    let (mut lo, mut hi, mut rlo, mut rhi) = (u16::MAX, 0u16, u16::MAX, 0u16);
    for &v in sample.iter() {
        lo = lo.min(ord(v));
        hi = hi.max(ord(v));
        rlo = rlo.min(ord(v) ^ R);
        rhi = rhi.max(ord(v) ^ R);
    }
    if hi - lo <= 64 {
        let base = lo.saturating_sub((255 - (hi - lo)) / 2).min(u16::MAX - 255);
        window_count256::<0>(arr, base)
    } else if hi >> 8 == lo >> 8 {
        // One high byte on the sample (Small): the window is that block of
        // 256 values (Surface: 1100-5000 keys 18-32 % faster than `range`,
        // 10-14k 15-30 % slower, still under blazing).
        window_count256::<0>(arr, lo & 0xFF00)
    } else if rhi - rlo <= 64 {
        let base = rlo.saturating_sub((255 - (rhi - rlo)) / 2).min(u16::MAX - 255);
        window_count256::<R>(arr, base)
    } else if hi - lo <= 255 {
        // A sample within 256 values across two high bytes (i16 Small:
        // -128..126, keys around 0x8000; the sample misses an end value of
        // 255 three times in four, so a window centred on it often falls
        // short): the exact minimum and maximum first (one vectorized
        // pass), then the window from the minimum. Idea: blazing-radix
        // `compact_range` (its separate narrow reduction).
        let (lo, hi) = arr.iter().fold((u16::MAX, 0u16), |(l, h), &v| (l.min(ord(v)), h.max(ord(v))));
        hi - lo <= 255 && window_count256_in::<0, false>(arr, lo.min(u16::MAX - 255))
    } else {
        false
    }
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

/// At most 4 distinct values in the spread sample: every key compared with
/// them (no table; independent counts the compiler vectorizes), nothing
/// written when a key is not among them. Idea: blazing-radix `few_values`.
fn few_compare(arr: &mut [u16], sample: &[u16; SAMPLE]) -> bool {
    let mut reps = [sample[0]; 4];
    let mut k = 1;
    for &v in sample.iter() {
        if !reps[..k].contains(&v) {
            if k == 4 {
                return false;
            }
            reps[k] = v;
            k += 1;
        }
    }
    reps[..k].sort_unstable_by_key(|&v| ord(v));
    match k {
        1 => few_compare_k::<1>(arr, &reps),
        2 => few_compare_k::<2>(arr, &reps),
        3 => few_compare_k::<3>(arr, &reps),
        _ => few_compare_k::<4>(arr, &reps),
    }
}

/// The counting pass of `few_compare` against `K` sorted values.
#[inline(never)]
fn few_compare_k<const KN: usize>(arr: &mut [u16], reps: &[u16; 4]) -> bool {
    let keys: [u16; KN] = std::array::from_fn(|i| reps[i]);
    let mut counts = [0usize; KN];
    // Blocks of 4096 keys: u16 counters, one check per block.
    for block in arr.chunks(4096) {
        let mut c = [0u16; KN];
        let mut miss = 0u16;
        for &v in block {
            let mut known = 0u16;
            for i in 0..KN {
                let m = (v == keys[i]) as u16;
                c[i] += m;
                known |= m;
            }
            miss |= known ^ 1;
        }
        if miss != 0 {
            return false;
        }
        for i in 0..KN {
            counts[i] += c[i] as usize;
        }
    }
    let mut start = 0;
    for i in 0..KN {
        arr[start..start + counts[i]].fill(keys[i]);
        start += counts[i];
    }
    true
}
