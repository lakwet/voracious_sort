//! The LSD itself: digit layout chosen (bytes or 11 bits), digits equal in
//! every key skipped, a single varying digit counted without scatter, the
//! passes alternating between the keys and a buffer.

macro_rules! lsd_passes {
    ($uint:ty) => {
        /// `ENC`: the input holds raw bits (encoded by the first pass);
        /// otherwise it holds encoded keys. The output is always raw
        /// bits. `buffer` is the scratch space, grown when needed.
        pub(crate) fn sort_digits<C: Counter, const R: usize, const ENC: bool, D: Digit<$uint>>(
            bits: &mut [$uint],
            all_shifts: &[D],
            tables: &mut [[C; R]],
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
        ) {
            let size = bits.len();
            // Skip the digits equal in every key: then the bucket of the
            // first key holds all of them (one lookup per digit, not a
            // scan of the table). No allocation (at most 16 digits:
            // bytes of a 128-bit key).
            let first = if ENC { encode(bits[0]) } else { bits[0] };
            let mut pass_store = [(all_shifts[0], 0usize); 16];
            let mut np = 0;
            for (t, &shift) in all_shifts.iter().enumerate() {
                if tables[t][shift.get::<R>(first)].get() != size {
                    pass_store[np] = (shift, t);
                    np += 1;
                }
            }
            let passes = &pass_store[..np];
            // Dev only (feature `ab`, `LV`): the user's histogram idea.
            #[cfg(feature = "ab")]
            if np >= 2 && top_only_ab::<C, R, ENC, D>(bits, passes[np - 1], tables, buffer) {
                return;
            }
            // Dev only (feature `ab`, `BIG_ARM`): give up on packs (see mod.rs).
            #[cfg(feature = "ab")]
            if np >= 3 && ENC && super::BIG_ARM.load(std::sync::atomic::Ordering::Relaxed) {
                let top = &tables[passes[np - 1].1];
                if top.iter().filter(|c| c.get() != 0).count() <= 4 {
                    super::BIG_DECLINED.store(true, std::sync::atomic::Ordering::Relaxed);
                    return;
                }
            }
            if passes.is_empty() {
                if !ENC {
                    bits.iter_mut().for_each(|b| *b = decode(*b));
                }
                return;
            }
            // One digit varying, the others equal in every key: each key
            // is the first one with that digit replaced, so the counts
            // alone give the output (no scatter, no copy back): e.g.
            // 16-bit multiples of 256, or keys within one aligned byte.
            if np == 1 && passes[0].0.shift().is_some() {
                let (d, t) = passes[0];
                let shift = d.shift().unwrap();
                let rest = first & !(((R - 1) as $uint) << shift);
                let mut start = 0;
                for b in 0..R {
                    let c = tables[t][b].get();
                    if c != 0 {
                        let v = decode(rest | ((b as $uint) << shift));
                        let end = start + c;
                        if c <= 64 && end + 16 <= size {
                            // Short runs by fixed blocks of 16 (the extra
                            // copies are overwritten by the next runs):
                            // a fill call per run costs more.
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
                return;
            }
            // Dev only (feature `ab`): the prefix sums of all the tables in
            // one sweep, independent running sums (`AB_PREFIX_ILP`).
            #[cfg(feature = "ab")]
            let interleaved = passes.len() <= 16
                && (crate::v2::devour::AB_PREFIX_ILP.load(std::sync::atomic::Ordering::Relaxed)
                    || crate::v2::devour::AB_LSD_FAST.load(std::sync::atomic::Ordering::Relaxed)
                        & 1
                        != 0);
            #[cfg(not(feature = "ab"))]
            let interleaved = false;
            if interleaved {
                let mut sums = [C::ZERO; 16];
                for b in 0..R {
                    for (j, &(_, t)) in passes.iter().enumerate() {
                        let v = tables[t][b];
                        tables[t][b] = sums[j];
                        sums[j] += v;
                    }
                }
            }
            // Exclusive prefix sums (of the digits sorted only).
            for &(_, t) in passes.iter().filter(|_| !interleaved) {
                let table = &mut tables[t];
                let mut sum = C::ZERO;
                for count in table.iter_mut() {
                    let mut next = sum;
                    next += *count;
                    *count = sum;
                    sum = next;
                }
                assert_eq!(sum.get(), size);
            }
            let buffer_ptr = buffer.slots(size);
            let last = passes.len() - 1;
            let mut staging: Vec<$uint> = Vec::new();
            let mut starts: Vec<usize> = Vec::new();
            #[cfg(feature = "ab")]
            let nt = match super::NT.load(std::sync::atomic::Ordering::Relaxed) {
                m @ 1..=2
                    if R == 256
                        && size * std::mem::size_of::<$uint>()
                            > crate::v2::cache::largest_bytes() =>
                {
                    m
                },
                _ => 0,
            };
            for (pass, &(shift, t)) in passes.iter().enumerate() {
                let heads = &mut tables[t];
                #[cfg(feature = "ab")]
                if nt != 0 {
                    if staging.is_empty() {
                        staging = vec![0; R * WB];
                        starts = vec![0; R];
                    }
                    // SAFETY: same as below.
                    unsafe {
                        let (src, dst): (&[$uint], *mut $uint) = if pass % 2 == 0 {
                            (&*bits, buffer_ptr)
                        } else {
                            (std::slice::from_raw_parts(buffer_ptr, size), bits.as_mut_ptr())
                        };
                        let (st, sb) = (&mut staging[..], &mut starts[..]);
                        match (ENC && pass == 0, pass == last, nt == 1) {
                            (true, true, true) => {
                                scatter_nt::<C, R, true, true, true>(src, dst, heads, shift, st, sb)
                            },
                            (true, false, true) => scatter_nt::<C, R, true, false, true>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (false, true, true) => scatter_nt::<C, R, false, true, true>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (false, false, true) => scatter_nt::<C, R, false, false, true>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (true, true, false) => scatter_nt::<C, R, true, true, false>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (true, false, false) => scatter_nt::<C, R, true, false, false>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (false, true, false) => scatter_nt::<C, R, false, true, false>(
                                src, dst, heads, shift, st, sb,
                            ),
                            (false, false, false) => scatter_nt::<C, R, false, false, false>(
                                src, dst, heads, shift, st, sb,
                            ),
                        }
                    }
                    continue;
                }
                if R == 256 && size >= ALIAS_MIN && aliased::<C, R>(heads, size) {
                    if staging.is_empty() {
                        staging = vec![0; R * WB];
                        starts = vec![0; R];
                    }
                    // SAFETY: same as below.
                    unsafe {
                        let (src, dst): (&[$uint], *mut $uint) = if pass % 2 == 0 {
                            (&*bits, buffer_ptr)
                        } else {
                            (std::slice::from_raw_parts(buffer_ptr, size), bits.as_mut_ptr())
                        };
                        let (st, sb) = (&mut staging[..], &mut starts[..]);
                        match (ENC && pass == 0, pass == last) {
                            (true, true) => {
                                scatter_staged::<C, R, true, true>(src, dst, heads, shift, st, sb)
                            },
                            (true, false) => {
                                scatter_staged::<C, R, true, false>(src, dst, heads, shift, st, sb)
                            },
                            (false, true) => {
                                scatter_staged::<C, R, false, true>(src, dst, heads, shift, st, sb)
                            },
                            (false, false) => {
                                scatter_staged::<C, R, false, false>(src, dst, heads, shift, st, sb)
                            },
                        }
                    }
                    continue;
                }
                // SAFETY: pass 0 reads `bits` and writes every slot of
                // `buffer` (a scatter writes each of the `size`
                // positions once), so from pass 1 on the buffer is
                // initialized and may be read as `[$uint]`. Array and
                // buffer never overlap. Heads are the prefix sums of this
                // digit over the same multiset of keys at every pass.
                unsafe {
                    let (src, dst): (&[$uint], *mut $uint) = if pass % 2 == 0 {
                        (&*bits, buffer_ptr)
                    } else {
                        (std::slice::from_raw_parts(buffer_ptr, size), bits.as_mut_ptr())
                    };
                    match (ENC && pass == 0, pass == last) {
                        (true, true) => scatter::<C, R, true, true, D>(src, dst, heads, shift),
                        (true, false) => scatter::<C, R, true, false, D>(src, dst, heads, shift),
                        (false, true) => scatter::<C, R, false, true, D>(src, dst, heads, shift),
                        (false, false) => scatter::<C, R, false, false, D>(src, dst, heads, shift),
                    }
                }
            }
            if passes.len() % 2 == 1 {
                // SAFETY: the buffer is fully initialized (see above).
                let sorted = unsafe { std::slice::from_raw_parts(buffer_ptr, size) };
                bits.copy_from_slice(sorted);
            }
        }

        /// Dev only (feature `ab`): `LV` 1-3, when the top varying digit
        /// `top` has at most 1 / 2 / 4 keys per bucket, its pass alone, then
        /// an insertion sort unless exact; `false`: nothing done.
        #[cfg(feature = "ab")]
        fn top_only_ab<C: Counter, const R: usize, const ENC: bool, D: Digit<$uint>>(
            bits: &mut [$uint],
            (d, t): (D, usize),
            tables: &mut [[C; R]],
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
        ) -> bool {
            let cap = match super::LV.load(std::sync::atomic::Ordering::Relaxed) {
                0 => return false,
                1 => 1,
                2 => 2,
                _ => 4,
            };
            let size = bits.len();
            let table = &mut tables[t];
            if table.iter().map(|c| c.get()).max().unwrap_or(0) > cap {
                return false;
            }
            let mut sum = C::ZERO;
            for count in table.iter_mut() {
                let mut next = sum;
                next += *count;
                *count = sum;
                sum = next;
            }
            let dst = buffer.slots(size);
            // SAFETY: one scatter writes each of the `size` slots of the
            // buffer once (heads: prefix sums of this digit over the keys).
            unsafe {
                match (ENC, cap == 1) {
                    (true, true) => scatter::<C, R, true, true, D>(bits, dst, table, d),
                    (true, false) => scatter::<C, R, true, false, D>(bits, dst, table, d),
                    (false, true) => scatter::<C, R, false, true, D>(bits, dst, table, d),
                    (false, false) => scatter::<C, R, false, false, D>(bits, dst, table, d),
                }
                bits.copy_from_slice(std::slice::from_raw_parts(dst, size));
            }
            if cap > 1 {
                for i in 1..size {
                    let v = bits[i];
                    let mut j = i;
                    while j > 0 && bits[j - 1] > v {
                        bits[j] = bits[j - 1];
                        j -= 1;
                    }
                    bits[j] = v;
                }
                bits.iter_mut().for_each(|b| *b = decode(*b));
            }
            true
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
                () if !ENC => {
                    fits && {
                        let first = bits[0];
                        let diff = bits.iter().fold(0, |acc: $uint, &k| acc | (k ^ first));
                        passes_of(diff, 11) < passes_of(diff, 8)
                    }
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

        /// Keys whose LSD buffer goes on the stack (`lsd_bytes`).
        const STACK_LSD_KEYS: usize = 1024;

        /// Sorts with 11-bit digits when they save a pass and stay in the
        /// cache (and their passes are not aliased), else bytes.
        fn sort_with<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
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
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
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
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
        ) {
            const P: usize = (BITS / 8) as usize;
            let digits: [Shift; P] = std::array::from_fn(|t| Shift(8 * t as u32));
            #[cfg(feature = "ab")]
            if bits.len() <= 1024
                && crate::v2::devour::AB_LSD_FAST.load(std::sync::atomic::Ordering::Relaxed) & 2
                    != 0
            {
                let mut tables = hist_stack1::<C, P, ENC, _, _>(bits, |t| Shift(8 * t as u32));
                sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer);
                return;
            }
            if bits.len() < SHORT_MAX {
                // Short arrays: one lane on the stack (4 lanes on the heap
                // cost more than the passes there).
                let mut tables = hist_stack::<C, P, ENC, _, _>(bits, |t| Shift(8 * t as u32));
                sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer);
            } else {
                let mut tables =
                    hist_const::<C, 256, P, 4, ENC, _, _>(bits, |t| Shift(8 * t as u32));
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

        /// Dev only (feature `ab`): `lsd` with its buffer on the stack up to
        /// `STACK_LSD_KEYS` keys (beyond: `lsd`).
        #[cfg(feature = "ab")]
        pub(crate) fn lsd_stack(bits: &mut [$uint]) {
            if bits.len() <= LSD_MIN || bits.len() > STACK_LSD_KEYS {
                lsd(bits);
                return;
            }
            let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_LSD_KEYS];
            let mut slots = crate::v2::engines::lsd::StackSlots(&mut stack[..]);
            sort_with::<u32, true>(bits, &mut slots);
        }

        /// Raw bits sorted by byte digits (never the 11-bit ones), the buffer
        /// on the stack up to `STACK_LSD_KEYS` keys (a heap buffer cost 2-4 %
        /// at 500-1k: Surface, u32 500 0.964 of the time on the stack).
        #[allow(dead_code)]
        pub(crate) fn lsd_bytes(bits: &mut [$uint]) {
            if bits.len() <= LSD_MIN {
                lsd(bits);
            } else if bits.len() <= STACK_LSD_KEYS {
                let mut stack = [MaybeUninit::<$uint>::uninit(); STACK_LSD_KEYS];
                let mut slots = crate::v2::engines::lsd::StackSlots(&mut stack[..]);
                sort_bytes::<u32, true>(bits, &mut slots);
            } else if bits.len() <= u32::MAX as usize {
                sort_bytes::<u32, true>(bits, &mut Vec::new());
            } else {
                sort_bytes::<usize, true>(bits, &mut Vec::new());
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
