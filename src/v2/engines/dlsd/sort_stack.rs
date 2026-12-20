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
    ($uint:ty, $alias_min:path, $four_lanes:expr $(; tf $tf:literal)?) => {
        /// Keys of the scratch buffer kept on the stack.
        #[allow(dead_code)]
        const STACK_KEYS: usize = 4096;

        /// The scratch buffer: `stack` when it holds the keys, else `heap`
        /// (grown when needed).
        pub(crate) struct Scratch<'a> {
            pub(crate) stack: &'a mut [MaybeUninit<$uint>],
            pub(crate) heap: &'a mut Vec<MaybeUninit<$uint>>,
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
        #[allow(unused_unsafe)]
        fn with_scratch(bits: &mut [$uint]) {
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let n = bits.len().min(STACK_KEYS);
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n], heap: &mut heap };
            // SAFETY (BMI2 twin, `tf`): this helper is inlined into the twin's
            // functions only, all compiled with the target feature.
            unsafe { dlsd_rec::<true>(bits, &mut scratch, None, None) };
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
        pub(crate) struct Layout {
            pub(crate) width: u32,
            pub(crate) digits: usize,
            pub(crate) base: u32,
            pub(crate) buckets: usize,
            pub(crate) mask: $uint,
            /// The prefix holds every varying bit (no finish).
            pub(crate) exact: bool,
        }

        impl Layout {
            /// Digits for a prefix of `prefix` bits under `top`: as few passes
            /// of at most `MAX_DIGIT_BITS` as possible, the prefix split evenly,
            /// at most about n / 16 digit values. From `WHOLE_KEY_MIN` keys,
            /// the whole key (`top` bits) in digits of at most
            /// `WHOLE_KEY_DIGIT` bits instead, when that takes fewer passes
            /// or as many without the finish (below 128 bits). 128-bit keys
            /// fill the passes paid for (smaller groups left to the finish).
            pub(crate) fn new(prefix: u32, top: u32, n: usize) -> Self {
                let log_n = usize::BITS - n.leading_zeros();
                // Digit width cap: log2(n) - 4 (at least 8).
                let slack = 4;
                let max_digit = MAX_DIGIT_BITS;
                let widest = max_digit.min(log_n.saturating_sub(slack).max(8));
                let mut bits = prefix;
                if <$uint>::BITS == 128 {
                    bits = (bits.div_ceil(widest) * widest).min(top);
                }
                let passes = bits.div_ceil(max_digit);
                let width = bits.div_ceil(passes).min(log_n.saturating_sub(slack).max(8)).max(1);
                let mut digits = bits.div_ceil(width) as usize;
                let mut width = width;
                // The whole key when it needs no more passes than the
                // prefix (fewer passes, or the same without the finish).
                let whole = top.div_ceil(WHOLE_KEY_DIGIT) as usize;
                let exact = top <= digits as u32 * width;
                let widen = <$uint>::BITS < 128
                    && n >= WHOLE_KEY_MIN
                    && (whole < digits || (whole == digits && !exact));
                if widen {
                    digits = whole;
                    width = top.div_ceil(whole as u32);
                }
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

        /// Sorts by the prefix `layout` of `key - min`: histograms, scatter
        /// passes, then the finish when the prefix is inexact.
        #[inline(always)]
        #[allow(unused_unsafe)]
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
                && keys.len() >= GAPPED_MIN
                && w::encode_key(1 as $uint) == (1 as $uint) ^ w::encode_key(0 as $uint)
                // SAFETY: see `passes_and_finish`.
                && unsafe { sort_gapped::<RAW>(keys, scratch, layout, min) }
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
                // SAFETY: see `passes_and_finish`.
                unsafe { sort_prefix_bytes::<RAW>(keys, scratch, min, base, digits) };
                return;
            }
            // 64-bit keys, two digits of 9 to 12 bits: their width and mask
            // constants in the hot loops, as the two bytes (blazing-radix's
            // fixed-width digits, its idea). Cold, Ryzen: u64 random keys
            // 8192-200k 0.93-0.97, i64 100k-200k 0.94-0.97, nothing lost.
            if const_width(layout, keys.len()) && !super::FORCED_TOP.with(|f| f.get()) {
                let base = layout.base;
                // SAFETY: see `passes_and_finish`.
                unsafe {
                    match layout.width {
                        9 => sort_prefix_const::<RAW, 9>(keys, scratch, min, base, 2),
                        10 => sort_prefix_const::<RAW, 10>(keys, scratch, min, base, 2),
                        11 => sort_prefix_const::<RAW, 11>(keys, scratch, min, base, 2),
                        _ => sort_prefix_const::<RAW, 12>(keys, scratch, min, base, 2),
                    }
                }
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
            crate::v2::pipelines::devour::ab_prof(5, t5);
            passes_and_finish::<RAW>(keys, scratch, tables, min, layout);
        }

        /// Whether an inexact prefix's last pass writes the keys decoded (the
        /// finish then compares them encoded again): only when the codec is a
        /// constant XOR (the integers: one instruction to re-encode a key), not
        /// for the floats (a sign test per key in every comparison of the
        /// finish). f64 with the decoded finish against the decoding pass, cold,
        /// 1000-10k: M2 1.04-1.08 slower on 22-25 shapes per size (2 rounds), the
        /// decoding pass back: 0.93-0.97 there, 102 cells faster, none slower
        /// (i64 level); f32 level (Surface). 32-bit integers, against the
        /// decoding pass, cold, u32 / i32 500-100k: level (Snapdragon X 0-2
        /// cells faster and 0-2 slower per size; Core Ultra 9 185H, 3 rounds,
        /// 0-5 and 0-8, none in every round).
        /// 128-bit keys keep the decoding pass (outside the 2.1.13 measures:
        /// 53-55 cells of 160 moved by 1-4 % in instructions, i5-4690K).
        #[inline(always)]
        pub(crate) fn dec_pays() -> bool {
            let (z, all) = (w::encode_key(0 as $uint), <$uint>::MAX);
            <$uint>::BITS <= 64
                && w::encode_key(all) == all ^ z
                && w::encode_key(1 as $uint) == (1 as $uint) ^ z
        }

        /// Whether the varying bits `var` hold a run of `GAP_BITS` constant
        /// bits or more between their lowest and highest bit.
        #[inline(always)]
        pub(crate) fn has_gap(var: $uint) -> bool {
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
        $(#[target_feature(enable = $tf)])?
        fn sort_gapped<const RAW: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            layout: &Layout,
            min: $uint,
        ) -> bool {
            let n = keys.len();
            #[cfg(feature = "ab")]
            let t0 = std::time::Instant::now();
            let first = enc::<RAW>(keys[0]);
            let mut v16 = 0 as $uint;
            for i in 0..16 {
                v16 |= enc::<RAW>(keys[i * (n - 1) / 15]) ^ first;
            }
            let range_bits = layout.base + layout.digits as u32 * layout.width;
            if !has_gap(v16) {
                return false;
            }
            let var = keys.iter().fold(0 as $uint, |v, &k| v | (enc::<RAW>(k) ^ first));
            if !has_gap(var) {
                return false;
            }
            // The keys minus the part of `min` above the highest constant run:
            // a range across a power of two no longer varies on every raw bit
            // above it (an i64 range around zero with an 8-bit run: 2.1-2.6x
            // slower on raw keys, 0.31-0.57 with `above_run` on the Surface).
            let (var, m) = above_run(var, min, range_bits);
            // The highest run squeezed out of the keys when that saves a pass
            // without adding a finish (`squeeze_pays`; Fields 64 3000-10 000
            // 0.69-0.78; squeezed in as many passes, the squeeze is paid in
            // every pass).
            let (mut lo, mut hi) = highest_run(var);
            if hi > 0 && !squeeze_pays(var, lo, hi, layout, n) {
                (lo, hi) = (0, 0);
            }
            let low = (1 as $uint).wrapping_shl(lo).wrapping_sub(1);
            let sq = move |x: $uint| ((x >> hi) << lo) | (x & low);
            let var = sq(var);
            let Some((shifts, d, covered, width)) = gapped_digits(var, layout, n) else {
                return false;
            };
            if gapped_loses(layout, d, var & !covered != 0) {
                return false;
            }
            trace!("dlsd_gapped");
            #[cfg(all(any(test, feature = "ab"), feature = "v2_trace"))]
            trace!(Box::leak(
                format!(
                    "gap_w{}_d{}_lay{}_sh{:?}_var{}_cov{}",
                    width,
                    d,
                    layout.digits,
                    &shifts[..d],
                    var.count_ones(),
                    (var & covered).count_ones()
                )
                .into_boxed_str()
            ));
            let exact = var & !covered == 0;
            let gaps = Gaps { shifts, d, width, covered, exact };
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(0, t0);
            // The keys read as they are when nothing is squeezed nor
            // subtracted: the transform costs five operations per key in
            // every pass (Fields 64 20 000-100 000 0.87-0.89 on the Ryzen,
            // 30 000-300 000 0.93-0.95 on the Surface without it).
            let plain = keys_as_they_are(hi, m);
            if plain {
                gapped_passes::<RAW, _>(keys, scratch, &gaps, |k: $uint| k);
            } else {
                gapped_passes::<RAW, _>(keys, scratch, &gaps, move |k: $uint| {
                    sq(k.wrapping_sub(m))
                });
            }
            true
        }

        /// Whether `sort_gapped` reads the keys as they are: no run squeezed
        /// out (`hi` 0) and nothing subtracted (`m` 0).
        pub(crate) fn keys_as_they_are(hi: u32, m: $uint) -> bool {
            hi == 0 && m == 0
        }

        /// The gapped digits of `sort_gapped`: their shifts (least significant
        /// first), count, width, the bits they cover, and whether they cover
        /// every varying bit (no finish).
        struct Gaps {
            shifts: [u32; 4],
            d: usize,
            width: u32,
            covered: $uint,
            exact: bool,
        }

        /// `sort_gapped`'s count, passes and finish on the keys seen through
        /// `key` (the squeeze and the subtraction of `min`'s high part, or
        /// the keys themselves).
        $(#[target_feature(enable = $tf)])?
        #[inline]
        fn gapped_passes<const RAW: bool, K: Fn($uint) -> $uint + Copy>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            g: &Gaps,
            key: K,
        ) {
            let (shifts, d, covered) = (g.shifts, g.d, g.covered);
            let mask = (1 as $uint).wrapping_shl(g.width).wrapping_sub(1);
            let r = 1usize << g.width;
            let dig = move |t: usize, a: $uint| ((a >> shifts[t]) & mask) as usize;
            let full = move |t: usize, k: $uint| ((key(k) >> shifts[t]) & mask) as usize;
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            #[cfg(feature = "ab")]
            let t1 = std::time::Instant::now();
            let tables = count_by::<RAW>(keys, key, dig, r, d, &mut stack, &mut heap);
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(1, t1);
            #[cfg(feature = "ab")]
            let t2 = std::time::Instant::now();
            let pass = move |t: usize| {
                let sh = shifts[t];
                move |k: $uint| ((key(k) >> sh) & mask) as usize
            };
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, r, d, g.exact);
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(2, t2);
            #[cfg(feature = "ab")]
            let t3 = std::time::Instant::now();
            if !g.exact && !finish_by_insertion::<false>(keys) {
                finish_groups_by::<false>(keys, scratch, |k: $uint| key(k) & covered);
            }
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(3, t3);
        }

        /// Whether squeezing the run `[lo, hi)` out of the varying bits `var`
        /// pays: fewer passes without adding a finish, and fewer than an exact
        /// plain prefix (two shifts and a mask per key in every pass: squeezed
        /// in as many passes, Snowflake 20 000-100 000 1.05-1.18 and the 5-bit
        /// run 1.05-1.25 slower on the Surface).
        pub(crate) fn squeeze_pays(
            var: $uint,
            lo: u32,
            hi: u32,
            layout: &Layout,
            n: usize,
        ) -> bool {
            let low = ((1 as $uint) << lo) - 1;
            let squeezed = ((var >> hi) << lo) | (var & low);
            // (passes, exact) of each placement.
            let of = |v: $uint| {
                gapped_digits(v, layout, n).map_or((usize::MAX, false), |g| (g.1, v & !g.2 == 0))
            };
            let ((d_s, e_s), (d_u, e_u)) = (of(squeezed), of(var));
            d_s < d_u && (e_s || !e_u) && !(layout.exact && d_s >= layout.digits)
        }

        /// Whether `d` gapped digits (`finish`: bits left to the finish) lose
        /// to the plain prefix: when its digits cover the range (exact), in as
        /// many passes or more, or with a finish (a finish costs about a pass;
        /// EightDup 20 000 / 100 000 1.33-1.49 and the 5-bit run 100 000-200
        /// 000 1.02-1.10 slower on the Surface before this rule).
        pub(crate) fn gapped_loses(layout: &Layout, d: usize, finish: bool) -> bool {
            layout.exact && (d >= layout.digits || finish)
        }

        /// The bits `[lo, hi)` of the highest run of `GAP_BITS` constant bits
        /// or more under the top varying bit of `var` (the whole run, not
        /// touching bit 0); `(0, 0)` without one.
        pub(crate) fn highest_run(var: $uint) -> (u32, u32) {
            let top = <$uint>::BITS - var.leading_zeros();
            let mut b = top;
            while b > 0 {
                b -= 1;
                if (var >> b) & 1 == 0 {
                    let hi = b + 1;
                    while b > 0 && (var >> (b - 1)) & 1 == 0 {
                        b -= 1;
                    }
                    if hi - b >= GAP_BITS && b > 0 {
                        return (b, hi);
                    }
                }
            }
            (0, 0)
        }

        /// The varying bits of `key - m`, `m` the part of `min` above the
        /// highest constant run of `GAP_BITS` in `var`
        /// (bits from `g` up): below `g` the keys are unchanged (the run
        /// stays constant, no borrow crosses it), above it they span the
        /// range only (a range across a power of two no longer varies on
        /// every raw bit). `(var, 0)` without such a run.
        pub(crate) fn above_run(var: $uint, min: $uint, range_bits: u32) -> ($uint, $uint) {
            let bits = <$uint>::BITS;
            let mask = |b: u32| if b >= bits { <$uint>::MAX } else { ((1 as $uint) << b) - 1 };
            let top = bits - var.leading_zeros();
            let (mut run, mut g) = (0, 0);
            for b in (0..top).rev() {
                if (var >> b) & 1 == 0 {
                    run += 1;
                    if run >= GAP_BITS {
                        g = b + run;
                        break;
                    }
                } else {
                    run = 0;
                }
            }
            if g == 0 {
                return (var, 0 as $uint);
            }
            // The run may go on below: `g` stays its upper end.
            let m = min & !mask(g);
            let t = (range_bits.max(g) + 1).min(bits);
            ((var & mask(g)) | (mask(t) & !mask(g)), m)
        }

        /// The shifts of the gapped digits (least significant first), their
        /// count, the bits they cover and their width: from the top varying
        /// bit down, each digit's top on the highest varying bit left, until
        /// log2(n) + 3 varying bits are covered (about one key per 8 buckets:
        /// blazing-radix's rule, its idea; the bits left go to the finish);
        /// digits of `layout.width`, widened up to `MAX_DIGIT_BITS` when that
        /// saves a pass, within about n / 4 counters a digit (log2(n) - 3
        /// bits), without adding a finish where the narrower digits had none,
        /// and below the passes of an exact plain prefix (4096 counters for
        /// 3000 keys lost Fields 64 1.15-1.17). `None` beyond 4 digits.
        pub(crate) fn gapped_digits(
            var: $uint,
            layout: &Layout,
            n: usize,
        ) -> Option<([u32; 4], usize, $uint, u32)> {
            let width = layout.width;
            let log_n = usize::BITS - n.leading_zeros();
            let want = (log_n + 3).min(var.count_ones());
            let (mut shifts, mut d, mut covered) = place_digits(var, width, want)?;
            let mut best = width;
            let exact = var & !covered == 0;
            let cap = log_n.saturating_sub(3).max(width).min(super::MAX_DIGIT_BITS);
            for w in width + 1..=cap {
                if let Some((s2, d2, c2)) = place_digits(var, w, want) {
                    let keeps =
                        (var & !c2 == 0 || !exact) && !(layout.exact && d2 >= layout.digits);
                    if d2 < d && keeps {
                        (shifts, d, covered, best) = (s2, d2, c2, w);
                    }
                }
            }
            Some((shifts, d, covered, best))
        }

        /// The shifts of digits `width` bits wide (least significant first),
        /// their count and the bits they cover: from the top varying bit
        /// down, each digit's top on the highest varying bit left, until
        /// `want` varying bits are covered. `None` beyond 4 digits.
        pub(crate) fn place_digits(
            var: $uint,
            width: u32,
            want: u32,
        ) -> Option<([u32; 4], usize, $uint)> {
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
        $(#[target_feature(enable = $tf)])?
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
            // The last pass writes the keys decoded: sorted when the prefix is
            // exact, else the finish compares them encoded.
            let dec = base != 0 && dec_pays();
            let raw_first = base == 0 || dec;
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, 256, digits, raw_first);
            if base == 0 {
                return;
            }
            finish_prefix(keys, scratch, move |k: $uint| k.wrapping_sub(min) >> base, dec, false);
        }

        /// Whether `sort_prefix` takes `sort_prefix_const`: 64-bit keys, two
        /// digits of 9 to 12 bits (`MAX_DIGIT_BITS`), from `BYTES_MIN` keys.
        pub(crate) fn const_width(layout: &Layout, n: usize) -> bool {
            <$uint>::BITS == 64
                && layout.digits == 2
                && (9..=super::MAX_DIGIT_BITS).contains(&layout.width)
                && n >= BYTES_MIN
        }

        /// `sort_prefix_bytes` with digits of `W` bits (width and mask
        /// constants in the hot loops).
        #[inline(never)]
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn sort_prefix_const<const RAW: bool, const W: u32>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            digits: usize,
        ) {
            let mask: $uint = (1 << W) - 1;
            let prep = move |k: $uint| k.wrapping_sub(min) >> base;
            let dig = move |t: usize, a: $uint| ((a >> (t as u32 * W)) & mask) as usize;
            let mut stack = std::mem::MaybeUninit::<[u32; STACK_COUNTERS]>::uninit();
            let mut heap: Vec<u32> = Vec::new();
            let r = 1usize << W;
            let tables = count_by::<RAW>(keys, prep, dig, r, digits, &mut stack, &mut heap);
            let full = move |t: usize, k: $uint| {
                ((k.wrapping_sub(min) >> (base + t as u32 * W)) & mask) as usize
            };
            let pass = move |t: usize| {
                let shift = base + t as u32 * W;
                move |k: $uint| ((k.wrapping_sub(min) >> shift) & mask) as usize
            };
            // The last pass writes the keys decoded: sorted when the prefix is
            // exact, else the finish compares them encoded.
            let dec = base != 0 && dec_pays();
            let raw_first = base == 0 || dec;
            scatter_passes_by::<RAW, _>(keys, scratch, tables, full, pass, r, digits, raw_first);
            if base == 0 {
                return;
            }
            finish_prefix(keys, scratch, move |k: $uint| k.wrapping_sub(min) >> base, dec, false);
        }

        /// The scatter passes of the prefix `layout` (its histograms counted in
        /// `tables`), then the finish when it is inexact.
        #[inline(always)]
        #[allow(unused_unsafe)]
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
            // SAFETY (BMI2 twin, `tf`): this helper is inlined into the twin's
            // functions only, all compiled with the target feature.
            // An inexact prefix's last pass writes the keys decoded (the finish
            // compares them encoded: no decoding pass after it), unless the
            // prefix is forced (its own finish below).
            let dec = !layout.exact && !skip && dec_pays();
            unsafe {
                scatter_passes_by::<RAW, _>(
                    keys,
                    scratch,
                    tables,
                    full,
                    pass,
                    r,
                    digits,
                    layout.exact || dec,
                )
            };
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(4, t1);
            if layout.exact {
                return;
            }
            #[cfg(feature = "ab")]
            let t6 = std::time::Instant::now();
            // SAFETY: as above.
            if dec {
                let base = layout.base;
                // SAFETY: as above.
                unsafe {
                    let digit = move |k: $uint| k.wrapping_sub(min) >> base;
                    finish_prefix(keys, scratch, digit, true, false)
                };
                return;
            }
            let done = !skip && unsafe { finish_by_insertion::<false>(keys) };
            #[cfg(feature = "ab")]
            crate::v2::pipelines::devour::ab_prof(6, t6);
            #[cfg(feature = "ab")]
            {
                static D: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                if *D.get_or_init(|| std::env::var("DLSD_DEBUG").is_ok()) {
                    eprintln!("  finish n {} insertion {}", keys.len(), done);
                }
            }
            if !done {
                let base = layout.base;
                #[cfg(feature = "ab")]
                let t7 = std::time::Instant::now();
                // SAFETY: as above.
                unsafe {
                    finish_groups_by::<false>(keys, scratch, |k: $uint| k.wrapping_sub(min) >> base)
                };
                #[cfg(feature = "ab")]
                crate::v2::pipelines::devour::ab_prof(7, t7);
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
        $(#[target_feature(enable = $tf)])?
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
        $(#[target_feature(enable = $tf)])?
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
            for (i, &t) in varying.iter().enumerate() {
                let table = &mut tables[t * r..(t + 1) * r];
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

        /// The finish of an inexact prefix (`group_of`: the prefix of an encoded
        /// key): the insertion sort (unless `skip`), else the groups one by
        /// one; `dec`: the keys were written decoded by the last pass.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn finish_prefix(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            group_of: impl Fn($uint) -> $uint,
            dec: bool,
            skip: bool,
        ) {
            if dec {
                if skip || !finish_by_insertion::<true>(keys) {
                    finish_groups_by::<true>(keys, scratch, group_of);
                }
            } else if skip || !finish_by_insertion::<false>(keys) {
                finish_groups_by::<false>(keys, scratch, group_of);
            }
        }

        /// Finish of an inexact prefix: the keys are sorted up to groups of equal
        /// prefix, mostly single keys or small groups. An insertion sort over the
        /// whole array then mostly takes the well predicted "in place" branch; a
        /// block of 16 keys already in order is passed in one vectorized test.
        /// Gives up (returns false) beyond `INSERTION_BUDGET` moves per key;
        /// returns true once every key is in place, decoded.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn finish_by_insertion<const DEC: bool>(keys: &mut [$uint]) -> bool {
            // `DEC`: the keys are decoded already, compared encoded.
            let e = |k: $uint| if DEC { w::encode_key(k) } else { k };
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
                        in_order &= e(block[p]) <= e(block[p + 1]);
                    }
                    if in_order {
                        i += 16;
                        continue;
                    }
                    test_at = i + 16;
                }
                let v = keys[i];
                if e(keys[i - 1]) > e(v) {
                    let mut j = i;
                    while j > 0 && e(keys[j - 1]) > e(v) {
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
            if !DEC {
                decode_all(keys);
            }
            true
        }

        /// The groups of keys equal on `group_of` (encoded keys, sorted up to
        /// them) finished one by one: insertion sort, or the DLSD again at
        /// the scale of the group (its own min and max).
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn finish_groups_by<const DEC: bool>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            group_of: impl Fn($uint) -> $uint,
        ) {
            let g = |k: $uint| group_of(if DEC { w::encode_key(k) } else { k });
            let n = keys.len();
            let mut i = 0;
            while i < n {
                let group = g(keys[i]);
                let mut j = i + 1;
                while j < n && g(keys[j]) == group {
                    j += 1;
                }
                finish_group::<DEC>(&mut keys[i..j], scratch);
                i = j;
            }
        }

        /// One group of keys equal on the prefix, sorted and decoded (`DEC`:
        /// given decoded).
        #[inline(always)]
        #[allow(unused_unsafe)]
        pub(crate) fn finish_group<const DEC: bool>(g: &mut [$uint], scratch: &mut Scratch) {
            if DEC {
                // Decoded keys: sorted as raw keys.
                if g.len() <= GROUP_INSERTION {
                    insertion_by(g, w::encode_key);
                } else {
                    // SAFETY: see `passes_and_finish`.
                    unsafe { dlsd_rec::<true>(g, scratch, None, None) };
                }
            } else if g.len() == 1 {
                g[0] = w::decode_key(g[0]);
            } else if g.len() <= GROUP_INSERTION {
                insertion(g);
                decode_all(g);
            } else {
                // SAFETY: see `passes_and_finish`.
                unsafe { dlsd_rec::<false>(g, scratch, None, None) };
            }
        }

        /// Insertion sort of `a` by `key` (small groups of decoded keys).
        #[inline(always)]
        pub(crate) fn insertion_by(a: &mut [$uint], key: impl Fn($uint) -> $uint) {
            for i in 1..a.len() {
                let v = a[i];
                let kv = key(v);
                let mut j = i;
                while j > 0 && key(a[j - 1]) > kv {
                    a[j] = a[j - 1];
                    j -= 1;
                }
                a[j] = v;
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
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }
    };
}
