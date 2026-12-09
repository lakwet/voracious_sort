//! The engines of the char chain (`chain_char!` in `devour/char`), moved here from the chain's
//! parts: the macro `char_engines!`, invoked once in the chain's module, so that its items see the
//! module's header (`Key`, `codec`, the engines' aliases) and the other parts, as when they were
//! included there. The half buffer LSD of code points and the count of a byte with its outliers,
//! outside the macro, are plain functions (`devour::char` imports them).

macro_rules! char_engines {
    () => {
        // The insertion of a short tail after a sorted head.
        /// `arr[..p]` and `arr[p..]` sorted: each tail key, from the first,
        /// moved into place in the sorted part before it.
        fn insert_tail(arr: &mut [Key], p: usize) {
            for i in p..arr.len() {
                let v = arr[i];
                let at = arr[..i].partition_point(|&x| x <= v);
                arr.copy_within(at..i, at + 1);
                arr[at] = v;
            }
        }

        // The counting on the stack on 4 lanes, the direct SIMD networks.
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
                let c =
                    unsafe { (*p[0].add(d) + *p[1].add(d) + *p[2].add(d) + *p[3].add(d)) as usize };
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

        // The counting on the stack.
        /// Keys within `lo..lo + width` (`width` at most 256), counted in
        /// two tables on the stack (consecutive keys alternate), written
        /// back.
        #[inline(never)]
        fn count_stack(bits: &mut [u32], lo: u32, width: usize) {
            // Neighbours often equal (Yes / No, padding, plateaus): 4 lanes,
            // the increments of one counter would wait on each other on 2.
            if width > 4 && repeats_near(bits) {
                count_stack4(bits, lo, width);
                return;
            }
            let mut a = [0u32; 256];
            let mut b = [0u32; 256];
            let off = |k: u32| (codec(k).wrapping_sub(lo) & 255) as usize;
            if width <= 4 {
                // At most 4 values: counted by comparisons (vectorized; two
                // counters in memory would wait on their previous increment:
                // Binary at 300-600 keys 2x slower than blazing on the
                // Surface).
                let mut c = [0u32; 4];
                for &k in bits.iter() {
                    let o = codec(k).wrapping_sub(lo);
                    for (j, cj) in c.iter_mut().enumerate() {
                        *cj += (o == j as u32) as u32;
                    }
                }
                a[..4].copy_from_slice(&c);
            } else {
                let (pairs, tail) = bits.as_chunks::<2>();
                for p in pairs {
                    a[off(p[0])] += 1;
                    b[off(p[1])] += 1;
                }
                for &k in tail {
                    a[off(k)] += 1;
                }
            }
            // Short runs by blocks of 16 (the extra copies overwritten by
            // the next runs), as `exact_count`.
            let n = bits.len();
            let mut at = 0;
            for d in 0..width {
                let c = (a[d] + b[d]) as usize;
                if c != 0 {
                    let v = codec(lo + d as u32);
                    let end = at + c;
                    if c <= 64 && end + 16 <= n {
                        let block = [v; 16];
                        let mut p = at;
                        while p < end {
                            bits[p..p + 16].copy_from_slice(&block);
                            p += 16;
                        }
                    } else {
                        bits[at..end].fill(v);
                    }
                    at = end;
                }
            }
        }
    };
}

/// LSD of code points (at most 21 bits) in two passes through a buffer of
/// `u16` (idea of the user): after the first pass, on the low `LB` bits, the
/// bucket of a key gives those bits, so the buffer keeps only the high
/// `21 - LB` bits (2n bytes instead of 4n: half the new pages of a cold
/// sort); the second pass reads it bucket by bucket and rebuilds each key.
/// The first digit: 12 bits from `HALF_BIG_DIGIT` keys; from 2^16, 9 bits
/// where the L2 holds 512 KiB or more (its 4096-counter second pass stays
/// there); otherwise log2(n) - 4 bits (10 to 13). Cold sweep of 8 to 13
/// bits, 65k-4M: Haswell (256 KiB L2) 12 best everywhere, small first digits
/// 1.3-1.5x slower; Ryzen and Surface 8 to 10 best up to 524k (0.77-0.93),
/// 12 from 1M (0.66-0.76; at 1 000 000 keys 9 bits 1.10x slower on the
/// Surface).
pub(crate) fn half_buffer_lsd(keys: &mut [u32]) {
    let n = keys.len();
    let lb = if n >= HALF_BIG_DIGIT {
        12
    } else if n >= 1 << 16 && crate::v2::cache::l2_bytes() >= 512 * 1024 {
        9
    } else {
        (usize::BITS - 1 - n.leading_zeros()).saturating_sub(4).clamp(10, 13)
    };
    match lb {
        8 => half_buffer_lsd_with::<8>(keys),
        9 => half_buffer_lsd_with::<9>(keys),
        10 => half_buffer_lsd_with::<10>(keys),
        11 => half_buffer_lsd_with::<11>(keys),
        12 => half_buffer_lsd_with::<12>(keys),
        _ => half_buffer_lsd_with::<13>(keys),
    }
}

