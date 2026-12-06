//! Dev only (feature `ab`): the 32-bit chain's stack DLSD (`sort_stack32.rs`)
//! made generic for 64-bit keys (the packed LSD and the plain LSD as
//! parameters, each decision behind a bit of `$rules`), to port its
//! decisions to u64 / i64 one by one. The 32-bit instances keep
//! `sort_stack32.rs` unchanged.

/// Smallest and largest key (encoded when `RAW`) and the bits that vary (an
/// OR of each key XOR the first), in two reads.
macro_rules! dlsd_min_max_var_split {
    ($uint:ty) => {
        #[inline(always)]
        fn min_max_var<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint, $uint) {
            // The library's min / max (AVX2 on x86-64 for 64-bit keys, the
            // plain loop vectorised on aarch64), then the OR of the XORs in
            // its own vectorisable loop. One fused three-accumulator loop was
            // neither: on x86 it was the scalar cmov chain again, 12-17 %
            // of the whole DLSD at 500-5000 keys (Ryzen, Haswell).
            let (min, max) = min_max::<RAW>(keys);
            let first = enc::<RAW>(keys[0]);
            let var = keys.iter().fold(0 as $uint, |v, &k| v | (enc::<RAW>(k) ^ first));
            (min, max, var)
        }
    };
}

