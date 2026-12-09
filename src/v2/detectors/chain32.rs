//! The detectors of the u32 / i32 chain (`chain32!` in `devour/chain32`), moved here from the
//! chain's parts: the macro `chain32_detectors!`, invoked once in the chain's module, so that its
//! items see the module's header (`Key`, `codec`, the engines' aliases, `profile`) and the other
//! parts, as when they were included there.

macro_rules! chain32_detectors {
    () => {
        // Few values on the sample, the head's probes, a sorted head with a short tail,
        // the large keys to the DLSD, the equal tests.
        /// `few` that also gives up on a heavy-hitter
        /// sample: at most 8 values repeated and the values seen once
        /// foreseeing more than `FEW_MAX` distinct values (their share of
        /// the sample, times n: Heavy 4 at 1k-5k, whose failed counting
        /// pass cost ~1.1 ns per key); then the library's counting pass.
        fn few_sampled(
            values: &mut [Key],
            sample: &[Key; crate::v2::detectors::special::SAMPLE],
        ) -> bool {
            use crate::v2::detectors::special::{
                FEW_BIG_MIN, FEW_MAX, FEW_MIN, FEW_TABLE, FEW_TABLE_BITS, SAMPLE,
            };
            let n = values.len();
            if n < FEW_MIN || n > u32::MAX as usize {
                return false;
            }
            let hash = |v: Key| {
                ((bits_of_one(v) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    >> (64 - FEW_TABLE_BITS)) as usize
            };
            let s = (n / 32).clamp(16, 256);
            let mut keys = [0 as Key; FEW_TABLE];
            let mut seen = [0u8; FEW_TABLE];
            let (mut distinct, mut once) = (0, 0usize);
            for i in 0..s as u64 {
                let v = if (i as usize) < SAMPLE {
                    sample[i as usize]
                } else {
                    values[(((i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32) * n as u64) >> 32)
                        as usize]
                };
                let mut h = hash(v);
                while seen[h] != 0 && keys[h] != v {
                    h = (h + 1) & (FEW_TABLE - 1);
                }
                // Values seen once, kept as the sample goes (no scan).
                match seen[h] {
                    0 => {
                        keys[h] = v;
                        distinct += 1;
                        once += 1;
                        if distinct > s / 2 {
                            return false;
                        }
                    },
                    1 => once -= 1,
                    _ => {},
                }
                seen[h] = seen[h].saturating_add(1);
            }
            // A heavy-hitter shape: few values repeated (at most 8), the
            // rest seen once (Int 0..100 repeats dozens of values a little:
            // its singletons do not foresee a tail).
            if once * n > FEW_MAX * s && distinct - once <= 8 {
                return false;
            }
            if distinct > FEW_TABLE / 8 && n >= FEW_BIG_MIN {
                detectors::few_count::<{ crate::v2::detectors::special::FEW_TABLE_BIG }>(values)
            } else {
                detectors::few_count::<FEW_TABLE>(values)
            }
        }

        /// The key's bits as an unsigned value (the hash of `few`).
        #[inline(always)]
        fn bits_of_one(v: Key) -> u32 { v as u32 }

        /// The 8 spread probes hold at most 4 values spanning at least n
        /// (Few 4, Sparse; not a narrow range like Binary, left to the
        /// range count): out at the 5th distinct value (random keys:
        /// after about 5 reads; the full fold cost 2 % at 500 keys on the
        /// Haswell).
        #[inline]
        fn few_probes(b: &[u32]) -> bool {
            let n = b.len();
            let mut vals = [0u32; 4];
            let mut k = 0;
            for i in 0..8 {
                let e = codec(b[i * (n - 1) / 7]);
                if !vals[..k].contains(&e) {
                    if k == 4 {
                        return false;
                    }
                    vals[k] = e;
                    k += 1;
                }
            }
            let (lo, hi) = vals[..k].iter().fold((u32::MAX, 0), |(l, h), &e| (l.min(e), h.max(e)));
            (hi - lo) as usize >= n
        }

        /// A sorted head `arr[..p]` of at least half the array and a tail
        /// of at most `TAIL_INSERT_MAX` keys: the tail sorted, then
        /// inserted key by key; `false`: nothing done.
        fn order_tail(arr: &mut [Key], known: Unsorted) -> bool {
            let (n, p) = (arr.len(), known.ascending_prefix);
            if p < n / 2 || p >= n {
                return false;
            }
            let tail = &mut arr[p..];
            if tail.len() <= TAIL_INSERT_MAX {
                if presorted(tail).is_err() {
                    tail.sort_unstable();
                }
                trace!("order_insert");
                insert_tail(arr, p);
                return true;
            }
            false
        }

        /// Beyond `DLSD_MAX` keys (the LSD's range): `key - min` within
        /// `BIG_BITS` on 256 spread keys (one bit of margin) → the DLSD;
        /// `true` when the keys are sorted.
        fn big_to_dlsd(bits: &mut [u32]) -> bool {
            if crate::v2::cache::old_intel() {
                return false;
            }
            let step = bits.len() / 256;
            let (lo, hi) = (0..256).fold((u32::MAX, 0u32), |(l, h), i| {
                let e = codec(bits[i * step]);
                (l.min(e), h.max(e))
            });
            if 32 - (hi - lo).leading_zeros() + 1 > big_bits() {
                return false;
            }
            st_eng::dlsd(bits);
            true
        }

        /// Every key equal to the first (ends and middle checked first).
        #[inline]
        fn all_equal_xor(b: &[u32]) -> bool {
            let (n, f) = (b.len(), b[0]);
            if b[n - 1] != f || b[n / 2] != f {
                return false;
            }
            #[cfg(feature = "ab")]
            if crate::v2::devour::AB_EQ_MODE.load(std::sync::atomic::Ordering::Relaxed) == 1 {
                return all_equal_wide(b, f);
            }
            let (blocks, rest) = b.as_chunks::<256>();
            for block in blocks {
                if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                    return false;
                }
            }
            rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
        }

        /// Dev only (feature `ab`): `all_equal_xor` with 16 independent
        /// accumulators (4 NEON / 2 AVX2 registers: the single
        /// accumulator's OR chain read 40 KB in 600 ns, blazing 360 ns).
        #[cfg(feature = "ab")]
        #[inline(always)]
        fn all_equal_wide(b: &[u32], f: u32) -> bool {
            let (blocks, rest) = b.as_chunks::<256>();
            for block in blocks {
                let mut acc = [0u32; 16];
                for c in block.as_chunks::<16>().0 {
                    for j in 0..16 {
                        acc[j] |= c[j] ^ f;
                    }
                }
                if acc.iter().fold(0, |a, &v| a | v) != 0 {
                    return false;
                }
            }
            rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
        }

        // Few values and a dominant value: the vote on 16 keys, the 4-value tests.
        /// One dominant value with a long tail of distinct values (Sparse)
        /// on 16 sample keys: the majority vote, its count at least 8 and
        /// no other value 3 times or more (FakeZipf repeats a second value:
        /// left to `few`). The full `dominant` on the 64 keys cost up to
        /// 0.8 ns per key at 250 keys.
        #[inline(always)]
        fn dominant16(s16: &[Key]) -> bool {
            let (mut v, mut votes) = (s16[0], 0usize);
            for &x in s16 {
                if votes == 0 {
                    v = x;
                }
                votes = if x == v { votes + 1 } else { votes - 1 };
            }
            let count = |u: Key| s16.iter().filter(|&&x| x == u).count();
            count(v) >= 8 && s16.iter().all(|&u| u == v || count(u) < 3)
        }

        /// Dev only (feature `ab`): the majority vote of 16 sample keys.
        #[cfg(feature = "ab")]
        #[inline(always)]
        fn vote16(s16: &[Key]) -> Key {
            let (mut v, mut votes) = (s16[0], 0usize);
            for &x in s16 {
                if votes == 0 {
                    v = x;
                }
                votes = if x == v { votes + 1 } else { votes - 1 };
            }
            v
        }

        /// Distinct values among the first 16 sample keys.
        #[inline(always)]
        fn distinct16(sample: &[Key]) -> usize {
            let mut distinct = 0;
            for i in 0..16 {
                distinct += !sample[..i].contains(&sample[i]) as usize;
            }
            distinct
        }

        /// At most 4 distinct values on the sample (Binary, Few 4): each key
        /// compared with them in one pass (no branch per key), the keys
        /// written back from the counts when they are all among them (else
        /// nothing written). Port of the 16-bit `cheap_few`; idea of
        /// blazing-radix (a sample proposes at most four keys, verified by a
        /// full scan before any write).
        fn few4(arr: &mut [Key], sample: &[Key]) -> bool {
            let mut reps = [sample[0]; 4];
            let mut k = 1;
            for &v in &sample[1..] {
                if !reps[..k].contains(&v) {
                    if k == 4 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                }
            }
            reps[..k].sort_unstable();
            match k {
                1 => few4_k::<1>(arr, &reps),
                2 => few4_k::<2>(arr, &reps),
                3 => few4_k::<3>(arr, &reps),
                _ => few4_k::<4>(arr, &reps),
            }
        }

        fn few4_k<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
            #[cfg(feature = "ab")]
            if crate::v2::devour::AB_FEW4_FAST.load(std::sync::atomic::Ordering::Relaxed) {
                return few4_k32::<KN>(arr, reps);
            }
            let mut c = [0usize; KN];
            for &x in arr.iter() {
                for j in 0..KN {
                    c[j] += (x == reps[j]) as usize;
                }
            }
            if c.iter().sum::<usize>() != arr.len() {
                return false;
            }
            let mut at = 0;
            for j in 0..KN {
                arr[at..at + c[j]].fill(reps[j]);
                at += c[j];
            }
            true
        }

        /// Dev only (feature `ab`): `few4_k` with 32-bit counters on the
        /// keys' bits, 4 lanes per value (the 64-bit counters halve the
        /// vector lanes; one counter per value chains its adds).
        #[cfg(feature = "ab")]
        #[inline(never)]
        fn few4_k32<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
            let r: [u32; KN] = std::array::from_fn(|j| bits_of_one(reps[j]));
            let tot = {
                let bits: &[u32] = bits_of(arr);
                let mut c = [[0u32; 8]; KN];
                let (blocks, rest) = bits.as_chunks::<8>();
                for b in blocks {
                    for j in 0..KN {
                        for l in 0..8 {
                            c[j][l] += (b[l] == r[j]) as u32;
                        }
                    }
                }
                let mut tot = [0usize; KN];
                for j in 0..KN {
                    tot[j] = c[j].iter().map(|&x| x as usize).sum::<usize>()
                        + rest.iter().filter(|&&x| x == r[j]).count();
                }
                tot
            };
            if tot.iter().sum::<usize>() != arr.len() {
                return false;
            }
            let mut at = 0;
            for j in 0..KN {
                arr[at..at + tot[j]].fill(reps[j]);
                at += tot[j];
            }
            true
        }

        // The short arrays: the probes of `short32`, its scan and bounds.
        /// Rule A on 8 spread probes: a span under 1024 values (the SIMD
        /// networks beat `short32` there up to 512 keys: Composite 0.72-0.78,
        /// Clusters 0.76-0.84, Exponential 0.68-0.74).
        #[inline(always)]
        pub(crate) fn net_narrow(bits: &[u32]) -> bool { (probes_span(bits) as usize) < 1024 }

        /// Span of 8 spread keys (encoded).
        #[inline(always)]
        fn probes_span(bits: &[u32]) -> u32 {
            let step = bits.len() / 8;
            let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
            for i in 1..8 {
                let e = codec(bits[i * step]);
                lo = lo.min(e);
                hi = hi.max(e);
            }
            hi - lo
        }

        /// 8 spread keys (encoded) spanning at
        /// least n values: the whole array does too (the sample's span is
        /// a lower bound), so no count path of `short32` can apply.
        #[inline(always)]
        pub(crate) fn probes_wide(bits: &[u32]) -> bool {
            let n = bits.len();
            let step = n / 8;
            let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
            for i in 1..8 {
                let e = codec(bits[i * step]);
                lo = lo.min(e);
                hi = hi.max(e);
            }
            (hi - lo) as usize >= n
        }

        /// The one pass of `short32` on raw bits: the ORs of the distances
        /// to the first key above and below it, the descents, the first
        /// key (encoded), whether a key lies below it.
        #[inline(always)]
        fn short_scan(bits: &[u32]) -> (u32, u32, usize, u32, bool) {
            let e0 = codec(bits[0]);
            let (up, down, desc, any) = bits.iter().zip(&bits[1..]).fold(
                (0u32, 0u32, 0u32, 0u32),
                |(u, dn, d, a_), (&a, &b)| {
                    let (ea, eb) = (codec(a), codec(b));
                    let x = eb.wrapping_sub(e0);
                    let below = ((x as i32) >> 31) as u32;
                    (u | (x & !below), dn | (!x & below), d + (ea > eb) as u32, a_ | below)
                },
            );
            (up, down, desc as usize, e0, any != 0)
        }

        /// Bounds of the encoded keys from the scan of `short32` (powers of
        /// two around the first key); `None` beyond 30 bits either side.
        #[inline(always)]
        pub(crate) fn short_bounds(
            up: u32,
            down: u32,
            e0: u32,
            any_below: bool,
        ) -> Option<(u32, u32)> {
            let tp = 32 - up.leading_zeros();
            let tn = 32 - down.leading_zeros();
            // No key below the first one: the low bound is the first key
            // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
            // 0..n starting at their minimum).
            let below = if !any_below { 0 } else { 1u32 << tn };
            if tp < 31 && tn < 31 {
                let low = if profile::BOUNDS_FIX || ab_flag!(AB_BOUNDS_FIX) {
                    Some(e0.saturating_sub(below))
                } else {
                    e0.checked_sub(below)
                };
                match (low, e0.checked_add((1u32 << tp) - 1)) {
                    (Some(l), Some(h)) => Some((l, h)),
                    _ => None,
                }
            } else {
                None
            }
        }

        /// 8 spread probes, given up at the 5th value. One value 5 times or
        /// more and the others once (Sparse): `sort_unstable`. At most 4
        /// values: `few4_early`, else many duplicates (FakeZipf):
        /// `sort_unstable` (its partitions set the keys equal to the pivot
        /// aside at once).
        #[inline(never)]
        fn probe8(arr: &mut [Key]) -> bool {
            let n = arr.len();
            let mut p = [arr[0]; 8];
            for i in 0..8 {
                p[i] = arr[i * (n - 1) / 7];
            }
            let mut vals = [p[0]; 4];
            let mut cnt = [0usize; 4];
            let mut k = 0;
            for &x in p.iter() {
                match vals[..k].iter().position(|&v| v == x) {
                    Some(j) => cnt[j] += 1,
                    None if k < 4 => {
                        vals[k] = x;
                        cnt[k] = 1;
                        k += 1;
                    },
                    None => return false,
                }
            }
            let top = *cnt[..k].iter().max().unwrap();
            if top >= 5 && top + (k - 1) == 8 {
                trace!("short32_dominant");
                #[cfg(feature = "ab")]
                if crate::v2::devour::AB_DOM_ASIDE.load(std::sync::atomic::Ordering::Relaxed) {
                    let j = (0..k).max_by_key(|&j| cnt[j]).unwrap();
                    dominant_aside(arr, vals[j]);
                    return true;
                }
                arr.sort_unstable();
                return true;
            }
            if few4_early(arr, &p[..]) {
                trace!("short32_few4");
                return true;
            }
            trace!("short32_dups");
            arr.sort_unstable();
            true
        }

        /// `few4` giving up at the first block of 64 keys holding a key
        /// outside the representatives (`few4` reads every key first). The 4
        /// comparisons of a key without a `j < k` test (missing values padded
        /// with copies, their counts ignored), u32 counters per block:
        /// vectorized (Few 4 at 300-600 keys was 1.6-1.8x slower than
        /// blazing on the Surface).
        fn few4_early(arr: &mut [Key], sample: &[Key]) -> bool {
            let mut reps = [sample[0]; 4];
            let mut k = 1;
            for &v in &sample[1..] {
                if !reps[..k].contains(&v) {
                    if k == 4 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                }
            }
            reps[..k].sort_unstable();
            let mut c = [0usize; 4];
            let pad = reps[0];
            for r in reps[k..].iter_mut() {
                *r = pad;
            }
            for chunk in arr.chunks(64) {
                let mut cc = [0u32; 4];
                for &x in chunk {
                    for j in 0..4 {
                        cc[j] += (x == reps[j]) as u32;
                    }
                }
                let hit: u32 = cc[..k].iter().sum();
                if hit as usize != chunk.len() {
                    return false;
                }
                for j in 0..k {
                    c[j] += cc[j] as usize;
                }
            }
            let mut at = 0;
            for j in 0..k {
                arr[at..at + c[j]].fill(reps[j]);
                at += c[j];
            }
            true
        }

        // The detectors of the larger arrays.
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
    };
}
