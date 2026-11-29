//! The LSD itself: digit layout chosen (bytes or 11 bits), digits equal in
//! every key skipped, a single varying digit counted without scatter, the
//! passes alternating between the keys and a buffer.

macro_rules! lsd_passes {
    ($uint:ty) => {
        /// Sorts by the digits `all` (lowest first) whose histograms are
        /// `tables`. `ENC`: the input holds raw bits (encoded by the first
        /// pass); otherwise it holds encoded keys. The output is always raw
        /// bits. `buffer` is the scratch space, grown when needed.
        pub(crate) fn sort_digits<C, const R: usize, const ENC: bool, D>(
            bits: &mut [$uint],
            all: &[D],
            tables: &mut [[C; R]],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) where
            C: Counter,
            D: Digit<$uint>,
        {
            let size = bits.len();
            let first = if ENC { encode(bits[0]) } else { bits[0] };
            let mut store = [(all[0], 0usize); 16];
            let passes = varying_digits::<C, R, D>(first, all, tables, size, &mut store);
            if passes.is_empty() {
                if !ENC {
                    bits.iter_mut().for_each(|b| *b = decode(*b));
                }
                return;
            }
            if passes.len() == 1 {
                let (d, t) = passes[0];
                if let Some(shift) = d.shift() {
                    fill_from_counts::<C, R>(bits, first, shift, &tables[t]);
                    return;
                }
            }
            for &(_, t) in passes.iter() {
                prefix_sums(&mut tables[t], size);
            }
            let buffer_ptr = grow(buffer, size);
            run_passes::<C, R, ENC, D>(bits, passes, tables, buffer_ptr);
            if passes.len() % 2 == 1 {
                // SAFETY: the buffer is fully initialized (every pass writes
                // all `size` slots).
                let sorted = unsafe { std::slice::from_raw_parts(buffer_ptr, size) };
                bits.copy_from_slice(sorted);
            }
        }

        /// The digits that vary, with their table index: a digit equal in
        /// every key has all of them in the bucket of the first key (one
        /// lookup per digit, not a scan of the table). No allocation (at
        /// most 16 digits: bytes of a 128-bit key).
        #[inline(always)]
        fn varying_digits<'a, C: Counter, const R: usize, D: Digit<$uint>>(
            first: $uint,
            all: &[D],
            tables: &[[C; R]],
            size: usize,
            store: &'a mut [(D, usize); 16],
        ) -> &'a [(D, usize)] {
            let mut np = 0;
            for (t, &d) in all.iter().enumerate() {
                if tables[t][d.get::<R>(first)].get() != size {
                    store[np] = (d, t);
                    np += 1;
                }
            }
            &store[..np]
        }

        /// One digit varying, the others equal in every key: each key is the
        /// first one with that digit replaced, so the counts alone give the
        /// output (no scatter, no copy back): e.g. 16-bit multiples of 256,
        /// or keys within one aligned byte.
        #[inline(always)]
        fn fill_from_counts<C: Counter, const R: usize>(
            bits: &mut [$uint],
            first: $uint,
            shift: u32,
            table: &[C; R],
        ) {
            let size = bits.len();
            let rest = first & !(((R - 1) as $uint) << shift);
            let mut start = 0;
            for b in 0..R {
                let c = table[b].get();
                if c != 0 {
                    let v = decode(rest | ((b as $uint) << shift));
                    let end = start + c;
                    if c <= 64 && end + 16 <= size {
                        // Short runs by fixed blocks of 16 (the extra copies
                        // are overwritten by the next runs): a fill call per
                        // run costs more.
                        let block = [v; 16];
                        let mut p = start;
                        while p < end {
                            bits[p..p + 16].copy_from_slice(&block);
                            p += 16;
                        }
                    } else {
                        bits[start..end].fill(v);
                    }
                    start = end;
                }
            }
            debug_assert_eq!(start, size);
        }

        /// The counts of one digit become its exclusive prefix sums (the
        /// bucket heads).
        #[inline(always)]
        fn prefix_sums<C: Counter, const R: usize>(table: &mut [C; R], size: usize) {
            let mut sum = C::ZERO;
            for count in table.iter_mut() {
                let mut next = sum;
                next += *count;
                *count = sum;
                sum = next;
            }
            assert_eq!(sum.get(), size);
        }

        /// The scratch buffer, at least `size` slots (uninitialized).
        #[inline(always)]
        fn grow(buffer: &mut Vec<MaybeUninit<$uint>>, size: usize) -> *mut $uint {
            if buffer.len() < size {
                buffer.reserve(size - buffer.len());
                // SAFETY: `MaybeUninit` needs no initialization.
                unsafe { buffer.set_len(size) };
            }
            buffer.as_mut_ptr() as *mut $uint
        }

        /// The scatter passes, keys and buffer alternating; a pass whose
        /// bucket starts alias in the cache is staged (byte digits).
        #[inline(always)]
        fn run_passes<C, const R: usize, const ENC: bool, D>(
            bits: &mut [$uint],
            passes: &[(D, usize)],
            tables: &mut [[C; R]],
            buffer_ptr: *mut $uint,
        ) where
            C: Counter,
            D: Digit<$uint>,
        {
            let size = bits.len();
            let last = passes.len() - 1;
            let mut staging: Vec<$uint> = Vec::new();
            let mut starts: Vec<usize> = Vec::new();
            for (pass, &(d, t)) in passes.iter().enumerate() {
                let heads = &mut tables[t];
                let staged = R == 256 && size >= ALIAS_MIN && aliased::<C, R>(heads, size);
                if staged && staging.is_empty() {
                    staging = vec![0; R * WB];
                    starts = vec![0; R];
                }
                // SAFETY: pass 0 reads `bits` and writes every slot of
                // `buffer` (a scatter writes each of the `size` positions
                // once), so from pass 1 on the buffer is initialized and may
                // be read as `[$uint]`. Array and buffer never overlap. Heads
                // are the prefix sums of this digit over the same multiset of
                // keys at every pass.
                unsafe {
                    let (src, dst): (&[$uint], *mut $uint) = if pass % 2 == 0 {
                        (&*bits, buffer_ptr)
                    } else {
                        (std::slice::from_raw_parts(buffer_ptr, size), bits.as_mut_ptr())
                    };
                    let first = ENC && pass == 0;
                    if staged {
                        let (st, sb) = (&mut staging[..], &mut starts[..]);
                        staged_pass::<C, R, D>(src, dst, heads, d, st, sb, first, pass == last);
                    } else {
                        plain_pass::<C, R, D>(src, dst, heads, d, first, pass == last);
                    }
                }
            }
        }

        /// One scatter pass, encoding on the first and decoding on the last.
        ///
        /// # Safety
        /// As `scatter`.
        #[inline(always)]
        unsafe fn plain_pass<C: Counter, const R: usize, D: Digit<$uint>>(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            d: D,
            first: bool,
            last: bool,
        ) {
            // SAFETY: the caller's contract.
            unsafe {
                match (first, last) {
                    (true, true) => scatter::<C, R, true, true, D>(src, dst, heads, d),
                    (true, false) => scatter::<C, R, true, false, D>(src, dst, heads, d),
                    (false, true) => scatter::<C, R, false, true, D>(src, dst, heads, d),
                    (false, false) => scatter::<C, R, false, false, D>(src, dst, heads, d),
                }
            }
        }

        /// One staged scatter pass (see `plain_pass`).
        ///
        /// # Safety
        /// As `scatter_staged`.
        #[inline(always)]
        #[allow(clippy::too_many_arguments)]
        unsafe fn staged_pass<C: Counter, const R: usize, D: Digit<$uint>>(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            d: D,
            st: &mut [$uint],
            sb: &mut [usize],
            first: bool,
            last: bool,
        ) {
            // SAFETY: the caller's contract.
            unsafe {
                match (first, last) {
                    (true, true) => scatter_staged::<C, R, true, true>(src, dst, heads, d, st, sb),
                    (true, false) => scatter_staged::<C, R, true, false>(src, dst, heads, d, st, sb),
                    (false, true) => scatter_staged::<C, R, false, true>(src, dst, heads, d, st, sb),
                    (false, false) => {
                        scatter_staged::<C, R, false, false>(src, dst, heads, d, st, sb)
                    },
                }
            }
        }

        /// Bits varying among 16 spread encoded keys (blazing's sample).
        fn variation(bits: &[$uint]) -> u32 {
            // Also used on encoded keys: `encode` then flips either all
            // bits or the top one only, so the count barely changes.
            let first = encode(bits[0]);
            bits.iter()
                .step_by((bits.len() / 16).max(1))
                .take(16)
                .fold(0, |acc, &v| acc | (encode(v) ^ first))
                .count_ones()
        }

        /// 11-bit digits when they save a pass and stay in the cache.
        #[inline(always)]
        fn wide_pays<const ENC: bool>(bits: &[$uint]) -> bool {
            // Dev only (feature `ab`): byte digits forced (`FORCE_BYTES`).
            #[cfg(feature = "ab")]
            if super::FORCE_BYTES.load(std::sync::atomic::Ordering::Relaxed) {
                return false;
            }
            let fits = bits.len() >= WIDE_MIN && (BITS == 64 || bits.len() <= wide_max_32());
            match () {
                // Encoded input (leaves of the rollercoaster, whose top bits
                // are equal): exact count of the passes.
                () if !ENC => fits && {
                    let first = bits[0];
                    let diff = bits.iter().fold(0, |acc: $uint, &k| acc | (k ^ first));
                    passes_of(diff, 11) < passes_of(diff, 8)
                },
                () => fits && variation(bits) >= WIDE_BITS,
            }
        }

        /// Windows of `step` bits from bit 0 holding varying bits of `diff`.
        #[inline(always)]
        fn passes_of(diff: $uint, step: u32) -> usize {
            // Mask of `step` bits within the key (8-bit keys: `1 << 11`
            // overflowed).
            let mask = <$uint>::MAX >> (BITS - step.min(BITS));
            (0..BITS).step_by(step as usize).filter(|s| (diff >> s) & mask != 0).count()
        }

        /// Sorts with 11-bit digits when they save a pass and stay in the
        /// cache (and their passes are not aliased), else bytes.
        fn sort_with<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) {
            if wide_pays::<ENC>(bits) && sort_wide::<C, ENC>(bits, buffer) {
                return;
            }
            sort_bytes::<C, ENC>(bits, buffer);
        }

        /// 11-bit digits; `false` (nothing done) when a pass would be
        /// aliased (the aliasing fix exists for byte digits only).
        #[inline(always)]
        fn sort_wide<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) -> bool {
            const P: usize = BITS.div_ceil(11) as usize;
            let digits: [Shift; P] = std::array::from_fn(|t| Shift(11 * t as u32));
            let mut tables = hist_const::<C, 2048, P, 2, ENC, _, _>(bits, |t| Shift(11 * t as u32));
            if wide_aliased(&tables, bits.len()) {
                return false;
            }
            sort_digits::<C, 2048, ENC, Shift>(bits, &digits, &mut tables, buffer);
            true
        }

        /// Byte digits.
        #[inline(always)]
        fn sort_bytes<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) {
            const P: usize = (BITS / 8) as usize;
            let digits: [Shift; P] = std::array::from_fn(|t| Shift(8 * t as u32));
            if bits.len() < SHORT_MAX {
                // Short arrays: one lane on the stack (4 lanes on the heap
                // cost more than the passes there).
                let mut tables = hist_stack::<C, P, ENC, _, _>(bits, |t| Shift(8 * t as u32));
                sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer);
            } else {
                let mut tables = hist_const::<C, 256, P, 4, ENC, _, _>(bits, |t| Shift(8 * t as u32));
                sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer);
            }
        }

        /// Sorts raw bits (in the order of the codec).
        pub(crate) fn lsd(bits: &mut [$uint]) {
            if bits.len() <= LSD_MIN {
                bits.iter_mut().for_each(|b| *b = encode(*b));
                bits.sort_unstable();
                bits.iter_mut().for_each(|b| *b = decode(*b));
            } else if bits.len() <= u32::MAX as usize {
                sort_with::<u32, true>(bits, &mut Vec::new());
            } else {
                sort_with::<usize, true>(bits, &mut Vec::new());
            }
        }

        /// Sorts already encoded keys and writes them back decoded,
        /// `buffer` as scratch space (grown when needed, kept).
        #[allow(dead_code)]
        pub(crate) fn lsd_encoded(keys: &mut [$uint], buffer: &mut Vec<MaybeUninit<$uint>>) {
            if keys.len() <= LSD_MIN {
                keys.sort_unstable();
                keys.iter_mut().for_each(|b| *b = decode(*b));
            } else if keys.len() <= u32::MAX as usize {
                sort_with::<u32, false>(keys, buffer);
            } else {
                sort_with::<usize, false>(keys, buffer);
            }
        }

        /// Raw bits to keys whose unsigned order is the wanted order.
        #[inline(always)]
        #[allow(dead_code)]
        pub(crate) fn encode_key(bits: $uint) -> $uint { encode(bits) }

        /// Inverse of `encode_key`.
        #[inline(always)]
        #[allow(dead_code)]
        pub(crate) fn decode_key(key: $uint) -> $uint { decode(key) }
    };
}
