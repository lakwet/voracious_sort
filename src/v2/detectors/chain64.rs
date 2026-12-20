//! The detectors of the u64 / i64 chain (`chain64!` in `devour/chain64`), moved here from the
//! chain's parts: the macro `chain64_detectors!`, invoked once in the chain's module, so that its
//! items see the module's header (`Key`, `enc64`, `code`, the engines' aliases) and the other
//! parts, as when they were included there.

macro_rules! chain64_detectors {
    () => {
        // Identical in the 32-bit, char and 64-bit chains (`detectors/shared.rs`).
        detectors_32_64!();

        // The keys narrowed to 32 bits: the spread span, the large keys, the trend.
        /// Span of 16 spread keys (encoded), a hint read before the
        /// bounds (no full read when the keys are visibly wide).
        #[inline(always)]
        fn spread_span(bits: &[u64]) -> u64 {
            let n = bits.len();
            let (mut lo, mut hi) = (u64::MAX, 0u64);
            for i in 0..16 {
                let e = code(bits[i * (n - 1) / 15]);
                lo = lo.min(e);
                hi = hi.max(e);
            }
            hi - lo
        }

        /// Keys narrowed to 32 bits when 16 spread keys lie within 2^33
        /// and the bounds read shows a span of at most 32 bits.
        #[inline(never)]
        fn narrow_big(bits: &mut [u64]) -> bool {
            use crate::v2::pipelines::devour::narrow64::{bounds, narrow_known};
            spread_span(bits) <= 1 << 33 && narrow_known(bits, bounds(bits, code), code, code)
        }

        /// Keys with a global trend and no local order, 16 spread keys
        /// within 32 bits: narrowed when the bounds read confirms the span.
        #[inline(never)]
        fn narrow_trend(bits: &mut [u64]) -> bool {
            use crate::v2::detectors::shape::{globally_ordered, locally_ordered};
            use crate::v2::pipelines::devour::narrow64::{bounds, narrow_known};
            spread_span(bits) <= u32::MAX as u64
                && globally_ordered(bits)
                && !locally_ordered(bits)
                && narrow_known(bits, bounds(bits, code), code, code)
        }

        // The sorted ends and the Chao1 guard of the separate small sort.
        /// Half the array or more sorted at one end, either way (a
        /// descending prefix: Desc 10pct; a sorted suffix after random
        /// keys: Asc / Desc 10pct st), the presorted
        /// check having seen only an ascending prefix. Three spread pairs
        /// first (end, quarter, middle), then the scan to the first break.
        /// `asc_known`: the ascending prefix already measured (presorted),
        /// not scanned again; `pairs`: the adjacent pairs at the quarter
        /// and the middle tested too (they must go the same way).
        fn sorted_end_half(arr: &[Key], asc_known: bool, pairs: bool) -> bool {
            use crate::v2::detectors::verge::scan::{
                explore_backward_asc, explore_backward_desc, explore_forward_asc,
                explore_forward_desc,
            };
            let n = arr.len();
            let (h, q, l) = (n / 2, n / 4, n - 1);
            let ge = |a: usize, b: usize| arr[a] >= arr[b];
            let le = |a: usize, b: usize| arr[a] <= arr[b];
            // The adjacent pairs at the quarter and near the middle of
            // the prefix (`front`) or of the suffix, when `pairs`.
            let front =
                |f: &dyn Fn(usize, usize) -> bool| !pairs || (f(q - 1, q) && f(h - 2, h - 1));
            let back = |f: &dyn Fn(usize, usize) -> bool| {
                !pairs || (f(l - q, l - q + 1) && f(l - h + 1, l - h + 2))
            };
            (ge(0, 1) && ge(1, q) && ge(q, h) && front(&ge) && explore_forward_desc(arr, 0) >= h)
                || (!asc_known
                    && le(0, 1)
                    && le(1, q)
                    && le(q, h)
                    && front(&le)
                    && explore_forward_asc(arr, 0) >= h)
                || (le(l - 1, l)
                    && le(l - q, l - 1)
                    && le(l - h, l - q)
                    && back(&le)
                    && n - explore_backward_asc(arr, l, 0) >= h)
                || (ge(l - 1, l)
                    && ge(l - q, l - 1)
                    && ge(l - h, l - q)
                    && back(&ge)
                    && n - explore_backward_desc(arr, l, 0) >= h)
        }

        // The global trend, the full pass of narrow keys.
        /// 17 keys at even positions mostly going one way (12 of their 16
        /// pairs): a sorted array with some disorder (Middle, Front,
        /// Asc10pct: the path's work), not many short runs (saw teeth,
        /// Runs: the engine's, their points falling in different runs).
        pub(crate) fn global_trend(arr: &[Key]) -> bool {
            let n = arr.len();
            let (mut up, mut down) = (0, 0);
            for i in 0..16 {
                let (a, b) = (arr[i * n / 17], arr[(i + 1) * n / 17]);
                up += (a < b) as usize;
                down += (a > b) as usize;
            }
            up >= 12 || down >= 12
        }

        /// The spread sample (its encoded bounds `lo`, `hi` and varying
        /// bits `var`) proposes the full pass: at most `EXACT_MAX` varying
        /// bits (aarch64: the exact windows; on x86 the DLSD's two 12-bit
        /// digits are as fast), or a span below n (a count). Random keys
        /// show about 64 varying bits: no pass.
        #[inline(always)]
        fn proposes_full_pass(lo: u64, hi: u64, var: u64, n: usize) -> bool {
            use crate::v2::engines::small::windows64::EXACT_MAX;
            (cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX) || hi - lo < n as u64
        }

        /// One pass over the keys (4 lanes): bounds and varying bits. A
        /// span below n is counted, at most `EXACT_MAX` varying bits are
        /// sorted exactly by byte windows (aarch64). Returns whether the
        /// keys are sorted. The sample only proposed: every key is read,
        /// nothing is bet. Cold, 500-1000 keys, against the DLSD: TwoDup /
        /// EightDup 0.4-0.6, Int 0..n 0.7 (Surface, Haswell; the Ryzen's
        /// DLSD is as fast as the count on 1000 distinct keys: 1.14 there,
        /// the one cell lost); Normale 10 / Range 2^16 / Timestamps
        /// 0.85-0.95 on the Surface (x86: the windows lose 1.1-1.3 to
        /// the DLSD, hence aarch64 only).
        fn full_pass(arr: &mut [Key]) -> bool {
            use crate::v2::engines::small::windows64::{sort_exact, EXACT_MAX};
            let bits = bits_of(arr);
            let n = bits.len();
            let first = bits[0];
            let (mut lo, mut hi, mut var) = ([u64::MAX; 4], [0u64; 4], [0u64; 4]);
            let (quads, rest) = bits.as_chunks::<4>();
            for q in quads {
                for j in 0..4 {
                    let e = code(q[j]);
                    lo[j] = lo[j].min(e);
                    hi[j] = hi[j].max(e);
                    var[j] |= q[j] ^ first;
                }
            }
            for &b in rest {
                let e = code(b);
                lo[0] = lo[0].min(e);
                hi[0] = hi[0].max(e);
                var[0] |= b ^ first;
            }
            let lo = lo.iter().copied().min().unwrap();
            let hi = hi.iter().copied().max().unwrap();
            let var = var[0] | var[1] | var[2] | var[3];
            if var == 0 {
                trace!("light_equal");
                return true;
            }
            if hi - lo < n as u64 {
                trace!("light_count");
                let width = (hi - lo) as usize + 1;
                crate::v2::engines::counting::exact_count(bits, lo, width, code, code);
                return true;
            }
            // The flip of the encoding (the sign bit for i64).
            if cfg!(target_arch = "aarch64")
                && var.count_ones() <= EXACT_MAX
                && sort_exact(bits, code(0), var)
            {
                trace!("light_windows");
                return true;
            }
            false
        }

        // The equal and order tests, the pass of the 4-value test, the detectors of
        // the larger arrays.
        /// Every key equal to the first (ends and middle checked first),
        /// the XOR with the first key ORed per block of `CONSTANT_BLOCK`
        /// (vectorised; a 64-bit `==` is no SSE2 instruction). Cold Equal
        /// 10k-10M against the comparisons of `presorted`: Ryzen
        /// 0.76-0.87, level with the fastest rival; Haswell 0.88-0.92
        /// from 600k.
        #[inline]
        fn all_equal_xor(b: &[u64]) -> bool {
            let (n, f) = (b.len(), b[0]);
            if b[n - 1] != f || b[n / 2] != f {
                return false;
            }
            let (blocks, rest) = b.as_chunks::<CONSTANT_BLOCK>();
            for block in blocks {
                if block.iter().fold(0, |a, &v| a | (v ^ f)) != 0 {
                    return false;
                }
            }
            rest.iter().fold(0, |a, &v| a | (v ^ f)) == 0
        }

        /// `presorted` for 64-bit keys. On ARM its ordered scans by blocks
        /// of 16 pairs (Surface cold Asc 500-50k 0.65-0.95, Desc
        /// 0.81-0.95; x86 keeps 32: 16 neutral on the Ryzen, Asc
        /// 1.13-1.26 on the Haswell). A descending array reversed and
        /// checked in one pass instead of two, in explicit SIMD, where
        /// `fused_desc_64` says (x86 AVX2 always, ARM beyond 512 KiB).
        #[inline(always)]
        fn presorted64(arr: &mut [Key]) -> Result<(), Unsorted> {
            let fused = crate::v2::detectors::inspect::presorted::fused_desc_64(arr.len());
            if cfg!(target_arch = "aarch64") {
                if fused {
                    presorted_by::<16, true, Key>(arr)
                } else {
                    presorted_by::<16, false, Key>(arr)
                }
            } else if fused {
                presorted_by::<32, true, Key>(arr)
            } else {
                presorted(arr)
            }
        }

        /// Whether the sample shows at most 4 values, each seen twice (a
        /// value seen once: a tail of other values, Sparse 90 %, whose count
        /// would fail after a whole pass). x86 counts them by comparisons
        /// only then (`few4`; the range count's table otherwise: i5-4690K,
        /// cold, Binary 10 000-1M 0.55-0.73 and Few 4 0.70-0.84 of the time,
        /// Sparse 90 % 0.92-0.96, nothing slower).
        #[inline(always)]
        pub(crate) fn few_values_seen_twice(sample: &[Key]) -> bool {
            let mut reps = [sample[0]; 4];
            let mut seen = [1usize; 4];
            let mut k = 1;
            for &v in &sample[1..] {
                match reps[..k].iter().position(|&r| r == v) {
                    Some(j) => seen[j] += 1,
                    None if k == 4 => return false,
                    None => {
                        reps[k] = v;
                        k += 1;
                    },
                }
            }
            seen[..k].iter().all(|&c| c >= 2)
        }

        pub(crate) fn few4_k<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
            let n = arr.len();
            // Counted by blocks: the blocks holding keys of other values
            // recorded, the only ones read again to set those keys aside.
            let mut c = [0usize; KN];
            let mut missed: Vec<usize> = Vec::new();
            for (b, block) in arr.chunks(FEW_BLOCK).enumerate() {
                let cb = count_block::<KN>(block, reps);
                let hit: usize = cb.iter().sum();
                for j in 0..KN {
                    c[j] += cb[j];
                }
                if hit < block.len() {
                    missed.push(b);
                }
            }
            let found = c.iter().sum::<usize>();
            if found == n {
                let mut at = 0;
                for j in 0..KN {
                    arr[at..at + c[j]].fill(reps[j]);
                    at += c[j];
                }
                return true;
            }
            // Keys of other values (the sample missed them): set aside when
            // at most one in `FEW_MISSES_PER`, sorted, and merged with the
            // runs (the count's pass kept: a fifth value as the last key
            // cost the count and the radix path after it, 1.5-1.7x on the
            // Ryzen); more, refused with nothing written.
            if (n - found) * FEW_MISSES_PER > n {
                return false;
            }
            let mut misses: Vec<Key> = Vec::with_capacity(n - found);
            for &b in &missed {
                let block = &arr[b * FEW_BLOCK..((b + 1) * FEW_BLOCK).min(n)];
                misses.extend(block.iter().filter(|x| !reps[..KN].contains(x)));
            }
            misses.sort_unstable();
            let (mut at, mut m) = (0, 0);
            for j in 0..KN {
                while m < misses.len() && misses[m] < reps[j] {
                    arr[at] = misses[m];
                    at += 1;
                    m += 1;
                }
                arr[at..at + c[j]].fill(reps[j]);
                at += c[j];
            }
            arr[at..].copy_from_slice(&misses[m..]);
            true
        }

        /// At most one key in this many outside the counted values is set
        /// aside by `few4_k` (a sort of the keys set aside and a merge stay a
        /// small part of the pass). Measured against refusing at the first
        /// other value: the few4 adversary (a fifth value in the last key)
        /// 0.80-1.03 of the time instead of 1.28-1.64 (i5-4690K), Binary /
        /// Few 4 unchanged; u64 / i64 against the chain before, 32 / 495 / 1
        /// and 33 / 478 / 9 cells won / tied / lost (Surface).
        const FEW_MISSES_PER: usize = 64;

        /// Keys per block of `few4_k`'s count: the blocks holding other
        /// values are read again, 8 KiB of 64-bit keys, within the L1 data
        /// cache of every core (32 KiB and more), and the per-block sums cost
        /// little against 1024 keys (the validation blocks of blazing-radix,
        /// its idea).
        const FEW_BLOCK: usize = 1024;

        /// The keys of `block` equal to each of `reps[..KN]` (x86: SSE2).
        #[inline(always)]
        fn count_block<const KN: usize>(block: &[Key], reps: &[Key; 4]) -> [usize; KN] {
            #[cfg(target_arch = "x86_64")]
            {
                let r: [u64; 4] = std::array::from_fn(|j| reps[j] as u64);
                // SAFETY: `Key` is a 64-bit integer: its bits read as u64.
                let bits = unsafe {
                    std::slice::from_raw_parts(block.as_ptr() as *const u64, block.len())
                };
                count_equal_sse2::<KN>(bits, &r)
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let mut c = [0usize; KN];
                for &x in block {
                    for j in 0..KN {
                        c[j] += (x == reps[j]) as usize;
                    }
                }
                c
            }
        }

        /// x86: the keys equal to each of `reps[..KN]`, two keys per SSE2
        /// register (a 64-bit equality from two 32-bit ones: x86-64 without
        /// SSE4.1 has no 64-bit compare, and the plain loop stayed scalar, 8
        /// instructions a key; i5-4690K: Binary's count 0.6 of its time).
        #[cfg(target_arch = "x86_64")]
        #[inline]
        pub(crate) fn count_equal_sse2<const KN: usize>(
            bits: &[u64],
            reps: &[u64; 4],
        ) -> [usize; KN] {
            use std::arch::x86_64::*;
            let (pairs, rest) = bits.as_chunks::<2>();
            let mut c = [0usize; KN];
            // SAFETY: SSE2 is part of x86-64; the loads read 16 bytes of
            // `pairs`, the stores write 16 bytes of `t`.
            unsafe {
                let r: [__m128i; KN] = std::array::from_fn(|j| _mm_set1_epi64x(reps[j] as i64));
                let mut acc = [_mm_setzero_si128(); KN];
                for p in pairs {
                    let v = _mm_loadu_si128(p.as_ptr() as *const __m128i);
                    for j in 0..KN {
                        let e = _mm_cmpeq_epi32(v, r[j]);
                        let e64 = _mm_and_si128(e, _mm_shuffle_epi32::<0xB1>(e));
                        acc[j] = _mm_sub_epi64(acc[j], e64);
                    }
                }
                for j in 0..KN {
                    let mut t = [0u64; 2];
                    _mm_storeu_si128(t.as_mut_ptr() as *mut __m128i, acc[j]);
                    c[j] = (t[0] + t[1]) as usize;
                }
            }
            for &x in rest {
                for j in 0..KN {
                    c[j] += (x == reps[j]) as usize;
                }
            }
            c
        }

        /// The detectors, on one spread sample (sorted once, only when the
        /// detectors that need it in order are reached). `equal_pairs`:
        /// equal pairs among the probes of the near-sorted repair.
        pub(crate) fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
            let mut sample = spread(arr);
            chain! {
                return true;
                // At most 4 values counted by comparisons first: ARM always
                // (Surface cold 10k-1M: Binary 0.51-0.68, Few 4 0.56-0.71),
                // x86 when each is seen twice, by SSE2 (the scalar count was
                // slower than the range count's table: Ryzen 1.22-1.43).
                "few4" if cfg!(target_arch = "aarch64") || few_values_seen_twice(&sample)
                    => try few4(arr, &sample);
                "range" => try detectors::range(arr, &sample);
                "plateaus" => try plateaus(arr, equal_pairs);
                // One dominant value among spread ones, short array: the
                // std partition settles the keys equal to its pivot in one
                // pass.
                "dominant" if arr.len() < DENSE_MIN
                    && dominant(&sample, |x, y| x == y)
                    => do { arr.sort_unstable() };
                "few" => try detectors::few(arr, &sample);
                // A span of at most n integers, from the size whose radix
                // buffer comes as fresh pages: counted (cold, Surface:
                // EightDup 30 000-1M 0.32-0.49, TwoDup 17 000-1M
                // 0.48-0.64, Int 0..n 0.70-0.96; after `few`, which keeps
                // the arrays of few values). Not an array with a global
                // trend: the runs of the path sort a nearly sorted one
                // faster than a count (Ryzen, i64 Asc 1 per mille 30 000-
                // 300 000: 1.57-2.04 counted).
                "range_whole" if !global_trend(arr) => try detectors::range_whole(arr, &sample);
            }
            // Heavy keys and dense ranges: the sample in order.
            if !sorted_sample_pays(arr.len(), &sample) {
                return false;
            }
            sample.sort_unstable();
            chain! {
                return true;
                "heavy" => try heavy_sorted_by(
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
