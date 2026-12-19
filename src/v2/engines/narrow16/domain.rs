//! The domain count (every key counted in a table of the 65536 values, then the values written
//! back) of the u16 / i16 chain (`narrow16!` in `devour/narrow16`), moved here from the chain's
//! parts: the macro `narrow16_domain!`, invoked through `narrow16_engines!` in the chain's module,
//! so that its items see the module's header (`K`, `F`, `ord`, `enc16`) and the other parts, as
//! when they were included there.

macro_rules! narrow16_domain {
    () => {
        /// Counting sort of any number of keys: u64 counters on the heap (512 KiB),
        /// one pass to count, one to write (keys beyond `u32::MAX`).
        pub(crate) fn count_all16(keys: &mut [u16]) {
            #[cfg(test)]
            super::COUNT_ALL16_CALLS.with(|c| c.set(c.get() + 1));
            let mut counts = vec![0u64; 1 << 16];
            for &k in keys.iter() {
                counts[ord(k) as usize] += 1;
            }
            let mut at = 0;
            for (v, &c) in counts.iter().enumerate() {
                let end = at + c as usize;
                keys[at..end].fill(ord(v as u16));
                at = end;
            }
        }

        /// Whether the domain count's 32-bit table reads the keys one load each
        /// (else four keys per 64-bit load split by shifts): on x86-64 cores with
        /// an L2 under 512 KiB (`cache::small_l2`: Intel Haswell to Comet Lake),
        /// whose shifts cost more than the loads they save, as in the 8-bit count
        /// (`engines::bytes::library_count`). i5-4690K, cold, pinned, 2 rounds,
        /// u16 100k-5M: faster on 31 cells (0.91-0.95, keys of a narrow span from
        /// 500k: Gaussian, Sensor, Normal 8, Bimodal), 105 level, none slower;
        /// cells lost against the best rival 44 -> 39. The newer cores keep the
        /// word reads (Zen 2: 10-20 % faster than one load per key).
        #[inline(always)]
        pub(crate) fn keys_by_loads16() -> bool {
            cfg!(target_arch = "x86_64") && crate::v2::cache::small_l2()
        }

        /// Counting sort over the 16-bit domain (copy of the shared `domain_count`,
        /// one lane of counters).
        ///
        /// - Counting: 16-bit counters (`count_narrow16`, a 128 KiB table) when the
        ///   32-bit table (256 KiB) does not fit in half the L2 (Haswell: 15-38 %
        ///   faster); else 32-bit counters (Zen 2: 16-bit ones 10-22 % slower on
        ///   values that stay in cache).
        /// - Beyond twice the largest cache (`n` keys of 2 bytes against
        ///   `largest_bytes`): `stream_write`.
        /// - Else `write_buckets`.
        #[inline(never)]
        pub(crate) fn domain_count16(keys: &mut [u16]) {
            let n = keys.len();
            debug_assert!(n <= u32::MAX as usize);
            // Nothing to sort; the span of an empty sample below would be
            // `0 - u16::MAX` (a panic under overflow checks).
            if n < 2 {
                return;
            }
            let big = n > crate::v2::cache::largest_bytes();
            let run4 = runs_pay(keys);
            // 16-bit counters on older Intel cores (`small_l2`: the 32-bit table
            // fills their 256 KiB L2), unless the keys span few counters (64 spread
            // keys: Gaussian, Sensor, Clusters):
            // their part of the table stays in the cache anyway, and the wrap test
            // costs 3 instructions per key (small intel, Gaussian 1M: 7.4 against
            // blazing's 4.4).
            let l2 = crate::v2::cache::l2_bytes();
            let narrow_span = || {
                let step = (n / 64).max(1);
                let (lo, hi) =
                    keys.iter().step_by(step).take(64).fold((u16::MAX, 0u16), |(l, h), &k| {
                        (l.min(ord(k)), h.max(ord(k)))
                    });
                (hi - lo) as usize * 4 * 4 <= l2
            };
            if crate::v2::cache::small_l2() && !narrow_span() {
                let (low, wraps) = count_narrow16(keys, run4);
                if wraps.is_empty() && !big {
                    write_buckets(keys, &low);
                    return;
                }
                let mut wide: Vec<u32> = low.iter().map(|&c| c as u32).collect();
                for &k in &wraps {
                    wide[k as usize] += 1 << 16;
                }
                if big && stream_write(keys, &wide) {
                    return;
                }
                write_buckets(keys, &wide);
                return;
            }
            // The table on the stack (256 KiB): on the heap it is new pages at each
            // call (64 page faults of 4 KiB: Core Ultra 185H 200k-1M up to 1.5x
            // slower).
            let mut counts = [0u32; 1 << 16];
            if !run4 && keys_by_loads16() {
                // One load per key on small-L2 x86 cores (`keys_by_loads16`).
                for &k in keys.iter() {
                    counts[ord(k) as usize] += 1;
                }
            } else {
                let (quads, tail) = keys.as_chunks::<4>();
                if !run4 {
                    // 4 keys read by one 64-bit load, the indexes taken by shifts:
                    // the loop is bound by its loads (Zen 2: 2 per cycle; 4 key loads
                    // + 4 counter loads per 4 keys, 5 this way). Zen 2 200k-5M 10-20 %
                    // faster, Surface 3-13 % (i16 Unif 1M: 0.76 to 0.66 ns per key,
                    // = blazing, whose i16 code does it by a vector load: 3.1 cycles
                    // per key against 3.8 for its u16 code).
                    for q in quads {
                        // Native byte order: the four keys land in the word in either
                        // order, the count does not depend on it (from_le_bytes swapped
                        // each key on big-endian targets).
                        // SAFETY: [u16; 4] and [u8; 8] have the same size, every bit
                        // pattern is valid for both.
                        let w = u64::from_ne_bytes(unsafe {
                            std::mem::transmute::<[u16; 4], [u8; 8]>(*q)
                        });
                        let k0 = ord(w as u16) as usize;
                        let k1 = ord((w >> 16) as u16) as usize;
                        let k2 = ord((w >> 32) as u16) as usize;
                        let k3 = ord((w >> 48) as u16) as usize;
                        // SAFETY: a u16 key is below 65536.
                        unsafe {
                            *counts.get_unchecked_mut(k0) += 1;
                            *counts.get_unchecked_mut(k1) += 1;
                            *counts.get_unchecked_mut(k2) += 1;
                            *counts.get_unchecked_mut(k3) += 1;
                        }
                    }
                    for &k in tail {
                        counts[ord(k) as usize] += 1;
                    }
                } else {
                for q in quads {
                    // 4 equal keys (runs of a value: sorted parts): one addition
                    // instead of 4 increments waiting on each other.
                    if run4 && q[0] == q[1] && q[1] == q[2] && q[2] == q[3] {
                        counts[ord(q[0]) as usize] += 4;
                        continue;
                    }
                    // SAFETY: a u16 key is below 65536.
                    unsafe {
                        *counts.get_unchecked_mut(ord(q[0]) as usize) += 1;
                        *counts.get_unchecked_mut(ord(q[1]) as usize) += 1;
                        *counts.get_unchecked_mut(ord(q[2]) as usize) += 1;
                        *counts.get_unchecked_mut(ord(q[3]) as usize) += 1;
                    }
                }
                for &k in tail {
                    counts[ord(k) as usize] += 1;
                }
                }
            }
            // Arrays beyond twice the largest cache: lines already out of the cache,
            // written without being read first.
            if big && stream_write(keys, &counts) {
                return;
            }
            write_buckets(keys, &counts);
        }

        /// Whether the 4-equal-keys shortcut of the counting pays: on 64 aligned
        /// quadruples spread over the array, at least half of them made of one value
        /// (else its branch mispredicts more than it saves: Runs 8 1M +136-196 %,
        /// FakeZipf +40-80 %, Near sorted 300k +70-85 %; with long runs of a value,
        /// Near sorted / Sort rnd tl / Pipe organ 3M-10M, Sparse 90 %: -20 to -61 %).
        fn runs_pay(keys: &[u16]) -> bool {
            let (quads, _) = keys.as_chunks::<4>();
            if quads.len() < 64 {
                return false;
            }
            let step = quads.len() / 64;
            let same = (0..64)
                .filter(|&i| {
                    let q = quads[i * step];
                    q[0] == q[1] && q[1] == q[2] && q[2] == q[3]
                })
                .count();
            same >= 32
        }

        /// 16-bit counters (half the table of 32-bit ones): a counter wrapping to 0
        /// records its key (a branch almost never taken). Returns the low 16 bits
        /// of each count and the keys of the wraps (one per 65536 keys of a value).
        fn count_narrow16(keys: &[u16], run4: bool) -> (Vec<u16>, Vec<u16>) {
            let mut low = vec![0u16; 1 << 16];
            let mut wraps = Vec::new();
            let (quads, tail) = keys.as_chunks::<4>();
            let mut add = |k: u16, d: u16| {
                // SAFETY: a u16 key is below 65536.
                let c = unsafe { low.get_unchecked_mut(k as usize) };
                let (v, wrapped) = c.overflowing_add(d);
                *c = v;
                if wrapped {
                    wraps.push(k);
                }
            };
            if !run4 {
                // 4 keys per 64-bit load, as the 32-bit table (see `domain_count16`).
                for q in quads {
                    // SAFETY: same size, every bit pattern valid; native order (see
                    // `domain_count16`).
                    let w = u64::from_ne_bytes(unsafe {
                        std::mem::transmute::<[u16; 4], [u8; 8]>(*q)
                    });
                    add(ord(w as u16), 1);
                    add(ord((w >> 16) as u16), 1);
                    add(ord((w >> 32) as u16), 1);
                    add(ord((w >> 48) as u16), 1);
                }
            } else {
                for q in quads {
                    if run4 && q[0] == q[1] && q[1] == q[2] && q[2] == q[3] {
                        add(ord(q[0]), 4);
                        continue;
                    }
                    add(ord(q[0]), 1);
                    add(ord(q[1]), 1);
                    add(ord(q[2]), 1);
                    add(ord(q[3]), 1);
                }
            }
            for &k in tail {
                add(ord(k), 1);
            }
            (low, wraps)
        }

        /// Writes the buckets of a full count table in order, one loop shape per
        /// call:
        ///
        /// - empty and full buckets alternating often (`flat_pays`): every bucket,
        ///   empty or not, writes one 32-key block at its position (no test on
        ///   empty buckets, which mispredicts when they alternate at random: Zipf,
        ///   Heavy 4 14-46 % faster);
        /// - else the touched buckets only, by 32-key stores when they hold 12 keys
        ///   or more on average (from 256 spread counters), else by 16-key stores;
        ///   no branch per bucket on its count (a test of each count against 16
        ///   mispredicts around 15 keys per value). Idea: blazing-radix
        ///   `counting16` (fixed 64-byte stores). Unif 1M 15 % faster, Sensor 300k
        ///   22-25 %.
        ///
        /// The copies written past a bucket are overwritten by the next buckets.
        #[inline(never)]
        fn write_buckets<C: Copy + Into<u32>>(keys: &mut [u16], counts: &[C]) {
            let n = keys.len();
            let at = |d: usize| counts[d].into() as usize;
            let mut start = 0;
            let (long, sparse) = {
                let (mut sum, mut used) = (0usize, 0usize);
                for i in 0..256 {
                    let c = at(i * 256 + 128);
                    sum += c;
                    used += (c != 0) as usize;
                }
                // Most blocks of 16 counters empty (a probed counter used with
                // probability used / 256): the walk tests a block at once (Normal 8,
                // Clusters, Few 16 at 200k: Zen 2 15-20 %, Haswell 5-8 % faster in
                // 6 code placements; 1M: 3-5 %). Denser tables keep the plain walk
                // (Spread 4k: the block test 7-14 % slower there).
                (sum >= 12 * used.max(1), (1.0 - used as f64 / 256.0).powi(16) > 0.5)
            };
            let flat = flat_pays(counts, long);
            if flat {
                for d in 0..counts.len() {
                    let c = at(d);
                    let v = (d as u16) ^ F;
                    let end = start + c;
                    if n - start >= 32 {
                        keys[start..start + 32].copy_from_slice(&[v; 32]);
                        let mut p = start + 32;
                        while p < end {
                            if n - p >= 32 {
                                keys[p..p + 32].copy_from_slice(&[v; 32]);
                            } else {
                                keys[p..end].fill(v);
                            }
                            p += 32;
                        }
                    } else {
                        keys[start..end].fill(v);
                    }
                    start = end;
                }
                debug_assert_eq!(start, n);
                return;
            }
            if long {
                if sparse {
                    for b in (0..counts.len()).step_by(16) {
                        if counts[b..b + 16].iter().fold(0u32, |a, &c| a | c.into()) == 0 {
                            continue;
                        }
                        for d in b..b + 16 {
                            let c = at(d);
                            if c != 0 {
                                let v = (d as u16) ^ F;
                                let end = start + c;
                                let mut p = start;
                                while p < end && n - p >= 32 {
                                    keys[p..p + 32].copy_from_slice(&[v; 32]);
                                    p += 32;
                                }
                                if p < end {
                                    keys[p..end].fill(v);
                                }
                                start = end;
                            }
                        }
                    }
                } else {
                    for d in 0..counts.len() {
                        let c = at(d);
                        if c != 0 {
                            let v = (d as u16) ^ F;
                            let end = start + c;
                            let mut p = start;
                            while p < end && n - p >= 32 {
                                keys[p..p + 32].copy_from_slice(&[v; 32]);
                                p += 32;
                            }
                            if p < end {
                                keys[p..end].fill(v);
                            }
                            start = end;
                        }
                    }
                }
            } else {
                if sparse {
                    for b in (0..counts.len()).step_by(16) {
                        if counts[b..b + 16].iter().fold(0u32, |a, &c| a | c.into()) == 0 {
                            continue;
                        }
                        for d in b..b + 16 {
                            let c = at(d);
                            if c != 0 {
                                let v = (d as u16) ^ F;
                                let end = start + c;
                                crate::v2::engines::counting::fill_run(keys, start, c, v);
                                start = end;
                            }
                        }
                    }
                } else {
                    for d in 0..counts.len() {
                        let c = at(d);
                        if c != 0 {
                            let v = (d as u16) ^ F;
                            let end = start + c;
                            crate::v2::engines::counting::fill_run(keys, start, c, v);
                            start = end;
                        }
                    }
                }
            }
            debug_assert_eq!(start, n);
        }

        /// Whether writing every bucket pays against testing for empty ones, from
        /// 256 pairs of neighbour counters. A mispredicted test costs about 18
        /// cycles; the flat write wastes about 4 per empty bucket and, against the
        /// 16-key stores (`long` false), about 2 per full bucket (32-key blocks).
        /// Few empty buckets: little to save (Unif 300k 10 % slower flat).
        fn flat_pays<C: Copy + Into<u32>>(counts: &[C], long: bool) -> bool {
            let (mut turns, mut empty) = (0usize, 0usize);
            for i in 0..256 {
                let a = counts[i * 256 + 37].into() == 0;
                let b = counts[i * 256 + 38].into() == 0;
                turns += (a != b) as usize;
                empty += a as usize;
            }
            let full = if long { 0 } else { 256 - empty };
            18 * turns > 4 * empty + 2 * full
        }

        /// Writes the buckets of `counts` by non-temporal 32-byte stores (lines sent
        /// to memory whole, not read into the cache first): a 16-lane accumulator
        /// filled by masked blends, stored once full; long buckets store their value
        /// directly. The keys before the first 32-byte boundary and the last
        /// partial block by plain stores. False where unavailable (no AVX2, other
        /// targets, Miri): nothing written. Twice the largest cache and beyond:
        /// 6-15 % faster (Haswell from 10M keys, Zen 2 and Snapdragon X from 30M);
        /// a loss below (up to 25 %).
        #[allow(unreachable_code)]
        fn stream_write(keys: &mut [u16], counts: &[u32]) -> bool {
            #[cfg(all(target_arch = "x86_64", not(miri)))]
            {
                if !x86_detected!("avx2") {
                    return false;
                }
                // SAFETY: AVX2 checked above.
                unsafe { stream_write_avx2(keys, counts) };
                return true;
            }
            // Little-endian only: `stnp` stores the registers' lanes in
            // memory order, reversed on big-endian aarch64.
            #[cfg(all(target_arch = "aarch64", target_endian = "little", not(miri)))]
            {
                // SAFETY: NEON is part of aarch64.
                unsafe { stream_write_neon(keys, counts) };
                return true;
            }
            let _ = (keys, counts);
            false
        }

        /// Fills `keys` from the start until `head` keys are written (plain stores);
        /// returns the next bucket and what is left of the current one.
        /// (Used by the streamed writes of aarch64 and x86-64 only.)
        #[cfg_attr(not(any(target_arch = "aarch64", target_arch = "x86_64")), allow(dead_code))]
        #[inline(always)]
        fn stream_head(keys: &mut [u16], counts: &[u32], head: usize) -> (usize, usize) {
            let (mut d, mut rem, mut p) = (0usize, 0usize, 0usize);
            while p < head {
                while rem == 0 {
                    rem = counts[d] as usize;
                    d += 1;
                }
                let k = rem.min(head - p);
                keys[p..p + k].fill(((d - 1) as u16) ^ F);
                p += k;
                rem -= k;
            }
            (d, rem)
        }

        #[cfg(all(target_arch = "x86_64", not(miri)))]
        #[target_feature(enable = "avx2")]
        unsafe fn stream_write_avx2(keys: &mut [u16], counts: &[u32]) {
            use std::arch::x86_64::*;
            let n = keys.len();
            let head = ((32 - (keys.as_ptr() as usize & 31)) & 31) / 2;
            let head = head.min(n);
            let (d, rem) = stream_head(keys, counts, head);
            // Taken after `stream_head`: its `&mut keys` would invalidate an
            // earlier pointer (Stacked Borrows).
            let base = keys.as_mut_ptr();
            let lanes = _mm256_setr_epi16(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
            // SAFETY: `head <= n`; every 32-byte store below holds 16 keys of
            // `keys` (the counts sum to n), aligned by the head.
            let mut q = unsafe { base.add(head) } as *mut __m256i;
            let mut acc = _mm256_setzero_si256();
            let mut f = 0usize;
            let mut put = |v: u16, c: usize| {
                let vv = _mm256_set1_epi16(v as i16);
                let e = f + c;
                let from = _mm256_cmpgt_epi16(lanes, _mm256_set1_epi16(f as i16 - 1));
                if e < 16 {
                    let below = _mm256_cmpgt_epi16(_mm256_set1_epi16(e as i16), lanes);
                    acc = _mm256_blendv_epi8(acc, vv, _mm256_and_si256(from, below));
                    f = e;
                    return;
                }
                acc = _mm256_blendv_epi8(acc, vv, from);
                unsafe {
                    _mm256_stream_si256(q, acc);
                    q = q.add(1);
                }
                let mut r = e - 16;
                while r >= 16 {
                    unsafe {
                        _mm256_stream_si256(q, vv);
                        q = q.add(1);
                    }
                    r -= 16;
                }
                acc = vv;
                f = r;
            };
            if rem != 0 {
                put(((d - 1) as u16) ^ F, rem);
            }
            for (i, &c) in counts.iter().enumerate().skip(d) {
                if c != 0 {
                    put((i as u16) ^ F, c as usize);
                }
            }
            _mm_sfence();
            let mut last = [0u16; 16];
            unsafe { _mm256_storeu_si256(last.as_mut_ptr() as *mut __m256i, acc) };
            keys[n - f..].copy_from_slice(&last[..f]);
        }

        #[cfg(all(target_arch = "aarch64", target_endian = "little", not(miri)))]
        unsafe fn stream_write_neon(keys: &mut [u16], counts: &[u32]) {
            use std::arch::aarch64::*;
            let n = keys.len();
            let head = ((32 - (keys.as_ptr() as usize & 31)) & 31) / 2;
            let head = head.min(n);
            let (d, rem) = stream_head(keys, counts, head);
            // Taken after `stream_head`: its `&mut keys` would invalidate an
            // earlier pointer (Stacked Borrows).
            let base = keys.as_mut_ptr();
            let (l0, l1): ([u16; 8], [u16; 8]) =
                ([0, 1, 2, 3, 4, 5, 6, 7], [8, 9, 10, 11, 12, 13, 14, 15]);
            // SAFETY: as in `stream_write_avx2`: 16 keys of `keys` per store.
            let (lane0, lane1) = unsafe { (vld1q_u16(l0.as_ptr()), vld1q_u16(l1.as_ptr())) };
            let mut q = unsafe { base.add(head) };
            let (mut a0, mut a1) = (vdupq_n_u16(0), vdupq_n_u16(0));
            let mut f = 0usize;
            let stream = |q: &mut *mut u16, x: uint16x8_t, y: uint16x8_t| unsafe {
                std::arch::asm!("stnp {a:q}, {b:q}, [{p}]", a = in(vreg) x, b = in(vreg) y,
                    p = in(reg) *q, options(nostack, preserves_flags));
                *q = q.add(16);
            };
            let mut put = |v: u16, c: usize| {
                let vv = vdupq_n_u16(v);
                let e = f + c;
                let fv = vdupq_n_u16(f as u16);
                let (m0, m1) = (vcgeq_u16(lane0, fv), vcgeq_u16(lane1, fv));
                if e < 16 {
                    let ev = vdupq_n_u16(e as u16);
                    a0 = vbslq_u16(vandq_u16(m0, vcltq_u16(lane0, ev)), vv, a0);
                    a1 = vbslq_u16(vandq_u16(m1, vcltq_u16(lane1, ev)), vv, a1);
                    f = e;
                    return;
                }
                a0 = vbslq_u16(m0, vv, a0);
                a1 = vbslq_u16(m1, vv, a1);
                stream(&mut q, a0, a1);
                let mut r = e - 16;
                while r >= 16 {
                    stream(&mut q, vv, vv);
                    r -= 16;
                }
                a0 = vv;
                a1 = vv;
                f = r;
            };
            if rem != 0 {
                put(((d - 1) as u16) ^ F, rem);
            }
            for (i, &c) in counts.iter().enumerate().skip(d) {
                if c != 0 {
                    put((i as u16) ^ F, c as usize);
                }
            }
            let mut last = [0u16; 16];
            unsafe {
                vst1q_u16(last.as_mut_ptr(), a0);
                vst1q_u16(last.as_mut_ptr().add(8), a1);
            }
            keys[n - f..].copy_from_slice(&last[..f]);
        }
    };
}
