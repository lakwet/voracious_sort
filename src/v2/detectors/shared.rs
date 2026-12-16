//! The detectors written identically in several chains, defined once: macros
//! invoked in the chains' detectors (`detectors_32_char!` by `chain32` and
//! `char`, `detectors_32_64!` by those and `chain64`); their items see the
//! chain's module (`Key`, `codec`, the other parts), as before. Only the
//! functions identical token for token are here (attributes included; the
//! doc comments of `big_to_dlsd`, `dominant16` and `few4` were unified
//! first); the near copies stay in each chain.

/// The detectors identical in `chain32` and `char`.
macro_rules! detectors_32_char {
    () => {
        /// Every key equal to the first (ends and middle checked first).
        #[inline]
        pub(crate) fn all_equal_xor(b: &[u32]) -> bool {
            let (n, f) = (b.len(), b[0]);
            if b[n - 1] != f || b[n / 2] != f {
                return false;
            }
            // 16 independent accumulators per block of 256 (4 NEON
            // registers, no chain of ORs waiting on each other): cold,
            // Surface Equal 1k-200k 0.57-0.76 of one accumulator (char;
            // u32 / i32 5k-500k 0.61-0.77, level with blazing-radix). From
            // 1M keys (4 MiB), blocks of 1024: 1M-10M 0.96-0.97 on the
            // Surface, the only machine measured (u32 / i32 take this test
            // on ARM only; the M2 to check).
            if n >= 1_000_000 {
                return equal_blocks::<1024>(b, f);
            }
            equal_blocks::<256>(b, f)
        }

        /// `all_equal_xor` by blocks of `B` keys on 16 accumulators.
        #[inline(always)]
        fn equal_blocks<const B: usize>(b: &[u32], f: u32) -> bool {
            // Whole rows of 16 in every block: none left out of the test.
            const { assert!(B % 16 == 0) };
            let (blocks, rest) = b.as_chunks::<B>();
            for block in blocks {
                let (rows, _) = block.as_chunks::<16>();
                let mut acc = [0u32; 16];
                for r in rows {
                    for j in 0..16 {
                        acc[j] |= r[j] ^ f;
                    }
                }
                if acc.iter().fold(0, |a, &v| a | v) != 0 {
                    return false;
                }
            }
            rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
        }

        /// Dev only (`AB_VALUES_OLD`, the old side of the A/B): the 32-bit
        /// chains' own sample rule before `few_sample`.
        /// `few` that also gives up on a heavy-hitter
        /// sample: at most 8 values repeated and the values seen once
        /// foreseeing more than `FEW_MAX` distinct values (their share of
        /// the sample, times n: Heavy 4 at 1k-5k, whose failed counting
        /// pass cost ~1.1 ns per key); then the library's counting pass.
        #[cfg(any(feature = "ab", test))]
        pub(crate) fn few_sampled(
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
                        // The shared sample all distinct: many values.
                        // At most `FEW_MAX` values in equal shares (the
                        // case with the fewest repeats) give `SAMPLE`
                        // distinct draws with odds below
                        // exp(-64 x 63 / 512) = 0.04 %; the keys read
                        // after the sample waited for a second wave of
                        // cache misses (Snapdragon X, 8192 random keys:
                        // 393 ns to 139).
                        if distinct == SAMPLE
                            && i as usize == SAMPLE - 1
                            && !crate::v2::detectors::special::old_sample_tests()
                        {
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

        /// The key's bits as an unsigned value (the hash of `few_sampled`).
        #[cfg(any(feature = "ab", test))]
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

        /// Beyond `DLSD_MAX` keys (the LSD's range): `key - min` within
        /// `big_bits()` on 256 spread keys (one bit of margin) → the DLSD;
        /// `true` when the keys are sorted.
        fn big_to_dlsd(bits: &mut [u32]) -> bool {
            if crate::v2::cache::small_l2() {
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
    };
}

/// The detectors identical in `chain32`, `char` and `chain64`: a dominant
/// value and the distinct values on 16 sample keys, at most 4 values.
macro_rules! detectors_32_64 {
    () => {
        /// `few` of the chain (the old side of the A/B under `AB_VALUES_OLD`:
        /// the 32-bit chains' `few_sampled` below 24 576 keys).
        #[inline(always)]
        fn few_values(
            arr: &mut [Key],
            sample: &[Key; crate::v2::detectors::special::SAMPLE],
        ) -> bool {
            #[cfg(any(feature = "ab", test))]
            if crate::v2::detectors::special::old_values_rule() {
                return few_old(arr, sample);
            }
            detectors::few(arr, sample)
        }

        /// Whether `detect` sorts its sample: the heavy step or `dense` can
        /// still take it. Below `DENSE_MIN` keys the heavy step alone, on 8
        /// picks (`may_be_heavy`); from `DENSE_MIN` the two exact refusals
        /// (`dense_possible`, `heavy_possible`: 4 and 60 ns against 385 for
        /// the sort, which random keys paid for nothing).
        #[inline(always)]
        pub(crate) fn sorted_sample_pays(
            n: usize,
            sample: &[Key; crate::v2::detectors::special::SAMPLE],
        ) -> bool {
            use crate::v2::detectors::special::heavy::{heavy_possible, may_be_heavy, HEAVY_MIN};
            use crate::v2::detectors::special::{slot8, DENSE_MIN};
            if n < DENSE_MIN {
                return n >= HEAVY_MIN && may_be_heavy(sample, |x, y| x == y);
            }
            detectors::dense_possible(n, sample) || heavy_possible(sample, |x| slot8(x as u64))
        }

        /// One dominant value with a long tail of distinct values (Sparse)
        /// on 16 sample keys: the majority vote, its count at least 8 and
        /// no other value 3 times or more (FakeZipf repeats a second value:
        /// left to `few`). The full `dominant` on the 64 keys cost up to
        /// 0.8 ns per key at 250 keys (32-bit keys).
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

        /// Distinct values among the first 16 sample keys.
        #[inline(always)]
        fn distinct16(sample: &[Key]) -> usize {
            let mut distinct = 0;
            for i in 0..16 {
                distinct += !sample[..i].contains(&sample[i]) as usize;
            }
            distinct
        }
    };
}
