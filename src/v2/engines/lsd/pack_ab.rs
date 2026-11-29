//! Dev only (feature `ab`): a copy of the library's LSD (histograms,
//! scatters, passes) for the user's idea of packed digits: each digit is
//! made of the bits that vary only (up to two pieces), gathered when the
//! bucket is computed; the keys are never rewritten. Everything else
//! (lanes, blocks of equal digits, staging against aliasing, a single
//! varying digit without scatter, the 11-bit / byte choice) as the LSD.

macro_rules! lsd_histograms_pk {
    ($uint:ty) => {
        /// Digit spec: `((key >> s) & m) | ((key >> s2) & m2)`, the second
        /// piece (bits equal in every key left out) already shifted above
        /// the first; plain digits: `m = R - 1`, `m2 = 0`.
        pub(crate) type Sh = (u32, $uint, u32, $uint);

        /// Plain digit of `R` values at `shift`.
        #[inline(always)]
        const fn plain<const R: usize>(shift: u32) -> Sh { (shift, (R - 1) as $uint, 0, 0) }

        /// Digit for a scatter pass: `PK` (two pieces) chosen per pass.
        #[inline(always)]
        fn digitp<const R: usize, const PK: bool>(key: $uint, sh: Sh) -> usize {
            if PK {
                (((key >> sh.0) & sh.1) | ((key >> sh.2) & sh.3)) as usize
            } else {
                ((key >> sh.0) as usize) & (R - 1)
            }
        }

        /// Digit `t` of the key in a histogram: the two-piece form only for
        /// the digits whose bit is set in `PKM` (known at compile time once
        /// the digit loop is unrolled).
        #[inline(always)]
        fn digitm<const R: usize, const PKM: u8>(key: $uint, specs: &[Sh], t: usize) -> usize {
            if (PKM >> t) & 1 == 1 {
                digitp::<R, true>(key, specs[t])
            } else {
                digitp::<R, false>(key, specs[t])
            }
        }

        /// Digit of `R` values of the key for the spec `sh`.
        #[inline(always)]
        fn digit<const R: usize>(key: $uint, sh: Sh) -> usize {
            // One piece: the bits above it are equal in every key (the last
            // digit) or belong to it, so the constant mask is enough.
            if sh.3 == 0 {
                // Unused digit (mask 0): constant, skipped by the passes.
                if sh.1 == 0 {
                    return 0;
                }
                ((key >> sh.0) as usize) & (R - 1)
            } else {
                (((key >> sh.0) & sh.1) | ((key >> sh.2) & sh.3)) as usize
            }
        }

        /// Byte histograms of the `P` bytes of the keys, on the stack, in
        /// 2 lanes (consecutive keys alternate, so that the near-constant
        /// top byte of floats does not chain every increment on one
        /// counter), for short arrays.
        #[inline(always)]
        fn hist_stack<C: Counter, const P: usize, const ENC: bool, const PKM: u8>(
            bits: &[$uint],
            specs: &[Sh; P],
        ) -> [[C; 256]; P] {
            let mut a = [[C::ZERO; 256]; P];
            let mut b = [[C::ZERO; 256]; P];
            let mut pairs = bits.chunks_exact(2);
            for pr in &mut pairs {
                let (x, y) = if ENC { (encode(pr[0]), encode(pr[1])) } else { (pr[0], pr[1]) };
                for t in 0..P {
                    a[t][digitm::<256, PKM>(x, specs, t)] += C::ONE;
                    b[t][digitm::<256, PKM>(y, specs, t)] += C::ONE;
                }
            }
            for &v in pairs.remainder() {
                let x = if ENC { encode(v) } else { v };
                for t in 0..P {
                    a[t][digitm::<256, PKM>(x, specs, t)] += C::ONE;
                }
            }
            for t in 0..P {
                for d in 0..256 {
                    a[t][d] += b[t][d];
                }
            }
            a
        }

        /// Histograms of the `P` digits of `step` bits (`R = 2^step`
        /// buckets) of the encoded keys, in `L` lanes (key `i` counted in
        /// lane `i % L`, so that consecutive keys sharing a digit do not
        /// wait on the same counter); the digit loop is unrolled.
        fn hist_const<
            C: Counter,
            const R: usize,
            const P: usize,
            const L: usize,
            const ENC: bool,
            const PKM: u8,
        >(
            bits: &[$uint],
            specs: &[Sh; P],
        ) -> Vec<[C; R]> {
            let encode = |v: $uint| if ENC { encode(v) } else { v };
            let mut lanes = vec![[[C::ZERO; R]; P]; L];
            // Digits constant on 16 spread keys: counted by blocks of 8
            // keys sharing the digit (one addition of 8 instead of 8
            // increments waiting on each other); the others key by key.
            let first = encode(bits[0]);
            let diff = bits
                .iter()
                .step_by((bits.len() / 16).max(1))
                .take(16)
                .fold(0, |acc: $uint, &v| acc | (encode(v) ^ first));
            let flat: [bool; P] = std::array::from_fn(|t| digitm::<R, PKM>(diff, specs, t) == 0);
            if L <= 8 && 8 % L == 0 && flat.iter().any(|&f| f) {
                let eight = {
                    let mut e = C::ZERO;
                    for _ in 0..8 {
                        e += C::ONE;
                    }
                    e
                };
                let mut blocks = bits.chunks_exact(8);
                for b in &mut blocks {
                    let keys: [$uint; 8] = std::array::from_fn(|i| encode(b[i]));
                    for t in 0..P {
                        let d: [usize; 8] =
                            std::array::from_fn(|i| digitm::<R, PKM>(keys[i], specs, t));
                        if !flat[t] {
                            for i in 0..8 {
                                lanes[i % L][t][d[i]] += C::ONE;
                            }
                            continue;
                        }
                        let mut same = true;
                        for i in 1..8 {
                            same &= d[i] == d[0];
                        }
                        if same {
                            lanes[0][t][d[0]] += eight;
                        } else {
                            for i in 0..8 {
                                lanes[i % L][t][d[i]] += C::ONE;
                            }
                        }
                    }
                }
                for &value in blocks.remainder() {
                    let key = encode(value);
                    for t in 0..P {
                        lanes[0][t][digitm::<R, PKM>(key, specs, t)] += C::ONE;
                    }
                }
                let mut total = vec![[C::ZERO; R]; P];
                for lane in lanes.iter() {
                    for t in 0..P {
                        for b in 0..R {
                            total[t][b] += lane[t][b];
                        }
                    }
                }
                return total;
            }
            let mut chunks = bits.chunks_exact(L);
            for chunk in &mut chunks {
                for l in 0..L {
                    let key = encode(chunk[l]);
                    let table = &mut lanes[l];
                    for t in 0..P {
                        table[t][digitm::<R, PKM>(key, specs, t)] += C::ONE;
                    }
                }
            }
            for &value in chunks.remainder() {
                let key = encode(value);
                for t in 0..P {
                    lanes[0][t][digitm::<R, PKM>(key, specs, t)] += C::ONE;
                }
            }
            let mut total = vec![[C::ZERO; R]; P];
            for lane in lanes.iter() {
                for t in 0..P {
                    for b in 0..R {
                        total[t][b] += lane[t][b];
                    }
                }
            }
            total
        }
    };
}

