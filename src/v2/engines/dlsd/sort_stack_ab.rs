//! Dev only (feature `ab`): A/B copy of `sort_stack.rs` (instances `su32x`,
//! `si32x`, used by `ab_copy32`). Trial: the low bits equal in every key
//! (from the min / max pass) left out of the prefix, which is then exact
//! sooner (no finish).
//!
//! The DLSD of the u32 / i32 chain (`sort.rs` with other rules): scratch
//! on the stack up to `STACK_KEYS` keys (`Scratch`), histograms in 4 lanes
//! from 4096 to 32k keys, aliasing checked from 32k keys; x86: an exact
//! prefix over nearly the whole key goes to the LSD. The DLSD steps: small
//! arrays, min / max, prefix layout, histograms, scatter passes on the
//! prefix digits, finish.

macro_rules! dlsd_sort_stack_ab {
    ($uint:ty, $alias_min:path) => {
        /// Keys of the scratch buffer kept on the stack.
        const STACK_KEYS: usize = 4096;

        /// The scratch buffer: on the stack up to `STACK_KEYS` keys, else on
        /// the heap.
        struct Scratch<'a> {
            stack: &'a mut [MaybeUninit<$uint>],
            heap: Vec<MaybeUninit<$uint>>,
        }

        impl Scratch<'_> {
            /// `n` slots.
            #[inline(always)]
            fn slots(&mut self, n: usize) -> *mut $uint {
                if n <= self.stack.len() {
                    return self.stack.as_mut_ptr() as *mut $uint;
                }
                if self.heap.len() < n {
                    self.heap.reserve(n - self.heap.len());
                    // SAFETY: `MaybeUninit` needs no initialization.
                    unsafe { self.heap.set_len(n) };
                }
                self.heap.as_mut_ptr() as *mut $uint
            }
        }

        /// Trial switch of the copy (env `AB_COMP=1`).
        fn comp_on() -> bool {
            static C: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *C.get_or_init(|| std::env::var("AB_COMP").is_ok_and(|v| v == "1"))
        }

        /// Composite keys on a sorted sample of encoded keys (the chain's
        /// `composite_like` on any sample length): 8 to 64 distinct high
        /// halves spanning at least 16 times their count, at least 4 groups
        /// of two keys or more, uniform low halves in 3 groups of 4.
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
                        wide += ((k[i - 1] & low_mask) - (k[start] & low_mask) >= (1 as $uint) << (half - 2)) as usize;
                    }
                    if i < s {
                        distinct += 1;
                        start = i;
                    }
                }
            }
            let span = ((k[s - 1] >> half) - (k[0] >> half)) as usize;
            (8..=64).contains(&distinct) && span >= 16 * distinct && groups >= 4 && wide * 4 >= groups * 3
        }

        /// Trial switch (env `AB_GAP2=1`): composite test up to 262 144 keys.
        fn gap2_on() -> bool {
            static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *P.get_or_init(|| std::env::var("AB_GAP2").is_ok_and(|v| v == "1"))
        }

        /// Trial switch of the copy (env `AB_GAP=1`).
        fn gap_on() -> bool {
            static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *P.get_or_init(|| std::env::var("AB_GAP").is_ok_and(|v| v == "1"))
        }

        /// Trial switch of the copy (env `AB_PLAN2=1`).
        fn plan2_on() -> bool {
            static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *P.get_or_init(|| std::env::var("AB_PLAN2").is_ok_and(|v| v == "1"))
        }

        /// Trial switch of the copy (env `AB_PLAN=1`).
        fn plan_on() -> bool {
            static P: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *P.get_or_init(|| std::env::var("AB_PLAN").is_ok_and(|v| v == "1"))
        }

        /// Exact LSD in two digits over the `b` bits of `key - min` above
        /// `low` (low digit `b / 2` bits, high digit the rest, at most 11),
        /// raw bits moved as they are; decoded at the end when `RAW` is false.
        fn exact2<const RAW: bool>(keys: &mut [$uint], scratch: &mut Scratch, min: $uint, low: u32, b: u32) {
            let n = keys.len();
            let w0 = b / 2;
            let w1 = b - w0;
            let (m0, m1) = (((1u32 << w0) - 1) as $uint, ((1u32 << w1) - 1) as $uint);
            let d0 = |k: $uint| ((enc::<RAW>(k).wrapping_sub(min) >> low) & m0) as usize;
            let d1 = |k: $uint| ((enc::<RAW>(k).wrapping_sub(min) >> (low + w0)) & m1) as usize;
            let (mut c0, mut c1) = ([0u32; 2048], [0u32; 2048]);
            for &k in keys.iter() {
                // SAFETY: masked digits below 2^11.
                unsafe {
                    *c0.get_unchecked_mut(d0(k)) += 1;
                    *c1.get_unchecked_mut(d1(k)) += 1;
                }
            }
            let (mut s0, mut s1) = (0u32, 0u32);
            for d in 0..(1usize << w1) {
                if d < (1usize << w0) {
                    let v = c0[d];
                    c0[d] = s0;
                    s0 += v;
                }
                let v = c1[d];
                c1[d] = s1;
                s1 += v;
            }
            let buf = scratch.slots(n);
            // SAFETY: both passes write each of the n slots once (prefix sums
            // of their digit over the same keys); keys and buffer differ.
            unsafe {
                for &k in keys.iter() {
                    let at = c0.get_unchecked_mut(d0(k));
                    *buf.add(*at as usize) = k;
                    *at += 1;
                }
                for i in 0..n {
                    let k = *buf.add(i);
                    let at = c1.get_unchecked_mut(d1(k));
                    *keys.get_unchecked_mut(*at as usize) = k;
                    *at += 1;
                }
            }
            if !RAW {
                decode_all(keys);
            }
        }

        /// `exact2` for large arrays: the keys turned into `key - min` in
        /// place, sorted by the radix grid's engine (`lsd_plan`: two
        /// histogram lanes, four keys read before writing) on two balanced
        /// digits above `low`, turned back into raw bits.
        fn exact2_big<const RAW: bool>(keys: &mut [$uint], min: $uint, low: u32, b: u32) {
            for k in keys.iter_mut() {
                *k = enc::<RAW>(*k).wrapping_sub(min);
            }
            let w0 = b / 2;
            // SAFETY: `$uint` is u32 here (the copy's two instances).
            let k32 = unsafe {
                std::slice::from_raw_parts_mut(keys.as_mut_ptr() as *mut u32, keys.len())
            };
            crate::v2::engines::lsd::plan_ab::lsd_plan(k32, &[(low, w0), (low + w0, b - w0)]);
            for k in keys.iter_mut() {
                *k = w::decode_key(k.wrapping_add(min));
            }
        }

        /// Trial switch of the copy (env `AB_ROUTE=1`).
        fn route_on() -> bool {
            static R: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *R.get_or_init(|| std::env::var("AB_ROUTE").is_ok_and(|v| v == "1"))
        }

        /// Sorts raw bits.
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let n = bits.len().min(STACK_KEYS);
            let mut scratch = Scratch { stack: &mut stack[..n], heap: Vec::new() };
            // Trial: x86, the switch to the LSD (an exact prefix over nearly
            // the whole key) decided on the sorted sample, before the min /
            // max pass (Clusters paid that pass and the sample for nothing);
            // the sample is then handed to the DLSD.
            let n = bits.len();
            if (cfg!(not(target_arch = "aarch64")) || route_on() || comp_on() || gap_on()) && n > small_limit() {
                let mut sst = [0 as $uint; STACK_SAMPLE];
                let mut sheap: Vec<$uint> = Vec::new();
                let sample = sample_slots(&mut sst, &mut sheap, sample_size(n));
                for (i, slot) in sample.iter_mut().enumerate() {
                    *slot = w::encode_key(bits[spread_position(i, n)]);
                }
                sample.sort_unstable();
                let (smin, smax) = (sample[0], sample[sample.len() - 1]);
                // Trial (AB_GAP=1): two narrow packs far apart (Bimodal):
                // cut at the middle of the widest gap of the sample, each
                // side sorted alone (its own narrow range).
                if gap_on() && smax > smin {
                    let (mut g, mut at) = (0 as $uint, 0);
                    for i in 1..sample.len() {
                        let d = sample[i] - sample[i - 1];
                        if d > g {
                            g = d;
                            at = i;
                        }
                    }
                    let total = smax - smin;
                    let left = sample[at - 1] - smin;
                    let right = smax - sample[at];
                    if at > 0 && left <= total >> 8 && right <= total >> 8 {
                        trace!("gap_split");
                        let t = sample[at - 1] + g / 2;
                        let mut j = 0;
                        for i in 0..n {
                            let x = bits[i];
                            let c = w::encode_key(x) <= t;
                            bits[i] = bits[j];
                            bits[j] = x;
                            j += c as usize;
                        }
                        let (lo, hi) = bits.split_at_mut(j);
                        dlsd_rec::<true>(lo, &mut scratch, None, None);
                        dlsd_rec::<true>(hi, &mut scratch, None, None);
                        return;
                    }
                }
                // Trial (AB_COMP=1): composite keys from 16 384 keys, seen on
                // this sample (free: it is taken anyway), to the LSD (the
                // chain's own test, on 256 keys, starts at 65 536: below,
                // its cost outweighed its gain).
                // Kept on x86 below 65 536 keys (sentinels: Composite 0.74-0.92,
                // Bimodal i32 0.77-0.97; Bimodal i32 100k 1.05 on the Ryzen;
                // ARM: Bimodal i32 50k 1.15).
                if comp_on()
                    && (cfg!(not(target_arch = "aarch64")) || gap_on())
                    && (16_384..if gap2_on() { 262_144 } else { 65_536 }).contains(&n)
                    && composite_sample(sample)
                {
                    trace!("lsd_composite_s");
                    w::lsd(bits);
                    return;
                }
                let (smin, smax) = (sample[0], sample[sample.len() - 1]);
                if smax > smin {
                    let top = <$uint>::BITS - (smax - smin).leading_zeros();
                    let mut rel = [0 as $uint; STACK_SAMPLE];
                    let mut rheap: Vec<$uint> = Vec::new();
                    let rel = sample_slots(&mut rel, &mut rheap, sample.len());
                    for (r, &k) in rel.iter_mut().zip(sample.iter()) {
                        *r = k - smin;
                    }
                    let l = Layout::new(prefix_from_sample(rel, n, top), top, n);
                    if cfg!(not(target_arch = "aarch64"))
                        && l.exact
                        && l.digits >= 3
                        && top + 4 >= <$uint>::BITS
                    {
                        trace!("dlsd_to_lsd");
                        w::lsd(bits);
                        return;
                    }
                    // Trial (AB_ROUTE=1): the LSD when its passes, foreseen
                    // on the sample (digits that vary, bytes or 11 bits as
                    // it would choose), are no more than the DLSD's digits,
                    // plus one for its finish when the prefix is inexact.
                    if route_on() {
                        let diff = sample.iter().fold(0 as $uint, |a, &k| a | (k ^ sample[0]));
                        let passes = |step: u32| {
                            let mask = <$uint>::MAX >> (<$uint>::BITS - step);
                            (0..<$uint>::BITS).step_by(step as usize).filter(|&s| (diff >> s) & mask != 0).count()
                        };
                        let lsd = if diff.count_ones() >= 20 { passes(11).min(passes(8)) } else { passes(8) };
                        if lsd <= l.digits + (!l.exact) as usize {
                            trace!("route_lsd");
                            w::lsd(bits);
                            return;
                        }
                    }
                }
                dlsd_rec::<true>(bits, &mut scratch, Some(sample), None);
                return;
            }
            dlsd_rec::<true>(bits, &mut scratch, None, None);
        }

        /// Sorts encoded keys and writes them back decoded, `scratch` (at
        /// least as long as `keys`) as the buffer: the out-of-place
        /// rollercoaster's leaves, sorted with the space their bucket left.
        #[allow(dead_code)]
        pub(crate) fn dlsd_encoded_in(keys: &mut [$uint], scratch: &mut [MaybeUninit<$uint>]) {
            debug_assert!(scratch.len() >= keys.len());
            let mut scratch = Scratch { stack: scratch, heap: Vec::new() };
            dlsd_rec::<false>(keys, &mut scratch, None, None);
        }

        /// The key of a stored value: encoded when `RAW`.
        #[inline(always)]
        fn enc<const RAW: bool>(v: $uint) -> $uint {
            if RAW {
                w::encode_key(v)
            } else {
                v
            }
        }

        #[inline(always)]
        /// Decodes every key in place.
        fn decode_all(keys: &mut [$uint]) { keys.iter_mut().for_each(|k| *k = w::decode_key(*k)); }

        /// The digits of the prefix: `digits` digits of `width` bits, the
        /// prefix being bits `base..top` of `key - min` (exact when `base` is 0).
        #[derive(Clone, Copy)]
        struct Layout {
            width: u32,
            digits: usize,
            base: u32,
            buckets: usize,
            mask: $uint,
            /// The prefix holds every varying bit (no finish).
            exact: bool,
        }

        impl Layout {
            /// Digits for a prefix of `prefix` bits under `top`: as few passes
            /// of at most `MAX_DIGIT_BITS` as possible, the prefix split evenly,
            /// at most about n / 16 digit values. 128-bit keys fill the passes
            /// paid for (smaller groups left to the finish).
            fn new(prefix: u32, top: u32, n: usize) -> Self {
                let log_n = usize::BITS - n.leading_zeros();
                let widest = MAX_DIGIT_BITS.min(log_n.saturating_sub(4).max(8));
                let mut bits = prefix;
                if <$uint>::BITS == 128 {
                    bits = (bits.div_ceil(widest) * widest).min(top);
                }
                let passes = bits.div_ceil(MAX_DIGIT_BITS);
                let width = bits.div_ceil(passes).min(log_n.saturating_sub(4).max(8)).max(1);
                let digits = bits.div_ceil(width) as usize;
                let base = top.saturating_sub(digits as u32 * width);
                let buckets = 1usize << width;
                Layout { width, digits, base, buckets, mask: (buckets - 1) as $uint, exact: base == 0 }
            }

            /// `new` over the bits above `low` (the bits below are equal in
            /// every key): the digits start at `low`, exact when they reach it.
            fn above(prefix: u32, top: u32, n: usize, low: u32) -> Self {
                let useful = top - low;
                let mut l = Layout::new(prefix.min(useful), useful, n);
                l.base += low;
                l
            }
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
            let (min, max, low) = match known {
                Some((a, b)) => (a, b, 0),
                None => min_max_low::<RAW>(keys),
            };
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            // 128-bit keys within a 64-bit range: sorted as 64- or 32-bit keys.
            if <$uint as WideNarrow>::narrow(keys, min, range, RAW, w::encode_key, w::decode_key) {
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            // Trial (AB_PLAN=1): up to 8192 keys whose varying bits (above
            // the low constant ones) number 17 to 22: an exact LSD in two
            // balanced digits (the radix grid: 0.65-0.80 of the DLSD at
            // 1k-5k on the three machines).
            let low_c = low.min(top - 1);
            // At least two keys per bucket on average (700-1000 keys with
            // 2048 buckets lost 1.1-1.6x: the prefix sums cost more than the
            // sort); x86 only (Surface mixed).
            let wide_digit = (top - low_c).div_ceil(2);
            let log_n = usize::BITS - 1 - n.leading_zeros();
            if plan_on()
                && cfg!(not(target_arch = "aarch64"))
                && n <= 8192
                && (17..=22).contains(&(top - low_c))
                && wide_digit + 1 <= log_n
            {
                trace!("plan2");
                exact2::<RAW>(keys, scratch, min, low_c, top - low_c);
                return;
            }
            // Trial (AB_PLAN2=1): above 8192 keys, 17 to 22 varying bits:
            // the same exact LSD in two balanced digits, every architecture
            // (the radix grid: 0.80-0.95 of the best engine at 10k-1M on the
            // Ryzen and the Surface).
            // Dense keys (at most log2(n) + 1 varying bits: Int 0..n,
            // EightDup) stay: the DLSD sorts them in one wide pass (two
            // digits lost 1.75-1.8x at 200k on the Surface).
            if plan2_on() && n > 8192 && (17..=22).contains(&(top - low_c)) && top - low_c > log_n + 1 {
                trace!("plan2_big");
                exact2_big::<RAW>(keys, min, low_c, top - low_c);
                return;
            }
            let layout = Layout::above(prefix_bits::<RAW>(keys, min, top, pre), top, n, low.min(top - 1));
            // An exact prefix over nearly the whole key (the sample separates
            // keys only on the whole range: Clusters, Exponential, Composite):
            // the DLSD is then an LSD of narrower digits, more passes; the
            // LSD instead (1.05-1.35x faster at 3000-200k keys on the Ryzen
            // and the Haswell; narrower exact prefixes, Normale 20-24 at
            // 3000-5000 keys, stay: 5-8 % slower there). x86 only (Surface:
            // Clusters 5-10 % slower at 3000-5000 keys, nothing won).
            if cfg!(not(target_arch = "aarch64"))
                && RAW
                && layout.exact
                && layout.digits >= 3
                && top + 4 >= <$uint>::BITS
            {
                trace!("dlsd_to_lsd");
                w::lsd(keys);
                return;
            }
            // Histograms: on the stack when they fit (only the part used is
            // zeroed), else on the heap.
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let size = layout.digits * layout.buckets;
            let four = (LANES4_MIN..LANES4_END).contains(&n)
                && layout.digits <= 4
                && 4 * size <= STACK_COUNTERS;
            let tables = zeroed_counters(&mut stack, &mut heap, if four { 4 } else { 2 } * size);
            if four {
                match layout.digits {
                    1 => hist4::<1, RAW>(keys, min, &layout, tables),
                    2 => hist4::<2, RAW>(keys, min, &layout, tables),
                    3 => hist4::<3, RAW>(keys, min, &layout, tables),
                    _ => hist4::<4, RAW>(keys, min, &layout, tables),
                }
            } else {
                count_digits::<RAW>(keys, min, &layout, tables);
            }
            let tables = &mut tables[..layout.digits * layout.buckets];
            scatter_passes::<RAW>(keys, scratch, tables, min, &layout);
            if layout.exact {
                return;
            }
            if !finish_by_insertion(keys) {
                finish_groups(keys, scratch, min, layout.base);
            }
        }

        /// 4 histogram lanes from `LANES4_MIN` to `LANES4_END` keys;
        /// aliasing checked from `ALIAS_KEYS_MIN` keys.
        const LANES4_MIN: usize = 4096;
        const LANES4_END: usize = 32_768;
        const ALIAS_KEYS_MIN: usize = 32_768;

        /// Histograms of `K` digits in one read, 4 lanes (`tables`: 4 x
        /// `K * buckets` counters, summed into the first).
        #[inline(always)]
        fn hist4<const K: usize, const RAW: bool>(
            keys: &[$uint],
            min: $uint,
            layout: &Layout,
            tables: &mut [u32],
        ) {
            let Layout { width, base, buckets, mask, .. } = *layout;
            let size = K * buckets;
            let (t0, rest) = tables.split_at_mut(size);
            let (t1, rest) = rest.split_at_mut(size);
            let (t2, t3) = rest.split_at_mut(size);
            let mut quads = keys.chunks_exact(4);
            for q in &mut quads {
                let a = enc::<RAW>(q[0]).wrapping_sub(min) >> base;
                let b = enc::<RAW>(q[1]).wrapping_sub(min) >> base;
                let c = enc::<RAW>(q[2]).wrapping_sub(min) >> base;
                let d = enc::<RAW>(q[3]).wrapping_sub(min) >> base;
                for t in 0..K {
                    let s = t as u32 * width;
                    let o = t * buckets;
                    // SAFETY: masked digits index a table of `buckets` counters.
                    unsafe {
                        *t0.get_unchecked_mut(o + ((a >> s) & mask) as usize) += 1;
                        *t1.get_unchecked_mut(o + ((b >> s) & mask) as usize) += 1;
                        *t2.get_unchecked_mut(o + ((c >> s) & mask) as usize) += 1;
                        *t3.get_unchecked_mut(o + ((d >> s) & mask) as usize) += 1;
                    }
                }
            }
            for &v in quads.remainder() {
                let a = enc::<RAW>(v).wrapping_sub(min) >> base;
                for t in 0..K {
                    t0[t * buckets + ((a >> (t as u32 * width)) & mask) as usize] += 1;
                }
            }
            for i in 0..size {
                t0[i] += t1[i] + t2[i] + t3[i];
            }
        }

        /// Arrays up to this size go to `sort_small`: larger for 128-bit keys
        /// (the fixed costs of a DLSD call outweigh `sort_unstable` there).
        #[inline(always)]
        fn small_limit() -> usize {
            if <$uint>::BITS == 128 {
                SMALL_128
            } else {
                SMALL
            }
        }

        /// Small arrays: insertion sort or `sort_unstable` on the encoded keys;
        /// 128-bit keys within a 64-bit range first narrowed.
        fn sort_small<const RAW: bool>(keys: &mut [$uint]) {
            let n = keys.len();
            if <$uint>::BITS == 128 && n > GROUP_INSERTION {
                let (min, max) = min_max::<RAW>(keys);
                if <$uint as WideNarrow>::narrow(
                    keys,
                    min,
                    max - min,
                    RAW,
                    w::encode_key,
                    w::decode_key,
                ) {
                    return;
                }
            }
            if RAW {
                keys.iter_mut().for_each(|k| *k = w::encode_key(*k));
            }
            if n <= GROUP_INSERTION {
                insertion(keys);
            } else {
                keys.sort_unstable();
            }
            decode_all(keys);
        }

        /// Smallest and largest key (encoded when `RAW`), and the number of
        /// low bits equal in every key (an OR of each key XOR the first).
        #[inline(always)]
        fn min_max_low<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint, u32) {
            let first = enc::<RAW>(keys[0]);
            let (mut min, mut max, mut var) = (<$uint>::MAX, 0 as $uint, 0 as $uint);
            for &v in keys.iter() {
                let k = enc::<RAW>(v);
                min = min.min(k);
                max = max.max(k);
                var |= k ^ first;
            }
            (min, max, if var == 0 { 0 } else { var.trailing_zeros() })
        }

        #[inline(always)]
        /// Smallest and largest key (encoded when `RAW`).
        fn min_max<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint) {
            let (mut min, mut max) = (<$uint>::MAX, 0 as $uint);
            for &v in keys.iter() {
                let k = enc::<RAW>(v);
                min = min.min(k);
                max = max.max(k);
            }
            (min, max)
        }

        /// `len` zeroed counters, on the stack when they fit.
        #[inline(always)]
        fn zeroed_counters<'a>(
            stack: &'a mut std::mem::MaybeUninit<[u32; STACK_COUNTERS]>,
            heap: &'a mut Vec<u32>,
            len: usize,
        ) -> &'a mut [u32] {
            if len <= STACK_COUNTERS {
                // SAFETY: the first `len` counters are zeroed before the slice
                // over them is formed.
                unsafe {
                    let ptr = stack.as_mut_ptr() as *mut u32;
                    std::ptr::write_bytes(ptr, 0, len);
                    std::slice::from_raw_parts_mut(ptr, len)
                }
            } else {
                heap.resize(len, 0);
                heap
            }
        }

        /// Histograms of the prefix digits in one read, two lanes (`tables`
        /// holds both: `digits * buckets` counters each; summed into the first).
        /// Up to 4 digits the digit loop is unrolled (`hist_k`).
        #[inline(always)]
        fn count_digits<const RAW: bool>(
            keys: &[$uint],
            min: $uint,
            layout: &Layout,
            tables: &mut [u32],
        ) {
            let Layout { width, digits, base, buckets, mask, .. } = *layout;
            let (t0, t1) = tables.split_at_mut(digits * buckets);
            match digits {
                1 => hist_k::<1, RAW>(keys, min, base, width, mask, buckets, t0, t1),
                2 => hist_k::<2, RAW>(keys, min, base, width, mask, buckets, t0, t1),
                3 => hist_k::<3, RAW>(keys, min, base, width, mask, buckets, t0, t1),
                4 => hist_k::<4, RAW>(keys, min, base, width, mask, buckets, t0, t1),
                _ => {
                    let mut pairs = keys.chunks_exact(2);
                    for pair in &mut pairs {
                        let a = enc::<RAW>(pair[0]).wrapping_sub(min) >> base;
                        let b = enc::<RAW>(pair[1]).wrapping_sub(min) >> base;
                        for t in 0..digits {
                            let s = t as u32 * width;
                            // SAFETY: masked digits index a table of `buckets` counters.
                            unsafe {
                                *t0.get_unchecked_mut(t * buckets + ((a >> s) & mask) as usize) +=
                                    1;
                                *t1.get_unchecked_mut(t * buckets + ((b >> s) & mask) as usize) +=
                                    1;
                            }
                        }
                    }
                    for &v in pairs.remainder() {
                        let a = enc::<RAW>(v).wrapping_sub(min) >> base;
                        for t in 0..digits {
                            t0[t * buckets + ((a >> (t as u32 * width)) & mask) as usize] += 1;
                        }
                    }
                    for i in 0..digits * buckets {
                        t0[i] += t1[i];
                    }
                },
            }
        }

        /// The scatter passes on the prefix digits that vary (a digit equal in
        /// every key has all of them in the bucket of the first key), keys and
        /// buffer alternating; a pass whose bucket starts alias in the cache is
        /// staged. Decodes in the last pass when the prefix is exact.
        fn scatter_passes<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            tables: &mut [u32],
            min: $uint,
            layout: &Layout,
        ) {
            let n = keys.len();
            let Layout { width, digits, base, buckets, mask, exact } = *layout;
            let first_prefix = enc::<RAW>(keys[0]).wrapping_sub(min) >> base;
            let mut varying = [0usize; 64];
            let mut passes = 0;
            for t in 0..digits {
                if tables[t * buckets + ((first_prefix >> (t as u32 * width)) & mask) as usize]
                    as usize
                    != n
                {
                    varying[passes] = t;
                    passes += 1;
                }
            }
            let varying = &varying[..passes];
            let buf = scratch.slots(n);
            // The tables become their exclusive prefix sums (the bucket heads).
            let check_alias =
                n >= $alias_min() / std::mem::size_of::<$uint>() && n >= ALIAS_KEYS_MIN;
            let mut staged = [false; 64];
            for (i, &t) in varying.iter().enumerate() {
                let table = &mut tables[t * buckets..(t + 1) * buckets];
                let mut sum = 0u32;
                for c in table.iter_mut() {
                    let v = *c;
                    *c = sum;
                    sum += v;
                }
                staged[i] = check_alias && aliased(table, n);
            }
            let mut staging: Vec<$uint> = Vec::new();
            let mut starts: Vec<u32> = Vec::new();
            let last = passes - 1;
            for (i, &t) in varying.iter().enumerate() {
                let shift = base + t as u32 * width;
                let heads = &mut tables[t * buckets..(t + 1) * buckets];
                if staged[i] && staging.len() < heads.len() * WB {
                    staging = vec![0; heads.len() * WB];
                    starts = vec![0; heads.len()];
                }
                // SAFETY: pass `i` reads `keys` (even) or the buffer (odd, fully
                // written by pass `i - 1`) and writes each of the `n` slots of the
                // other once (heads are the prefix sums of this digit over the same
                // keys); they do not overlap.
                unsafe {
                    let (src, dst): (&[$uint], *mut $uint) = if i % 2 == 0 {
                        (&*keys, buf)
                    } else {
                        (std::slice::from_raw_parts(buf, n), keys.as_mut_ptr())
                    };
                    macro_rules! pass {
                        ($first:expr, $decode:expr) => {
                            if staged[i] {
                                scatter_staged::<$first, $decode>(
                                    src,
                                    dst,
                                    heads,
                                    min,
                                    shift,
                                    mask,
                                    &mut staging,
                                    &mut starts,
                                )
                            } else {
                                scatter::<$first, $decode>(src, dst, heads, min, shift, mask)
                            }
                        };
                    }
                    match (RAW && i == 0, exact && i == last) {
                        (true, true) => pass!(true, true),
                        (true, false) => pass!(true, false),
                        (false, true) => pass!(false, true),
                        (false, false) => pass!(false, false),
                    }
                }
            }
            if passes % 2 == 1 {
                // SAFETY: the buffer was fully written by the last pass.
                keys.copy_from_slice(unsafe { std::slice::from_raw_parts(buf, n) });
            }
        }

        /// Finish of an inexact prefix: the keys are sorted up to groups of equal
        /// prefix, mostly single keys or small groups. An insertion sort over the
        /// whole array then mostly takes the well predicted "in place" branch; a
        /// block of 16 keys already in order is passed in one vectorized test.
        /// Gives up (returns false) beyond `INSERTION_BUDGET` moves per key;
        /// returns true once every key is in place, decoded.
        fn finish_by_insertion(keys: &mut [$uint]) -> bool {
            let n = keys.len();
            let budget = INSERTION_BUDGET * n;
            let mut moves = 0;
            let mut i = 1;
            // Blocks are tested from this index on (a failed test lets the
            // scalar loop through the whole block first).
            let mut test_at = 1;
            while i < n {
                if i >= test_at && i + 16 <= n {
                    let block = &keys[i - 1..i + 16];
                    let mut in_order = true;
                    for p in 0..16 {
                        in_order &= block[p] <= block[p + 1];
                    }
                    if in_order {
                        i += 16;
                        continue;
                    }
                    test_at = i + 16;
                }
                let v = keys[i];
                if keys[i - 1] > v {
                    let mut j = i;
                    while j > 0 && keys[j - 1] > v {
                        keys[j] = keys[j - 1];
                        j -= 1;
                    }
                    keys[j] = v;
                    moves += i - j;
                    if moves > budget {
                        return false;
                    }
                }
                i += 1;
            }
            decode_all(keys);
            true
        }

        /// Groups of equal prefix finished one by one: insertion sort, or the
        /// DLSD again at the scale of the group (its own min and max).
        fn finish_groups(keys: &mut [$uint], scratch: &mut Scratch, min: $uint, low: u32) {
            let n = keys.len();
            let prefix = |k: $uint| k.wrapping_sub(min) >> low;
            let mut i = 0;
            while i < n {
                let group = prefix(keys[i]);
                let mut j = i + 1;
                while j < n && prefix(keys[j]) == group {
                    j += 1;
                }
                if j == i + 1 {
                    keys[i] = w::decode_key(keys[i]);
                } else if j - i <= GROUP_INSERTION {
                    let g = &mut keys[i..j];
                    insertion(g);
                    decode_all(g);
                } else {
                    dlsd_rec::<false>(&mut keys[i..j], scratch, None, None);
                }
                i = j;
            }
        }
    };
}
