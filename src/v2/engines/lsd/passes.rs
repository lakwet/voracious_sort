//! The LSD itself: digit layout chosen (bytes or 11 bits), digits equal in
//! every key skipped, a single varying digit counted without scatter, the
//! passes alternating between the keys and a buffer.

macro_rules! lsd_passes {
    ($uint:ty $(; twin $twin:ident)? $(; tf $tf:literal)?) => {
        /// `ENC`: the input holds raw bits (encoded by the first pass);
        /// otherwise it holds encoded keys. The output is always raw
        /// bits. `buffer` is the scratch space, grown when needed.
        $(#[target_feature(enable = $tf)])?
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
                        // Short runs by fixed blocks of 16 (a fill call
                        // per run costs more).
                        crate::v2::engines::counting::fill_run(bits, start, c, v);
                        start = end;
                    }
                }
                debug_assert_eq!(start, size);
                return;
            }
            // ARM, 32-bit keys: the prefix sums of all the tables in one
            // sweep, an independent running sum per table, instead of one
            // table after the other (the LSD alone, Surface 300-2k keys:
            // 0.93-0.98 of the time, 10-45 shapes faster, none slower; M2
            // f32 500 / 1k / 2k won / tied / lost 9/39/0, 10/38/0, 2/46/0,
            // u32 / i32 tied). Not on x86 (Ryzen 9 3950X neutral, i5-4690K
            // 4-8 cells of ~50 lost at 500-2k); not measured on wider keys.
            let interleaved =
                cfg!(target_arch = "aarch64") && BITS == 32 && passes.len() <= 16;
            if interleaved {
                let mut sums = [C::ZERO; 16];
                for b in 0..R {
                    for (j, &(_, t)) in passes.iter().enumerate() {
                        let v = tables[t][b];
                        tables[t][b] = sums[j];
                        sums[j] += v;
                    }
                }
                for sum in &sums[..passes.len()] {
                    assert_eq!(sum.get(), size);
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
                    if crate::v2::engines::lsd::trial_wide(1) {
                        let (h, d) = (heads, shift);
                        match (ENC && pass == 0, pass == last) {
                            (true, true) => scatter8::<C, R, true, true, D>(src, dst, h, d),
                            (true, false) => scatter8::<C, R, true, false, D>(src, dst, h, d),
                            (false, true) => scatter8::<C, R, false, true, D>(src, dst, h, d),
                            (false, false) => scatter8::<C, R, false, false, D>(src, dst, h, d),
                        }
                        continue;
                    }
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

        /// The bits varying among 16 spread encoded keys.
        fn variation(bits: &[$uint]) -> $uint {
            // Also used on encoded keys: `encode` then flips either all
            // bits or the top one only, so the count barely changes.
            let first = encode(bits[0]);
            bits.iter()
                .step_by((bits.len() / 16).max(1))
                .take(16)
                .fold(0, |acc, &v| acc | (encode(v) ^ first))
        }

        /// 11-bit digits when they save a pass and stay in the cache.
        #[inline(always)]
        pub(super) fn wide_pays<const ENC: bool>(bits: &[$uint]) -> bool {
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
                // Raw input: the same rule on the sample's varying bits
                // (they hold at most the true ones: a miss keeps bytes).
                () => {
                    fits && {
                        let diff = variation(bits);
                        passes_of(diff, 11) < passes_of(diff, 8)
                    }
                },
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

        /// Keys whose LSD buffer goes on the stack (`lsd_bytes`): the
        /// engines' stack budget (`STACK_BUDGET`).
        pub(crate) const STACK_LSD_KEYS: usize =
            crate::v2::engines::STACK_BUDGET / std::mem::size_of::<$uint>();

        /// Sorts with 11-bit digits when they save a pass and stay in the
        /// cache (and their passes are not aliased), else bytes.
        $(#[target_feature(enable = $tf)])?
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
        #[allow(unused_unsafe)]
        fn sort_wide<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
        ) -> bool {
            const P: usize = BITS.div_ceil(11) as usize;
            let digits: [Shift; P] = std::array::from_fn(|t| Shift(11 * t as u32));
            // 2 lanes of counters (4 would double the tables to 96 KiB for
            // 32-bit keys): never compared with 4, to measure (the M2's L1
            // holds 128 KiB, the Haswell's 32).
            // SAFETY (twin): reached from its BMI2 functions only.
            let mut tables = unsafe {
                if crate::v2::engines::lsd::trial_wide(2) {
                    hist_const::<C, 2048, P, 4, ENC, _, _>(bits, |t| Shift(11 * t as u32))
                } else {
                    hist_const::<C, 2048, P, 2, ENC, _, _>(bits, |t| Shift(11 * t as u32))
                }
            };
            if wide_aliased(&tables, bits.len()) {
                return false;
            }
            unsafe { sort_digits::<C, 2048, ENC, Shift>(bits, &digits, &mut tables, buffer) };
            true
        }

        /// Byte digits.
        #[inline(always)]
        #[allow(unused_unsafe)]
        fn sort_bytes<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut impl crate::v2::engines::lsd::Slots<$uint>,
        ) {
            const P: usize = (BITS / 8) as usize;
            let digits: [Shift; P] = std::array::from_fn(|t| Shift(8 * t as u32));
            if bits.len() < SHORT_MAX {
                // Short arrays: one lane on the stack (4 lanes on the heap
                // cost more than the passes there).
                let mut tables = hist_stack::<C, P, ENC, _, _>(bits, |t| Shift(8 * t as u32));
                // SAFETY (twin): reached from its BMI2 functions only.
                unsafe { sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer) };
            } else {
                // 4 lanes: consecutive keys of one digit do not wait on the
                // same counter (histogram 2.3 -> 0.75 ns per key; 1 lane
                // slower from 600 keys); 16 KiB of tables, within every L1.
                // SAFETY (twin): reached from its BMI2 functions only.
                let mut tables =
                    unsafe { hist_const::<C, 256, P, 4, ENC, _, _>(bits, |t| Shift(8 * t as u32)) };
                unsafe { sort_digits::<C, 256, ENC, Shift>(bits, &digits, &mut tables, buffer) };
            }
        }

        /// Sorts raw bits (in the order of the codec).
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn lsd(bits: &mut [$uint]) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::lsd(bits) };
                }
            )?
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
        /// `STACK_LSD_KEYS` keys (beyond: `lsd`; the A/B entry calls the u32
        /// instance only).
        #[cfg(feature = "ab")]
        #[allow(dead_code)]
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn lsd_stack(bits: &mut [$uint]) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::lsd_stack(bits) };
                }
            )?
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
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn lsd_bytes(bits: &mut [$uint]) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::lsd_bytes(bits) };
                }
            )?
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
        $(#[target_feature(enable = $tf)])?
        pub(crate) fn lsd_encoded(keys: &mut [$uint], buffer: &mut Vec<MaybeUninit<$uint>>) {
            $(
                #[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
                if super::bmi2() {
                    // SAFETY: the CPU has BMI2 (detected at run time).
                    return unsafe { super::$twin::lsd_encoded(keys, buffer) };
                }
            )?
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
