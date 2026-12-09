//! The detectors of the char chain (`chain_char!` in `devour/char`), moved here from the chain's
//! parts: the macro `char_detectors!`, invoked once in the chain's module, so that its items see
//! the module's header (`Key`, `codec`, the engines' aliases) and the other parts, as when they
//! were included there. `runs_of_equal`, outside the macro, is a plain function (`devour::char`
//! imports it).

macro_rules! char_detectors {
    () => {
        // The global trend kept on ARM beyond `DLSD_MAX` (`sort_chunk`).
        /// ARM, beyond `DLSD_MAX`: keys with a global trend (timestamps with
        /// jitter, nearly sorted keys) stay with the chain's engines (Surface
        /// cold: Wide jitter 1.18-1.19, Wide near sorted 1.11-1.16 through
        /// the half buffer at 600k-1M; with this rule 0.84-0.93 of it). Local
        /// order alone (short sorted runs) keeps the half buffer (1.17-1.40
        /// without it). x86 keeps it for all (Ryzen 0.86-0.91 on both).
        #[inline(always)]
        fn arm_trend(bits: &[u32]) -> bool {
            cfg!(target_arch = "aarch64") && globally_ordered(bits)
        }

        // Few values on the sample, the head's probes, a sorted head with a short tail,
        // the large keys to the DLSD, the constant and equal tests, heavy keys.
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
        /// `big_bits()` on 256 spread keys (one bit of margin) → the DLSD;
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

        /// Whether the array is constant, on the targets where this step
        /// beats `presorted`'s equality test: ARM (Surface: Equal 500
        /// 0.79-0.81, 1k-200k 0.57-0.76 with 16 accumulators); x86 from
        /// `EQUAL_LONG_MIN` keys, a first block of 128 keys then blocks
        /// of 4096 (idea of blazing-radix: long loops without an exit;
        /// Ryzen / Haswell Equal 10M 0.92-0.94). Below it on x86, the XOR
        /// scans lost to `presorted` (2k-20k 1.14-1.21, 100-100k 1.1-2x).
        #[inline(always)]
        fn constant(arr: &mut [Key]) -> bool {
            let n = arr.len();
            if arr[0] != arr[n - 1] || arr[n / 2] != arr[0] {
                return false;
            }
            if cfg!(target_arch = "aarch64") {
                return all_equal_xor(bits_of(arr));
            }
            n >= EQUAL_LONG_MIN && equal_long_blocks(bits_of(arr))
        }

        /// x86: the long-block constant scan from this many keys (3M: a
        /// tie; 10M: 0.92-0.94).
        const EQUAL_LONG_MIN: usize = 4_000_000;

        /// Every key equal to the first (ends and middle checked first).
        #[inline]
        fn all_equal_xor(b: &[u32]) -> bool {
            let (n, f) = (b.len(), b[0]);
            if b[n - 1] != f || b[n / 2] != f {
                return false;
            }
            // 16 independent accumulators per block of 256 (4 NEON
            // registers, no chain of ORs waiting on each other): cold,
            // Surface Equal 1k-200k 0.57-0.76 of one accumulator. From
            // 1M keys, blocks of 1024 (1M-10M 0.96-0.97).
            if n >= 1_000_000 {
                return equal_blocks::<1024>(b, f);
            }
            equal_blocks::<256>(b, f)
        }

        /// `all_equal_xor` by blocks of `B` keys on 16 accumulators.
        #[inline(always)]
        fn equal_blocks<const B: usize>(b: &[u32], f: u32) -> bool {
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

        /// Length of the ascending prefix of `b` (code points, below 2^31:
        /// compared as i32), blocks of 64 pairs without branch, the
        /// failing block searched for the exact end.
        #[inline]
        fn asc_len_i32(b: &[u32]) -> usize {
            let n = b.len();
            let mut i = 0;
            while i + 64 < n {
                let mut good = true;
                let w = &b[i..i + 65];
                for k in 0..64 {
                    good &= (w[k] as i32) <= (w[k + 1] as i32);
                }
                if !good {
                    break;
                }
                i += 64;
            }
            while i + 1 < n {
                if b[i] <= b[i + 1] {
                    i += 1;
                } else {
                    return i + 1;
                }
            }
            n
        }

        /// Every key equal to the first: a first block of 128 keys (an early
        /// exit for varying keys), then blocks of 4096 on one accumulator.
        fn equal_long_blocks(b: &[u32]) -> bool {
            let f = b[0];
            let block = |blk: &[u32]| blk.iter().fold(0, |a, &v| a | (v ^ f)) == 0;
            let (head, tail) = b.split_at(128);
            block(head) && tail.chunks(4096).all(block)
        }

        /// The heavy values (1 to 4 holding a quarter of the sample)
        /// extracted, the other keys sorted by the chain (`heavy`).
        fn heavy_try(
            arr: &mut [Key],
            sample: [Key; crate::v2::detectors::special::SAMPLE],
        ) -> bool {
            heavy_from_spread(arr, sample, 0, &|r: &mut [Key]| sort(r), |x, y| x == y, |x, y| x < y)
        }

        // The quick count of narrow keys, the equal neighbours.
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
            let mut c = [0usize; KN];
            // u32 counters per block of 2^16 keys: twice the vector lanes
            // of usize ones (cold, Yes / No 10k-10M: Ryzen 0.50-0.88,
            // Surface 0.51-0.71, Haswell 0.53-0.95).
            for block in arr.chunks(1 << 16) {
                let mut b = [0u32; KN];
                for &x in block {
                    for j in 0..KN {
                        b[j] += (x == reps[j]) as u32;
                    }
                }
                for j in 0..KN {
                    c[j] += b[j] as usize;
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

        // The short arrays: the scan and bounds of `short32`, its probes.
        /// The one pass of `short32` on raw bits: the ORs of the distances
        /// to the first key above and below it, the first key (encoded),
        /// whether a key lies below it.
        #[inline(always)]
        fn short_scan(bits: &[u32]) -> (u32, u32, u32, bool) {
            let e0 = codec(bits[0]);
            let (up, down, any) = bits[1..].iter().fold((0u32, 0u32, 0u32), |(u, dn, a_), &b| {
                let x = codec(b).wrapping_sub(e0);
                let below = ((x as i32) >> 31) as u32;
                (u | (x & !below), dn | (!x & below), a_ | below)
            });
            (up, down, e0, any != 0)
        }

        /// Bounds of the encoded keys from the scan of `short32` (powers of
        /// two around the first key); `None` beyond 30 bits either side.
        #[inline(always)]
        fn short_bounds(up: u32, down: u32, e0: u32, any_below: bool) -> Option<(u32, u32)> {
            let tp = 32 - up.leading_zeros();
            let tn = 32 - down.leading_zeros();
            // No key below the first one: the low bound is the first key
            // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
            // 0..n starting at their minimum).
            let below = if !any_below { 0 } else { 1u32 << tn };
            if tp < 31 && tn < 31 {
                // The low bound clamped to 0: code points are never negative,
                // and text holds the newline (10) near it (dropping the bounds
                // there sent text to the DLSD: Digits CSV 500 2x slower).
                match (Some(e0.saturating_sub(below)), e0.checked_add((1u32 << tp) - 1)) {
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

        // The detectors of the larger arrays, the range first.
        /// The detectors, on one spread sample (sorted once, only when the detectors
        /// that need it in order are reached).
        fn detect(arr: &mut [Key]) -> bool {
            let mut sample = spread(arr);
            chain! {
                return true;
                "few4" => try few4(arr, &sample);
                "range" => try detectors::range(arr, &sample);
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

        /// The narrow-range count on the spread sample, before the repair,
        /// when the sample holds more than two values within fewer than n
        /// integers.
        #[inline(always)]
        fn range_first(arr: &mut [Key]) -> bool {
            let sample = spread(arr);
            // One or two values: `few4` (two tests per key) beats the count
            // (Yes / No).
            let first = sample[0];
            let second = sample.iter().copied().find(|&v| v != first).unwrap_or(first);
            if sample.iter().all(|&v| v == first || v == second) {
                return false;
            }
            // A sample spanning n values or more: no full read for a count
            // that would fail or lose (Wide pipe organ 1.04-1.37 on the Ryzen
            // with it: its repair is a reversal).
            let (lo, hi) = sample.iter().fold((u32::MAX, 0), |(l, h), &v| {
                let e = codec(v as u32);
                (l.min(e), h.max(e))
            });
            if (hi - lo) as usize >= arr.len() {
                return false;
            }
            // A sample within one block of 256 values (text): the keys counted
            // on their low byte (`byte_count`), unless they come in long runs
            // of one value (Plateaus, Near sorted: the run count) or one value
            // dominates the sample (Padded: the window count). Cold, text
            // 10k-1M: Ryzen 0.92-0.97, Haswell 0.78-0.82, Surface 0.56-0.97;
            // Late emoji (one late outlier) 0.26-0.40.
            if (lo >> 8) == (hi >> 8)
                && !super::runs_of_equal(bits_of(arr))
                && !dominant(&sample, |x, y| x == y)
                && super::byte_count(bits_of(arr), lo & !255)
            {
                trace!("byte_count");
                return true;
            }
            // One value dominating wide keys (Wide sparse): extracted at once
            // (one pass sets the other keys aside, only those sorted); one
            // counter would take 90 % of the increments, each waiting on the
            // previous one (Surface 10M 0.28 of the count). Narrow keys
            // (Padded) stay counted (x86: extracted 1.4-1.7x slower).
            if (hi - lo) as usize >= 1 << 16
                && arr.len() >= HEAVY_MIN
                && dominant(&sample, |x, y| x == y)
                && heavy_try(arr, sample)
            {
                trace!("dominant_heavy");
                return true;
            }
            // No count whose table leaves the L2, unless one value dominates
            // the sample (Wide sparse: counted well anyway). Wide keys at
            // 10M span 1.1M integers (a 4.4 MB table): Wide pipe organ 10M
            // 0.47-0.55 on the Ryzen / Haswell; the Surface's 12 MB L2 keeps
            // its tables, the rule never fires there.
            if (hi - lo) as usize * 4 > crate::v2::cache::l2_bytes()
                && !dominant(&sample, |x, y| x == y)
            {
                return false;
            }
            detectors::range(arr, &sample)
        }
    };
}

/// At least 56 of 64 spread aligned quadruples made of one value (as the
/// run count's own test).
pub(crate) fn runs_of_equal(keys: &[u32]) -> bool {
    let (quads, _) = keys.as_chunks::<4>();
    if quads.len() < 64 {
        return false;
    }
    let step = quads.len() / 64;
    (0..64)
        .filter(|&i| {
            let q = quads[i * step];
            q[0] == q[1] && q[1] == q[2] && q[2] == q[3]
        })
        .count()
        >= 56
}
