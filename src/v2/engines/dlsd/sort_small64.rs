//! The engine of the separate small sort of 64-bit integer keys (150 to
//! 3000 keys; `chain64`): the stack DLSD (`dlsd_stack_parts!`: min / max,
//! the prefix from its sample, histograms, finishes, the groups' recursion)
//! with its own top level. Its choices (bits of a mode, fixed per
//! architecture in `library_mode`):
//! - 1: a prefix of at most two digits sorted on two byte digits whose mask
//!   is a constant, the bucket heads in an array local to the pass (the
//!   stack DLSD's pass reloads its table pointer, `min` and the mask from
//!   the stack every 4 keys on x86: 45 instructions per 4 keys against 37
//!   for blazing's); 2: those digits read on the encoded key itself (no
//!   `- min` per key and per pass) when every key shares the bits above.
//!   Cold, random keys against blazing: Ryzen 1.01-1.04 at 500-3000 (the
//!   stack DLSD 1.23-1.31), Haswell 1.16-1.24 (1.49-1.57);
//! - 4: 16-bit counters and heads (ARM and older Intel cores, `small_l2`:
//!   Haswell 27-37 cells of 62 faster at 300-3000, none slower beyond 1.09,
//!   two code placements; the Ryzen 1.3-1.5x slower on ordered inputs);
//! - 8: a span below n / 2 (below n up to 1024 keys), known from min / max,
//!   counted; 16: at most 4 values in the prefix's sample, each seen twice,
//!   counted (one pass checks every key, else the DLSD goes on): Binary /
//!   Few 4 / TwoDup / EightDup / Alt16 0.24-0.48;
//! - 32: one histogram lane per byte (x86: half the counters to zero,
//!   random keys 0.90-0.94 at 150-300 on the Ryzen; ARM 1.08-1.10);
//! - 64: two byte digits placed on the varying bits across a constant run of
//!   `GAP_MIN` bits or more (`gapped_bytes`, the small sizes' gapped digits:
//!   Snowflake 500-1000 0.58-0.83 on the Surface, two lanes of counters).

