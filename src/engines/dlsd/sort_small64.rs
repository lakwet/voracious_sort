//! The engine of the separate small sort of 64-bit integer keys (150 to 3000 keys; `chain64`): the
//! stack DLSD (`dlsd_stack_parts!`: min / max, the prefix from its sample, histograms, finishes,
//! the groups' recursion) with its own top level. Its choices, the bits of a mode fixed per
//! architecture in `library_mode`, each measured cold on three machines:
//! - 1: a prefix of two digits at most sorted on two byte digits whose mask is a constant, the
//!   bucket heads in an array local to the pass (the stack DLSD's pass reads its table pointer,
//!   `min` and the mask again from the stack every 4 keys on x86); 2: those digits read on the
//!   encoded key itself when every key shares the bits above;
//! - 4: 16-bit counters and heads (ARM and the Intel cores of `small_l2`; slower on the Ryzen);
//! - 8: a span below n / 2 (below n up to 1024 keys), known from min / max, counted; 16: at most 4
//!   values in the prefix's sample, each seen twice, counted (one pass checks every key, else the
//!   DLSD goes on);
//! - 32: one histogram lane per byte (x86: half the counters to zero; slower on ARM);
//! - 64: two byte digits placed on the varying bits across a constant run of `GAP_MIN` bits or
//!   more (`gapped_bytes`);
//! - 128: the few values of `16` from a sample that saw one of them once (one of 4 values is
//!   missed or seen once by 16 keys a fifth of the time), the count learning the values that the
//!   sample missed (`few_count_learning`);
//! - 256: the count of a short span (mode 8) with its tables on the stack (`exact_count_stack`).