macro_rules! lsd_scatters_pk {
    ($uint:ty) => {
        /// One stable scatter pass. `FIRST` encodes the raw bits read,
        /// `LAST` decodes the keys written.
        ///
        /// # Safety
        /// `dst` must be valid for `src.len()` writes and must not
        /// overlap `src`; `heads` must be the exclusive prefix sums of
        /// the digit at `shift` of exactly the keys of `src`.
        #[inline(always)]
        unsafe fn scatter<C: Counter, const R: usize, const FIRST: bool, const LAST: bool, const PK: bool>(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            shift: Sh,
        ) {
            let key = |v: $uint| if FIRST { encode(v) } else { v };
            let out = |k: $uint| if LAST { decode(k) } else { k };
            let mut blocks = src.chunks_exact(4);
            // SAFETY (all writes): for each bucket, its head plus the
            // number of its keys already written is an unused index below
            // `src.len()` (buckets partition 0..len); `dst` is valid for
            // `src.len()` writes (caller).
            // Branch-free position resolution on the top digit only
            // (sign + exponent for floats: few, unbalanced buckets, so
            // consecutive keys often share a bucket counter).
            if shift.3 == 0 && shift.0 as usize + R.trailing_zeros() as usize >= BITS as usize {
                for block in &mut blocks {
                    let (a, b, c, d) = (key(block[0]), key(block[1]), key(block[2]), key(block[3]));
                    let (da, db) = (digitp::<R, PK>(a, shift), digitp::<R, PK>(b, shift));
                    let (dc, dd) = (digitp::<R, PK>(c, shift), digitp::<R, PK>(d, shift));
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
                let (da, db) = (digitp::<R, PK>(a, shift), digitp::<R, PK>(b, shift));
                let (dc, dd) = (digitp::<R, PK>(c, shift), digitp::<R, PK>(d, shift));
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
                let dk = digitp::<R, PK>(k, shift);
                let p = heads[dk].get();
                heads[dk] += C::ONE;
                unsafe { dst.add(p).write(out(k)) };
            }
        }

        /// From this size the bucket starts are checked for cache aliasing
        /// (below, the written data fits in L1 and conflicts are cheap;
        /// machine dependent, measured on ARM only). Byte digits only: the
        /// staging lines of 2048 buckets would not fit in L1 themselves.
        const ALIAS_MIN: usize = 32_768;

        /// Elements per staging slot: one 64-byte cache line.
        const WB: usize = 64 / std::mem::size_of::<$uint>();

        /// Whether the starts of the buckets of a pass (exclusive prefix
        /// sums `heads`) crowd on a few positions inside a 4 KiB page.
        /// Integer-valued or grid floats give bucket sizes that are
        /// multiples of powers of two, so up to ~150 of the 256 write
        /// streams then map to the same cache sets and evict each other
        /// (a scatter pass measured 5-12x slower). Criterion: one of the
        /// 64 line positions holds more than 16 bucket starts and more
        /// than 4 times the average (random data: at most ~11; the few
        /// buckets of a top digit never reach it). The 16 relates to the
        /// cache associativity: machine dependent, measured on ARM only.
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
            const PK: bool,
        >(
            src: &[$uint],
            dst: *mut $uint,
            heads: &mut [C; R],
            shift: Sh,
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
                let b = digitp::<R, PK>(k, shift);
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

        /// Whether one of the passes of the 11-bit histograms `tables`
        /// (counts) would scatter to aliased bucket starts.
        fn wide_aliased<C: Counter>(tables: &[[C; 2048]], size: usize) -> bool {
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

macro_rules! lsd_passes_pk {
    ($uint:ty) => {
        /// `ENC`: the input holds raw bits (encoded by the first pass);
        /// otherwise it holds encoded keys. The output is always raw
        /// bits. `buffer` is the scratch space, grown when needed.
        fn sort_digits<C: Counter, const R: usize, const ENC: bool>(
            bits: &mut [$uint],
            all_shifts: &[Sh],
            tables: &mut [[C; R]],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) {
            let size = bits.len();
            // Skip the digits equal in every key: then the bucket of the
            // first key holds all of them (one lookup per digit, not a
            // scan of the table). No allocation (at most 16 digits:
            // bytes of a 128-bit key).
            let first = if ENC { encode(bits[0]) } else { bits[0] };
            let mut pass_store = [((0u32, 0 as $uint, 0u32, 0 as $uint), 0usize); 16];
            let mut np = 0;
            for (t, &shift) in all_shifts.iter().enumerate() {
                if tables[t][digit::<R>(first, shift)].get() != size {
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
            if np == 1 && passes[0].0 .3 == 0 && passes[0].0 .1 == (R - 1) as $uint {
                let (sh, t) = passes[0];
                let shift = sh.0;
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
            // Exclusive prefix sums (of the digits sorted only).
            for &(_, t) in passes.iter() {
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
            if buffer.len() < size {
                buffer.reserve(size - buffer.len());
                // SAFETY: `MaybeUninit` needs no initialization.
                unsafe { buffer.set_len(size) };
            }
            let buffer_ptr = buffer.as_mut_ptr() as *mut $uint;
            let last = passes.len() - 1;
            let mut staging: Vec<$uint> = Vec::new();
            let mut starts: Vec<usize> = Vec::new();
            for (pass, &(shift, t)) in passes.iter().enumerate() {
                let heads = &mut tables[t];
                // Diagnostic (dev): `AB_PK_STAGE` 0 never stages, 1 always.
                let stage = match diag("AB_PK_STAGE") {
                    0 => false,
                    1 => true,
                    _ => R == 256 && size >= ALIAS_MIN && aliased::<C, R>(heads, size),
                };
                if R == 256 && stage {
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
                                if shift.3 != 0 { scatter_staged::<C, R, true, true, true>(src, dst, heads, shift, st, sb) } else { scatter_staged::<C, R, true, true, false>(src, dst, heads, shift, st, sb) }
                            },
                            (true, false) => {
                                if shift.3 != 0 { scatter_staged::<C, R, true, false, true>(src, dst, heads, shift, st, sb) } else { scatter_staged::<C, R, true, false, false>(src, dst, heads, shift, st, sb) }
                            },
                            (false, true) => {
                                if shift.3 != 0 { scatter_staged::<C, R, false, true, true>(src, dst, heads, shift, st, sb) } else { scatter_staged::<C, R, false, true, false>(src, dst, heads, shift, st, sb) }
                            },
                            (false, false) => {
                                if shift.3 != 0 { scatter_staged::<C, R, false, false, true>(src, dst, heads, shift, st, sb) } else { scatter_staged::<C, R, false, false, false>(src, dst, heads, shift, st, sb) }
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
                        (true, true) => if shift.3 != 0 { scatter::<C, R, true, true, true>(src, dst, heads, shift) } else { scatter::<C, R, true, true, false>(src, dst, heads, shift) },
                        (true, false) => if shift.3 != 0 { scatter::<C, R, true, false, true>(src, dst, heads, shift) } else { scatter::<C, R, true, false, false>(src, dst, heads, shift) },
                        (false, true) => if shift.3 != 0 { scatter::<C, R, false, true, true>(src, dst, heads, shift) } else { scatter::<C, R, false, true, false>(src, dst, heads, shift) },
                        (false, false) => if shift.3 != 0 { scatter::<C, R, false, false, true>(src, dst, heads, shift) } else { scatter::<C, R, false, false, false>(src, dst, heads, shift) },
                    }
                }
            }
            if passes.len() % 2 == 1 {
                // SAFETY: the buffer is fully initialized (see above).
                let sorted = unsafe { std::slice::from_raw_parts(buffer_ptr, size) };
                bits.copy_from_slice(sorted);
            }
        }

        /// Diagnostic switch (dev): the value of env `name`, 99 when unset.
        fn diag(name: &str) -> u32 {
            std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(99)
        }

        /// Packed digit specs of `w` bits over the varying bits `mask`
        /// (lowest first, each digit at most two pieces), `P` entries (the
        /// unused ones constant: skipped); `None` if a digit needs more.
        fn packed_specs<const P: usize>(mask: $uint, w: u32) -> Option<[Sh; P]> {
            let mut out = [(0u32, 0 as $uint, 0u32, 0 as $uint); P];
            let (mut bit, mut left, mut t) = (0u32, mask.count_ones(), 0usize);
            let next = |b: u32| b + (mask >> b).trailing_zeros();
            let run_len = |b: u32| (!(mask >> b)).trailing_zeros().min(BITS - b);
            while left > 0 {
                if t == P {
                    return None;
                }
                let want = left.min(w);
                let s1 = next(bit);
                let l1 = run_len(s1).min(want);
                let mut sh: Sh = (s1, (((1u64 << l1) - 1) as $uint), 0, 0);
                bit = s1 + l1;
                let mut took = l1;
                if took < want {
                    let s2 = next(bit);
                    let l2 = run_len(s2).min(want - took);
                    sh.2 = s2 - l1;
                    sh.3 = (((1u64 << l2) - 1) as $uint) << l1;
                    took += l2;
                    bit = s2 + l2;
                }
                if took < want {
                    return None;
                }
                if sh.3 == 0 {
                    // One piece: the whole window (the bits above it are
                    // equal in every key), so that both digit forms agree.
                    sh.1 = (((1u64 << w) - 1) as $uint);
                }
                out[t] = sh;
                t += 1;
                left -= took;
            }
            Some(out)
        }

        /// Plain passes of the library's LSD (windows from bit 0) over the
        /// varying bits `mask`, for digits of `w` bits.
        fn lsd_passes_of(mask: $uint, w: u32) -> usize {
            let m = <$uint>::MAX >> (BITS - w.min(BITS));
            (0..BITS).step_by(w as usize).filter(|&s| (mask >> s) & m != 0).count()
        }

        /// The packed LSD: digits of 11 bits or bytes as the library's LSD
        /// would choose them, made of the varying bits only (the bits equal
        /// in every key left out when the bucket is computed, the keys never
        /// rewritten). `mask`: the varying bits of the encoded keys.
        fn sort_with<C: Counter, const ENC: bool>(
            bits: &mut [$uint],
            buffer: &mut Vec<MaybeUninit<$uint>>,
            mask: $uint,
        ) {
            let pop = mask.count_ones();
            // Diagnostic (dev): `AB_PK_W` 8 forces bytes, 11 forces 11 bits.
            let wide = match diag("AB_PK_W") {
                8 => false,
                11 => true,
                _ => {
                    bits.len() >= WIDE_MIN
                        && bits.len() <= wide_max_32()
                        && pop.div_ceil(11) < pop.div_ceil(8)
                },
            };
            if wide {
                if let Some(specs) = packed_specs::<{ BITS.div_ceil(11) as usize }>(mask, 11) {
                    let k = specs.iter().filter(|s| s.1 != 0).count().clamp(1, 3);
                    let pkm = specs.iter().take(k).enumerate().fold(0u8, |m, (t, s)| m | (((s.3 != 0) as u8) << t));
                    let done = match (k, pkm) {
                        (1, 0) => go_wide::<C, 1, ENC, 0>(bits, &specs, buffer),
                        (1, 1) => go_wide::<C, 1, ENC, 1>(bits, &specs, buffer),
                        (2, 0) => go_wide::<C, 2, ENC, 0>(bits, &specs, buffer),
                        (2, 1) => go_wide::<C, 2, ENC, 1>(bits, &specs, buffer),
                        (2, 2) => go_wide::<C, 2, ENC, 2>(bits, &specs, buffer),
                        (2, 3) => go_wide::<C, 2, ENC, 3>(bits, &specs, buffer),
                        (3, 0) => go_wide::<C, 3, ENC, 0>(bits, &specs, buffer),
                        (3, 1) => go_wide::<C, 3, ENC, 1>(bits, &specs, buffer),
                        (3, 2) => go_wide::<C, 3, ENC, 2>(bits, &specs, buffer),
                        (3, 3) => go_wide::<C, 3, ENC, 3>(bits, &specs, buffer),
                        (3, 4) => go_wide::<C, 3, ENC, 4>(bits, &specs, buffer),
                        (3, 5) => go_wide::<C, 3, ENC, 5>(bits, &specs, buffer),
                        (3, 6) => go_wide::<C, 3, ENC, 6>(bits, &specs, buffer),
                        (3, 7) => go_wide::<C, 3, ENC, 7>(bits, &specs, buffer),
                        _ => unreachable!(),
                    };
                    if done {
                        return;
                    }
                }
            }
            let specs = packed_specs::<{ (BITS / 8) as usize }>(mask, 8)
                .unwrap_or(std::array::from_fn(|t| plain::<256>(8 * t as u32)));
            let k = specs.iter().filter(|s| s.1 != 0).count().clamp(1, 4);
            let pkm = specs.iter().take(k).enumerate().fold(0u8, |m, (t, s)| m | (((s.3 != 0) as u8) << t));
            match (k, pkm) {
                (1, 0) => go_bytes::<C, 1, ENC, 0>(bits, &specs, buffer),
                (1, 1) => go_bytes::<C, 1, ENC, 1>(bits, &specs, buffer),
                (2, 0) => go_bytes::<C, 2, ENC, 0>(bits, &specs, buffer),
                (2, 1) => go_bytes::<C, 2, ENC, 1>(bits, &specs, buffer),
                (2, 2) => go_bytes::<C, 2, ENC, 2>(bits, &specs, buffer),
                (2, 3) => go_bytes::<C, 2, ENC, 3>(bits, &specs, buffer),
                (3, 0) => go_bytes::<C, 3, ENC, 0>(bits, &specs, buffer),
                (3, 1) => go_bytes::<C, 3, ENC, 1>(bits, &specs, buffer),
                (3, 2) => go_bytes::<C, 3, ENC, 2>(bits, &specs, buffer),
                (3, 3) => go_bytes::<C, 3, ENC, 3>(bits, &specs, buffer),
                (3, 4) => go_bytes::<C, 3, ENC, 4>(bits, &specs, buffer),
                (3, 5) => go_bytes::<C, 3, ENC, 5>(bits, &specs, buffer),
                (3, 6) => go_bytes::<C, 3, ENC, 6>(bits, &specs, buffer),
                (3, 7) => go_bytes::<C, 3, ENC, 7>(bits, &specs, buffer),
                (4, 0) => go_bytes::<C, 4, ENC, 0>(bits, &specs, buffer),
                (4, 1) => go_bytes::<C, 4, ENC, 1>(bits, &specs, buffer),
                (4, 2) => go_bytes::<C, 4, ENC, 2>(bits, &specs, buffer),
                (4, 3) => go_bytes::<C, 4, ENC, 3>(bits, &specs, buffer),
                (4, 4) => go_bytes::<C, 4, ENC, 4>(bits, &specs, buffer),
                (4, 5) => go_bytes::<C, 4, ENC, 5>(bits, &specs, buffer),
                (4, 6) => go_bytes::<C, 4, ENC, 6>(bits, &specs, buffer),
                (4, 7) => go_bytes::<C, 4, ENC, 7>(bits, &specs, buffer),
                (4, 8) => go_bytes::<C, 4, ENC, 8>(bits, &specs, buffer),
                (4, 9) => go_bytes::<C, 4, ENC, 9>(bits, &specs, buffer),
                (4, 10) => go_bytes::<C, 4, ENC, 10>(bits, &specs, buffer),
                (4, 11) => go_bytes::<C, 4, ENC, 11>(bits, &specs, buffer),
                (4, 12) => go_bytes::<C, 4, ENC, 12>(bits, &specs, buffer),
                (4, 13) => go_bytes::<C, 4, ENC, 13>(bits, &specs, buffer),
                (4, 14) => go_bytes::<C, 4, ENC, 14>(bits, &specs, buffer),
                (4, 15) => go_bytes::<C, 4, ENC, 15>(bits, &specs, buffer),
                _ => unreachable!(),
            }
        }

        /// 11-bit digits, the `K` used ones; `false` if a pass is aliased.
        fn go_wide<C: Counter, const K: usize, const ENC: bool, const PKM: u8>(
            bits: &mut [$uint],
            specs: &[Sh],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) -> bool {
            let sp: [Sh; K] = std::array::from_fn(|t| specs[t]);
            let mut tables = hist_const::<C, 2048, K, 2, ENC, PKM>(bits, &sp);
            if wide_aliased(&tables, bits.len()) {
                return false;
            }
            sort_digits::<C, 2048, ENC>(bits, &sp, &mut tables, buffer);
            true
        }

        /// Byte digits, the `K` used ones.
        fn go_bytes<C: Counter, const K: usize, const ENC: bool, const PKM: u8>(
            bits: &mut [$uint],
            specs: &[Sh],
            buffer: &mut Vec<MaybeUninit<$uint>>,
        ) {
            let sp: [Sh; K] = std::array::from_fn(|t| specs[t]);
            if bits.len() < SHORT_MAX {
                let mut tables = hist_stack::<C, K, ENC, PKM>(bits, &sp);
                sort_digits::<C, 256, ENC>(bits, &sp, &mut tables, buffer);
            } else {
                let mut tables = hist_const::<C, 256, K, 4, ENC, PKM>(bits, &sp);
                sort_digits::<C, 256, ENC>(bits, &sp, &mut tables, buffer);
            }
        }

        /// Passes of the packed LSD on `mask` for `n` keys when fewer than
        /// the library's LSD (`None` otherwise).
        pub(crate) fn saves(mask: $uint, n: usize) -> Option<usize> {
            let pop = mask.count_ones();
            let wide = n >= WIDE_MIN && n <= wide_max_32();
            let w = if wide && pop.div_ceil(11) < pop.div_ceil(8) { 11 } else { 8 };
            let lsd_w = if wide { 11 } else { 8 };
            let lsd = lsd_passes_of(mask, lsd_w).min(lsd_passes_of(mask, 8));
            let packed = if w == 11 {
                packed_specs::<{ BITS.div_ceil(11) as usize }>(mask, 11).map(|_| pop.div_ceil(11))
            } else {
                packed_specs::<{ (BITS / 8) as usize }>(mask, 8).map(|_| pop.div_ceil(8))
            }? as usize;
            (packed < lsd).then_some(packed)
        }

        /// Sorts raw bits (in the order of the codec).
        pub(crate) fn lsd(bits: &mut [$uint], mask: $uint) {
            if bits.len() <= LSD_MIN {
                bits.iter_mut().for_each(|b| *b = encode(*b));
                bits.sort_unstable();
                bits.iter_mut().for_each(|b| *b = decode(*b));
            } else if bits.len() <= u32::MAX as usize {
                sort_with::<u32, true>(bits, &mut Vec::new(), mask);
            } else {
                sort_with::<usize, true>(bits, &mut Vec::new(), mask);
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

macro_rules! packed_lsd {
    ($uint:ty, $sint:ty, $name:ident, $codec:ident) => {
        pub(crate) mod $name {
            use super::super::{wide_max_32, Counter, MaybeUninit, LSD_MIN, SHORT_MAX, WIDE_MIN};

            const BITS: u32 = <$uint>::BITS;

            key_codec!($codec, $uint, $sint);
            lsd_histograms_pk!($uint);
            lsd_scatters_pk!($uint);
            lsd_passes_pk!($uint);
        }
    };
}

packed_lsd!(u32, i32, pu32, unsigned);
packed_lsd!(u32, i32, pi32, signed);
