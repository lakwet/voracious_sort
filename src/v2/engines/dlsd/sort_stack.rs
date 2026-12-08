//! The DLSD of the u32 / i32 chain (`sort.rs` with other rules): scratch
//! on the stack up to `STACK_KEYS` keys (`Scratch`), histograms in 4 lanes
//! from 4096 to 32k keys, aliasing checked from 32k keys; x86: an exact
//! prefix over nearly the whole key goes to the LSD. The DLSD steps: small
//! arrays, min / max, prefix layout, histograms, scatter passes on the
//! prefix digits, finish.
//!
//! `dlsd_stack_parts!` holds the steps, shared with the A/B copy (whose
//! entry adds the trials) and with the DLSD of the other key widths
//! (`sort.rs`: scratch on the heap, two histogram lanes); `dlsd_sort_stack!`
//! adds the library's entry.

macro_rules! dlsd_stack_parts {
    ($uint:ty, $alias_min:path, $four_lanes:expr) => {
        /// Keys of the scratch buffer kept on the stack.
        #[allow(dead_code)]
        const STACK_KEYS: usize = 4096;

        /// The scratch buffer: `stack` when it holds the keys, else `heap`
        /// (grown when needed).
        struct Scratch<'a> {
            stack: &'a mut [MaybeUninit<$uint>],
            heap: &'a mut Vec<MaybeUninit<$uint>>,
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

        /// Sorts raw bits with a scratch on the stack.
        #[inline(always)]
        #[allow(dead_code)]
        fn with_scratch(bits: &mut [$uint]) {
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let n = bits.len().min(STACK_KEYS);
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n], heap: &mut heap };
            dlsd_rec::<true>(bits, &mut scratch, None, None);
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
        /// prefix being bits `base..top` of `key - min`.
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
                // Digit width cap: log2(n) - 4 (at least 8). Dev only (feature
                // `ab`, `AB_W=1`): log2(n) - 3, wider digits below 4096 keys.
                #[allow(unused_mut)]
                let mut slack = 4;
                #[cfg(feature = "ab")]
                {
                    static W: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    if *W.get_or_init(|| std::env::var("AB_W").is_ok_and(|v| v == "1")) {
                        slack = 3;
                    }
                }
                #[allow(unused_mut)]
                let mut max_digit = MAX_DIGIT_BITS;
                // Dev only (feature `ab`): the digit cap of the next sorts
                // (`ab_set_max_digit`, 0: the library's).
                #[cfg(feature = "ab")]
                {
                    let v = super::AB_MAX_DIGIT.load(std::sync::atomic::Ordering::Relaxed);
                    if v != 0 {
                        max_digit = v;
                    }
                }
                let widest = max_digit.min(log_n.saturating_sub(slack).max(8));
                let mut bits = prefix;
                if <$uint>::BITS == 128 {
                    bits = (bits.div_ceil(widest) * widest).min(top);
                }
                let passes = bits.div_ceil(max_digit);
                let width = bits.div_ceil(passes).min(log_n.saturating_sub(slack).max(8)).max(1);
                let digits = bits.div_ceil(width) as usize;
                let base = top.saturating_sub(digits as u32 * width);
                let buckets = 1usize << width;
                Layout {
                    width,
                    digits,
                    base,
                    buckets,
                    mask: (buckets - 1) as $uint,
                    exact: base == 0,
                }
            }

            /// `new` over the bits above `low` (the bits below are equal in
            /// every key): the digits start at `low`, exact when they reach it.
            #[allow(dead_code)]
            fn above(prefix: u32, top: u32, n: usize, low: u32) -> Self {
                let useful = top - low;
                let mut l = Layout::new(prefix.min(useful), useful, n);
                l.base += low;
                l
            }

            /// Prepared key: the prefix bits of `key - min`.
            #[inline(always)]
            fn prep(&self, min: $uint) -> impl Fn($uint) -> $uint + Copy {
                let base = self.base;
                move |k: $uint| k.wrapping_sub(min) >> base
            }

            /// Digit `t` of an encoded key, in one shift (the passes).
            #[inline(always)]
            fn full(&self, min: $uint) -> impl Fn(usize, $uint) -> usize + Copy {
                let (base, width, mask) = (self.base, self.width, self.mask);
                move |t: usize, k: $uint| {
                    ((k.wrapping_sub(min) >> (base + t as u32 * width)) & mask) as usize
                }
            }

            /// Digit `t` of a prepared key.
            #[inline(always)]
            fn dig(&self) -> impl Fn(usize, $uint) -> usize + Copy {
                let (width, mask) = (self.width, self.mask);
                move |t: usize, a: $uint| ((a >> (t as u32 * width)) & mask) as usize
            }
        }

        /// 4 histogram lanes from `LANES4_MIN` to `LANES4_END` keys;
        /// aliasing checked from `ALIAS_KEYS_MIN` keys.
        const LANES4_MIN: usize = 4096;
        const LANES4_END: usize = 32_768;
        const ALIAS_KEYS_MIN: usize = 32_768;

        /// An exact prefix over nearly the whole key (the sample separates
        /// keys only on the whole range: Clusters, Exponential, Composite):
        /// the DLSD is then an LSD of narrower digits, more passes; the LSD
        /// instead (1.05-1.35x faster at 3000-200k keys on the Ryzen and the
        /// Haswell; narrower exact prefixes, Normale 20-24 at 3000-5000 keys,
        /// stay: 5-8 % slower there). x86 only (Surface: Clusters 5-10 %
        /// slower at 3000-5000 keys, nothing won).
        #[inline(always)]
        #[allow(dead_code)]
        fn whole_key_to_lsd<const RAW: bool>(layout: &Layout, top: u32) -> bool {
            cfg!(not(target_arch = "aarch64"))
                && RAW
                && layout.exact
                && layout.digits >= 3
                && top + 4 >= <$uint>::BITS
        }

        /// Dev only (feature `ab`, `ab_set_bmi2(true)`): `sort_prefix`
        /// compiled for AVX2 + BMI2 (variable shifts without the `cl`
        /// register) when the CPU has them.
        #[cfg(feature = "ab")]
        #[allow(dead_code)]
        fn sort_prefix_dispatch<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            layout: &Layout,
        ) {
            #[cfg(target_arch = "x86_64")]
            if super::AB_BMI2.load(std::sync::atomic::Ordering::Relaxed)
                && std::arch::is_x86_feature_detected!("bmi2")
                && std::arch::is_x86_feature_detected!("avx2")
            {
                #[target_feature(enable = "avx2,bmi2")]
                unsafe fn go<const RAW: bool>(
                    keys: &mut [$uint],
                    scratch: &mut Scratch,
                    min: $uint,
                    layout: &Layout,
                ) {
                    sort_prefix::<RAW>(keys, scratch, min, layout)
                }
                // SAFETY: AVX2 and BMI2 detected.
                unsafe { go::<RAW>(keys, scratch, min, layout) };
                return;
            }
            sort_prefix::<RAW>(keys, scratch, min, layout)
        }

        /// Sorts by the prefix `layout` of `key - min`: histograms, scatter
        /// passes, then the finish when the prefix is inexact.
        #[inline(always)]
        fn sort_prefix<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            layout: &Layout,
        ) {
            // 64-bit integer keys with a constant run inside their varying
            // bits: digits placed on the varying bits; raw keys only (the
            // rollercoaster's leaves and the groups take the plain prefix:
            // Ryzen cold, Fields 64 600k-3M 1.04-1.10 with gapped leaves).
            if <$uint>::BITS == 64
                && RAW
                && (GAPPED_MIN..=GAPPED_MAX).contains(&keys.len())
                && w::encode_key(1 as $uint) == (1 as $uint) ^ w::encode_key(0 as $uint)
                && gapped_on()
                && sort_gapped::<RAW>(keys, scratch, layout)
            {
                return;
            }
            // 64-bit keys, at most two digits of under 8 bits: two bytes
            // instead, their width and mask constants in the hot loops (and
            // two more prefix bits: fewer collisions for the finish). From
            // `BYTES_MIN` keys: below, 256 buckets instead of 128 cost more
            // than the finish saves (Surface 500 keys 1.03-1.04 on random
            // keys, Ryzen level). Warm, random keys: 1000-2000 keys Surface
            // 0.89-0.96, Ryzen 0.88-0.99, Haswell 0.89-0.98; nothing lost
            // beyond the noise to 20k.
            if <$uint>::BITS == 64
                && layout.digits <= 2
                && layout.width < 8
                && keys.len() >= BYTES_MIN
            {
                let top = layout.base + layout.digits as u32 * layout.width;
                let digits = layout.digits;
                let base = top.saturating_sub(8 * digits as u32);
                sort_prefix_bytes::<RAW>(keys, scratch, min, base, digits);
                return;
            }
            let (prep, dig) = (layout.prep(min), layout.dig());
            let (r, digits) = (layout.buckets, layout.digits);
            // Histograms: on the stack when they fit (only the part used is
            // zeroed), else on the heap.
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            #[cfg(feature = "ab")]
            let t5 = std::time::Instant::now();
            let tables = count_by::<RAW>(keys, prep, dig, r, digits, &mut stack, &mut heap);
            #[cfg(feature = "ab")]
            crate::v2::devour::ab_prof(5, t5);
            passes_and_finish::<RAW>(keys, scratch, tables, min, layout);
        }

        /// Gapped digits allowed (dev only, feature `ab`: `ab_set_no_gapped`).
        #[inline(always)]
        fn gapped_on() -> bool {
            #[cfg(feature = "ab")]
            {
                !super::AB_NO_GAPPED.load(std::sync::atomic::Ordering::Relaxed)
            }
            #[cfg(not(feature = "ab"))]
            {
                true
            }
        }

        /// Whether the varying bits `var` hold a run of `GAP_BITS` constant
        /// bits or more between their lowest and highest bit.
        #[inline(always)]
        fn has_gap(var: $uint) -> bool {
            if var == 0 {
                return false;
            }
            let (top, low) = (<$uint>::BITS - var.leading_zeros(), var.trailing_zeros());
            let inner = var >> low;
            let mut run = 0;
            for b in 0..(top - low) {
                if (inner >> b) & 1 == 0 {
                    run += 1;
                    if run >= GAP_BITS {
                        return true;
                    }
                } else {
                    run = 0;
                }
            }
            false
        }

        /// Digits placed on the bits that vary (the OR of the XORs of the
        /// encoded keys), as blazing-radix does: each digit's top on the
        /// highest varying bit not yet covered, the constant runs between
        /// them skipped (bit fields; the plain prefix of `key - min` spends
        /// whole digits there, and the borrows of the subtraction hide the
        /// runs from its sample), the digits read from the encoded key itself
        /// (the keys share every bit above the top varying one); as many
        /// varying bits as the layout's prefix. Only when a constant run of
        /// `GAP_BITS` lies inside: 16 spread keys first (a run of every key
        /// is a run of theirs: no run there, no full read), then the full
        /// OR of the XORs confirms (cold, Fields 64: see `GAPPED_MIN`; other
        /// inputs level, no run among the 16 keys). Returns whether it
        /// sorted.
        fn sort_gapped<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            layout: &Layout,
        ) -> bool {
            let n = keys.len();
            let first = enc::<RAW>(keys[0]);
            let mut v16 = 0 as $uint;
            for i in 0..16 {
                v16 |= enc::<RAW>(keys[i * (n - 1) / 15]) ^ first;
            }
            if !has_gap(v16) {
                return false;
            }
            let var = keys.iter().fold(0 as $uint, |v, &k| v | (enc::<RAW>(k) ^ first));
            if !has_gap(var) {
                return false;
            }
            let Some((shifts, d, covered)) = gapped_digits(var, layout) else {
                return false;
            };
            trace!("dlsd_gapped");
            let width = layout.width;
            let mask = (1 as $uint).wrapping_shl(width).wrapping_sub(1);
            let r = 1usize << width;
            let exact = var & !covered == 0;
            let dig = move |t: usize, a: $uint| ((a >> shifts[t]) & mask) as usize;
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let tables = count_by::<RAW>(keys, |k: $uint| k, dig, r, d, &mut stack, &mut heap);
            let pass = move |t: usize| {
                let sh = shifts[t];
                move |k: $uint| ((k >> sh) & mask) as usize
            };
            scatter_passes_by::<RAW, _>(keys, scratch, tables, dig, pass, r, d, exact);
            if !exact && !finish_by_insertion(keys) {
                finish_groups_by(keys, scratch, |k: $uint| k & covered);
            }
            true
        }

        /// The shifts of the gapped digits (least significant first), their
        /// count and the bits they cover: from the top varying bit down,
        /// each digit `layout.width` bits wide starting at the highest
        /// varying bit left, until the layout's prefix bits are covered.
        /// `None` beyond 4 digits.
        fn gapped_digits(var: $uint, layout: &Layout) -> Option<([u32; 4], usize, $uint)> {
            let width = layout.width;
            let want = (layout.digits as u32 * width).min(var.count_ones());
            let low = var.trailing_zeros();
            let mut shifts = [0u32; 4];
            let (mut d, mut covered) = (0, 0 as $uint);
            let mut cur = <$uint>::BITS - var.leading_zeros();
            while (covered & var).count_ones() < want && cur > low {
                let below = var & (<$uint>::MAX >> (<$uint>::BITS - cur));
                if below == 0 {
                    break;
                }
                if d == 4 {
                    return None;
                }
                let hi = <$uint>::BITS - below.leading_zeros();
                let sh = hi.saturating_sub(width);
                shifts[d] = sh;
                d += 1;
                covered |= (<$uint>::MAX >> (<$uint>::BITS - (hi - sh))) << sh;
                cur = sh;
            }
            if d == 0 {
                return None;
            }
            shifts[..d].reverse();
            Some((shifts, d, covered))
        }

        /// `sort_prefix` with byte digits (width 8, mask 255 as constants)
        /// over `key - min` from bit `base`.
        #[inline(never)]
        fn sort_prefix_bytes<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            digits: usize,
        ) {
            let prep = move |k: $uint| k.wrapping_sub(min) >> base;
            let dig = |t: usize, a: $uint| ((a >> (t as u32 * 8)) & 0xFF) as usize;
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let tables = count_by::<RAW>(keys, prep, dig, 256, digits, &mut stack, &mut heap);
            let full = move |t: usize, k: $uint| {
                ((k.wrapping_sub(min) >> (base + t as u32 * 8)) & 0xFF) as usize
            };
            let pass = move |t: usize| {
                let shift = base + t as u32 * 8;
                move |k: $uint| ((k.wrapping_sub(min) >> shift) & 0xFF) as usize
            };
            let exact = base == 0;
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, 256, digits, exact);
            if exact {
                return;
            }
            if !finish_by_insertion(keys) {
                finish_groups_by(keys, scratch, |k: $uint| k.wrapping_sub(min) >> base);
            }
        }

        /// The scatter passes of the prefix `layout` (its histograms counted in
        /// `tables`), then the finish when it is inexact.
        #[inline(always)]
        fn passes_and_finish<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            tables: &mut [u32],
            min: $uint,
            layout: &Layout,
        ) {
            let (r, digits) = (layout.buckets, layout.digits);
            let full = layout.full(min);
            let (base, width, mask) = (layout.base, layout.width, layout.mask);
            let pass = move |t: usize| {
                let shift = base + t as u32 * width;
                move |k: $uint| ((k.wrapping_sub(min) >> shift) & mask) as usize
            };
            // A prefix forced to one top digit (an unseen outlier): straight
            // to the groups, the insertion attempt would fail (Clusters:
            // 1.06-1.5 with it, 0.91-0.95 without).
            let skip = super::FORCED_TOP.with(|f| f.replace(false));
            #[cfg(feature = "ab")]
            let t1 = std::time::Instant::now();
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, r, digits, layout.exact);
            #[cfg(feature = "ab")]
            crate::v2::devour::ab_prof(4, t1);
            if layout.exact {
                return;
            }
            #[cfg(feature = "ab")]
            let t6 = std::time::Instant::now();
            let done = !skip && finish_by_insertion(keys);
            #[cfg(feature = "ab")]
            crate::v2::devour::ab_prof(6, t6);
            #[cfg(feature = "ab")]
            {
                static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                if *D.get_or_init(|| std::env::var("DLSD_DEBUG").is_ok()) {
                    eprintln!("  finish n {} insertion {}", keys.len(), done);
                }
            }
            if !done {
                let base = layout.base;
                finish_groups_by(keys, scratch, |k: $uint| k.wrapping_sub(min) >> base);
            }
        }

        /// Histograms of `digits` digits of `r` buckets in one read: 4 lanes
        /// from `LANES4_MIN` to `LANES4_END` keys (when they fit on the
        /// stack), else 2. Returns the counts (`digits * r`).
        #[inline(always)]
        fn count_by<'a, const RAW: bool>(
            keys: &[$uint],
            prep: impl Fn($uint) -> $uint + Copy,
            dig: impl Fn(usize, $uint) -> usize + Copy,
            r: usize,
            digits: usize,
            stack: &'a mut std::mem::MaybeUninit<[u32; STACK_COUNTERS]>,
            heap: &'a mut Vec<u32>,
        ) -> &'a mut [u32] {
            let n = keys.len();
            let size = digits * r;
            let four = $four_lanes
                && (LANES4_MIN..LANES4_END).contains(&n)
                && digits <= 4
                && 4 * size <= STACK_COUNTERS;
            let tables = zeroed_counters(stack, heap, if four { 4 } else { 2 } * size);
            // Trial (feature `ab`, `ab_set_unroll(3)`): 8 keys per round on the
            // same lanes.
            #[cfg(feature = "ab")]
            if crate::v2::engines::counting::ab::UNROLL.load(std::sync::atomic::Ordering::Relaxed)
                == 3
                && digits <= 4
            {
                match (four, digits) {
                    (true, 1) => hist8_by::<1, 4, RAW>(keys, prep, dig, r, tables),
                    (true, 2) => hist8_by::<2, 4, RAW>(keys, prep, dig, r, tables),
                    (true, 3) => hist8_by::<3, 4, RAW>(keys, prep, dig, r, tables),
                    (true, _) => hist8_by::<4, 4, RAW>(keys, prep, dig, r, tables),
                    (false, 1) => hist8_by::<1, 2, RAW>(keys, prep, dig, r, tables),
                    (false, 2) => hist8_by::<2, 2, RAW>(keys, prep, dig, r, tables),
                    (false, 3) => hist8_by::<3, 2, RAW>(keys, prep, dig, r, tables),
                    (false, _) => hist8_by::<4, 2, RAW>(keys, prep, dig, r, tables),
                }
                return &mut tables[..size];
            }
            if four {
                match digits {
                    1 => hist4_by::<1, RAW>(keys, prep, dig, r, tables),
                    2 => hist4_by::<2, RAW>(keys, prep, dig, r, tables),
                    3 => hist4_by::<3, RAW>(keys, prep, dig, r, tables),
                    _ => hist4_by::<4, RAW>(keys, prep, dig, r, tables),
                }
            } else {
                count2_by::<RAW>(keys, prep, dig, r, digits, tables);
            }
            &mut tables[..size]
        }

        /// Histograms of `K` digits in one read, 4 lanes (`tables`: 4 x
        /// `K * r` counters, summed into the first).
        #[inline(always)]
        fn hist4_by<const K: usize, const RAW: bool>(
            keys: &[$uint],
            prep: impl Fn($uint) -> $uint + Copy,
            dig: impl Fn(usize, $uint) -> usize + Copy,
            r: usize,
            tables: &mut [u32],
        ) {
            let size = K * r;
            let (t0, rest) = tables.split_at_mut(size);
            let (t1, rest) = rest.split_at_mut(size);
            let (t2, t3) = rest.split_at_mut(size);
            let mut quads = keys.chunks_exact(4);
            for q in &mut quads {
                let a = prep(enc::<RAW>(q[0]));
                let b = prep(enc::<RAW>(q[1]));
                let c = prep(enc::<RAW>(q[2]));
                let d = prep(enc::<RAW>(q[3]));
                for t in 0..K {
                    let o = t * r;
                    // SAFETY: digits are below `r` (the caller's digit).
                    unsafe {
                        *t0.get_unchecked_mut(o + dig(t, a)) += 1;
                        *t1.get_unchecked_mut(o + dig(t, b)) += 1;
                        *t2.get_unchecked_mut(o + dig(t, c)) += 1;
                        *t3.get_unchecked_mut(o + dig(t, d)) += 1;
                    }
                }
            }
            for &v in quads.remainder() {
                let a = prep(enc::<RAW>(v));
                for t in 0..K {
                    t0[t * r + dig(t, a)] += 1;
                }
            }
            for i in 0..size {
                t0[i] += t1[i] + t2[i] + t3[i];
            }
        }

        /// Trial (feature `ab`): histograms of `K` digits at 8 keys per round,
        /// key `j` of a round on lane `j % L` (`L` = 4 or 2 tables of `K * r`
        /// counters, one slice each, summed into the first).
        #[cfg(feature = "ab")]
        #[inline(always)]
        fn hist8_by<const K: usize, const L: usize, const RAW: bool>(
            keys: &[$uint],
            prep: impl Fn($uint) -> $uint + Copy,
            dig: impl Fn(usize, $uint) -> usize + Copy,
            r: usize,
            tables: &mut [u32],
        ) {
            let size = K * r;
            let mut it = tables.chunks_exact_mut(size);
            let lanes: [&mut [u32]; L] = std::array::from_fn(|_| it.next().unwrap());
            let p: [*mut u32; L] = lanes.map(|x| x.as_mut_ptr());
            let [p0, p1, p2, p3, p4, p5, p6, p7]: [*mut u32; 8] = std::array::from_fn(|j| p[j % L]);
            let (blocks, tail) = keys.as_chunks::<8>();
            for b in blocks {
                let k: [$uint; 8] = std::array::from_fn(|j| prep(enc::<RAW>(b[j])));
                for t in 0..K {
                    let o = t * r;
                    // SAFETY: digits are below `r` (the caller's digit); each
                    // pointer starts a table of `K * r` counters.
                    unsafe {
                        *p0.add(o + dig(t, k[0])) += 1;
                        *p1.add(o + dig(t, k[1])) += 1;
                        *p2.add(o + dig(t, k[2])) += 1;
                        *p3.add(o + dig(t, k[3])) += 1;
                        *p4.add(o + dig(t, k[4])) += 1;
                        *p5.add(o + dig(t, k[5])) += 1;
                        *p6.add(o + dig(t, k[6])) += 1;
                        *p7.add(o + dig(t, k[7])) += 1;
                    }
                }
            }
            let (t0, rest) = tables.split_at_mut(size);
            for &v in tail {
                let a = prep(enc::<RAW>(v));
                for t in 0..K {
                    t0[t * r + dig(t, a)] += 1;
                }
            }
            for l in 0..L - 1 {
                for i in 0..size {
                    t0[i] += rest[l * size + i];
                }
            }
        }

        /// Histograms of the digits in one read, two lanes (`tables` holds
        /// both: `digits * r` counters each; summed into the first). Up to 4
        /// digits the digit loop is unrolled (`hist2_by`).
        #[inline(always)]
        fn count2_by<const RAW: bool>(
            keys: &[$uint],
            prep: impl Fn($uint) -> $uint + Copy,
            dig: impl Fn(usize, $uint) -> usize + Copy,
            r: usize,
            digits: usize,
            tables: &mut [u32],
        ) {
            let (t0, t1) = tables.split_at_mut(digits * r);
            match digits {
                1 => hist2_by::<1, RAW>(keys, prep, dig, r, t0, t1),
                2 => hist2_by::<2, RAW>(keys, prep, dig, r, t0, t1),
                3 => hist2_by::<3, RAW>(keys, prep, dig, r, t0, t1),
                4 => hist2_by::<4, RAW>(keys, prep, dig, r, t0, t1),
                _ => {
                    let mut pairs = keys.chunks_exact(2);
                    for pair in &mut pairs {
                        let a = prep(enc::<RAW>(pair[0]));
                        let b = prep(enc::<RAW>(pair[1]));
                        for t in 0..digits {
                            // SAFETY: digits are below `r` (the caller's digit).
                            unsafe {
                                *t0.get_unchecked_mut(t * r + dig(t, a)) += 1;
                                *t1.get_unchecked_mut(t * r + dig(t, b)) += 1;
                            }
                        }
                    }
                    for &v in pairs.remainder() {
                        let a = prep(enc::<RAW>(v));
                        for t in 0..digits {
                            t0[t * r + dig(t, a)] += 1;
                        }
                    }
                    for i in 0..digits * r {
                        t0[i] += t1[i];
                    }
                },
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

        #[inline(always)]
        /// Smallest and largest key (encoded when `RAW`).
        fn min_max<const RAW: bool>(keys: &[$uint]) -> ($uint, $uint) {
            // 64-bit integer keys (their encoding an XOR, not floats) on an
            // x86 CPU with AVX2: the vectorised min / max.
            if <$uint>::BITS == 64
                && w::encode_key(1 as $uint) == (1 as $uint) ^ w::encode_key(0 as $uint)
                && w::encode_key(<$uint>::MAX) == <$uint>::MAX ^ w::encode_key(0 as $uint)
            {
                // The flip of the encoding (the sign bit for i64; raw keys
                // only: encoded ones are already flipped).
                let flip = if RAW { w::encode_key(0 as $uint) as u64 } else { 0 };
                // SAFETY: `$uint` is a 64-bit integer here.
                let k64 =
                    unsafe { std::slice::from_raw_parts(keys.as_ptr() as *const u64, keys.len()) };
                if let Some((lo, hi)) = super::min_max_u64_simd(k64, flip) {
                    return (lo as $uint, hi as $uint);
                }
            }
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

        /// The scatter passes on the prefix digits that vary (a digit equal in
        /// every key has all of them in the bucket of the first key), keys and
        /// buffer alternating; a pass whose bucket starts alias in the cache is
        /// staged. Decodes in the last pass when `exact`. `full(t, key)`: digit
        /// `t` of an encoded key; `pass(t)`: the same digit as a function of
        /// the key, its shift computed once per pass (one body, as the hot loop
        /// of the original: split, it cost the LSD 5-24 % on the Ryzen).
        #[allow(clippy::too_many_arguments)]
        fn scatter_passes_by<const RAW: bool, G: Fn($uint) -> usize + Copy>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            tables: &mut [u32],
            full: impl Fn(usize, $uint) -> usize,
            pass: impl Fn(usize) -> G,
            r: usize,
            digits: usize,
            exact: bool,
        ) {
            let n = keys.len();
            let first = enc::<RAW>(keys[0]);
            let mut varying = [0usize; 64];
            let mut passes = 0;
            for t in 0..digits {
                if tables[t * r + full(t, first)] as usize != n {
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
            // Dev only (feature `ab`): the prefix sums of all the varying
            // tables in one sweep, independent running sums (`AB_PREFIX_ILP`).
            #[cfg(feature = "ab")]
            let interleaved = varying.len() <= 16
                && crate::v2::devour::AB_PREFIX_ILP.load(std::sync::atomic::Ordering::Relaxed);
            #[cfg(not(feature = "ab"))]
            let interleaved = false;
            if interleaved {
                let mut sums = [0u32; 16];
                for b in 0..r {
                    for (j, &t) in varying.iter().enumerate() {
                        let v = tables[t * r + b];
                        tables[t * r + b] = sums[j];
                        sums[j] += v;
                    }
                }
            }
            for (i, &t) in varying.iter().enumerate() {
                let table = &mut tables[t * r..(t + 1) * r];
                if !interleaved {
                    let mut sum = 0u32;
                    for c in table.iter_mut() {
                        let v = *c;
                        *c = sum;
                        sum += v;
                    }
                }
                staged[i] = check_alias && aliased(table, n);
            }
            let mut staging: Vec<$uint> = Vec::new();
            let mut starts: Vec<u32> = Vec::new();
            let last = passes - 1;
            for (i, &t) in varying.iter().enumerate() {
                let heads = &mut tables[t * r..(t + 1) * r];
                if staged[i] && staging.len() < r * WB {
                    staging = vec![0; r * WB];
                    starts = vec![0; r];
                }
                let d = pass(t);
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
                    macro_rules! go {
                        ($first:expr, $decode:expr) => {
                            if staged[i] {
                                scatter_staged::<$first, $decode>(
                                    src,
                                    dst,
                                    heads,
                                    d,
                                    r,
                                    &mut staging,
                                    &mut starts,
                                )
                            } else {
                                scatter::<$first, $decode>(src, dst, heads, d)
                            }
                        };
                    }
                    match (RAW && i == 0, exact && i == last) {
                        (true, true) => go!(true, true),
                        (true, false) => go!(true, false),
                        (false, true) => go!(false, true),
                        (false, false) => go!(false, false),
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

        /// The groups of keys equal on `group_of` (encoded keys, sorted up to
        /// them) finished one by one: insertion sort, or the DLSD again at
        /// the scale of the group (its own min and max).
        fn finish_groups_by(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            group_of: impl Fn($uint) -> $uint,
        ) {
            let n = keys.len();
            let mut i = 0;
            while i < n {
                let group = group_of(keys[i]);
                let mut j = i + 1;
                while j < n && group_of(keys[j]) == group {
                    j += 1;
                }
                finish_group(&mut keys[i..j], scratch);
                i = j;
            }
        }

        /// One group of keys equal on the prefix (encoded), decoded.
        #[inline(always)]
        fn finish_group(g: &mut [$uint], scratch: &mut Scratch) {
            if g.len() == 1 {
                g[0] = w::decode_key(g[0]);
            } else if g.len() <= GROUP_INSERTION {
                insertion(g);
                decode_all(g);
            } else {
                dlsd_rec::<false>(g, scratch, None, None);
            }
        }
    };
}

#[cfg(any(feature = "ab", target_arch = "aarch64"))]
macro_rules! dlsd_sort_stack {
    ($uint:ty, $alias_min:path) => {
        dlsd_stack_parts!($uint, $alias_min, true);

        /// Sorts raw bits.
        pub(crate) fn dlsd(bits: &mut [$uint]) {
            if bits.len() > u32::MAX as usize {
                w::lsd(bits);
                return;
            }
            with_scratch(bits);
        }

        /// `dlsd`, unless `reject` refuses the sorted spread sample of the
        /// encoded keys that sizes the prefix (the caller's own decision read
        /// on the same sample). Returns whether the keys were sorted.
        #[allow(dead_code)]
        pub(crate) fn dlsd_unless<F: FnOnce(&[$uint]) -> bool>(
            bits: &mut [$uint],
            reject: F,
        ) -> bool {
            let n = bits.len();
            if n > u32::MAX as usize || n <= small_limit() {
                dlsd(bits);
                return true;
            }
            let mut sst = [0 as $uint; STACK_SAMPLE];
            let mut sheap: Vec<$uint> = Vec::new();
            let sample = sample_slots(&mut sst, &mut sheap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = w::encode_key(bits[spread_position(i, n)]);
            }
            sort_sample(sample);
            if reject(sample) {
                return false;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n.min(STACK_KEYS)], heap: &mut heap };
            dlsd_rec::<true>(bits, &mut scratch, Some(sample), None);
            true
        }

        /// Sorts encoded keys and writes them back decoded, `scratch` (at
        /// least as long as `keys`) as the buffer: the out-of-place
        /// rollercoaster's leaves, sorted with the space their bucket left.
        #[allow(dead_code)]
        pub(crate) fn dlsd_encoded_in(keys: &mut [$uint], scratch: &mut [MaybeUninit<$uint>]) {
            debug_assert!(scratch.len() >= keys.len());
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: scratch, heap: &mut heap };
            dlsd_rec::<false>(keys, &mut scratch, None, None);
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
            let (min, max) = known.unwrap_or_else(|| min_max::<RAW>(keys));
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
            let layout = Layout::new(prefix_bits::<RAW>(keys, min, top, pre), top, n);
            if whole_key_to_lsd::<RAW>(&layout, top) {
                trace!("dlsd_to_lsd");
                w::lsd(keys);
                return;
            }
            #[cfg(feature = "ab")]
            sort_prefix_dispatch::<RAW>(keys, scratch, min, &layout);
            #[cfg(not(feature = "ab"))]
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }
    };
}
