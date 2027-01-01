//! Narrow ranges of integers, sorted by counting: a window that follows
//! the keys, the whole domain, a range wrapping around the end of the
//! domain, or keys at both ends (offset sort); wide ranges when their
//! counters fit in the cache.

macro_rules! int_range {
    ($t:ty, $uint:ty, $encode:expr, $decode:expr, $roller_min:path) => {
        /// Narrow range: values spanning at most `RANGE_MAX` integers and
        /// at most one counter per `RANGE_KEYS_PER_COUNTER` keys are sorted by
        /// counting (one counting pass, then the values written in order).
        /// A spread sample rejects wide ranges first. A sample range narrow
        /// against the limit (ratings, small counters) is counted in one
        /// pass in a window around it (`window_count`); a wider one gets
        /// the exact min / max first, then the count. One wide outlier late
        /// in narrow keys costs a wasted counting pass.
        pub(crate) fn range(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            range_by(values, sample, None, true, true)
        }

        /// `range` where several threads sort the array next: a wide range is left to them but
        /// when four keys share each counter (`wide_range`).
        #[allow(dead_code)] // as `range_counted`
        pub(crate) fn range_beside(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            range_by(values, sample, None, true, false)
        }

        /// `range_beside`, only by counting: the keys at both ends of the domain, which `range`
        /// sorts by radix once rotated, are left to the caller's engine.
        #[allow(dead_code)] // the 32-bit chain, with the multithread sort
        pub(crate) fn range_counted(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            range_by(values, sample, None, false, false)
        }

        /// 64-bit keys spanning at most n integers (and the counters within
        /// the largest cache, `Budget::WideCount`), from the size whose radix
        /// buffer comes as fresh pages (`FRESH_BUFFER`): counted, a counter
        /// per key at most (half the radix buffer's bytes, zeroed in the
        /// cache instead of faulting fresh pages). The sample's span first
        /// (nothing read beyond it when too wide), then the exact bounds (one
        /// pass, nothing written when a key the sample missed widens the
        /// span past the limit). After `few` in the 64-bit chain.
        // Generated for every integer chain, called by the 64-bit one only.
        #[allow(dead_code)]
        pub(crate) fn range_whole(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            let n = values.len();
            if <$uint>::BITS < 64
                || n > u32::MAX as usize
                || std::mem::size_of_val(values) < crate::cache::FRESH_BUFFER
            {
                return false;
            }
            let wide = (budget(Budget::WideCount) / 8).min(n) as u128;
            let (lo, hi) =
                sample.iter().fold((values[0], values[0]), |(l, h), &v| (l.min(v), h.max(v)));
            if ((hi as i128 - lo as i128) as u128) >= wide {
                return false;
            }
            let (lo, hi) = values.iter().fold((lo, hi), |(l, h), &v| (l.min(v), h.max(v)));
            let span = (hi as i128 - lo as i128) as u128 + 1;
            if span > wide {
                return false;
            }
            exact_count(bits_of(values), $encode(lo as $uint), span as usize, $encode, $decode);
            true
        }

        /// The sample's bounds read once for `range_by` and the chain's
        /// other sample tests: min and max (with the first key, as
        /// `range`), the same with the keys rotated by half the domain, and
        /// the bits that vary (encoded).
        #[derive(Clone, Copy)]
        #[allow(dead_code)]
        pub(crate) struct SampleBounds {
            pub(crate) lo: $t,
            pub(crate) hi: $t,
            pub(crate) rlo: $t,
            pub(crate) rhi: $t,
            pub(crate) var: $uint,
        }

        /// `SampleBounds` of `sample` and the first key, in one read.
        #[allow(dead_code)]
        pub(crate) fn sample_bounds(first: $t, sample: &[$t; SAMPLE]) -> SampleBounds {
            let rot = |v: $t| $encode(v as $uint) ^ ((1 as $uint) << (<$uint>::BITS - 1));
            let e0 = $encode(sample[0] as $uint);
            let (mut lo, mut hi, mut rlo, mut rhi) = (first, first, first, first);
            let mut var = $encode(first as $uint) ^ e0;
            for &v in sample.iter() {
                lo = lo.min(v);
                hi = hi.max(v);
                var |= $encode(v as $uint) ^ e0;
                if rot(v) < rot(rlo) {
                    rlo = v;
                }
                if rot(v) > rot(rhi) {
                    rhi = v;
                }
            }
            SampleBounds { lo, hi, rlo, rhi, var }
        }

        /// `range`, the sample's bounds `given` (else read here); `sorts`: with the radix sort
        /// of the keys at both ends of the domain (`offset_sort`).
        pub(crate) fn range_by(
            values: &mut [$t],
            sample: &[$t; SAMPLE],
            given: Option<&SampleBounds>,
            sorts: bool,
            alone: bool,
        ) -> bool {
            let n = values.len();
            if n < FEW_MIN {
                return false;
            }
            let limit = RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) as u64;
            // Whole domain within the limit (8- and 16-bit keys): direct count.
            let domain = n <= u32::MAX as usize && (<$uint>::MAX as u64) < limit;
            // From 8 keys per domain counter on, the whole table is cheap
            // against the keys: counted directly.
            if domain && n as u64 >= (<$uint>::MAX as u64).saturating_add(1).saturating_mul(8) {
                domain_count(bits_of(values), $encode, $decode);
                return true;
            }
            let (mut lo, mut hi) = (values[0], values[0]);
            // Same sample, keys rotated by half the domain (top encoded bit
            // flipped): a range wrapping around the end of the domain
            // (small values and values just below the maximum, e.g. signed
            // offsets stored unsigned) becomes contiguous.
            let rot = |v: $t| $encode(v as $uint) ^ ((1 as $uint) << (<$uint>::BITS - 1));
            let (mut rlo, mut rhi) = (values[0], values[0]);
            if let Some(b) = given {
                (lo, hi, rlo, rhi) = (b.lo, b.hi, b.rlo, b.rhi);
            } else {
                for &v in sample.iter() {
                    lo = lo.min(v);
                    hi = hi.max(v);
                    if rot(v) < rot(rlo) {
                        rlo = v;
                    }
                    if rot(v) > rot(rhi) {
                        rhi = v;
                    }
                }
            }
            if domain {
                // Very narrow sample range (in either order): its span at
                // most 1/64 of the table, so the window counted (twice the
                // sample's span) at most 1/32 of it; the whole domain when
                // keys fall outside it. The 1/64 has no measure behind it
                // (first v2 version): to measure when this detector is
                // reworked.
                let span = (hi as i128 - lo as i128) as u64 + 1;
                let rspan = (rot(rhi) - rot(rlo)) as u64 + 1;
                let tiny = limit / 64;
                if span <= tiny
                    && window_count(
                        bits_of(values),
                        lo as $uint,
                        hi as $uint,
                        limit as usize,
                        $encode,
                        $decode,
                    )
                {
                    return true;
                }
                if span > tiny && rspan <= tiny && wrapped_count(values, rlo, rhi, limit as usize) {
                    return true;
                }
                domain_count(bits_of(values), $encode, $decode);
                return true;
            }
            if (hi as i128 - lo as i128) as u64 >= limit {
                let rspan = ((rot(rhi) - rot(rlo)) as u64).saturating_add(1);
                if n <= u32::MAX as usize && rspan.saturating_mul(2) < limit {
                    return wrapped_count(values, rlo, rhi, limit as usize);
                }
                // Low bits equal in all keys (aligned values, a 16-bit field
                // in the middle of the key): counted on the keys shifted
                // right past them.
                if n <= u32::MAX as usize && shifted_count(values, sample, limit, given) {
                    return true;
                }
                // Values at both ends of the domain, wider than a window.
                if sorts
                    && <$uint>::BITS >= 32
                    && n < $roller_min()
                    && offset_sort(values, lo, hi, rlo, rhi)
                {
                    return true;
                }
                // Wide range, counted all the same when its counters, of one byte, fit in the
                // largest cache with the keys being read, and enough keys share each: one read
                // and one write against the radix passes (`wide_range`). The sample's span is
                // known: keys spread over more, random ones first, cost one comparison here.
                if <$uint>::BITS >= 32 && n <= u32::MAX as usize {
                    let wide = wide_range(n, (hi as i128 - lo as i128) as u128, sample, alone);
                    if ((hi as i128 - lo as i128) as u128) < wide {
                        let (lo, hi) =
                            values.iter().fold((lo, hi), |(l, h), &v| (l.min(v), h.max(v)));
                        let span = (hi as i128 - lo as i128) as u128 + 1;
                        if span <= wide {
                            exact_count(
                                bits_of(values),
                                $encode(lo as $uint),
                                span as usize,
                                $encode,
                                $decode,
                            );
                            return true;
                        }
                    }
                }
                return false;
            }

            /// The widest range that counts beat the radix passes on, for `n` keys whose sample
            /// spans `span`. A key for each counter is enough up to a quarter of the largest cache,
            /// two up to half of it. Four are needed where some values come back over and over:
            /// other detectors take these at less cost, counted each increment waits for the last
            /// one.
            ///
            /// Identifiers 0..n, `u32`, against the radix passes: i5-4690K 10 000 keys 2.3 ns a key
            /// for 4.7, 1 million 4.4 for 6.4; Snapdragon X 3 million 2.2 for 5.3; Core Ultra 185H
            /// 1 million 2.6 for 3.4, 10 million over that quarter 5.6 for 3.3. Several threads sort
            /// them in less time than one counts them (not `alone`: four keys for each counter;
            /// Ryzen 9 3950X, 200 000 to 500 000 keys: 1.7 to 2.3 ns a key for 2.5 to 2.9).
            fn wide_range(n: usize, span: u128, sample: &[$t; SAMPLE], alone: bool) -> u128 {
                let cache = budget(Budget::WideCount);
                let few = (n / WIDE_KEYS_PER_COUNTER).min(cache / 2) as u128;
                let most = n.min(cache / 4).max((n / 2).min(cache / 2)) as u128;
                match alone && span >= few && span < most && mostly_distinct(sample) {
                    true => most,
                    false => few,
                }
            }

            /// Whether three quarters of the sample's values at least are different: those of a
            /// wide range at random nearly all are.
            #[inline(never)]
            fn mostly_distinct(sample: &[$t; SAMPLE]) -> bool {
                let mut sorted = *sample;
                sorted.sort_unstable();
                let different = sorted.windows(2).filter(|pair| pair[0] != pair[1]).count() + 1;
                4 * different >= 3 * SAMPLE
            }

            /// Keys at both ends of the domain (small values and values just
            /// below the maximum, wider than a counting window): rotated by
            /// half the domain and shifted to `key - min`, they span fewer
            /// bytes than vary among them; sorted on the remaining bytes,
            /// rotated back into true order and shifted back. From the
            /// sample first, then checked on the exact min / max (one pass,
            /// nothing written when the gain is not there). Only below the
            /// rollercoaster size: its MSD pass already splits the two ends.
            /// Without rotation (a narrow range across a byte boundary) the
            /// DLSD already sizes its digits from a sample: 10-25 % slower.
            fn offset_sort(values: &mut [$t], lo: $t, hi: $t, rlo: $t, rhi: $t) -> bool {
                const TOP: $uint = (1 as $uint) << (<$uint>::BITS - 1);
                let bytes = |x: $uint| (<$uint>::BITS - x.leading_zeros()).div_ceil(8);
                let rot = |v: $t| $encode(v as $uint) ^ TOP;
                let (elo, ehi) = ($encode(lo as $uint), $encode(hi as $uint));
                let rspan = rot(rhi).wrapping_sub(rot(rlo));
                if rspan >= ehi - elo || bytes(rspan) + OFFSET_BYTES > bytes(elo ^ ehi) {
                    return false;
                }
                let keys = bits_of(values);
                // Exact min / max of the rotated keys, and the bytes that vary
                // among the keys as they are (what the radix sort would see).
                let e0 = $encode(keys[0]);
                let (mut kmin, mut kmax, mut diff) = (<$uint>::MAX, 0 as $uint, 0 as $uint);
                for &k in keys.iter() {
                    let e = $encode(k);
                    diff |= e ^ e0;
                    kmin = kmin.min(e ^ TOP);
                    kmax = kmax.max(e ^ TOP);
                }
                if bytes(kmax - kmin) + OFFSET_BYTES > bytes(diff) {
                    return false;
                }
                for k in keys.iter_mut() {
                    *k = ($encode(*k) ^ TOP) - kmin;
                }
                <$uint as DevourSort>::devour_sort_impl(keys);
                // Rotated order puts the keys of the top half of the encoded
                // domain first; true order puts them last.
                let split = keys.partition_point(|&k| k + kmin < TOP);
                keys.rotate_left(split);
                for k in keys.iter_mut() {
                    *k = $decode((*k + kmin) ^ TOP);
                }
                true
            }

            /// Counting sort of keys whose low `tz` bits are the same in all
            /// of them, on `key >> tz` (the shifted range within `limit`):
            /// from the sample first, then checked on all the keys (one pass
            /// for the exact min / max and the bits that differ).
            fn shifted_count(
                values: &mut [$t],
                sample: &[$t; SAMPLE],
                limit: u64,
                given: Option<&SampleBounds>,
            ) -> bool {
                let e0 = $encode(sample[0] as $uint);
                let (mut slo, mut shi, mut sdiff) = (e0, e0, 0 as $uint);
                if let Some(b) = given {
                    // The first key is in the given bounds: a wider span, a
                    // narrower tz, the same tests on the keys below.
                    (slo, shi, sdiff) = ($encode(b.lo as $uint), $encode(b.hi as $uint), b.var);
                } else {
                    for &v in sample.iter() {
                        let e = $encode(v as $uint);
                        sdiff |= e ^ e0;
                        slo = slo.min(e);
                        shi = shi.max(e);
                    }
                }
                let tz = sdiff.trailing_zeros();
                if tz == 0 || tz >= <$uint>::BITS || ((shi - slo) >> tz) as u64 >= limit {
                    return false;
                }
                let keys = bits_of(values);
                let k0 = $encode(keys[0]);
                let (mut kmin, mut kmax, mut diff) = (k0, k0, 0 as $uint);
                for &k in keys.iter() {
                    let e = $encode(k);
                    diff |= e ^ k0;
                    kmin = kmin.min(e);
                    kmax = kmax.max(e);
                }
                let tz = diff.trailing_zeros();
                if tz == 0 || tz >= <$uint>::BITS {
                    return tz >= <$uint>::BITS;
                }
                let span = ((kmax - kmin) >> tz) as u64 + 1;
                if span > limit {
                    return false;
                }
                let low = k0 & (((1 as $uint) << tz) - 1);
                exact_count(
                    keys,
                    kmin >> tz,
                    span as usize,
                    move |k: $uint| $encode(k) >> tz,
                    move |v: $uint| $decode((v << tz) | low),
                );
                true
            }

            /// Window count on keys rotated by half the domain, written back
            /// from the rotated value `TOP` on (the keys of the bottom half
            /// of the encoded domain first, their true order).
            fn wrapped_count(values: &mut [$t], rlo: $t, rhi: $t, limit: usize) -> bool {
                const TOP: $uint = (1 as $uint) << (<$uint>::BITS - 1);
                fn renc(k: $uint) -> $uint { $encode(k) ^ TOP }
                fn rdec(k: $uint) -> $uint { $decode(k ^ TOP) }
                window_count_split(
                    bits_of(values),
                    rlo as $uint,
                    rhi as $uint,
                    limit,
                    renc,
                    rdec,
                    TOP as u64,
                )
            }

            let small = n <= u32::MAX as usize;
            // Sample range narrow against the limit: count in a window
            // around it, in one pass.
            if small && 2 * (hi as i128 - lo as i128 + 1) < limit as i128 {
                trace!("range_window");
                return window_count(
                    bits_of(values),
                    lo as $uint,
                    hi as $uint,
                    limit as usize,
                    $encode,
                    $decode,
                );
            }
            let (lo, hi) = values.iter().fold((lo, hi), |(l, h), &v| (l.min(v), h.max(v)));
            // In u128: MIN and MAX of a 64-bit type span 2^64 integers.
            let span = (hi as i128 - lo as i128) as u128 + 1;
            if span > limit as u128 {
                return false;
            }
            let span = span as u64;
            if small {
                trace!("range_exact");
                exact_count(bits_of(values), $encode(lo as $uint), span as usize, $encode, $decode);
                return true;
            }
            let mut counts = vec![0u32; span as usize];
            // Counts of at most 2^31 keys per block (u32 counters).
            let mut total = vec![0usize; 0];
            let big = n > u32::MAX as usize;
            if big {
                total = vec![0usize; span as usize];
            }
            for block in values.chunks(if big { 1 << 31 } else { usize::MAX }) {
                for &v in block {
                    // SAFETY: lo <= v <= hi, so the offset is below span.
                    unsafe { *counts.get_unchecked_mut((v as i128 - lo as i128) as usize) += 1 };
                }
                if big {
                    for (t, c) in total.iter_mut().zip(counts.iter_mut()) {
                        *t += *c as usize;
                        *c = 0;
                    }
                }
            }
            let mut start = 0;
            for d in 0..span as usize {
                let c = if big { total[d] } else { counts[d] as usize };
                if c != 0 {
                    values[start..start + c].fill((lo as i128 + d as i128) as $t);
                    start += c;
                }
            }
            debug_assert_eq!(start, n);
            true
        }
    };
}
