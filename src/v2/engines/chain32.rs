//! The engines of the u32 / i32 chain (`chain32!` in `devour/chain32`), moved here from the chain's
//! parts: the macro `chain32_engines!`, invoked once in the chain's module, so that its items see
//! the module's header (`Key`, `codec`, the engines' aliases, `profile`) and the other parts, as
//! when they were included there.

macro_rules! chain32_engines {
    () => {
        // The insertion of a short tail after a sorted head.
        /// `arr[..p]` and `arr[p..]` sorted: each tail key, from the first,
        /// moved into place in the sorted part before it.
        fn insert_tail(arr: &mut [Key], p: usize) {
            for i in p..arr.len() {
                let v = arr[i];
                let at = arr[..i].partition_point(|&x| x <= v);
                arr.copy_within(at..i, at + 1);
                arr[at] = v;
            }
        }

        // Dev only: a dominant value set aside, the other keys sorted by the chain.
        /// Dev only (feature `ab`): `v` set aside (one branchless pass:
        /// the other keys compacted to the front), the others sorted by
        /// the chain, then `v`'s block put back between the smaller and
        /// the larger ones.
        #[cfg(feature = "ab")]
        fn dominant_aside(arr: &mut [Key], v: Key) {
            let n = arr.len();
            let mut r = 0;
            for j in 0..n {
                let x = arr[j];
                arr[r] = x;
                r += usize::from(x != v);
            }
            sort(&mut arr[..r]);
            let lt = arr[..r].partition_point(|&x| x < v);
            let c = n - r;
            arr.copy_within(lt..r, lt + c);
            arr[lt..lt + c].fill(v);
        }

        // The direct SIMD networks (a narrow range counted).
        /// The direct SIMD networks: up to 128 keys the range is checked in
        /// the registers (ARM beyond 128: a min / max pass first); within n
        /// values, counted instead.
        fn direct(arr: &mut [Key]) {
            let n = arr.len();
            let r = if cfg!(target_arch = "aarch64") && n > 128 {
                let (lo, hi) = bits_of(arr)
                    .iter()
                    .fold((u32::MAX, 0u32), |(l, h), &b| (l.min(codec(b)), h.max(codec(b))));
                if ((hi - lo) as usize) < n {
                    Some((lo, hi))
                } else {
                    simd::sort(bits_of(arr), codec(0));
                    None
                }
            } else {
                simd::sort_or_range(bits_of(arr), codec(0), n)
            };
            match r {
                None => {
                    trace!("simd32_direct");
                },
                Some((lo, hi)) if hi - lo < 256 => {
                    trace!("simd32_count");
                    count_stack(bits_of(arr), lo, (hi - lo) as usize + 1);
                },
                Some((lo, hi)) => {
                    trace!("simd32_count");
                    exact_count(bits_of(arr), lo, (hi - lo) as usize + 1, codec, codec);
                },
            }
        }

        // The engines of the short arrays: the small DLSD, the counting on the stack, the
        // short radix sort and its passes.
        /// The DLSD of the small arrays (or the type's own engine).
        #[inline(always)]
        fn small_dlsd(bits: &mut [u32]) {
            if profile::small_engine(bits) {
                return;
            }
            st_eng::dlsd(bits);
        }

        /// Keys within `lo..lo + width` (`width` at most 256), counted in
        /// two tables on the stack (consecutive keys alternate), written
        /// back.
        #[inline(never)]
        fn count_stack(bits: &mut [u32], lo: u32, width: usize) {
            let mut a = [0u32; 256];
            let mut b = [0u32; 256];
            let off = |k: u32| (codec(k).wrapping_sub(lo) & 255) as usize;
            if width <= 4 {
                // At most 4 values: counted by comparisons (vectorized; two
                // counters in memory would wait on their previous increment:
                // Binary at 300-600 keys 2x slower than blazing on the
                // Surface).
                let mut c = [0u32; 4];
                for &k in bits.iter() {
                    let o = codec(k).wrapping_sub(lo);
                    for (j, cj) in c.iter_mut().enumerate() {
                        *cj += (o == j as u32) as u32;
                    }
                }
                a[..4].copy_from_slice(&c);
            } else {
                let (pairs, tail) = bits.as_chunks::<2>();
                for p in pairs {
                    a[off(p[0])] += 1;
                    b[off(p[1])] += 1;
                }
                for &k in tail {
                    a[off(k)] += 1;
                }
            }
            // Short runs by blocks of 16 (the extra copies overwritten by
            // the next runs), as `exact_count`.
            let n = bits.len();
            let mut at = 0;
            // Dev only (feature `ab`, `AB_COUNT4`): blocks of 4 keys (one
            // 16-byte store), at least one per value (no test on the
            // count), while 4 keys fit before the end (Small1 / Pipe
            // Organ at 500: ~2 keys per value, 64-byte blocks wrote 8x).
            #[cfg(feature = "ab")]
            // At most 2 keys per value on average (Small1, Pipe Organ;
            // Int 0..100 at 500, 5 per value: 1.08-1.13).
            if crate::v2::devour::AB_COUNT4.load(std::sync::atomic::Ordering::Relaxed)
                && n <= 2 * width
            {
                let mut d = 0;
                while d < width {
                    let c = (a[d] + b[d]) as usize;
                    let v = codec(lo + d as u32);
                    let end = at + c;
                    if end + 16 > n || at + 8 > n {
                        break;
                    }
                    // 8 keys always (two 16-byte stores, no test: a loop
                    // of 1 or 2 rounds mispredicted per value, Int 0..100
                    // at 500 1.75x), blocks of 16 past 8 keys (a test
                    // predictable per shape).
                    bits[at..at + 8].copy_from_slice(&[v; 8]);
                    if c > 8 {
                        let block = [v; 16];
                        let mut p = at + 8;
                        while p < end {
                            bits[p..p + 16].copy_from_slice(&block);
                            p += 16;
                        }
                    }
                    at = end;
                    d += 1;
                }
                while d < width {
                    let c = (a[d] + b[d]) as usize;
                    bits[at..at + c].fill(codec(lo + d as u32));
                    at += c;
                    d += 1;
                }
                return;
            }
            for d in 0..width {
                let c = (a[d] + b[d]) as usize;
                if c != 0 {
                    let v = codec(lo + d as u32);
                    let end = at + c;
                    if c <= 64 && end + 16 <= n {
                        let block = [v; 16];
                        let mut p = at;
                        while p < end {
                            bits[p..p + 16].copy_from_slice(&block);
                            p += 16;
                        }
                    } else {
                        bits[at..end].fill(v);
                    }
                    at = end;
                }
            }
        }

        /// The short radix sort of `short32` (x86, up to `SHORT_MAX` keys),
        /// on raw bits whose encoded keys lie in `lo..=hi`: the top
        /// log2(n) + 3 bits of `key - lo` (at most 12), one pass up to 8
        /// bits, else 2 LSD passes, both histograms in one read, buffer and
        /// counters on the stack; then an insertion sort finishes the keys
        /// sharing a prefix (`sort_unstable` beyond 2n moves: clustered
        /// keys). No sample, no allocation (the 16-bit short LSD's approach).
        fn short_radix(bits: &mut [u32], lo: u32, hi: u32) {
            let n = bits.len();
            debug_assert!(n <= SHORT_MAX);
            let range = hi - lo;
            if range == 0 {
                return;
            }
            let top = 32 - range.leading_zeros();
            let log_n = usize::BITS - n.leading_zeros();
            let p = (log_n + 3).min(top);
            let base = top - p;
            // At most 8 bits: one pass (a counting sort that moves the keys:
            // a range of 256 values at 150 keys, where writing the values
            // back from 256 counters costs 2.5x).
            if p <= 8 {
                radix_one_pass(bits, lo, base, p);
            } else {
                radix_two_passes(bits, lo, base, p);
            }
        }

        /// `short_radix` in one pass: the top `p` (at most 8) bits of
        /// `key - lo` counted, the keys moved; the insertion finish
        /// unless the digit covers the whole key.
        #[inline(always)]
        fn radix_one_pass(bits: &mut [u32], lo: u32, base: u32, p: u32) {
            let n = bits.len();
            let key = |b: u32| (codec(b).wrapping_sub(lo) >> base) as usize;
            let mut c = [0u32; 256];
            let c = &mut c[..1 << p];
            for &b in bits.iter() {
                // SAFETY: key < 2^p <= 256.
                unsafe { *c.get_unchecked_mut(key(b)) += 1 };
            }
            let mut sum = 0;
            for x in c.iter_mut() {
                let v = *x;
                *x = sum;
                sum += v;
            }
            let mut store = [0u32; SHORT_MAX];
            let buf = &mut store[..n];
            // SAFETY: as above; each head plus its keys written is below n.
            unsafe {
                for &b in bits.iter() {
                    let at = c.get_unchecked_mut(key(b));
                    *buf.get_unchecked_mut(*at as usize) = b;
                    *at += 1;
                }
            }
            bits.copy_from_slice(buf);
            if base > 0 {
                finish_short(bits, n);
            }
        }

        /// `short_radix` in two LSD passes on the top `p` (9 to 12) bits of
        /// `key - lo`, both histograms in one read; the insertion finish
        /// unless the digits cover the whole key.
        #[inline(always)]
        fn radix_two_passes(bits: &mut [u32], lo: u32, base: u32, p: u32) {
            let n = bits.len();
            let w0 = p / 2;
            let m0 = (1u32 << w0) - 1;
            let key = |b: u32| codec(b).wrapping_sub(lo) >> base;
            let (mut c0, mut c1) = ([0u32; 128], [0u32; 128]);
            for &b in bits.iter() {
                let k = key(b);
                // SAFETY: k < 2^p, p <= 12, so both digits are below 128.
                unsafe {
                    *c0.get_unchecked_mut((k & m0) as usize) += 1;
                    *c1.get_unchecked_mut((k >> w0) as usize) += 1;
                }
            }
            let (mut s0, mut s1) = (0u32, 0u32);
            for d in 0..128 {
                let (a, b) = (c0[d], c1[d]);
                c0[d] = s0;
                c1[d] = s1;
                s0 += a;
                s1 += b;
            }
            let mut store = [0u32; SHORT_MAX];
            let buf = &mut store[..n];
            // SAFETY (both passes): the digits are below 128 (above); each
            // head plus the keys of its bucket already written is below n.
            unsafe {
                for &b in bits.iter() {
                    let d = (key(b) & m0) as usize;
                    let at = c0.get_unchecked_mut(d);
                    *buf.get_unchecked_mut(*at as usize) = b;
                    *at += 1;
                }
                for &b in buf.iter() {
                    let d = (key(b) >> w0) as usize;
                    let at = c1.get_unchecked_mut(d);
                    *bits.get_unchecked_mut(*at as usize) = b;
                    *at += 1;
                }
            }
            if base == 0 {
                return;
            }
            finish_short(bits, n);
        }

        /// The insertion finish of the short radix sort: a block of 16
        /// keys in order passed in one test; `sort_unstable` beyond 2n moves.
        fn finish_short(bits: &mut [u32], n: usize) {
            let mut moves = 0;
            let (mut i, mut test_at) = (1, 1);
            while i < n {
                if i >= test_at && i + 16 <= n {
                    let block = &bits[i - 1..i + 16];
                    let mut in_order = true;
                    for p in 0..16 {
                        in_order &= codec(block[p]) <= codec(block[p + 1]);
                    }
                    if in_order {
                        i += 16;
                        continue;
                    }
                    test_at = i + 16;
                }
                let v = bits[i];
                let kv = codec(v);
                if codec(bits[i - 1]) > kv {
                    let mut j = i;
                    while j > 0 && codec(bits[j - 1]) > kv {
                        bits[j] = bits[j - 1];
                        j -= 1;
                    }
                    bits[j] = v;
                    moves += i - j;
                    if moves > 2 * n {
                        bits.sort_unstable_by_key(|&b| codec(b));
                        return;
                    }
                }
                i += 1;
            }
        }

        // The reduced-buffer LSD.
        /// The reduced-buffer LSD (`engines::lsd::reduced`) when the encoded
        /// keys span 17 to `REDUCED_BITS` bits and are not dense (a span of
        /// at least 2n: Int 0..n and EightDup stay with the DLSD, 1.4-3.7x
        /// faster there); not on older Intel cores (L2 of 256 KiB:
        /// Haswell Timestamps 50k 1.06-1.18); not for 64-bit keys narrowed
        /// to 32 bits (`narrow64::narrowed`). 16 spread keys decline
        /// first: their span is at most the true span, so a decline only
        /// gives up a gain; the full read is lost only when outliers
        /// widen the span past the limit.
        fn reduced_lsd(bits: &mut [u32]) -> bool {
            let n = bits.len();
            if crate::v2::cache::old_intel() || crate::v2::devour::narrow64::narrowed() {
                return false;
            }
            let step = n / 16;
            let (mut lo, mut hi) = (u32::MAX, 0u32);
            for i in 0..16 {
                let k = codec(bits[i * step]);
                lo = lo.min(k);
                hi = hi.max(k);
            }
            let fits = |s: u32| s >> REDUCED_BITS == 0 && s as usize >= 2 * n;
            if !fits(hi - lo) {
                return false;
            }
            let (min, max) =
                bits.iter().fold((u32::MAX, 0u32), |(l, h), &k| (l.min(codec(k)), h.max(codec(k))));
            if !fits(max - min) {
                return false;
            }
            bits.iter_mut().for_each(|k| *k = codec(*k));
            crate::v2::engines::lsd::reduced::sort_span(bits, min, max - min);
            bits.iter_mut().for_each(|k| *k = codec(*k));
            true
        }
    };
}
