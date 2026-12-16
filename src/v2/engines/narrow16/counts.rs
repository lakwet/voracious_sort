//! The small counting sorts of the u16 / i16 chain (`narrow16!` in `devour/narrow16`), moved here
//! from the chain's parts: the macro `narrow16_counts!`, invoked through `narrow16_engines!` in the
//! chain's module, so that its items see the module's header (`K`, `F`, `ord`, `enc16`) and the
//! other parts, as when they were included there.

macro_rules! narrow16_counts {
    () => {
        // The windows of 256 values, the tiny ranges and the high byte counted, their writer.
        /// The counting of `window256` in [`base`, `base + 255`] (keys xored with
        /// `ROT`).
        fn window_count256<const ROT: u16>(arr: &mut [u16], base: u16) -> bool {
            window_count256_in::<ROT, true>(arr, base)
        }

        /// `window_count256`; `CHECK` false: every key known inside the window
        /// (exact minimum and maximum taken), no checking pass.
        #[inline(always)]
        fn window_count256_in<const ROT: u16, const CHECK: bool>(
            arr: &mut [u16],
            base: u16,
        ) -> bool {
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
        /// written when the range is wider. At most `C::MAX` keys (one value may
        /// hold them all).
        fn tiny_range<const ROT: u16, C: Count16>(arr: &mut [u16]) -> bool {
            let n = arr.len();
            debug_assert!(n <= C::MAX);
            let (lo, hi) = arr
                .iter()
                .fold((u16::MAX, 0u16), |(l, h), &v| (l.min(v ^ ROT ^ F), h.max(v ^ ROT ^ F)));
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

        /// Tests only: `tiny_range` with 16-bit (`WIDE` false) or 32-bit counters.
        #[cfg(test)]
        pub(crate) fn tiny_range_test<const WIDE: bool>(arr: &mut [u16]) -> bool {
            if WIDE {
                tiny_range::<0, u32>(arr)
            } else {
                tiny_range::<0, u16>(arr)
            }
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
            tiny_write(
                arr,
                &c[0],
                0..256,
                |d| (((d as u16) << 8) | low) ^ F,
                |v| (ord(v) >> 8) as usize,
            );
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

        // The counting lanes of the probes, one varying byte counted.
        /// From this size the counts of the probes on four tables (keys in turn: a
        /// repeated value does not wait on its own counter); below, one.
        const LANES_MIN: usize = 1024;

        /// Up to 4 counting tables, one per lane (keys in turn). Built for recent
        /// Intel CPUs (`target-cpu=native` on a Core Ultra: `meteorlake`), the
        /// compiler loaded the 4 counters of a block by one vector gather, slow
        /// there: Bimodal, Range 16, Aligned, Small up to 2x slower than the generic
        /// build. There each counter is read by a volatile load, which it cannot
        /// gather; the lanes stay separate arrays, so their updates still overlap.
        struct Lanes<const L: usize> {
            t: [[u32; 256]; L],
        }

        impl<const L: usize> Lanes<L> {
            #[inline(always)]
            fn new() -> Self { Lanes { t: [[0; 256]; L] } }

            /// One more key of digit `d` (below 256) in lane `j` (below `L`).
            #[inline(always)]
            fn add(&mut self, j: usize, d: usize) {
                let c = &mut self.t[j][d & 255];
                // Built for recent Intel CPUs (AVX-VNNI: Alder Lake, Meteor Lake;
                // AVX-512: their server parts), whose tuning makes the compiler
                // gather the counters: the counter read by a volatile load, which
                // it cannot gather. Elsewhere the plain increment (the volatile
                // load costs Aligned 30-40 % on the Ryzen, generic build).
                #[cfg(any(target_feature = "avxvnni", target_feature = "avx512f"))]
                {
                    // SAFETY: `c` is a valid, aligned, exclusive reference.
                    let v = unsafe { std::ptr::read_volatile(c) };
                    *c = v + 1;
                }
                #[cfg(not(any(target_feature = "avxvnni", target_feature = "avx512f")))]
                {
                    *c += 1;
                }
            }

            /// The lanes summed.
            #[inline(always)]
            fn sum(&self) -> [u32; 256] {
                // One pass over the counters, the lanes added at each (as before).
                let mut c = [0u32; 256];
                for d in 0..256 {
                    let mut v = 0;
                    for j in 0..L {
                        v += self.t[j][d];
                    }
                    c[d] = v;
                }
                c
            }
        }

        /// The counts of `digit` over `a`, on `L` tables (keys in turn).
        #[inline(always)]
        fn count_lanes<const L: usize>(a: &[u16], digit: impl Fn(u16) -> usize) -> [u32; 256] {
            let mut cs = Lanes::<L>::new();
            let (blocks, rest) = a.as_chunks::<L>();
            for q in blocks {
                for j in 0..L {
                    cs.add(j, digit(q[j]) & 255);
                }
            }
            for &x in rest {
                cs.add(0, digit(x) & 255);
            }
            cs.sum()
        }

        fn one_byte_in<const S: u32, const L: usize>(a: &mut [u16]) -> bool {
            let first = a[0];
            let other = !(255u16 << S);
            let mut cs = Lanes::<L>::new();
            let mut bad = [0u16; L];
            let (blocks, rest) = a.as_chunks::<L>();
            for q in blocks {
                for j in 0..L {
                    bad[j] |= (q[j] ^ first) & other;
                    cs.add(j, ((ord(q[j]) >> S) & 255) as usize);
                }
            }
            for &x in rest {
                bad[0] |= (x ^ first) & other;
                cs.add(0, ((ord(x) >> S) & 255) as usize);
            }
            if bad.iter().fold(0, |m, &b| m | b) != 0 {
                return false;
            }
            let c = cs.sum();
            // SAFETY: `c` counts the keys of `a`: they add up to `a.len()`.
            unsafe { crate::v2::engines::lsd::short16::put_byte::<F, S>(a, &c) };
            true
        }
    };
}
