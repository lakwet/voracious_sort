//! The detectors of the u64 / i64 chain (`chain64!` in `devour/chain64`), moved here from the
//! chain's parts: the macro `chain64_detectors!`, invoked once in the chain's module, so that its
//! items see the module's header (`Key`, `enc64`, `code`, the engines' aliases) and the other
//! parts, as when they were included there.

macro_rules! chain64_detectors {
    () => {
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
            use crate::v2::devour::narrow64::{bounds, narrow_known};
            spread_span(bits) <= 1 << 33 && narrow_known(bits, bounds(bits, code), code, code)
        }

        /// Keys with a global trend and no local order, 16 spread keys
        /// within 32 bits: narrowed when the bounds read confirms the span.
        #[inline(never)]
        fn narrow_trend(bits: &mut [u64]) -> bool {
            use crate::v2::decide::shape::{globally_ordered, locally_ordered};
            use crate::v2::devour::narrow64::{bounds, narrow_known};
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
            use crate::v2::runs::verge::scan::{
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

        /// Dev only (feature `ab`): more than `FEW_MAX` values for sure
        /// (Chao1, a lower bound of the number of values from the
        /// spread sample's d values, f1 seen once, f2 twice:
        /// `d + f1 (f1 - 1) / 2 (f2 + 1)`). Heavy 4 (40 % random keys) passes `few`'s
        /// half-distinct test, then fails its count after ~640 keys and
        /// a 12 KiB table; a sample's singletons alone (Good-Turing)
        /// also rejected EightDup 2048, whose values repeat a few times.
        fn few_hopeless(sample: &[Key; SAMPLE], _n: usize) -> bool {
            const SLOTS: usize = 2 * SAMPLE;
            let mut keys = [0 as Key; SLOTS];
            let mut counts = [0u8; SLOTS];
            for &v in sample {
                let mut h = ((v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 57) as usize;
                while counts[h] != 0 && keys[h] != v {
                    h = (h + 1) & (SLOTS - 1);
                }
                keys[h] = v;
                counts[h] += 1;
            }
            let seen = |k: u8| counts.iter().filter(|&&c| c == k).count();
            let (d, f1, f2) = (SLOTS - seen(0), seen(1), seen(2));
            d + f1 * f1.saturating_sub(1) / (2 * (f2 + 1)) > crate::v2::detectors::special::FEW_MAX
        }

        // The global trend, the full pass of narrow keys.
        /// 17 keys at even positions mostly going one way (12 of their 16
        /// pairs): a sorted array with some disorder (Middle, Front,
        /// Asc10pct: the path's work), not many short runs (saw teeth,
        /// Runs: the engine's, their points falling in different runs).
        fn global_trend(arr: &[Key]) -> bool {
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
            if cfg!(target_arch = "aarch64") && var.count_ones() <= EXACT_MAX {
                trace!("light_windows");
                // The flip of the encoding (the sign bit for i64).
                sort_exact(bits, code(0), var);
                return true;
            }
            false
        }

        // The equal and order tests, few values and a dominant value, the detectors of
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
                    presorted_by::<16, 3, Key>(arr)
                } else {
                    presorted_by::<16, 0, Key>(arr)
                }
            } else if fused {
                presorted_by::<32, 3, Key>(arr)
            } else {
                presorted(arr)
            }
        }

        /// One dominant value with a long tail of distinct values on 16
        /// sample keys: the majority vote, its count at least 8 and no
        /// other value 3 times or more.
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

        /// At most 4 distinct values on the sample (Binary, Few 4): each
        /// key compared with them in one pass, the keys written back from
        /// the counts when they are all among them (else nothing written).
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

        /// The detectors, on one spread sample (sorted once, only when the
        /// detectors that need it in order are reached). `equal_pairs`:
        /// equal pairs among the probes of the near-sorted repair.
        fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
            let mut sample = spread(arr);
            chain! {
                return true;
                // ARM: at most 4 values counted by comparisons first
                // (Surface cold 10k-1M: Binary 0.51-0.68, Few 4 0.56-0.71;
                // the Ryzen's range count is faster: 1.22-1.43 there).
                "few4" if cfg!(target_arch = "aarch64") => try few4(arr, &sample);
                "range" => try detectors::range(arr, &sample);
                "plateaus" => try plateaus(arr, equal_pairs);
                // One dominant value among spread ones, short array: the
                // std partition settles the keys equal to its pivot in one
                // pass.
                "dominant" if arr.len() < DENSE_MIN
                    && dominant(&sample, |x, y| x == y)
                    => do { arr.sort_unstable() };
                "few" => try detectors::few(arr, &sample);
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