macro_rules! dlsd_sort_small {
    ($uint:ty, $alias_min:path $(; twin $twin:ident)? $(; tf $tf:literal)?) => {
        use super::sort_small64::SmallCounter;

        dlsd_stack_parts!($uint, $alias_min, true $(; tf $tf)?);

        /// The choices of the library (see the file's head): x86 1, 2, 8,
        /// 16, 32, 64, and 4 on older Intel cores; ARM 1, 2, 4, 8, 16, 64.
        #[inline(always)]
        fn library_mode() -> u32 {
            if cfg!(target_arch = "aarch64") {
                95
            } else if crate::v2::cache::small_l2() {
                127
            } else {
                123
            }
        }

        /// The mode of this sort.
        #[inline(always)]
        fn mode() -> u32 { library_mode() | gap_trial() }

        /// Dev only (trials 1048576 / 2097152 of `AB_FINISH`): modes 128
        /// (`few_learned`) and 256 (`exact_count_stack`); 0 in the library.
        #[inline(always)]
        fn gap_trial() -> u32 {
            let t = super::finish_trial();
            (if t & 1048576 != 0 { 128 } else { 0 }) | (if t & 2097152 != 0 { 256 } else { 0 })
        }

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
        fn gapped_bytes(var: $uint, range_bits: u32) -> Option<(u32, u32)> {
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

        /// Dev only: the varying bits of the encoded keys (the OR of each
        /// XOR the first), every key read.
        $(#[target_feature(enable = $tf)])?
        fn varying_bits(keys: &[$uint]) -> $uint {
            let first = w::encode_key(keys[0]);
            keys.iter().fold(0 as $uint, |v, &k| v | (w::encode_key(k) ^ first))
        }

        /// Dev only: the keys sorted on the bytes at `lo` and `hi` of the
        /// encoded keys (`gapped_bytes`), then finished when `lo > 0`.
        $(#[target_feature(enable = $tf)])?
        fn two_bytes_gapped<C: SmallCounter>(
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
            // SAFETY: as `sort_on_bytes` (one pass per array, heads the
            // exclusive sums of its digit over the same keys).
            unsafe {
                let bslice = || std::slice::from_raw_parts(buf, n);
                match (p0, p1, exact) {
                    (true, true, true) => {
                        pass::<true, false, false, C>(keys, buf, h0, 0, lo);
                        pass::<false, true, false, C>(bslice(), keys.as_mut_ptr(), h1, 0, hi);
                    },
                    (true, true, false) => {
                        pass::<true, false, false, C>(keys, buf, h0, 0, lo);
                        pass::<false, false, false, C>(bslice(), keys.as_mut_ptr(), h1, 0, hi);
                    },
                    (true, false, e) | (false, true, e) => {
                        let (heads, shift) = if p0 { (h0, lo) } else { (h1, hi) };
                        if e {
                            pass::<true, true, false, C>(keys, buf, heads, 0, shift);
                        } else {
                            pass::<true, false, false, C>(keys, buf, heads, 0, shift);
                        }
                        keys.copy_from_slice(bslice());
                    },
                    (false, false, _) => keys.iter_mut().for_each(|k| *k = w::encode_key(*k)),
                }
            }
            if exact && (p0 || p1) {
                return;
            }
            #[allow(unused_unsafe)]
            unsafe {
                if !finish_by_insertion(keys) {
                    finish_groups_by(keys, scratch, |k: $uint| k >> lo);
                }
            }
        }

        /// Dev only (`dlsd_unless_dups`): the duplicate gate after the span
        /// count.
        pub(crate) const DUPS_LATE: usize = 1 << 16;

        /// Dev only (`dlsd_unless_dups`): also declined, the arrays whose
        /// generic prefix takes `d` digits or more, `d` in these bits (`d <<
        /// 17`; skewed keys: Clusters, Exponential, Bimodal take 7-8 at 500
        /// keys, a whole-key LSD, 1.5-1.9x `sort_unstable`; Unif 3).
        pub(crate) const DECLINE_PREFIX: usize = 1 << 17;

        /// Dev only (`dlsd_unless_dups`): the prefix decline decided on the
        /// sorted sample alone, before the min / max pass.
        pub(crate) const PREFIX_EARLY: usize = 1 << 21;

        /// Dev only (`dlsd_unless_dups`): also declined, the arrays whose
        /// sorted sample has one value on 1 / `k` of its keys or more, `k` in
        /// these bits (`k << 22`).
        pub(crate) const DECLINE_DOMINANT: usize = 1 << 22;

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

        /// Dev only: the longest run of equal keys in the sorted `sample`.
        $(#[target_feature(enable = $tf)])?
        fn longest_run(sample: &[$uint]) -> usize {
            let (mut best, mut run) = (1, 1);
            for w in sample.windows(2) {
                run = if w[0] == w[1] { run + 1 } else { 1 };
                best = best.max(run);
            }
            best
        }

        /// Dev only: the digits of the generic prefix estimated on the sorted
        /// `sample` alone (its own range for the keys'): a wider true range
        /// only lengthens the prefix, so a decline on it is never wrong.
        $(#[target_feature(enable = $tf)])?
        fn sample_digits(sample: &[$uint], n: usize) -> usize {
            let s = sample.len();
            let top = <$uint>::BITS - (sample[0] ^ sample[s - 1]).leading_zeros();
            if top == 0 || s > STACK_SAMPLE {
                return 0;
            }
            let mut copy = [0 as $uint; STACK_SAMPLE];
            copy[..s].copy_from_slice(sample);
            Layout::new(prefix_from_sample(&mut copy[..s], n, top), top, n).digits
        }

        /// Keys of the sorted `sample` equal to their predecessor.
        #[inline(always)]
        fn repeats(sample: &[$uint]) -> usize { sample.windows(2).filter(|w| w[0] == w[1]).count() }

        /// The top level of the DLSD on raw bits (`dups`: see
        /// `dlsd_unless_dups`, 0: none; `false`: declined).
        $(#[target_feature(enable = $tf)])?
        fn top_level(keys: &mut [$uint], scratch: &mut Scratch, mode: u32, dups: usize) -> bool {
            let n = keys.len();
            if n <= small_limit() {
                sort_small::<true>(keys);
                return true;
            }
            // The prefix's sorted sample, taken first: at most 4 values in it
            // (each seen twice) propose a count of those values, one pass
            // checking every key, before the min / max pass (Surface cold,
            // Few 4 / Binary 2000-3000 keys: 1.55-2.0x the best rival with
            // the count after min / max).
            let mut sst = [0 as $uint; STACK_SAMPLE];
            let mut sheap: Vec<$uint> = Vec::new();
            let sample = sample_slots(&mut sst, &mut sheap, sample_size(n));
            for (i, slot) in sample.iter_mut().enumerate() {
                *slot = w::encode_key(keys[spread_position(i, n)]);
            }
            sort_sample(sample);
            if mode & 16 != 0 && mode & 128 != 0 && few_learned(keys, sample) {
                return true;
            }
            if mode & 16 != 0 && mode & 128 == 0 && few_values(keys, sample) {
                return true;
            }
            // `dups` with `DUPS_LATE`: the gate after the span count (arrays
            // of a short span stay counted here).
            let late = dups & DUPS_LATE != 0;
            let prefix_out = (dups / DECLINE_PREFIX) & 15;
            let early = dups & PREFIX_EARLY != 0;
            let dominant = (dups / DECLINE_DOMINANT) & 7;
            let dups = dups & (DUPS_LATE - 1);
            if dups != 0 && !late && repeats(sample) >= dups {
                return false;
            }
            if dominant != 0 && longest_run(sample) * dominant >= sample.len() {
                return false;
            }
            if early && prefix_out != 0 && sample_digits(sample, n) >= prefix_out {
                return false;
            }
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
            // A span below n / 2 (below n up to 1024 keys), known from min /
            // max: counted (Surface cold: Int 0..n counted at 2000-3000 keys
            // 1.36-1.53x the DLSD, as the light chain measured).
            let span_max = if n <= 1024 { n } else { n / 2 };
            // Dev only (mode 256, trial 2097152 of the finish switch): the
            // count's tables on the stack, its runs written without a
            // branch per count.
            #[cfg(feature = "ab")]
            if mode & 8 != 0
                && mode & 256 != 0
                && range < span_max as $uint
                && crate::v2::engines::counting::exact_count_stack(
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
                crate::v2::engines::counting::exact_count(
                    keys,
                    min,
                    range as usize + 1,
                    w::encode_key,
                    w::decode_key,
                );
                return true;
            }
            if dups != 0 && late && repeats(sample) >= dups {
                return false;
            }
            let top = <$uint>::BITS - range.leading_zeros();
            let layout = Layout::new(prefix_bits::<true>(keys, min, top, Some(sample)), top, n);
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
            if !early && prefix_out != 0 && layout.digits >= prefix_out {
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
                let ptop = layout.base + 2 * layout.width;
                let base = ptop.saturating_sub(16);
                let hi = base + 16;
                let raw = mode & 2 != 0 && (hi >= <$uint>::BITS || (min ^ max) >> hi == 0);
                let one = mode & 32 != 0;
                match (raw, mode & 4 != 0) {
                    (false, false) => two_bytes::<true, u32>(keys, scratch, min, base, one),
                    (false, true) => two_bytes::<true, u16>(keys, scratch, min, base, one),
                    (true, false) => two_bytes::<false, u32>(keys, scratch, min, base, one),
                    (true, true) => two_bytes::<false, u16>(keys, scratch, min, base, one),
                }
                return true;
            }
            sort_prefix::<true>(keys, scratch, min, &layout);
            true
        }

        /// Raw keys taking at most 4 values, all in the sorted sample
        /// (encoded): counted and written as runs; `false` (nothing done)
        /// when the sample shows more or a key is none of them.
        $(#[target_feature(enable = $tf)])?
        fn few_values(keys: &mut [$uint], sample: &[$uint]) -> bool {
            let mut reps = [sample[0]; 4];
            let mut k = 1;
            // Every value seen at least twice (a value seen once: a tail of
            // other values, FakeZipf / Sparse: the check would fail).
            let mut run = 1;
            for &v in &sample[1..] {
                if v != reps[k - 1] {
                    if k == 4 || run < 2 {
                        return false;
                    }
                    reps[k] = v;
                    k += 1;
                    run = 1;
                } else {
                    run += 1;
                }
            }
            if run < 2 {
                return false;
            }
            match k {
                1 => few_k::<1>(keys, &reps),
                2 => few_k::<2>(keys, &reps),
                3 => few_k::<3>(keys, &reps),
                _ => few_k::<4>(keys, &reps),
            }
        }

        /// Dev only (trial 1048576 of `AB_FINISH`, mode 128): at most 4
        /// values in the sorted sample, each seen twice (counted as
        /// `few_values` does), or one of them seen once (the
        /// values seen once estimate the share of the values the sample
        /// missed: two or more, a tail of other values), counted in one pass
        /// that learns the values the sample missed, up to 4, and gives up at
        /// the first fifth value, nothing written.
        $(#[target_feature(enable = $tf)])?
        fn few_learned(keys: &mut [$uint], sample: &[$uint]) -> bool {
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
                (1, _) => few_count_learning(keys, reps, k),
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

        /// Counts the keys of at most 4 values, `reps[..k]` known first
        /// (encoded), by blocks (64 keys, then 1024: blazing-radix's
        /// validation blocks, its idea): a block whose keys all take a known
        /// value is counted by comparisons alone; a block with another value
        /// ends the count when the 4 slots are taken (`false`, nothing
        /// written), else is counted again key by key, a new value taking a
        /// free slot. Then the keys written as runs in order.
        $(#[target_feature(enable = $tf)])?
        fn few_count_learning(keys: &mut [$uint], mut reps: [$uint; 4], mut k: usize) -> bool {
            let mut c = [0usize; 4];
            let (head, tail) = keys.split_at(keys.len().min(64));
            for block in std::iter::once(head).chain(tail.chunks(1024)) {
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

        /// `few_values` for `K` values (`reps`, sorted, encoded).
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

        /// Raw keys sorted on the two bytes from bit `base` of `key - min`
        /// (`SUB`) or of the encoded key, then finished when `base > 0`.
        /// Counters and heads of type `C` (u16 below 65536 keys).
        $(#[target_feature(enable = $tf)])?
        fn two_bytes<const SUB: bool, C: SmallCounter>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            one_lane: bool,
        ) {
            let mut h = [[C::ZERO; 256]; 2];
            if one_lane {
                count_one::<SUB, C>(keys, min, base, &mut h);
            } else {
                count_two::<SUB, C>(keys, min, base, &mut h);
            }
            sort_on_bytes::<SUB, C>(keys, scratch, min, base, &mut h);
        }

        /// The two byte histograms in one read, one lane each.
        #[inline(always)]
        fn count_one<const SUB: bool, C: SmallCounter>(
            keys: &[$uint],
            min: $uint,
            base: u32,
            h: &mut [[C; 256]; 2],
        ) {
            let [a0, a1] = h;
            for &v in keys {
                let x = above::<SUB>(w::encode_key(v), min, base);
                a0[x as u8 as usize].inc();
                a1[(x >> 8) as u8 as usize].inc();
            }
        }

        /// The two byte histograms in one read, two lanes each (summed).
        #[inline(always)]
        fn count_two<const SUB: bool, C: SmallCounter>(
            keys: &[$uint],
            min: $uint,
            base: u32,
            out: &mut [[C; 256]; 2],
        ) {
            let mut h = [[C::ZERO; 256]; 2];
            {
                let [a0, a1] = out;
                let [b0, b1] = &mut h;
                let mut pairs = keys.chunks_exact(2);
                for p in &mut pairs {
                    let x = above::<SUB>(w::encode_key(p[0]), min, base);
                    let y = above::<SUB>(w::encode_key(p[1]), min, base);
                    a0[x as u8 as usize].inc();
                    a1[(x >> 8) as u8 as usize].inc();
                    b0[y as u8 as usize].inc();
                    b1[(y >> 8) as u8 as usize].inc();
                }
                for &v in pairs.remainder() {
                    let x = above::<SUB>(w::encode_key(v), min, base);
                    a0[x as u8 as usize].inc();
                    a1[(x >> 8) as u8 as usize].inc();
                }
                for i in 0..256 {
                    a0[i] = a0[i].add(b0[i]);
                    a1[i] = a1[i].add(b1[i]);
                }
            }
        }

        /// The keys sorted on the two bytes counted in `h` (then finished
        /// when `base > 0`).
        #[inline(always)]
        fn sort_on_bytes<const SUB: bool, C: SmallCounter>(
            keys: &mut [$uint],
            scratch: &mut Scratch,
            min: $uint,
            base: u32,
            h: &mut [[C; 256]; 2],
        ) {
            let n = keys.len();
            let first = above::<SUB>(w::encode_key(keys[0]), min, base);
            let p0 = h[0][first as u8 as usize].get() != n;
            let p1 = h[1][(first >> 8) as u8 as usize].get() != n;
            let [h0, h1] = h;
            exclusive_sums(h0);
            exclusive_sums(h1);
            let exact = base == 0;
            let buf = scratch.slots(n);
            // SAFETY: each pass reads `n` keys of one array and writes the
            // `n` slots of the other once (heads: the exclusive sums of its
            // digit over the same keys); `keys` and `buf` do not overlap.
            unsafe {
                let bslice = || std::slice::from_raw_parts(buf, n);
                match (p0, p1, exact) {
                    (true, true, true) => {
                        pass::<true, false, SUB, C>(keys, buf, h0, min, base);
                        pass::<false, true, SUB, C>(bslice(), keys.as_mut_ptr(), h1, min, base + 8);
                    },
                    (true, true, false) => {
                        pass::<true, false, SUB, C>(keys, buf, h0, min, base);
                        pass::<false, false, SUB, C>(
                            bslice(),
                            keys.as_mut_ptr(),
                            h1,
                            min,
                            base + 8,
                        );
                    },
                    (true, false, e) | (false, true, e) => {
                        let (heads, shift) = if p0 { (h0, base) } else { (h1, base + 8) };
                        if e {
                            pass::<true, true, SUB, C>(keys, buf, heads, min, shift);
                        } else {
                            pass::<true, false, SUB, C>(keys, buf, heads, min, shift);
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
                if !finish_by_insertion(keys) {
                    finish_groups_by(keys, scratch, |k: $uint| above::<SUB>(k, min, base));
                }
            }
        }

        /// Exclusive prefix sums in place (the bucket heads).
        #[inline(always)]
        fn exclusive_sums<C: SmallCounter>(t: &mut [C; 256]) {
            let mut sum = C::ZERO;
            for c in t.iter_mut() {
                let v = *c;
                *c = sum;
                sum = sum.add(v);
            }
        }

        /// One stable scatter pass on the byte at `shift` of `above` (the
        /// library's pass: 4 keys read before their stores, 4 equal digits
        /// in one head update), on the caller's local heads (inlined: they
        /// stay addressed on its frame).
        /// `FIRST` encodes the raw bits read, `LAST` decodes the keys written.
        ///
        /// # Safety
        /// `dst` valid for `src.len()` writes, not overlapping `src`; `heads`
        /// the exclusive sums of this digit over the keys of `src`.
        #[inline(always)]
        unsafe fn pass<const FIRST: bool, const LAST: bool, const SUB: bool, C: SmallCounter>(
            src: &[$uint],
            dst: *mut $uint,
            h: &mut [C; 256],
            min: $uint,
            shift: u32,
        ) {
            let key = |v: $uint| if FIRST { w::encode_key(v) } else { v };
            let out = |k: $uint| if LAST { w::decode_key(k) } else { k };
            let dig = |k: $uint| above::<SUB>(k, min, shift) as u8 as usize;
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
