//! The stack DLSD of the u32 / i32 chain: the library's steps
//! (`dlsd_stack_parts!`) with the decisions measured on 32-bit keys:
//! - on the sorted sample (x86 always; ARM from 4096 keys, where its cost
//!   pays): two far packs cut at the widest gap and sorted apart (Bimodal),
//!   composite keys to the LSD, an exact prefix over nearly the whole key to
//!   the LSD;
//! - in `dlsd_rec`: the packed bits (varying bits in pieces packed into the
//!   digits when it saves a pass), two balanced exact digits for 17 to 22
//!   varying bits, the low constant bits left out of the prefix.

/// Smallest and largest key (encoded when `RAW`) and the bits that vary (an
/// OR of each key XOR the first), in one read.
macro_rules! dlsd_min_max_var {
    ($uint:ty) => {
        #[inline(always)]
        fn min_max_var<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint, $uint) {
            let first = enc::<RAW>(keys[0]);
            let (mut min, mut max, mut var) = (<$uint>::MAX, 0 as $uint, 0 as $uint);
            for &v in keys.iter() {
                let k = enc::<RAW>(v);
                min = min.min(k);
                max = max.max(k);
                var |= k ^ first;
            }
            (min, max, var)
        }
    };
}

macro_rules! dlsd_sort_stack32 {
    ($uint:ty, $alias_min:path $(; twin $twin:ident)? $(; tf $tf:literal)?) => {
        dlsd_stack_parts!($uint, $alias_min, true $(; tf $tf)?);
        dlsd_min_max_var!($uint);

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
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::dlsd(bits) };
                }
            )?
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            let n = bits.len();
            let sampled = cfg!(not(target_arch = "aarch64")) || n >= SAMPLE_ARM_MIN;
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
        $(#[target_feature(enable = $tf)])?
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
        $(#[target_feature(enable = $tf)])?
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
        $(#[target_feature(enable = $tf)])?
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
        $(#[target_feature(enable = $tf)])?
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
            #[cfg(feature = "ab")]
            let t0 = std::time::Instant::now();
            let (min, max, var) = match known {
                Some((a, b)) => (a, b, 0),
                None => min_max_var::<RAW>(keys),
            };
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(0, t0);
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            // The low bits equal in every key are left out of the prefix.
            let low = if var == 0 { 0 } else { var.trailing_zeros().min(top - 1) };
            if try_pack::<RAW>(keys, var) || try_plan::<RAW>(keys, scratch, min, low, top) {
                return;
            }
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(1, t0);
            let prefix = prefix_bits::<RAW>(keys, min, top, pre);
            #[cfg(feature = "ab")]
            let prefix = ab_prefix_var(prefix, var, top, low, n);
            let layout = Layout::above(prefix, top, n, low);
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(2, t0);
            #[cfg(feature = "ab")]
            if ab_whole_small::<RAW>(&layout, top, n) {
                trace!("dlsd_to_lsd_small");
                use std::sync::atomic::Ordering::Relaxed;
                crate::v2::engines::lsd::FORCE_BYTES.store(true, Relaxed);
                if n <= 1024 {
                    w::lsd_stack(keys);
                } else {
                    w::lsd(keys);
                }
                crate::v2::engines::lsd::FORCE_BYTES.store(false, Relaxed);
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            if whole_key_to_lsd::<RAW>(&layout, top) {
                trace!("dlsd_to_lsd");
                w::lsd(keys);
                return;
            }
            sort_prefix::<RAW>(keys, scratch, min, &layout);
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(3, t0);
        }

        /// Dev only (feature `ab`, `AB_PREFIX_VAR`): the prefix lengthened
        /// by the bits equal in every key inside it (they separate nothing:
        /// Bitfield 26, 8 bits at 24 and 18 at 0, had a 14-bit prefix of 8
        /// useful bits, buckets of 16-31 keys left to the finish at 4000-
        /// 8000 keys: 2.0-2.3x the LSD).
        #[cfg(feature = "ab")]
        #[inline(always)]
        fn ab_prefix_var(prefix: u32, var: $uint, top: u32, low: u32, n: usize) -> u32 {
            if !crate::v2::pipelines::devour::AB_PREFIX_VAR.load(std::sync::atomic::Ordering::Relaxed) {
                return prefix;
            }
            // Bits that vary inside the prefix, then more bits below it
            // until log2(n) + 2 of them vary (enough to separate the keys:
            // Bitfield's 23-bit prefix holds 15, left as it is).
            let target = usize::BITS - n.leading_zeros() + 1;
            let mut p = prefix.min(top - low);
            let varying = |p: u32| (0..p).filter(|&i| var >> (top - 1 - i) & 1 == 1).count() as u32;
            let mut useful = varying(p);
            // Only a prefix holding constant bits (Timestamps 4000, no
            // constant bit, lengthened: 1.55x).
            if useful == p {
                return prefix;
            }
            while useful < target && p < top - low {
                p += 1;
                useful += (var >> (top - p) & 1) as u32;
            }
            if crate::v2::pipelines::devour::AB_WHOLE_DEBUG.load(std::sync::atomic::Ordering::Relaxed) {
                eprintln!(
                    "PVAR prefix {} top {} low {} useful {} -> {}",
                    prefix, top, low, useful, p
                );
            }
            p
        }

        /// Dev only (feature `ab`): `whole_key_to_lsd` on every CPU up to
        /// `AB_WHOLE_MAX` keys (0: off), the byte LSD on the stack up to 1024
        /// keys (Surface 500-1k: Composite LSD 1.06 vs DLSD 1.52, Clusters
        /// 1.02 vs 1.23, Exponential 0.91 vs 1.11 of the rival).
        #[cfg(feature = "ab")]
        #[inline(always)]
        fn ab_whole_small<const RAW: bool>(layout: &Layout, top: u32, n: usize) -> bool {
            use std::sync::atomic::Ordering::Relaxed;
            let max = crate::v2::pipelines::devour::AB_WHOLE_MAX.load(Relaxed);
            if crate::v2::pipelines::devour::AB_WHOLE_DEBUG.load(Relaxed) {
                eprintln!(
                    "WHOLE n {} top {} digits {} width {} base {} exact {}",
                    n, top, layout.digits, layout.width, layout.base, layout.exact
                );
            }
            // Mode 2: any prefix of two passes or more (Composite: a 20-bit
            // inexact prefix, two passes of 1024 buckets).
            if crate::v2::pipelines::devour::AB_WHOLE_MODE.load(Relaxed) == 2 {
                return RAW && n <= max && layout.digits >= 2;
            }
            RAW && n <= max && layout.exact && layout.digits >= 3 && top + 4 >= <$uint>::BITS
        }

        /// The varying bits form pieces such that packing them in the
        /// digits saves a pass: the packed LSD, up to `PACK_MAX` keys (below
        /// 8192 keys, two packed passes at most); dense keys above 65 536
        /// stay (the DLSD's one wide pass). EightDup 0.55-0.91, Bitfield,
        /// multiples.
        $(#[target_feature(enable = $tf)])?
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
            let Some(passes) = crate::v2::engines::lsd::pack::p32::saves_vs_span(var as u32, n)
            else {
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
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn packed_big(bits: &mut [$uint]) -> bool {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::packed_big(bits) };
                }
            )?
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
                || !crate::v2::engines::lsd::pack::p32::saves_at_lsd(var as u32, n)
            {
                return false;
            }
            packed::<true>(bits, var);
            true
        }

        /// The packed LSD on the encoded keys, output raw.
        $(#[target_feature(enable = $tf)])?
        fn packed<const RAW: bool>(keys: &mut [$uint], var: $uint) {
            for k in keys.iter_mut() {
                *k = enc::<RAW>(*k);
            }
            // SAFETY: `$uint` is u32 here (the two instances).
            let k32 = unsafe {
                std::slice::from_raw_parts_mut(keys.as_mut_ptr() as *mut u32, keys.len())
            };
            if !crate::v2::engines::lsd::pack::p32::lsd(k32, var as u32) {
                crate::v2::engines::lsd::wu32::lsd(k32);
            }
            decode_all(keys);
        }

        /// 17 to 22 varying bits above the low constant ones: the DLSD's
        /// passes in two balanced exact digits (the radix grid: 0.65-0.95 of
        /// the best engine). Up to `PLAN_SMALL_MAX` keys (x86) at least two
        /// keys per bucket (700-1000 keys with 2048 buckets lost 1.1-1.6x);
        /// above, dense keys (at most log2(n) + 1 varying bits) stay.
        $(#[target_feature(enable = $tf)])?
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
