//! Scatter passes: each key written to the next slot of its bucket. When the
//! bucket starts crowd on a few cache sets (aliasing), keys are staged by
//! bucket in cache lines first.

macro_rules! lsd_scatters {
    ($uint:ty) => {
        /// One stable scatter pass. `FIRST` encodes the raw bits read,
        /// `LAST` decodes the keys written.
        ///
        /// # Safety
        /// `dst` must be valid for `src.len()` writes and must not
        /// overlap `src`; `heads` must be the exclusive prefix sums of
        /// the digit `dig` of exactly the keys of `src`.
        #[inline(always)]
        unsafe fn scatter<C, const R: usize, const FIRST: bool, const LAST: bool, D>(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            dig: D,
        ) where
            C: Counter,
            D: Digit<$uint>,
        {
            let key = |v: $uint| if FIRST { encode(v) } else { v };
            let out = |k: $uint| if LAST { decode(k) } else { k };
            let mut blocks = src.chunks_exact(4);
            // SAFETY (all writes): for each bucket, its head plus the
            // number of its keys already written is an unused index below
            // `src.len()` (buckets partition 0..len); `dst` is valid for
            // `src.len()` writes (caller).
            // Branch-free position resolution on the top digit, when the
            // all-equal shortcut below would often mispredict
            // (`shortcut_unpredictable`).
            let resolve = dig.is_top::<R>(BITS) && shortcut_unpredictable::<R, _>(src, key, dig);
            if resolve {
                for block in &mut blocks {
                    let (a, b, c, d) = (key(block[0]), key(block[1]), key(block[2]), key(block[3]));
                    let (da, db) = (dig.get::<R>(a), dig.get::<R>(b));
                    let (dc, dd) = (dig.get::<R>(c), dig.get::<R>(d));
                    // Positions resolved inside the block: each key adds
                    // the number of previous keys of the block in the
                    // same bucket, so the 4 counter loads are independent
                    // (no store-to-load chain inside the block).
                    let pa = heads[da].get();
                    let pb = heads[db].get() + usize::from(db == da);
                    let pc = heads[dc].get() + usize::from(dc == da) + usize::from(dc == db);
                    let pd = heads[dd].get()
                        + usize::from(dd == da)
                        + usize::from(dd == db)
                        + usize::from(dd == dc);
                    // Stores in block order: for equal digits the last
                    // one (largest position) wins.
                    heads[da] = C::from_usize(pa + 1);
                    heads[db] = C::from_usize(pb + 1);
                    heads[dc] = C::from_usize(pc + 1);
                    heads[dd] = C::from_usize(pd + 1);
                    unsafe {
                        dst.add(pa).write(out(a));
                        dst.add(pb).write(out(b));
                        dst.add(pc).write(out(c));
                        dst.add(pd).write(out(d));
                    }
                }
            }
            for block in &mut blocks {
                let (a, b, c, d) = (key(block[0]), key(block[1]), key(block[2]), key(block[3]));
                let (da, db) = (dig.get::<R>(a), dig.get::<R>(b));
                let (dc, dd) = (dig.get::<R>(c), dig.get::<R>(d));
                if da == dd && da == db && dc == dd {
                    let p = heads[da].get();
                    heads[da] += C::FOUR;
                    unsafe {
                        let w = dst.add(p);
                        w.write(out(a));
                        w.add(1).write(out(b));
                        w.add(2).write(out(c));
                        w.add(3).write(out(d));
                    }
                    continue;
                }
                let pa = heads[da].get();
                heads[da] += C::ONE;
                let pb = heads[db].get();
                heads[db] += C::ONE;
                let pc = heads[dc].get();
                heads[dc] += C::ONE;
                let pd = heads[dd].get();
                heads[dd] += C::ONE;
                unsafe {
                    dst.add(pa).write(out(a));
                    dst.add(pb).write(out(b));
                    dst.add(pc).write(out(c));
                    dst.add(pd).write(out(d));
                }
            }
            for &v in blocks.remainder() {
                let k = key(v);
                let dk = dig.get::<R>(k);
                let p = heads[dk].get();
                heads[dk] += C::ONE;
                unsafe { dst.add(p).write(out(k)) };
            }
        }

        /// Trial for wide cores (`trial_wide`): `scatter` by blocks of 8 keys, all read and
        /// their digits taken before the first write; 8 keys of one bucket written at once.
        /// Without the position resolution of the top digit.
        ///
        /// # Safety
        /// As `scatter`.
        #[inline(always)]
        unsafe fn scatter8<C, const R: usize, const FIRST: bool, const LAST: bool, D>(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            dig: D,
        ) where
            C: Counter,
            D: Digit<$uint>,
        {
            let key = |v: $uint| if FIRST { encode(v) } else { v };
            let out = |k: $uint| if LAST { decode(k) } else { k };
            let mut blocks = src.chunks_exact(8);
            // SAFETY (all writes): as `scatter`.
            for block in &mut blocks {
                let k: [$uint; 8] = std::array::from_fn(|i| key(block[i]));
                let d: [usize; 8] = std::array::from_fn(|i| dig.get::<R>(k[i]));
                if d.iter().fold(true, |same, &x| same & (x == d[0])) {
                    let p = heads[d[0]].get();
                    heads[d[0]] += C::FOUR;
                    heads[d[0]] += C::FOUR;
                    for i in 0..8 {
                        unsafe { dst.add(p + i).write(out(k[i])) };
                    }
                    continue;
                }
                let mut p = [0usize; 8];
                for i in 0..8 {
                    p[i] = heads[d[i]].get();
                    heads[d[i]] += C::ONE;
                }
                for i in 0..8 {
                    unsafe { dst.add(p[i]).write(out(k[i])) };
                }
            }
            for &v in blocks.remainder() {
                let k = key(v);
                let dk = dig.get::<R>(k);
                let p = heads[dk].get();
                heads[dk] += C::ONE;
                unsafe { dst.add(p).write(out(k)) };
            }
        }

        /// Blocks of 4 keys read by `shortcut_unpredictable`, spread over
        /// the pass, at most: the rule's quarter of mixed blocks then has a
        /// resolution of 1 / 64, and the sample stays at 256 keys at every
        /// size (reached from 8192 keys, `KEYS_PER_SAMPLED_BLOCK`).
        const SHORTCUT_SAMPLE: usize = 64;

        /// Keys of the pass per sampled block: the sample reads 1 key in 32
        /// (all 64 blocks from 8192 keys), a small part of the pass it
        /// decides at every size. 64 blocks at 1000 keys read a quarter of
        /// them: f32 1k (byte LSD, mixed top digit) 1.07-1.14x slower on the
        /// Ryzen and the Snapdragon X, 1.08x on the M2. One block per 128
        /// keys, compares without branches: Ryzen f32 1k 0.92-0.95 of the
        /// time of 64 blocks (one per 64 keys: 0.92-0.95; M2 0.91-0.93),
        /// Clusters 1k-100k kept (always resolving: 1.04-1.14x).
        const KEYS_PER_SAMPLED_BLOCK: usize = 128;

        /// Whether the shortcut of the plain scatter (4 keys of one bucket
        /// written at once) would mispredict on a quarter of the blocks or
        /// more: blocks of the sample holding two keys of one bucket but
        /// not four. Then the position resolution, branch-free, is worth
        /// its compares (about 6 per block against a misprediction of 15-20
        /// cycles: even at a quarter). Seen on the top digit only: few
        /// buckets mixed in short stretches (floats' sign and exponent,
        /// composite keys whose few high values met in the lower passes'
        /// order); runs (clusters) and spread digits (uniform keys) keep
        /// the plain pass. Ryzen, u32 / i32 5k-2M against always
        /// resolving: Clusters 5k-100k 0.90-0.96 of the time, uniform 1M-2M
        /// 0.96, timestamps 1M 0.94, Composite kept (34-43 of 64 mixed at
        /// 200k); a threshold of 4 or 8 lost the Clusters gain at 100k.
        #[inline(always)]
        pub(crate) fn shortcut_unpredictable<const R: usize, D: Digit<$uint>>(
            src: &[$uint],
            key: impl Fn($uint) -> $uint,
            dig: D,
        ) -> bool {
            let blocks = src.len() / 4;
            let cap = (src.len() / KEYS_PER_SAMPLED_BLOCK).clamp(1, SHORTCUT_SAMPLE);
            let mut sampled = 0;
            let mut mixed = 0;
            for j in (0..blocks).step_by((blocks / cap).max(1)).take(cap) {
                let d: [usize; 4] = std::array::from_fn(|i| dig.get::<R>(key(src[4 * j + i])));
                // `&` and `|`, not `&&` and `||`: on mixed blocks the
                // short-circuit branches mispredict (half the sample's cost
                // at 1000 keys, M2).
                let all = (d[0] == d[1]) & (d[1] == d[2]) & (d[2] == d[3]);
                let pair = (d[0] == d[1])
                    | (d[0] == d[2])
                    | (d[0] == d[3])
                    | (d[1] == d[2])
                    | (d[1] == d[3])
                    | (d[2] == d[3]);
                mixed += usize::from(pair & !all);
                sampled += 1;
            }
            4 * mixed >= sampled.max(1)
        }

        /// From this size the bucket starts are checked for cache aliasing
        /// (below, the written data fits in L1 and conflicts are cheap;
        /// machine dependent, measured on ARM only). Byte digits only: the
        /// staging lines of 2048 buckets would not fit in L1 themselves.
        const ALIAS_MIN: usize = 32_768;

        /// Elements per staging slot (`STAGING_LINE`).
        const WB: usize = crate::v2::engines::STAGING_LINE / std::mem::size_of::<$uint>();

        /// Whether the starts of the buckets of a pass (exclusive prefix
        /// sums `heads`) crowd on a few positions inside a 4 KiB page.
        /// Integer-valued or grid floats give bucket sizes that are
        /// multiples of powers of two, so up to ~150 of the 256 write
        /// streams then map to the same cache sets and evict each other
        /// (a scatter pass measured 5-12x slower). Criterion
        /// (`cache::crowded`): one line position of the page holds more
        /// than `CROWD_MIN` (8, the ways of an L1 set on many cores) bucket
        /// starts and more than 4 times the average. With 256 streams on a
        /// 4 KiB page of 64-byte lines (64 positions, 4 per position on
        /// average) that is more than 16 (random data: at most ~11; the few
        /// buckets of a top digit never reach it); with larger pages the
        /// floor of 8 decides. Machine dependent, measured on ARM only.
        fn aliased<C: Counter, const R: usize>(heads: &[C; R], size: usize) -> bool {
            crate::v2::cache::crowded((0..R).map(|b| {
                let start = heads[b].get();
                let end = if b + 1 < R { heads[b + 1].get() } else { size };
                (start * std::mem::size_of::<$uint>(), (end - start) * std::mem::size_of::<$uint>())
            }))
        }

        /// Scatter pass through per-bucket staging lines: keys are
        /// gathered by bucket in a small contiguous buffer and written to
        /// the destination a cache line at a time, so the scattered
        /// destination lines never need to stay resident together (used
        /// when `aliased`).
        ///
        /// # Safety
        /// Same contract as `scatter`.
        #[inline(always)]
        unsafe fn scatter_staged<
            C: Counter,
            const R: usize,
            const FIRST: bool,
            const LAST: bool,
        >(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            dig: impl Digit<$uint>,
            staging: &mut [$uint],
            starts: &mut [usize],
        ) {
            assert!(staging.len() >= R * WB && starts.len() >= R);
            let key = |v: $uint| if FIRST { encode(v) } else { v };
            let out = |k: $uint| if LAST { decode(k) } else { k };
            for b in 0..R {
                starts[b] = heads[b].get();
            }
            let stage = staging.as_mut_ptr();
            // A key going to position `p` is staged at slot `p % WB` of
            // its bucket; when slot `WB - 1` is written, the line (from
            // the bucket start at most) is copied to the destination.
            // SAFETY (all accesses): `b < R` and slots `< WB` stay inside
            // `staging`; positions `from..to` belong to bucket `b` (heads
            // are the prefix sums of this digit over the keys of `src`)
            // and `dst` is valid for `src.len()` writes (caller).
            for &v in src.iter() {
                let k = key(v);
                let b = dig.get::<R>(k);
                let p = heads[b].get();
                heads[b] += C::ONE;
                let slot = p & (WB - 1);
                unsafe { stage.add(b * WB + slot).write(out(k)) };
                if slot == WB - 1 {
                    let line = p + 1 - WB;
                    if line >= starts[b] {
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                stage.add(b * WB) as *const [$uint; WB],
                                dst.add(line) as *mut [$uint; WB],
                                1,
                            )
                        };
                    } else {
                        let from = starts[b];
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                stage.add(b * WB + (from & (WB - 1))),
                                dst.add(from),
                                p + 1 - from,
                            )
                        };
                    }
                }
            }
            for b in 0..R {
                let end = heads[b].get();
                let from = (end & !(WB - 1)).max(starts[b]);
                if end > from {
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            stage.add(b * WB + (from & (WB - 1))),
                            dst.add(from),
                            end - from,
                        )
                    };
                }
            }
        }

        /// Dev only (feature `ab`, `NT`): `scatter_staged` with the staging
        /// lines aligned on the destination's 64-byte lines (offset of its
        /// base), whole lines flushed by non-temporal stores (`STREAM`) or
        /// ordinary ones; partial lines (bucket ends) by ordinary copies.
        ///
        /// # Safety
        /// Same contract as `scatter`.
        #[cfg(feature = "ab")]
        #[inline(always)]
        unsafe fn scatter_nt<
            C: Counter,
            const R: usize,
            const FIRST: bool,
            const LAST: bool,
            const STREAM: bool,
        >(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            dig: impl Digit<$uint>,
            staging: &mut [$uint],
            starts: &mut [usize],
        ) {
            assert!(staging.len() >= R * WB && starts.len() >= R);
            let key = |v: $uint| if FIRST { encode(v) } else { v };
            let out = |k: $uint| if LAST { decode(k) } else { k };
            for b in 0..R {
                starts[b] = heads[b].get();
            }
            // Elements from the previous 64-byte boundary to `dst`.
            let off = (dst as usize % 64) / std::mem::size_of::<$uint>();
            let stage = staging.as_mut_ptr();
            // SAFETY (all accesses): as `scatter_staged`; a whole line
            // starts at an index `line` with `(line + off) % WB == 0`, so
            // `dst.add(line)` is 64-byte aligned.
            for &v in src.iter() {
                let k = key(v);
                let b = dig.get::<R>(k);
                let p = heads[b].get();
                heads[b] += C::ONE;
                let slot = (p + off) & (WB - 1);
                unsafe { stage.add(b * WB + slot).write(out(k)) };
                if slot == WB - 1 {
                    if p + 1 >= WB && p + 1 - WB >= starts[b] {
                        let line = p + 1 - WB;
                        unsafe {
                            if STREAM {
                                crate::v2::engines::lsd::stream_line(
                                    stage.add(b * WB) as *const u8,
                                    dst.add(line) as *mut u8,
                                )
                            } else {
                                std::ptr::copy_nonoverlapping(
                                    stage.add(b * WB) as *const [$uint; WB],
                                    dst.add(line) as *mut [$uint; WB],
                                    1,
                                )
                            }
                        };
                    } else {
                        let from = starts[b];
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                stage.add(b * WB + ((from + off) & (WB - 1))),
                                dst.add(from),
                                p + 1 - from,
                            )
                        };
                    }
                }
            }
            for b in 0..R {
                let end = heads[b].get();
                let aligned = (end + off) & !(WB - 1);
                let from = aligned.saturating_sub(off).max(starts[b]);
                if end > from {
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            stage.add(b * WB + ((from + off) & (WB - 1))),
                            dst.add(from),
                            end - from,
                        )
                    };
                }
            }
            if STREAM {
                crate::v2::engines::lsd::stream_fence();
            }
        }

        /// Whether one of the passes of the 11-bit histograms `tables`
        /// (counts) would scatter to aliased bucket starts.
        pub(crate) fn wide_aliased<C: Counter>(tables: &[[C; 2048]], size: usize) -> bool {
            tables.iter().any(|table| {
                if size < ALIAS_MIN || table.iter().any(|&c| c.get() == size) {
                    return false;
                }
                let mut heads = [C::ZERO; 2048];
                let mut sum = C::ZERO;
                for b in 0..2048 {
                    heads[b] = sum;
                    sum += table[b];
                }
                aliased::<C, 2048>(&heads, size)
            })
        }
    };
}