/// Keys counted on their low byte, all assumed within `base..base + 256`
/// (from the sample), 4 lanes of 256 counters on the stack, checked by
/// blocks of 1024 keys. No bet on the sample: a key outside the block is set
/// aside (its block counted again key by key) and the count goes on; past 8
/// of them (frequent outliers: Charset Den), one read of the rest gives the
/// bounds and a countable span goes on in a wider table (`widen_count`) that
/// keeps every count. At the end the outliers below the block, sorted, the
/// counted values, then the outliers above. False only past n / 16 outliers
/// (wide keys, found early), nothing written then. Idea of blazing-radix's
/// one-byte count; its sample bet (a miss throws the count away: Late emoji
/// 5.7-6x slower there) replaced by the outliers set aside (Axelle's rule).
pub(crate) fn byte_count(keys: &mut [u32], base: u32) -> bool {
    let n = keys.len();
    let mut c = [[0u32; 256]; 4];
    let mut out: Vec<u32> = Vec::new();
    let max_out = n / 16;
    let mut widened = false;
    let mut at = 0;
    while at < n {
        let end = if at == 0 { n.min(64) } else { (at + 1024).min(n) };
        let block = &keys[at..end];
        let mut outside = 0u32;
        let (quads, tail) = block.as_chunks::<4>();
        for q in quads {
            for (l, &k) in q.iter().enumerate() {
                outside |= (k ^ base) & !255;
                // SAFETY: masked to 0..256, l below 4.
                unsafe { *c.get_unchecked_mut(l).get_unchecked_mut((k & 255) as usize) += 1 };
            }
        }
        for &k in tail {
            outside |= (k ^ base) & !255;
            c[0][(k & 255) as usize] += 1;
        }
        if outside != 0 {
            // Undo the block, then count it again key by key.
            for (i, &k) in block.iter().enumerate() {
                let l = if i < quads.len() * 4 { i % 4 } else { 0 };
                c[l][(k & 255) as usize] -= 1;
            }
            for &k in block {
                if (k ^ base) & !255 == 0 {
                    c[0][(k & 255) as usize] += 1;
                } else {
                    out.push(k);
                }
            }
            if out.len() > max_out {
                return false;
            }
            // Past 8 outliers (frequent ones), one read of the rest for its
            // bounds; a countable span goes on in a wider table.
            if !widened && out.len() > 8 {
                widened = true;
                if widen_count(keys, end, &c, &out, base) {
                    return true;
                }
            }
        }
        at = end;
    }
    out.sort_unstable();
    let below = out.partition_point(|&k| k < base);
    keys[..below].copy_from_slice(&out[..below]);
    let mut start = below;
    for b in 0..256 {
        let m = (c[0][b] + c[1][b] + c[2][b] + c[3][b]) as usize;
        if m != 0 {
            keys[start..start + m].fill(base | b as u32);
            start += m;
        }
    }
    keys[start..].copy_from_slice(&out[below..]);
    true
}

/// The count of `byte_count` moved to a table spanning
/// the counted keys, the outliers and the keys from `from` on (one read for
/// their bounds), then the rest counted there and everything written. False,
/// nothing written, when the span is wider than 2^16 or than n.
fn widen_count(keys: &mut [u32], from: usize, c: &[[u32; 256]; 4], out: &[u32], base: u32) -> bool {
    let n = keys.len();
    let used = |b: usize| c[0][b] + c[1][b] + c[2][b] + c[3][b] != 0;
    let first = (0..256).find(|&b| used(b)).map_or(u32::MAX, |b| base + b as u32);
    let last = (0..256).rev().find(|&b| used(b)).map_or(0, |b| base + b as u32);
    let (mut lo, mut hi) = out.iter().fold((first, last), |(l, h), &k| (l.min(k), h.max(k)));
    for &k in &keys[from..] {
        lo = lo.min(k);
        hi = hi.max(k);
    }
    let span = (hi - lo) as usize + 1;
    if span > 1 << 16 || span > n {
        return false;
    }
    let mut t = vec![0u32; span];
    for b in 0..256 {
        let m = c[0][b] + c[1][b] + c[2][b] + c[3][b];
        if m != 0 {
            t[(base + b as u32 - lo) as usize] += m;
        }
    }
    for &k in out {
        t[(k - lo) as usize] += 1;
    }
    for &k in &keys[from..] {
        // SAFETY: lo <= k <= hi.
        unsafe { *t.get_unchecked_mut((k - lo) as usize) += 1 };
    }
    let mut start = 0;
    for (d, &m) in t.iter().enumerate() {
        if m != 0 {
            keys[start..start + m as usize].fill(lo + d as u32);
            start += m as usize;
        }
    }
    true
}