macro_rules! dlsd_sort_small {
    ($uint:ty, $alias_min:path $(; twin $twin:ident)? $(; tf $tf:literal)?) => {
        use super::sort_small64::SmallCounter;

        dlsd_stack_parts!($uint, $alias_min, true $(; tf $tf)?);

        /// The choices of the library (see the file's head): x86 1, 2, 8,
        /// 16, 32, 64, 128, 256, and 4 on older Intel cores; ARM 1, 2, 4,
        /// 8, 16, 64, 128, 256.
        #[inline(always)]
        fn library_mode() -> u32 {
            if cfg!(target_arch = "aarch64") {
                479
            } else if crate::cache::small_l2() {
                511
            } else {
                507
            }
        }

        /// The mode of this sort.
        #[inline(always)]
        fn mode() -> u32 { library_mode() }

        /// Fewest keys among which a heavy value is looked for.
        const HEAVY_FROM: usize = 64;

        /// Heavy values set aside at most: each leaves three quarters of the keys at most, so that
        /// `STACK_KEYS` keys are fewer than `HEAVY_FROM` before.
        const HEAVY_MOST: usize = 16;

        /// The shortest constant run worth skipping between the two bytes:
        /// half a byte digit (the DLSD's `GAP_BITS`).
        const GAP_MIN: u32 = super::GAP_BITS;

        /// The two bytes of the varying bits of the encoded keys, read on
        /// every key (`var`: the OR of each key XOR the first): the high byte
        /// ends at the top varying bit, the low byte at the next varying bit
        /// below it. `Some((lo, hi))`, their shifts, when a constant run of
        /// `GAP_MIN` bits or more separates them; bits outside the two bytes
        /// and the run below `lo` excepted, every bit from `lo` up is then
        /// constant: sorting on the two bytes sorts on the bits from `lo`.
        /// `range_bits`: the bits of max - min. Only when the raw keys vary on
        /// fewer bits: a range across a power of two (i64 around zero,
        /// encoded across 2^63) varies on every bit below it in the raw keys,
        /// where `key - min` keeps only the span's bits.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn gapped_bytes(var: $uint, range_bits: u32) -> Option<(u32, u32)> {
            if var.count_ones() >= range_bits {
                return None;
            }
            let top = <$uint>::BITS - var.leading_zeros();
            if top <= 16 {
                return None;
            }
            let hi = top - 8;
            let below = var & ((1 as $uint) << hi).wrapping_sub(1);
            if below == 0 {
                return None;
            }
            let g = <$uint>::BITS - below.leading_zeros();
            (hi - g >= GAP_MIN).then(|| (g.saturating_sub(8), hi))
        }

        /// The varying bits of the encoded keys (the OR of each XOR the
        /// first), every key read.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn varying_bits(keys: &[$uint]) -> $uint {
            let first = w::encode_key(keys[0]);
            keys.iter().fold(0 as $uint, |v, &k| v | (w::encode_key(k) ^ first))
        }

        /// The keys sorted on the bytes at `lo` and `hi` of the encoded keys
        /// (`gapped_bytes`), then finished when `lo > 0`.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn two_bytes_gapped<C: SmallCounter>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            lo: u32,
            hi: u32,
        ) {
            let n = keys.len();
            let mut h = [[C::ZERO; 256]; 2];
            {
                // Two lanes, summed (as `count_two`).
                let mut g = [[C::ZERO; 256]; 2];
                let [a0, a1] = &mut h;
                let [b0, b1] = &mut g;
                let mut pairs = keys.chunks_exact(2);
                for p in &mut pairs {
                    let (x, y) = (w::encode_key(p[0]), w::encode_key(p[1]));
                    a0[(x >> lo) as u8 as usize].inc();
                    a1[(x >> hi) as u8 as usize].inc();
                    b0[(y >> lo) as u8 as usize].inc();
                    b1[(y >> hi) as u8 as usize].inc();
                }
                for &v in pairs.remainder() {
                    let k = w::encode_key(v);
                    a0[(k >> lo) as u8 as usize].inc();
                    a1[(k >> hi) as u8 as usize].inc();
                }
                for i in 0..256 {
                    a0[i] = a0[i].add(b0[i]);
                    a1[i] = a1[i].add(b1[i]);
                }
            }
            let first = w::encode_key(keys[0]);
            let p0 = h[0][(first >> lo) as u8 as usize].get() != n;
            let p1 = h[1][(first >> hi) as u8 as usize].get() != n;
            let [h0, h1] = &mut h;
            exclusive_sums(h0);
            exclusive_sums(h1);
            let exact = lo == 0;
            let buf = scratch.slots(n);
            // SAFETY: as `sort_on_digits` (one pass per array, heads the
            // exclusive sums of its digit over the same keys).
            unsafe {
                let bslice = || std::slice::from_raw_parts(buf, n);
                match (p0, p1, exact) {
                    (true, true, true) => {
                        pass::<true, false, false, C, 256>(keys, buf, h0, 0, lo);
                        pass::<false, true, false, C, 256>(bslice(), keys.as_mut_ptr(), h1, 0, hi);
                    },
                    (true, true, false) => {
                        pass::<true, false, false, C, 256>(keys, buf, h0, 0, lo);
                        pass::<false, false, false, C, 256>(bslice(), keys.as_mut_ptr(), h1, 0, hi);
                    },
                    (true, false, e) | (false, true, e) => {
                        let (heads, shift) = if p0 { (h0, lo) } else { (h1, hi) };
                        if e {
                            pass::<true, true, false, C, 256>(keys, buf, heads, 0, shift);
                        } else {
                            pass::<true, false, false, C, 256>(keys, buf, heads, 0, shift);
                        }
                        keys.copy_from_slice(bslice());
                    },
                    (false, false, _) => keys.iter_mut().for_each(|k| *k = w::encode_key(*k)),
                }
            }
            if exact && (p0 || p1) {
                return;
            }
            // SAFETY: in a twin compiled with a target feature (BMI2), the
            // finishes carry it too and this body is inlined into its
            // callers, which carry it as well (reached only on a CPU that
            // has it); elsewhere the block is a plain call.
            #[allow(unused_unsafe)]
            unsafe {
                if !finish_by_insertion::<false>(keys) {
                    finish_groups_by::<false>(keys, scratch, |k: $uint| k >> lo);
                }
            }
        }

        /// `dlsd_unless_dups`: also declined, the arrays whose
        /// generic prefix takes `d` digits or more, `d` in these bits (`d <<
        /// 17`; skewed keys: Clusters, Exponential, Bimodal take 7-8 at 500
        /// keys, a whole-key LSD, 1.5-1.9x `sort_unstable`; Unif 3).
        pub(crate) const DECLINE_PREFIX: usize = 1 << 17;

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
            let n = bits.len();
            let mode = mode();
            if n > STACK_KEYS {
                with_scratch(bits);
                return;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n], heap: &mut heap };
            top_level(bits, &mut scratch, mode, 0);
        }

        /// `dlsd`, unless the prefix's sorted sample shows `dups` repeated
        /// keys or more (and is not a few values' count): `false`, nothing
        /// done (the caller's detectors take those arrays).
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn dlsd_unless_dups(bits: &mut [$uint], dups: usize) -> bool {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::dlsd_unless_dups(bits, dups) };
                }
            )?
            let n = bits.len();
            if n > STACK_KEYS {
                with_scratch(bits);
                return true;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_KEYS];
            let mut heap = Vec::new();
            let mut scratch = Scratch { stack: &mut stack[..n], heap: &mut heap };
            top_level(bits, &mut scratch, mode(), dups)
        }

        /// The longest run of equal keys in the sorted `sample`, and its key.
        $(#[target_feature(enable = $tf)])?
        fn longest_run(sample: &[$uint]) -> (usize, $uint) {
            let (mut best, mut run) = ((1, sample[0]), 1);
            for w in sample.windows(2) {
                run = if w[0] == w[1] { run + 1 } else { 1 };
                if run > best.0 {
                    best = (run, w[1]);
                }
            }
            best
        }

        /// Keys of the sorted `sample` equal to their predecessor.
        #[inline(always)]
        fn repeats(sample: &[$uint]) -> usize { sample.windows(2).filter(|w| w[0] == w[1]).count() }

        /// The other keys moved to the start, `value` (encoded) left out, and how many they are;
        /// `None`, nothing done: under a quarter of the keys hold it. Out of `top_level`, which the
        /// compiler then sets in its callers.
        $(#[target_feature(enable = $tf)])?
        #[inline(never)]
        fn heavy_apart(keys: &mut [$uint], value: $uint) -> Option<usize> {
            let value = w::decode_key(value);
            let heavy = 4 * keys.iter().filter(|&&k| k == value).count() >= keys.len();
            heavy.then(|| pack_others(keys, value))
        }

        /// The top level of the DLSD on raw bits (`dups`: see `dlsd_unless_dups`, 0: none; `false`:
        /// declined).
        ///
        /// A value on a quarter of the sample, then on a quarter of the keys, is set aside, the
        /// others sorted alone, their own heavy value set aside too. Each pass over it would place
        /// it a key after the other (Snapdragon X, 500 to 2000 keys, half of them one value: 0.85
        /// of the time; nine in ten: 0.80). In a loop: a function that called itself would take
        /// its tables on the stack again for each value of a geometric law.
        $(#[target_feature(enable = $tf)])?
        fn top_level(all: &mut [$uint], scratch: &mut Scratch, mode: u32, dups: usize) -> bool {
            let mut sst = [0 as $uint; STACK_SAMPLE];
            let mut sheap: Vec<$uint> = Vec::new();
            // The values set aside, and the keys there were before each.
            let mut aside = [(0 as $uint, 0); HEAVY_MOST];
            let (mut values, mut n) = (0, all.len());
            let sorted = loop {
                let keys = &mut all[..n];
                if n <= small_limit() {
                    sort_small::<true>(keys);
                    break true;
                }
                // The prefix's sorted sample, taken first: at most 4 values in it
                // (each seen twice) propose a count of those values, one pass
                // checking every key, before the min / max pass (Surface cold,
                // Few 4 / Binary 2000-3000 keys: 1.55-2.0x the best rival with
                // the count after min / max).
                let sample = sample_slots(&mut sst, &mut sheap, sample_size(n));
                for (i, slot) in sample.iter_mut().enumerate() {
                    *slot = w::encode_key(keys[spread_position(i, n)]);
                }
                sort_sample(sample);
                if mode & 16 != 0 && few_learned(keys, sample, mode & 128 != 0) {
                    break true;
                }
                // Nothing is declined once keys have moved.
                let dups = if values == 0 { dups } else { 0 };
                let prefix_out = (dups / DECLINE_PREFIX) & 15;
                let dups = dups & (DECLINE_PREFIX - 1);
                if dups != 0 && repeats(sample) >= dups {
                    return false;
                }
                let (run, value) = longest_run(sample);
                if 4 * run >= sample.len() && n >= HEAVY_FROM && values < HEAVY_MOST {
                    if let Some(others) = heavy_apart(keys, value) {
                        aside[values] = (w::decode_key(value), n);
                        (values, n) = (values + 1, others);
                        continue;
                    }
                }
                break sort_sampled(keys, scratch, mode, sample, prefix_out);
            };
            for &(value, len) in aside[..values].iter().rev() {
                put_back(&mut all[..len], n, value);
                n = len;
            }
            sorted
        }

        /// The end of `top_level`: no heavy value in `keys`, whose sorted `sample` is given.
        $(#[target_feature(enable = $tf)])?
        fn sort_sampled(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            mode: u32,
            sample: &mut [$uint],
            prefix_out: usize,
        ) -> bool {
            let n = keys.len();
            // The sample's varying bits show a constant run first; only then
            // are all keys read for it (a sample that saw a run the keys do
            // not have costs that read, nothing else: the plain path follows).
            let sample_var = sample.iter().fold(0 as $uint, |v, &k| v | (k ^ sample[0]));
            let hint = mode & 64 != 0 && gapped_bytes(sample_var, <$uint>::BITS + 1).is_some();
            let (min, max) = min_max::<true>(keys);
            let range = max - min;
            if range == 0 {
                return true;
            }
            // A span below n / 2 (n up to 1024 keys: a value seen twice on the average is counted
            // in half the time of two passes), known from min / max: counted (Surface cold: Int
            // 0..n counted at 2000-3000 keys 1.36-1.53x the DLSD, as the light chain measured).
            let span_max = if n <= 1024 { n } else { n / 2 };
            // Mode 256: the count's tables on the stack when they fit.
            if mode & 8 != 0
                && mode & 256 != 0
                && range < span_max as $uint
                && crate::engines::counting::exact_count_stack(
                    keys,
                    min,
                    range as usize + 1,
                    w::encode_key,
                    w::decode_key,
                )
                .is_some()
            {
                return true;
            }
            if mode & 8 != 0 && range < span_max as $uint {
                crate::engines::counting::exact_count(
                    keys,
                    min,
                    range as usize + 1,
                    w::encode_key,
                    w::decode_key,
                );
                return true;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            let prefix = prefix_bits::<true>(keys, min, top, Some(sample));
            let layout = Layout::new(prefix, top, n);
            // Dev trace: the generic prefix's layout (range bits, digits,
            // digit width, exact or with a finish).
            #[cfg(all(any(test, feature = "ab"), feature = "v2_trace"))]
            trace!(Box::leak(
                format!(
                    "pfx_t{}_d{}_w{}_{}",
                    top,
                    layout.digits,
                    layout.width,
                    if layout.exact { "x" } else { "f" }
                )
                .into_boxed_str()
            ));
            // Before the whole-key LSD of x86, which takes the same arrays.
            if prefix_out != 0 && layout.digits >= prefix_out {
                return false;
            }
            // An outlier the sample did not see (one top digit forced): the
            // library's path, which skips the insertion attempt.
            let forced = super::FORCED_TOP.with(|f| f.get());
            if whole_key_to_lsd::<true>(&layout, top) {
                w::lsd(keys);
                return true;
            }
            let gapped = n >= GAPPED_MIN;
            if hint && layout.digits == 2 && layout.width <= 8 && !gapped && !forced {
                if let Some((lo, hi)) = gapped_bytes(varying_bits(keys), top) {
                    trace!("two_bytes_gapped");
                    if mode & 4 != 0 {
                        two_bytes_gapped::<u16>(keys, scratch, lo, hi);
                    } else {
                        two_bytes_gapped::<u32>(keys, scratch, lo, hi);
                    }
                    return true;
                }
            }
            if mode & 1 != 0 && layout.digits == 2 && layout.width <= 8 && !gapped && !forced {
                let ptop = (layout.base + 2 * layout.width).min(top);
                // Two digits of 8 bits; narrower ones, whose tables cost less to clear and to sum,
                // when they hold the whole keys, or tell most of them apart: 5 bits more than count
                // the keys leave one in 64 beside another with the same digits.
                let whole = if ptop <= 14 { ptop } else { u32::MAX };
                let apart = prefix.max(usize::BITS - n.leading_zeros() + 5);
                let width = whole.min(apart).div_ceil(2).clamp(5, 8);
                let base = ptop.saturating_sub(2 * width);
                let hi = base + 2 * width;
                let raw = mode & 2 != 0 && (hi >= <$uint>::BITS || (min ^ max) >> hi == 0);
                let one = mode & 32 != 0;
                macro_rules! sort {
                    ($values:literal) => {
                        match (raw, mode & 4 != 0) {
                            (false, false) => {
                                two_digits::<true, u32, $values>(keys, scratch, min, base, one)
                            },
                            (false, true) => {
                                two_digits::<true, u16, $values>(keys, scratch, min, base, one)
                            },
                            (true, false) => {
                                two_digits::<false, u32, $values>(keys, scratch, min, base, one)
                            },
                            (true, true) => {
                                two_digits::<false, u16, $values>(keys, scratch, min, base, one)
                            },
                        }
                    };
                }
                match width {
                    5 => sort!(32),
                    6 => sort!(64),
                    7 => sort!(128),
                    _ => sort!(256),
                }
                return true;
            }
            sort_prefix::<true>(keys, scratch, min, &layout);
            true
        }

        /// Raw keys taking at most 4 values in the sorted sample (encoded),
        /// each seen twice: counted and written as runs, `false` (nothing
        /// done) when a key is none of them. With `learn` (mode 128), one of
        /// them may be seen once (the
        /// values seen once estimate the share of the values the sample
        /// missed: two or more, a tail of other values), counted in one pass
        /// that learns the values the sample missed, up to 4, and gives up at
        /// the first fifth value, nothing written.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn few_learned(keys: &mut [$uint], sample: &[$uint], learn: bool) -> bool {
            let mut reps = [sample[0]; 4];
            let (mut k, mut run, mut once) = (1, 1, 0);
            for &v in &sample[1..] {
                if v != reps[k - 1] {
                    once += (run == 1) as usize;
                    if k == 4 || once > 1 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                    run = 1;
                } else {
                    run += 1;
                }
            }
            once += (run == 1) as usize;
            // Every value seen twice: the library's count of those values.
            match (once, k) {
                (0, 1) => few_k::<1>(keys, &reps),
                (0, 2) => few_k::<2>(keys, &reps),
                (0, 3) => few_k::<3>(keys, &reps),
                (0, _) => few_k::<4>(keys, &reps),
                (1, _) if learn => few_count_learning(keys, reps, k),
                _ => false,
            }
        }

        /// The keys of `block` equal to each of `reps[..K]` (encoded), by
        /// comparisons alone (vectorised).
        #[inline(always)]
        fn count_known<const K: usize>(block: &[$uint], reps: &[$uint; 4]) -> [usize; 4] {
            let mut cb = [0usize; 4];
            for &x in block {
                let e = w::encode_key(x);
                for j in 0..K {
                    cb[j] += (e == reps[j]) as usize;
                }
            }
            cb
        }

        /// First block of `few_count_learning`: a head that misses the
        /// known values ends the count after 64 keys.
        const LEARN_HEAD: usize = 64;

        /// Its next blocks: 8 KiB of 64-bit keys, within every L1 data cache
        /// (32 KiB and more), read again when a key takes a new value.
        const LEARN_BLOCK: usize = 1024;

        /// Counts the keys of at most 4 values, `reps[..k]` known first
        /// (encoded), by blocks (`LEARN_HEAD` keys, then `LEARN_BLOCK`): a
        /// block whose keys all take a known value is counted by comparisons
        /// alone; a block with another value ends the count when the 4 slots
        /// are taken (`false`, nothing written), else is counted again key by
        /// key, a new value taking a free slot. Then the keys written as runs
        /// in order.
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn few_count_learning(
            keys: &mut [$uint],
            mut reps: [$uint; 4],
            mut k: usize,
        ) -> bool {
            let mut c = [0usize; 4];
            let (head, tail) = keys.split_at(keys.len().min(LEARN_HEAD));
            for block in std::iter::once(head).chain(tail.chunks(LEARN_BLOCK)) {
                let cb = match k {
                    1 => count_known::<1>(block, &reps),
                    2 => count_known::<2>(block, &reps),
                    3 => count_known::<3>(block, &reps),
                    _ => count_known::<4>(block, &reps),
                };
                if cb[..k].iter().sum::<usize>() == block.len() {
                    for j in 0..k {
                        c[j] += cb[j];
                    }
                    continue;
                }
                if k == 4 {
                    return false;
                }
                // Another value in the block: key by key.
                for &x in block {
                    let e = w::encode_key(x);
                    match reps[..k].iter().position(|&r| r == e) {
                        Some(j) => c[j] += 1,
                        None if k == 4 => return false,
                        None => {
                            reps[k] = e;
                            c[k] = 1;
                            k += 1;
                        },
                    }
                }
            }
            let mut order = [0usize, 1, 2, 3];
            order[..k].sort_unstable_by_key(|&j| reps[j]);
            let mut at = 0;
            for &j in &order[..k] {
                keys[at..at + c[j]].fill(w::decode_key(reps[j]));
                at += c[j];
            }
            debug_assert_eq!(at, keys.len());
            true
        }

        /// `few_learned` for `K` values (`reps`, sorted, encoded).
        $(#[target_feature(enable = $tf)])?
        fn few_k<const K: usize>(keys: &mut [$uint], reps: &[$uint; 4]) -> bool {
            let mut c = [0usize; K];
            for &x in keys.iter() {
                let e = w::encode_key(x);
                for j in 0..K {
                    c[j] += (e == reps[j]) as usize;
                }
            }
            if c.iter().sum::<usize>() != keys.len() {
                return false;
            }
            let mut at = 0;
            for j in 0..K {
                keys[at..at + c[j]].fill(w::decode_key(reps[j]));
                at += c[j];
            }
            true
        }

        /// The key's bits from `base` on: of `key - min` (`SUB`), else of
        /// the encoded key.
        #[inline(always)]
        fn above<const SUB: bool>(k: $uint, min: $uint, base: u32) -> $uint {
            (if SUB { k.wrapping_sub(min) } else { k }) >> base
        }

        /// Raw keys sorted on two digits of `N` values from bit `base` of `key - min`
        /// (`SUB`) or of the encoded key, then finished when `base > 0`.
        /// Counters and heads of type `C` (u16 below 65536 keys).
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn two_digits<const SUB: bool, C: SmallCounter, const N: usize>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            one_lane: bool,
        ) {
            let mut h = [[C::ZERO; N]; 2];
            if one_lane {
                count_one::<SUB, C, N>(keys, min, base, &mut h);
            } else {
                count_two::<SUB, C, N>(keys, min, base, &mut h);
            }
            sort_on_digits::<SUB, C, N>(keys, scratch, min, base, &mut h);
        }

        /// The keys other than `value` moved to the start, in their order: how many.
        fn pack_others(keys: &mut [$uint], value: $uint) -> usize {
            let mut others = 0;
            for i in 0..keys.len() {
                let key = keys[i];
                keys[others] = key;
                others += (key != value) as usize;
            }
            others
        }

        /// `value` written after the smaller ones of the `others` first keys, sorted, as many times
        /// as there are places left.
        fn put_back(keys: &mut [$uint], others: usize, value: $uint) {
            let order = w::encode_key(value);
            let at = keys[..others].partition_point(|&k| w::encode_key(k) < order);
            let count = keys.len() - others;
            keys.copy_within(at..others, at + count);
            keys[at..at + count].fill(value);
        }

        /// The digit of a key shifted to it.
        #[inline(always)]
        fn low_digit<const N: usize>(x: $uint) -> usize { x as usize & (N - 1) }

        /// The histograms of both digits in one read, one lane each.
        #[inline(always)]
        fn count_one<const SUB: bool, C: SmallCounter, const N: usize>(
            keys: &[$uint],
            min: $uint,
            base: u32,
            h: &mut [[C; N]; 2],
        ) {
            let [a0, a1] = h;
            for &v in keys {
                let x = above::<SUB>(w::encode_key(v), min, base);
                a0[low_digit::<N>(x)].inc();
                a1[low_digit::<N>(x >> N.trailing_zeros())].inc();
            }
        }

        /// The histograms of both digits in one read, two lanes each (summed). The keys are taken
        /// from four places of the array in turn: neighbours often hold the same digit (dates), and
        /// a counter waits for its last increment.
        #[inline(always)]
        fn count_two<const SUB: bool, C: SmallCounter, const N: usize>(
            keys: &[$uint],
            min: $uint,
            base: u32,
            out: &mut [[C; N]; 2],
        ) {
            let mut other = [[C::ZERO; N]; 2];
            let inc = |h: &mut [[C; N]; 2], key: $uint| {
                let x = above::<SUB>(w::encode_key(key), min, base);
                h[0][low_digit::<N>(x)].inc();
                h[1][low_digit::<N>(x >> N.trailing_zeros())].inc();
            };
            let (first, last) = keys.split_at(keys.len() / 4 * 2);
            let (a, b) = first.split_at(first.len() / 2);
            let (c, last) = last.split_at(a.len());
            let (d, rest) = last.split_at(a.len());
            for (((&a, &b), &c), &d) in a.iter().zip(b).zip(c).zip(d) {
                inc(out, a);
                inc(&mut other, b);
                inc(out, c);
                inc(&mut other, d);
            }
            rest.iter().for_each(|&key| inc(out, key));
            for (sums, more) in out.iter_mut().zip(&other) {
                sums.iter_mut().zip(more).for_each(|(sum, &more)| *sum = sum.add(more));
            }
        }

        /// The keys sorted on the two digits counted in `h` (then finished
        /// when `base > 0`).
        #[inline(always)]
        fn sort_on_digits<const SUB: bool, C: SmallCounter, const N: usize>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            h: &mut [[C; N]; 2],
        ) {
            let (n, bits) = (keys.len(), N.trailing_zeros());
            let first = above::<SUB>(w::encode_key(keys[0]), min, base);
            let p0 = h[0][low_digit::<N>(first)].get() != n;
            let p1 = h[1][low_digit::<N>(first >> bits)].get() != n;
            let [h0, h1] = h;
            exclusive_sums(h0);
            exclusive_sums(h1);
            let exact = base == 0;
            // The last pass writes the keys decoded: sorted when the prefix is
            // exact, else the finish compares them encoded.
            let dec = !exact;
            let buf = scratch.slots(n);
            // SAFETY: each pass reads `n` keys of one array and writes the
            // `n` slots of the other once (heads: the exclusive sums of its
            // digit over the same keys); `keys` and `buf` do not overlap.
            unsafe {
                let bslice = || std::slice::from_raw_parts(buf, n);
                match (p0, p1) {
                    (true, true) => {
                        pass::<true, false, SUB, C, N>(keys, buf, h0, min, base);
                        let (to, high) = (keys.as_mut_ptr(), base + bits);
                        pass::<false, true, SUB, C, N>(bslice(), to, h1, min, high);
                    },
                    (true, false) | (false, true) => {
                        let (heads, shift) = if p0 { (h0, base) } else { (h1, base + bits) };
                        pass::<true, true, SUB, C, N>(keys, buf, heads, min, shift);
                        keys.copy_from_slice(bslice());
                    },
                    (false, false) => {
                        if !dec {
                            keys.iter_mut().for_each(|k| *k = w::encode_key(*k))
                        }
                    },
                }
            }
            if exact && (p0 || p1) {
                return;
            }
            // SAFETY: in a twin compiled with a target feature (BMI2), the
            // finishes carry it too and this body is inlined into its
            // callers, which carry it as well (reached only on a CPU that
            // has it); elsewhere the block is a plain call.
            #[allow(unused_unsafe)]
            unsafe {
                let digit = move |k: $uint| above::<SUB>(k, min, base);
                finish_prefix(keys, scratch, digit, dec, false);
            }
        }

        /// Exclusive prefix sums in place (the bucket heads).
        #[inline(always)]
        fn exclusive_sums<C: SmallCounter, const N: usize>(t: &mut [C; N]) {
            let mut sum = C::ZERO;
            for c in t.iter_mut() {
                let v = *c;
                *c = sum;
                sum = sum.add(v);
            }
        }

        /// One stable scatter pass on the digit at `shift` of `above` (the
        /// library's pass: 4 keys read before their stores, 4 equal digits
        /// in one head update), on the caller's local heads (inlined: they
        /// stay addressed on its frame).
        /// `FIRST` encodes the raw bits read, `LAST` decodes the keys written.
        ///
        /// # Safety
        /// `dst` valid for `src.len()` writes, not overlapping `src`; `heads`
        /// the exclusive sums of this digit over the keys of `src`.
        #[inline(always)]
        unsafe fn pass<
            const FIRST: bool,
            const LAST: bool,
            const SUB: bool,
            C: SmallCounter,
            const N: usize,
        >(
            src: &[$uint],
            dst: *mut $uint,
            h: &mut [C; N],
            min: $uint,
            shift: u32,
        ) {
            let key = |v: $uint| if FIRST { w::encode_key(v) } else { v };
            let out = |k: $uint| if LAST { w::decode_key(k) } else { k };
            let dig = |k: $uint| low_digit::<N>(above::<SUB>(k, min, shift));
            let mut blocks = src.chunks_exact(4);
            // SAFETY (all writes): each head plus the keys of its bucket
            // already written is an unused position below `src.len()`.
            unsafe {
                for q in &mut blocks {
                    let (a, b, c, d) = (key(q[0]), key(q[1]), key(q[2]), key(q[3]));
                    let (da, db, dc, dd) = (dig(a), dig(b), dig(c), dig(d));
                    if da == db && da == dc && da == dd {
                        let p = h[da].get();
                        h[da] = C::from(p + 4);
                        let w = dst.add(p);
                        w.write(out(a));
                        w.add(1).write(out(b));
                        w.add(2).write(out(c));
                        w.add(3).write(out(d));
                        continue;
                    }
                    let pa = h[da].get();
                    h[da] = C::from(pa + 1);
                    let pb = h[db].get();
                    h[db] = C::from(pb + 1);
                    let pc = h[dc].get();
                    h[dc] = C::from(pc + 1);
                    let pd = h[dd].get();
                    h[dd] = C::from(pd + 1);
                    dst.add(pa).write(out(a));
                    dst.add(pb).write(out(b));
                    dst.add(pc).write(out(c));
                    dst.add(pd).write(out(d));
                }
                for &v in blocks.remainder() {
                    let k = key(v);
                    let dk = dig(k);
                    let p = h[dk].get();
                    h[dk] = C::from(p + 1);
                    dst.add(p).write(out(k));
                }
            }
        }

        /// The library's DLSD on encoded or raw keys (the groups'
        /// recursion), as `dlsd_sort_stack!`.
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
            let (min, max) = known.unwrap_or_else(|| min_max::<RAW>(keys));
            let range = max - min;
            if range == 0 {
                if !RAW {
                    decode_all(keys);
                }
                return;
            }
            if <$uint as WideNarrow>::narrow(keys, min, range, RAW, w::encode_key, w::decode_key) {
                return;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            let layout = Layout::new(prefix_bits::<RAW>(keys, min, top, pre), top, n);
            if whole_key_to_lsd::<RAW>(&layout, top) {
                w::lsd(keys);
                return;
            }
            sort_prefix::<RAW>(keys, scratch, min, &layout);
        }
    };
}

/// Counters of the small sort's two byte digits: u32 or u16 (fewer than
/// 65536 keys).
pub(crate) trait SmallCounter: Copy {
    const ZERO: Self;
    fn get(self) -> usize;
    fn from(v: usize) -> Self;
    #[inline(always)]
    fn inc(&mut self) { *self = Self::from(self.get() + 1); }
    #[inline(always)]
    fn add(self, o: Self) -> Self { Self::from(self.get() + o.get()) }
}

impl SmallCounter for u32 {
    const ZERO: Self = 0;
    #[inline(always)]
    fn get(self) -> usize { self as usize }
    #[inline(always)]
    fn from(v: usize) -> Self { v as u32 }
}

impl SmallCounter for u16 {
    const ZERO: Self = 0;
    #[inline(always)]
    fn get(self) -> usize { self as usize }
    #[inline(always)]
    fn from(v: usize) -> Self { v as u16 }
}
