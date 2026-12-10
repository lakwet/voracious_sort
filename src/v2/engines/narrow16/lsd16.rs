//! The 16-bit LSD (two byte passes), its counters and its flat-byte shortcut of the u16 / i16 chain
//! (`narrow16!` in `devour/narrow16`), moved here from the chain's parts: the macro
//! `narrow16_lsd16!`, invoked through `narrow16_engines!` in the chain's module, so that its items
//! see the module's header (`K`, `F`, `ord`, `enc16`) and the other parts, as when they were
//! included there.

macro_rules! narrow16_lsd16 {
    () => {
        /// Up to this size the buffer of `lsd16` lives on the stack (4 KiB).
        const LSD_STACK: usize = 2048;

        /// Counter of `lsd16`: 16 bits below 65536 keys (tables of 512 bytes, prefix
        /// sums on half the bytes), 32 bits beyond.
        trait Count16: Copy {
            const ZERO: Self;
            fn inc(&mut self);
            fn get(self) -> usize;
            fn put(&mut self, v: usize);
        }

        impl Count16 for u16 {
            const ZERO: Self = 0;
            #[inline(always)]
            fn inc(&mut self) { *self = self.wrapping_add(1) }
            #[inline(always)]
            fn get(self) -> usize { self as usize }
            #[inline(always)]
            fn put(&mut self, v: usize) { *self = v as u16 }
        }

        impl Count16 for u32 {
            const ZERO: Self = 0;
            #[inline(always)]
            fn inc(&mut self) { *self += 1 }
            #[inline(always)]
            fn get(self) -> usize { self as usize }
            #[inline(always)]
            fn put(&mut self, v: usize) { *self = v as u32 }
        }

        /// `lsd16`: the low byte scattered one counter at a time, the high byte
        /// (whose input holds equal keys side by side) branch-free or one key at a
        /// time (`seq_high_pass`), a byte constant on a sample counted alone by
        /// `flat_byte16`; one histogram lane under 300 keys; counters `WIDE`: 32
        /// bits at every size.
        fn lsd16_mode<const WIDE: bool>(keys: &mut [u16]) {
            let n = keys.len();
            if n < 2 {
                return;
            }
            if n <= LSD_STACK {
                let mut buf = [MaybeUninit::<u16>::uninit(); LSD_STACK];
                if WIDE {
                    lsd16_with::<u32>(keys, &mut buf[..n]);
                } else {
                    lsd16_with::<u16>(keys, &mut buf[..n]);
                }
            } else {
                let mut buf: Vec<MaybeUninit<u16>> = Vec::with_capacity(n);
                // SAFETY: `MaybeUninit` needs no initialization.
                unsafe { buf.set_len(n) };
                if !WIDE && n < 1 << 16 {
                    lsd16_with::<u16>(keys, &mut buf);
                } else {
                    lsd16_with::<u32>(keys, &mut buf);
                }
            }
        }

        /// `lsd16` with counters `C` (able to hold `keys.len()`), `buf` of the same
        /// length as `keys`.
        fn lsd16_with<C: Count16>(keys: &mut [u16], buf: &mut [MaybeUninit<u16>]) {
            let n = keys.len();
            debug_assert_eq!(buf.len(), n);
            if flat_byte16::<C, false>(keys) {
                return;
            }
            let one_lane = n < 300;
            let (mut lo, mut hi) = if one_lane {
                // Short arrays: one counter per byte value (less to zero and add).
                let mut lo = [C::ZERO; 256];
                let mut hi = [C::ZERO; 256];
                for &k in keys.iter() {
                    lo[(k & 255) as usize].inc();
                    hi[(k >> 8) as usize].inc();
                }
                (lo, hi)
            } else {
                // Two lanes per byte (consecutive keys on different counters).
                let mut lo = [[C::ZERO; 256]; 2];
                let mut hi = [[C::ZERO; 256]; 2];
                if n >= 4096 && smooth_high(keys) {
                    // Smooth keys (`smooth_high`): 8 keys sharing their high byte add
                    // 8 to its counter at once (the same counter otherwise waits on
                    // its own previous store; Depth 5k-10k: Surface 25-28 %, Zen 2
                    // 9 % faster). Idea: blazing-radix.
                    let (oct, rest) = keys.as_chunks::<8>();
                    for o in oct {
                        for i in 0..4 {
                            lo[0][(o[2 * i] & 255) as usize].inc();
                            lo[1][(o[2 * i + 1] & 255) as usize].inc();
                        }
                        let h = o[0] >> 8;
                        if o.iter().all(|&k| k >> 8 == h) {
                            let c = &mut hi[0][h as usize];
                            c.put(c.get() + 8);
                        } else {
                            for i in 0..4 {
                                hi[0][(o[2 * i] >> 8) as usize].inc();
                                hi[1][(o[2 * i + 1] >> 8) as usize].inc();
                            }
                        }
                    }
                    for &k in rest {
                        lo[0][(k & 255) as usize].inc();
                        hi[0][(k >> 8) as usize].inc();
                    }
                } else {
                    let (pairs, rest) = keys.as_chunks::<2>();
                    for p in pairs {
                        lo[0][(p[0] & 255) as usize].inc();
                        hi[0][(p[0] >> 8) as usize].inc();
                        lo[1][(p[1] & 255) as usize].inc();
                        hi[1][(p[1] >> 8) as usize].inc();
                    }
                    for &k in rest {
                        lo[0][(k & 255) as usize].inc();
                        hi[0][(k >> 8) as usize].inc();
                    }
                }
                let (mut a, mut b) = (lo[0], hi[0]);
                for d in 0..256 {
                    a[d].put(a[d].get() + lo[1][d].get());
                    b[d].put(b[d].get() + hi[1][d].get());
                }
                (a, b)
            };
            let first = keys[0];
            let lo_varies = lo[(first & 255) as usize].get() != n;
            let hi_varies = hi[(first >> 8) as usize].get() != n;
            match (lo_varies, hi_varies) {
                (false, false) => {},
                (true, false) => write_counts16(keys, &lo, first & 0xFF00, 0),
                (false, true) => write_counts16(keys, &hi, first & 0x00FF, 8),
                (true, true) => {
                    // The high byte's buckets in key order (`F`: the sign bit flips
                    // the top bit of that byte); the low byte's in their own.
                    let prefix = |table: &mut [C; 256], rot: usize| {
                        let mut sum = 0usize;
                        for i in 0..256 {
                            let c = &mut table[i ^ rot];
                            let next = sum + c.get();
                            c.put(sum);
                            sum = next;
                        }
                    };
                    prefix(&mut lo, 0);
                    prefix(&mut hi, (F >> 8) as usize);
                    let dst = buf.as_mut_ptr() as *mut u16;
                    // SAFETY: `buf` holds `n` slots, all written by the first pass
                    // (the heads are the prefix sums of the low byte over the keys),
                    // then read as `[u16]` by the second; no overlap with `keys`.
                    unsafe {
                        scatter16::<C, 0, true>(keys, dst, &mut lo);
                        let mid = std::slice::from_raw_parts(dst as *const u16, n);
                        // The high pass one key at a time too, a block of 4
                        // sharing its byte in one update (idea: blazing-radix's
                        // scatter): fewer instructions than the branch-free positions,
                        // the branch predictable on varied keys (Unif 1k: 1.11 to 1.04
                        // of blazing on Zen 2, 1.11 to 0.96 on Haswell; 31
                        // distributions 1-2 % faster on Zen 2, 2-6 % on Haswell).
                        if seq_high_pass() {
                            scatter16::<C, 8, true>(mid, keys.as_mut_ptr(), &mut hi);
                        } else {
                            scatter16::<C, 8, false>(mid, keys.as_mut_ptr(), &mut hi);
                        }
                    }
                },
            }
        }

        /// Whether at least 60 of the first 64 neighbours share their high byte
        /// (Depth: ~62; Runs 8: ~37 at 5k, ~57 at 20k, where the shared-byte test of 8 keys
        /// mispredicts: 15-23 % slower on Zen 2).
        fn smooth_high(keys: &[u16]) -> bool {
            let mut same = 0usize;
            for i in 0..63 {
                same += (keys[i] >> 8 == keys[i + 1] >> 8) as usize;
            }
            same >= 60
        }

        /// A byte constant on 16 spread keys (idea of the shared LSD): only the
        /// other byte counted (2 lanes), every key ORed to check the first one; when
        /// it is constant indeed, the keys are written from the counts and `true`
        /// returned (else `false`, nothing changed: the full histograms follow).
        /// Saves the increments chained on one counter (Small: high byte 0).
        /// `LOW_ONLY`: only a constant low byte (keys 256 apart) is looked for.
        fn flat_byte16<C: Count16, const LOW_ONLY: bool>(keys: &mut [u16]) -> bool {
            let n = keys.len();
            let first = keys[0];
            // Odd step: alternating keys (Bimodal) are not all sampled on one side.
            let diff = keys
                .iter()
                .step_by((n / 16).max(1) | 1)
                .take(16)
                .fold(0u16, |acc, &k| acc | (k ^ first));
            let shift = if !LOW_ONLY && diff >> 8 == 0 {
                0
            } else if diff & 255 == 0 {
                8
            } else {
                return false;
            };
            let other = 0xFFu16 << (8 - shift);
            // 4 lanes of 32-bit counters, written by 32-key stores (as the
            // window).
            let mut q = Lanes::<4>::new();
            let mut x = [0u16; 4];
            let (quads, rest) = keys.as_chunks::<4>();
            for k in quads {
                for l in 0..4 {
                    q.add(l, ((k[l] >> shift) & 255) as usize);
                    x[l] |= k[l] ^ first;
                }
            }
            for &k in rest {
                q.add(0, ((k >> shift) & 255) as usize);
                x[0] |= k ^ first;
            }
            if (x[0] | x[1] | x[2] | x[3]) & other != 0 {
                return false;
            }
            let counts = q.sum();
            if counts[((first >> shift) & 255) as usize] as usize != n {
                let rest = first & other;
                let rot = if shift == 8 { (F >> 8) as usize } else { 0 };
                let mut start = 0;
                for d0 in 0..256 {
                    let d = d0 ^ rot;
                    let cnt = counts[d] as usize;
                    if cnt == 0 {
                        continue;
                    }
                    let v = rest | ((d as u16) << shift);
                    if cnt <= 32 && n - start >= 32 {
                        keys[start..start + 32].copy_from_slice(&[v; 32]);
                    } else if cnt > 32 && cnt <= 128 {
                        let end = start + cnt;
                        let mut o = start;
                        while end - o > 32 {
                            keys[o..o + 32].copy_from_slice(&[v; 32]);
                            o += 32;
                        }
                        keys[end - 32..end].copy_from_slice(&[v; 32]);
                    } else {
                        keys[start..start + cnt].fill(v);
                    }
                    start += cnt;
                }
            }
            true
        }

        /// Keys with one varying byte (at `shift`, the other byte `rest` in every
        /// key): written in order from the counts of that byte.
        fn write_counts16<C: Count16>(keys: &mut [u16], counts: &[C; 256], rest: u16, shift: u32) {
            let n = keys.len();
            let rot = if shift == 8 { (F >> 8) as usize } else { 0 };
            let mut start = 0;
            for b0 in 0..256 {
                let b = b0 ^ rot;
                let c = counts[b].get();
                if c != 0 {
                    let v = rest | ((b as u16) << shift);
                    let end = start + c;
                    if c <= 64 && end + 16 <= n {
                        let block = [v; 16];
                        let mut p = start;
                        while p < end {
                            keys[p..p + 16].copy_from_slice(&block);
                            p += 16;
                        }
                    } else {
                        keys[start..end].fill(v);
                    }
                    start = end;
                }
            }
        }

        /// One stable scatter pass on the byte at `SHIFT`: 4 keys read before being
        /// written; positions resolved inside the block (each key adds the number
        /// of previous keys of the block in its bucket: independent counter loads).
        ///
        /// # Safety
        /// `dst` valid for `src.len()` writes, not overlapping `src`; `heads` the
        /// exclusive prefix sums of that byte over exactly the keys of `src`.
        #[inline(always)]
        unsafe fn scatter16<C: Count16, const SHIFT: u32, const SEQ: bool>(
            src: &[u16],
            dst: *mut u16,
            heads: &mut [C; 256],
        ) {
            let dig = |k: u16| ((k >> SHIFT) & 255) as usize;
            let (blocks, rest) = src.as_chunks::<4>();
            if SEQ {
                // One counter at a time (a block sharing its digit: one update).
                for b in blocks {
                    let (a, bb, c, d) = (b[0], b[1], b[2], b[3]);
                    let (da, db, dc, dd) = (dig(a), dig(bb), dig(c), dig(d));
                    let (pa, pb, pc, pd);
                    if da == dd && da == db && dc == dd {
                        pa = heads[da].get();
                        (pb, pc, pd) = (pa + 1, pa + 2, pa + 3);
                        heads[da].put(pa + 4);
                    } else {
                        pa = heads[da].get();
                        heads[da].put(pa + 1);
                        pb = heads[db].get();
                        heads[db].put(pb + 1);
                        pc = heads[dc].get();
                        heads[dc].put(pc + 1);
                        pd = heads[dd].get();
                        heads[dd].put(pd + 1);
                    }
                    // SAFETY: each position is a free slot of its bucket, below len.
                    unsafe {
                        dst.add(pa).write(a);
                        dst.add(pb).write(bb);
                        dst.add(pc).write(c);
                        dst.add(pd).write(d);
                    }
                }
                for &k in rest {
                    let dk = dig(k);
                    let p = heads[dk].get();
                    heads[dk].put(p + 1);
                    // SAFETY: as above.
                    unsafe { dst.add(p).write(k) };
                }
                return;
            }
            for b in blocks {
                let (a, bb, c, d) = (b[0], b[1], b[2], b[3]);
                let (da, db, dc, dd) = (dig(a), dig(bb), dig(c), dig(d));
                let pa = heads[da].get();
                let pb = heads[db].get() + usize::from(db == da);
                let pc = heads[dc].get() + usize::from(dc == da) + usize::from(dc == db);
                let pd = heads[dd].get()
                    + usize::from(dd == da)
                    + usize::from(dd == db)
                    + usize::from(dd == dc);
                heads[da].put(pa + 1);
                heads[db].put(pb + 1);
                heads[dc].put(pc + 1);
                heads[dd].put(pd + 1);
                // SAFETY: each position is a free slot of its bucket, below len.
                unsafe {
                    dst.add(pa).write(a);
                    dst.add(pb).write(bb);
                    dst.add(pc).write(c);
                    dst.add(pd).write(d);
                }
            }
            for &k in rest {
                let dk = dig(k);
                let p = heads[dk].get();
                heads[dk].put(p + 1);
                // SAFETY: as above.
                unsafe { dst.add(p).write(k) };
            }
        }
    };
}