/// From this many keys the half buffer LSD's first digit takes 12 bits (the
/// sweep's crossover, between 524 288 and 1 000 000 keys).
const HALF_BIG_DIGIT: usize = 3 << 18;

/// `half_buffer_lsd` with a first digit of `LB` bits: counters on the stack,
/// 4 keys per round in the histograms and the first pass, the bucket ends of
/// the first pass reused by the second (one function: hot loops).
#[inline(always)]
fn half_buffer_lsd_with<const LB: u32>(keys: &mut [u32]) {
    const { assert!(LB >= 8 && LB <= 13) };
    let low = 1usize << LB;
    let n = keys.len();
    let mut lo = [0u32; 1 << 13];
    // The high counters: 2^(21 - LB) used (2048 for LB 10, 8192 for LB 8),
    // only those zeroed.
    let hn = 1usize << (21 - LB);
    let mut hi_raw = [std::mem::MaybeUninit::<u32>::uninit(); 1 << 13];
    for x in hi_raw[..hn].iter_mut() {
        x.write(0);
    }
    // SAFETY: the first `hn` counters are initialised above.
    let hi: &mut [u32] =
        unsafe { std::slice::from_raw_parts_mut(hi_raw.as_mut_ptr() as *mut u32, hn) };
    let lmask = low - 1;
    let (quads, tail) = keys.as_chunks::<4>();
    // SAFETY (whole function): a code point is below 2^21, so its low part is
    // below `low` <= 8192 and its high part below 2^(21 - LB) <= 8192; the
    // heads stay within their buckets, below n.
    unsafe {
        for q in quads {
            for &k in q {
                *lo.get_unchecked_mut(k as usize & lmask) += 1;
                *hi.get_unchecked_mut((k >> LB) as usize) += 1;
            }
        }
        for &k in tail {
            *lo.get_unchecked_mut(k as usize & lmask) += 1;
            *hi.get_unchecked_mut((k >> LB) as usize) += 1;
        }
        let mut at = 0u32;
        for c in lo[..low].iter_mut() {
            let x = *c;
            *c = at;
            at += x;
        }
        let mut at = 0u32;
        for c in hi[..1 << (21 - LB)].iter_mut() {
            let x = *c;
            *c = at;
            at += x;
        }
        let mut buf: Vec<std::mem::MaybeUninit<u16>> = Vec::with_capacity(n);
        buf.set_len(n);
        let bp = buf.as_mut_ptr();
        for q in quads {
            let (b0, b1, b2, b3) = (
                q[0] as usize & lmask,
                q[1] as usize & lmask,
                q[2] as usize & lmask,
                q[3] as usize & lmask,
            );
            let p0 = *lo.get_unchecked(b0);
            *lo.get_unchecked_mut(b0) += 1;
            let p1 = *lo.get_unchecked(b1);
            *lo.get_unchecked_mut(b1) += 1;
            let p2 = *lo.get_unchecked(b2);
            *lo.get_unchecked_mut(b2) += 1;
            let p3 = *lo.get_unchecked(b3);
            *lo.get_unchecked_mut(b3) += 1;
            (*bp.add(p0 as usize)).write((q[0] >> LB) as u16);
            (*bp.add(p1 as usize)).write((q[1] >> LB) as u16);
            (*bp.add(p2 as usize)).write((q[2] >> LB) as u16);
            (*bp.add(p3 as usize)).write((q[3] >> LB) as u16);
        }
        for &k in tail {
            let b = k as usize & lmask;
            let p = *lo.get_unchecked(b);
            *lo.get_unchecked_mut(b) += 1;
            (*bp.add(p as usize)).write((k >> LB) as u16);
        }
        // `lo[b]` now ends bucket b (and starts b + 1).
        let mut s = 0usize;
        for b in 0..low {
            let e = *lo.get_unchecked(b) as usize;
            let low_bits = b as u32;
            for i in s..e {
                let h = (*bp.add(i)).assume_init() as usize;
                let o = hi.get_unchecked_mut(h);
                *keys.get_unchecked_mut(*o as usize) = ((h as u32) << LB) | low_bits;
                *o += 1;
            }
            s = e;
        }
    }
}
