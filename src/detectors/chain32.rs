//! The detectors of the u32 / i32 chain (`chain32!` in `devour/chain32`), moved here from the
//! chain's parts: the macro `chain32_detectors!`, invoked once in the chain's module, so that its
//! items see the module's header (`Key`, `codec`, the engines' aliases, `profile`) and the other
//! parts, as when they were included there.

macro_rules! chain32_detectors {
    () => {
        // Identical in the u32 / i32 and char chains (`detectors/shared.rs`).
        detectors_32_char!();
        // Identical in the 32-bit, char and 64-bit chains (`detectors/shared.rs`).
        detectors_32_64!();

        // A dominant value (its vote), the passes of the 4-value test.
        /// The majority vote of 16 sample keys (Boyer-Moore): the dominant
        /// value when one holds more than half of them.
        #[inline(always)]
        fn vote16(s16: &[Key]) -> Key {
            let (mut v, mut votes) = (s16[0], 0usize);
            for &x in s16 {
                if votes == 0 {
                    v = x;
                }
                votes = if x == v { votes + 1 } else { votes - 1 };
            }
            v
        }

        /// The keys of the `KN` values `reps` (in order) counted, then written back; `false`,
        /// nothing written, when the array holds another value.
        ///
        /// 32-bit counters, as wide as the keys, on 8 lanes per value: the compiler compares a
        /// whole register at a time (64-bit counters halve its lanes, and a single counter per
        /// value makes each addition wait for the last one). Few 4, 2 000 to 50 000 keys: 0.51
        /// to 0.84 of the time on ARM and on x86. A counter that wrapped (over 2^32 times 8 keys)
        /// makes the sum differ from the length: `false`, the array sorted otherwise.
        #[inline(never)]
        pub(crate) fn few4_k<const KN: usize>(arr: &mut [Key], reps: &[Key; 4]) -> bool {
            const LANES: usize = 8;
            let r: [Key; KN] = std::array::from_fn(|j| reps[j]);
            let mut lanes = [[0u32; LANES]; KN];
            let (blocks, rest) = arr.as_chunks::<LANES>();
            for b in blocks {
                for j in 0..KN {
                    for l in 0..LANES {
                        lanes[j][l] = lanes[j][l].wrapping_add((b[l] == r[j]) as u32);
                    }
                }
            }
            let count: [usize; KN] = std::array::from_fn(|j| {
                lanes[j].iter().map(|&c| c as usize).sum::<usize>()
                    + rest.iter().filter(|&&x| x == r[j]).count()
            });
            if count.iter().sum::<usize>() != arr.len() {
                return false;
            }
            let mut at = 0;
            for j in 0..KN {
                arr[at..at + count[j]].fill(r[j]);
                at += count[j];
            }
            true
        }

        // The short arrays: the probes of `short32`, its scan and bounds.
        /// Rule A's span: probes within fewer values go to the networks.
        /// A measured value, not derived (Surface, u32 / i32 at 300-500
        /// keys: 12-14 shapes faster, 3-4 slower per size against `short32`;
        /// the other forms of the rule, A1-A3, were no better; Ryzen 9 3950X
        /// and Core Ultra 185H in the package of the four choices).
        pub(crate) const NARROW_SPAN: usize = 1024;

        /// Rule A on 8 spread probes: a span under `NARROW_SPAN` values (the
        /// SIMD networks beat `short32` there up to 512 keys: Composite
        /// 0.72-0.78, Clusters 0.76-0.84, Exponential 0.68-0.74).
        #[inline(always)]
        pub(crate) fn net_narrow(bits: &[u32]) -> bool {
            (probes_span(bits) as usize) < NARROW_SPAN
        }

        /// Span of 8 spread keys (encoded).
        #[inline(always)]
        fn probes_span(bits: &[u32]) -> u32 {
            let step = bits.len() / 8;
            let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
            for i in 1..8 {
                let e = codec(bits[i * step]);
                lo = lo.min(e);
                hi = hi.max(e);
            }
            hi - lo
        }

        /// 8 spread keys (encoded) spanning at
        /// least n values: the whole array does too (the sample's span is
        /// a lower bound), so no count path of `short32` can apply.
        #[inline(always)]
        pub(crate) fn probes_wide(bits: &[u32]) -> bool {
            let n = bits.len();
            let step = n / 8;
            let (mut lo, mut hi) = (codec(bits[0]), codec(bits[0]));
            for i in 1..8 {
                let e = codec(bits[i * step]);
                lo = lo.min(e);
                hi = hi.max(e);
            }
            (hi - lo) as usize >= n
        }

        /// The one pass of `short32` on raw bits: the ORs of the distances
        /// to the first key above and below it, the first key (encoded),
        /// whether a key lies below it, the largest key (encoded). A key
        /// 2^31 or more above the first one wraps and counts as below: the
        /// largest key shows it (`short_bounds`). No count of the descents:
        /// the order steps before `short32` have already returned on sorted
        /// and reversed arrays (`presorted`; a strictly descending array
        /// starts higher than it ends, so the descending scan took it).
        #[inline(always)]
        pub(crate) fn short_scan(bits: &[u32]) -> (u32, u32, u32, bool, u32) {
            let e0 = codec(bits[0]);
            let (up, down, any, max) =
                bits[1..].iter().fold((0u32, 0u32, 0u32, e0), |(u, dn, a_, m), &b| {
                    let eb = codec(b);
                    let x = eb.wrapping_sub(e0);
                    let below = ((x as i32) >> 31) as u32;
                    (u | (x & !below), dn | (!x & below), a_ | below, m.max(eb))
                });
            (up, down, e0, any != 0, max)
        }

        /// Bounds of the encoded keys from the scan of `short32` (powers of
        /// two around the first key); `None` beyond 30 bits either side, and
        /// when the largest key `max` lies above the high bound (a key 2^31
        /// or more above the first one, taken for a key below it: with the
        /// low bound clamped at 0 it fell outside both bounds; the count and
        /// radix paths after it index their tables by these bounds).
        #[inline(always)]
        pub(crate) fn short_bounds(
            up: u32,
            down: u32,
            e0: u32,
            any_below: bool,
            max: u32,
        ) -> Option<(u32, u32)> {
            let tp = 32 - up.leading_zeros();
            let tn = 32 - down.leading_zeros();
            // No key below the first one: the low bound is the first key
            // (`e0 - 1` underflowed at 0 and dropped the bounds: saws, Int
            // 0..n starting at their minimum).
            if tp < 31 && tn < 31 {
                let below = if !any_below { 0 } else { 1u32 << tn };
                let low = if profile::BOUNDS_FIX {
                    Some(e0.saturating_sub(below))
                } else {
                    e0.checked_sub(below)
                };
                match (low, e0.checked_add((1u32 << tp) - 1)) {
                    (Some(l), Some(h)) if max <= h => Some((l, h)),
                    _ => None,
                }
            } else {
                None
            }
        }

        /// 8 spread probes, given up at the 5th value. One value 5 times or
        /// more and the others once (Sparse): `sort_unstable`. At most 4
        /// values: `few4_early`, else many duplicates (FakeZipf):
        /// `sort_unstable` (its partitions set the keys equal to the pivot
        /// aside at once).
        #[inline(never)]
        fn probe8(arr: &mut [Key]) -> bool {
            let n = arr.len();
            let mut p = [arr[0]; 8];
            for i in 0..8 {
                p[i] = arr[i * (n - 1) / 7];
            }
            let mut vals = [p[0]; 4];
            let mut cnt = [0usize; 4];
            let mut k = 0;
            for &x in p.iter() {
                match vals[..k].iter().position(|&v| v == x) {
                    Some(j) => cnt[j] += 1,
                    None if k < 4 => {
                        vals[k] = x;
                        cnt[k] = 1;
                        k += 1;
                    },
                    None => return false,
                }
            }
            let top = *cnt[..k].iter().max().unwrap();
            if top >= 5 && top + (k - 1) == 8 {
                trace!("short32_dominant");
                if profile::DOM_ASIDE {
                    let j = (0..k).max_by_key(|&j| cnt[j]).unwrap();
                    dominant_aside(arr, vals[j]);
                    return true;
                }
                arr.sort_unstable();
                return true;
            }
            if few4_early(arr, &p[..]) {
                trace!("short32_few4");
                return true;
            }
            trace!("short32_dups");
            if !tiny(arr, BLOCKS_LOG) {
                arr.sort_unstable();
            }
            true
        }

        // The detectors of the larger arrays.
        /// The detectors, on one spread sample (sorted once, only when the detectors
        /// that need it in order are reached). `equal_pairs`: equal pairs among the
        /// probes of the near-sorted repair.
        pub(crate) fn detect(arr: &mut [Key], equal_pairs: usize) -> bool {
            detect_by(arr, equal_pairs, detectors::range)
        }

        /// `detect` where the caller's engine, of several threads most often, sorts what it leaves:
        /// the widest ranges go to it (`range_beside`).
        #[allow(dead_code)] // as `sort_with`
        pub(crate) fn detect_beside(arr: &mut [Key], equal_pairs: usize) -> bool {
            detect_by(arr, equal_pairs, detectors::range_beside)
        }

        /// The detectors of `detect`, `range` the one of the ranges.
        #[inline(always)]
        fn detect_by(
            arr: &mut [Key],
            equal_pairs: usize,
            range: impl Fn(&mut [Key], &[Key; crate::detectors::special::SAMPLE]) -> bool,
        ) -> bool {
            let mut sample = spread(arr);
            chain! {
                return true;
                "few4" => try few4(arr, &sample);
                "range" => try range(arr, &sample);
                "plateaus" => try plateaus(arr, equal_pairs);
                // One dominant value among spread ones, short array: the std
                // partition settles the keys equal to its pivot in one pass.
                "dominant" if arr.len() < DENSE_MIN
                    && dominant(&sample, |x, y| x == y)
                    => do { arr.sort_unstable() };
                "few" => try detectors::few(arr, &sample);
            }
            // Heavy keys and dense ranges: the sample in order.
            if !sorted_sample_pays(arr.len(), &sample) {
                return false;
            }
            sample.sort_unstable();
            chain! {
                return true;
                // Inlined here (char's extraction): cold Heavy 4 10k-10M
                // Ryzen 0.90-0.97, Haswell 0.91-1.0, Surface neutral.
                "heavy" => try heavy_sorted_inline(
                    arr,
                    &sample,
                    HEAVY_MIN,
                    &|r: &mut [Key]| sort(r),
                    |x, y| x == y,
                    |x, y| x < y,
                );
                "dense" if arr.len() >= DENSE_MIN => try detectors::dense(arr, &sample);
            }
            false
        }

        /// The detectors for an array that several threads sort next, after `few_quick`: the
        /// long runs of equal keys and the ranges that a table counts. No other value is set
        /// aside: the threads sort such keys in less time than one thread needs to find them.
        #[cfg(any(test, feature = "voracious_multithread"))]
        #[allow(dead_code)] // the types of `sort_before_crowd` only
        pub(crate) fn detect_before_crowd(arr: &mut [Key], equal_pairs: usize) -> bool {
            let sample = spread(arr);
            chain! {
                return true;
                "plateaus" => try plateaus(arr, equal_pairs);
                "range" => try detectors::range_counted(arr, &sample);
            }
            false
        }

        /// An array of few values, or of few values but for some keys, sorted by the vectorised
        /// quicksort on this thread; false when the sample shows more.
        #[cfg(any(test, feature = "voracious_multithread"))]
        #[allow(dead_code)] // as `detect_before_crowd`
        pub(crate) fn few_quick(arr: &mut [Key]) -> bool {
            let few = few_in(&mut spread(arr));
            if few {
                trace!("few_quick");
                crate::engines::vquick::sort(bits_of(arr), codec(0));
            }
            few
        }

        /// Whether a value comes back 4 times or more on average in `sample` (sorted here).
        /// The quicksort sets the keys equal to a pivot aside at once, so such an array costs
        /// it about a partition per doubling of the values: 0.15 to 0.8 ns per key against 0.6
        /// to 1.4 for the same on several threads (Ryzen 9 3950X, 2 to 16 values, 100k to 1M
        /// keys). A sample that lies costs the threads' share of the time, never a pass for
        /// nothing: what is started is the sort.
        #[cfg(any(test, feature = "voracious_multithread"))]
        #[allow(dead_code)] // as `detect_before_crowd`
        fn few_in(sample: &mut [Key; crate::detectors::special::SAMPLE]) -> bool {
            sample.sort_unstable();
            let values = 1 + sample.windows(2).filter(|pair| pair[0] != pair[1]).count();
            4 * values <= sample.len()
        }
    };
}