macro_rules! dlsd_sort_stack32x64 {
    ($uint:ty, $alias_min:path, $pack:ident, $plain:ident, $rules:expr, $dev:expr) => {
        /// The decisions this instance keeps (`$rules`, a compile-time mask:
        /// 1 the sorted sample with its gap cut and composite test, 2 the
        /// packed bits, 4 the two-digit plan, 8 the low constant bits left
        /// out; 15 for the 32-bit chain). Dev only (`$dev` instances,
        /// feature `ab`): further narrowed at run time by the env mask
        /// `AB_D32` (read once; unset: all of `$rules`).
        #[inline(always)]
        fn d32(bit: u32) -> bool {
            if $rules & bit == 0 {
                return false;
            }
            if !$dev {
                return true;
            }
            #[cfg(feature = "ab")]
            {
                // Read once per thread into a plain cell: a `OnceLock` read
                // (atomic load + branch) at every recursion level cost 5 % on
                // skewed keys (Clusters, Composite, Exponential, RootDup).
                thread_local! {
                    static M: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
                }
                let m = M.with(|c| {
                    let v = c.get();
                    if v != u32::MAX {
                        return v;
                    }
                    let v = std::env::var("AB_D32").ok().and_then(|x| x.parse().ok()).unwrap_or(15);
                    c.set(v);
                    v
                });
                return m & bit != 0;
            }
            #[allow(unreachable_code)]
            true
        }

        dlsd_stack_parts!($uint, $alias_min, true);
        dlsd_min_max_var_split!($uint);

        /// ARM: the sorted sample from this many keys only (the gap cut wins
        /// from 5000 keys, the composite test from 16 384; below, the sample
        /// cost 3-5 % of the DLSD at 500-1000 keys on the Surface).
        const SAMPLE_ARM_MIN: usize = 4096;

        /// Composite keys go to the LSD in this size range (the sample is
        /// too small below; beyond, the chain's LSD takes every key).
        const COMPOSITE: std::ops::Range<usize> = 16_384..262_144;

        /// The packed bits up to this many keys.
        const PACK_MAX: usize = 1 << 20;

        /// Two balanced exact digits for this many varying bits.
        const PLAN_BITS: std::ops::RangeInclusive<u32> = 17..=22;

        /// x86: the two-digit plan up to this many keys too (at least two
        /// keys per bucket).
        const PLAN_SMALL_MAX: usize = 8192;

        /// Sorts raw bits.
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            let n = bits.len();
            let sampled = d32(1) && (cfg!(not(target_arch = "aarch64")) || n >= SAMPLE_ARM_MIN);
            if !sampled || n <= small_limit() {
                with_scratch(bits);
                return;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n.min(STACK_KEYS)], heap: &mut heap };
            let mut sst = [0 as $uint; STACK_SAMPLE];
            let mut sheap: Vec<$uint> = Vec::new();
            let sample = sorted_sample(bits, &mut sst, &mut sheap);
            if gap_split(bits, &mut scratch, sample) || sample_to_lsd(bits, sample) {
                return;
            }
            dlsd_rec::<true>(bits, &mut scratch, Some(sample), None);
        }

        /// The spread sample of the encoded keys, sorted.
        #[inline(always)]
        fn sorted_sample<'a>(
            bits: &[$uint],
            stack: &'a mut [$uint; STACK_SAMPLE],
            heap: &'a mut Vec<$uint>,
        ) -> &'a mut [$uint] {
            let n = bits.len();
            let sample = sample_slots(stack, heap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = w::encode_key(bits[spread_position(i, n)]);
            }
            sample.sort_unstable();
            sample
        }

        /// Two narrow packs far apart (Bimodal): cut at the middle of the
        /// widest gap of the sample, each side sorted alone on its own
        /// narrow range (Surface: Bimodal i32 0.54-0.87; Ryzen 0.66-0.96).
        fn gap_split(bits: &mut [$uint], scratch: &mut Scratch, sample: &[$uint]) -> bool {
            let (smin, smax) = (sample[0], sample[sample.len() - 1]);
            if smax == smin {
                return false;
            }
            let (mut g, mut at) = (0 as $uint, 0);
            for i in 1..sample.len() {
                let d = sample[i] - sample[i - 1];
                if d > g {
                    g = d;
                    at = i;
                }
            }
            let total = smax - smin;
            if at == 0 || sample[at - 1] - smin > total >> 8 || smax - sample[at] > total >> 8 {
                return false;
            }
            trace!("gap_split");
            let j = partition_at(bits, sample[at - 1] + g / 2);
            let (lo, hi) = bits.split_at_mut(j);
            dlsd_rec::<true>(lo, scratch, None, None);
            dlsd_rec::<true>(hi, scratch, None, None);
            true
        }

        /// Branch-free partition: keys whose encoding is at most `t` first;
        /// returns their count.
        fn partition_at(bits: &mut [$uint], t: $uint) -> usize {
            let mut j = 0;
            for i in 0..bits.len() {
                let x = bits[i];
                let c = w::encode_key(x) <= t;
                bits[i] = bits[j];
                bits[j] = x;
                j += c as usize;
            }
            j
        }

        /// Decisions on the sorted sample that send the keys to the LSD:
        /// composite keys (seen on this sample, taken anyway: the DLSD sizes
        /// its prefix for the tenants, 1.1-1.25x slower), an exact prefix
        /// over nearly the whole key.
        fn sample_to_lsd(bits: &mut [$uint], sample: &mut [$uint]) -> bool {
            let n = bits.len();
            if COMPOSITE.contains(&n) && composite_sample(sample) {
                trace!("lsd_composite_s");
                w::lsd(bits);
                return true;
            }
            let (smin, smax) = (sample[0], sample[sample.len() - 1]);
            if smax == smin {
                return false;
            }
            let top = <$uint>::BITS - (smax - smin).leading_zeros();
            let l = Layout::new(sample_prefix(sample, smin, n, top), top, n);
            if whole_key_to_lsd::<true>(&l, top) {
                trace!("dlsd_to_lsd");
                w::lsd(bits);
                return true;
            }
            false
        }

        /// Prefix length from the sorted sample, relative to its smallest key.
        fn sample_prefix(sample: &[$uint], smin: $uint, n: usize, top: u32) -> u32 {
            let mut st = [0 as $uint; STACK_SAMPLE];
            let mut heap: Vec<$uint> = Vec::new();
            let rel = sample_slots(&mut st, &mut heap, sample.len());
            for (r, &k) in rel.iter_mut().zip(sample.iter()) {
                *r = k - smin;
            }
            prefix_from_sample(rel, n, top)
        }

        /// Composite keys on a sorted sample of encoded keys: 8 to 64
        /// distinct high halves spanning at least 16 times their count, at
        /// least 4 groups of two keys or more, uniform low halves in 3
        /// groups of 4.
        fn composite_sample(k: &[$uint]) -> bool {
            let half = <$uint>::BITS / 2;
            let low_mask = ((1 as $uint) << half) - 1;
            let s = k.len();
            let (mut distinct, mut groups, mut wide) = (1usize, 0usize, 0usize);
            let mut start = 0;
            for i in 1..=s {
                if i == s || k[i] >> half != k[start] >> half {
                    if i - start >= 2 {
                        groups += 1;
                        let spread = (k[i - 1] & low_mask) - (k[start] & low_mask);
                        wide += (spread >= (1 as $uint) << (half - 2)) as usize;
                    }
                    if i < s {
                        distinct += 1;
                        start = i;
                    }
                }
            }
            let span = ((k[s - 1] >> half) - (k[0] >> half)) as usize;
            (8..=64).contains(&distinct)
                && span >= 16 * distinct
                && groups >= 4
                && wide * 4 >= groups * 3
        }

        /// `RAW`: `keys` hold raw bits, else encoded keys; output: raw bits.
        /// `pre`: the sorted spread sample of the encoded keys, when taken.
        fn dlsd_rec<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            pre: Option<&mut [$uint]>,
            known: Option<($uint, $uint)>,
        ) {
            let n = keys.len();
            if n <= small_limit() {
                sort_small::<RAW>(keys);
                return;
            }
            let (min, max, var) = match known {
                Some((a, b)) => (a, b, 0),
                None => min_max_var::<RAW>(keys),
            };
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            // The low bits equal in every key are left out of the prefix.
            let low = if var == 0 || !d32(8) { 0 } else { var.trailing_zeros().min(top - 1) };
            if (d32(2) && try_pack::<RAW>(keys, var))
                || (d32(4) && try_plan::<RAW>(keys, scratch, min, low, top))
            {
                return;
            }
            let layout = Layout::above(prefix_bits::<RAW>(keys, min, top, pre), top, n, low);
            if whole_key_to_lsd::<RAW>(&layout, top) {
                trace!("dlsd_to_lsd");
                w::lsd(keys);
                return;
            }
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }

        /// The varying bits form pieces such that packing them in the
        /// digits saves a pass: the packed LSD, up to `PACK_MAX` keys (below
        /// 8192 keys, two packed passes at most); dense keys above 65 536
        /// stay (the DLSD's one wide pass). EightDup 0.55-0.91, Bitfield,
        /// multiples.
        fn try_pack<const RAW: bool>(keys: &mut [$uint], var: $uint) -> bool {
            let n = keys.len();
            let dense = n > 65_536 && var.count_ones() <= usize::BITS - n.leading_zeros();
            if n > PACK_MAX || var == 0 || dense {
                return false;
            }
            // Varying bits in one contiguous run (most keys) cannot save a
            // digit: out before `saves_vs_span`, which builds its digits in
            // a `Vec` (a heap allocation per call: 2-4 % of the DLSD at
            // 1k-2k keys on the Surface).
            let run = var >> var.trailing_zeros();
            if run & run.wrapping_add(1) == 0 {
                return false;
            }
            let Some(passes) = crate::v2::engines::lsd::pack::$pack::saves_vs_span(var, n) else {
                return false;
            };
            // Below 8192 keys the DLSD beats three packed passes (Bitfield
            // 1k-5k 1.06-1.17 on the Surface); two pay (EightDup 0.71-0.77).
            if n < 8192 && passes > 2 {
                return false;
            }
            trace!("pack");
            packed::<RAW>(keys, var);
            true
        }

        /// The packed bits where the chain takes the LSD (beyond the DLSD's
        /// sizes): the packed LSD when it makes fewer passes, up to
        /// `PACK_MAX` keys; `false`: nothing done (one read for the mask).
        #[allow(dead_code)]
        pub(crate) fn packed_big(bits: &mut [$uint]) -> bool {
            if bits.len() > PACK_MAX {
                return false;
            }
            let (_, _, var) = min_max_var::<true>(bits);
            let n = bits.len();
            // x86: dense keys stay with the LSD (EightDup 1M 1.05-1.07 on the
            // Ryzen; 0.89-0.96 on the Surface).
            let dense = var.count_ones() <= usize::BITS - n.leading_zeros();
            if var == 0
                || (cfg!(not(target_arch = "aarch64")) && dense)
                || !crate::v2::engines::lsd::pack::$pack::saves_at_lsd(var, n)
            {
                return false;
            }
            packed::<true>(bits, var);
            true
        }

        /// The packed LSD on the encoded keys, output raw.
        fn packed<const RAW: bool>(keys: &mut [$uint], var: $uint) {
            for k in keys.iter_mut() {
                *k = enc::<RAW>(*k);
            }
            if !crate::v2::engines::lsd::pack::$pack::lsd(keys, var) {
                crate::v2::engines::lsd::$plain::lsd(keys);
            }
            decode_all(keys);
        }

        /// 17 to 22 varying bits above the low constant ones: the DLSD's
        /// passes in two balanced exact digits (the radix grid: 0.65-0.95 of
        /// the best engine). Up to `PLAN_SMALL_MAX` keys (x86) at least two
        /// keys per bucket (700-1000 keys with 2048 buckets lost 1.1-1.6x);
        /// above, dense keys (at most log2(n) + 1 varying bits) stay.
        fn try_plan<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            low: u32,
            top: u32,
        ) -> bool {
            let n = keys.len();
            let b = top - low;
            let log_n = usize::BITS - 1 - n.leading_zeros();
            let small =
                cfg!(not(target_arch = "aarch64")) && n <= PLAN_SMALL_MAX && b.div_ceil(2) < log_n;
            let big = n > PLAN_SMALL_MAX && b > log_n + 1;
            if !PLAN_BITS.contains(&b) || !(small || big) {
                return false;
            }
            if small {
                trace!("plan2");
            } else {
                trace!("plan2_big");
            }
            let width = b.div_ceil(2);
            let buckets = 1usize << width;
            let layout = Layout {
                width,
                digits: 2,
                base: low,
                buckets,
                mask: (buckets - 1) as $uint,
                exact: true,
            };
            sort_prefix::<RAW>(keys, scratch, min, &layout);
            true
        }
    };
}
