//! Dense range with outliers: a 3-way partition, the inside counted.

macro_rules! int_dense {
    ($t:ty, $uint:ty, $encode:expr, $decode:expr) => {
        /// Most keys in a narrow range, a minority spread (text with a
        /// few rare characters, sparse data, sensors with outliers): when
        /// 3 / 4 of the sample fit in a window of half the counting
        /// limit, a 3-way partition (below / inside / above), the inside
        /// counted, the two minorities sorted recursively: nothing to
        /// merge. Tried after the few-values count (cheaper when it
        /// applies). Gives up (array permuted, unsorted) when less than
        /// half the keys fall inside.
        pub(crate) fn dense(values: &mut [$t], sample: &[$t; SAMPLE]) -> bool {
            let n = values.len();
            if n < DENSE_MIN || n > u32::MAX as usize {
                return false;
            }
            let limit = RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) as u64;
            // `sample`: the spread sample, sorted.
            let w = limit as i128 / 2;
            let (mut best, mut bi, mut bj, mut j) = (0, 0, 0, 0);
            for i in 0..SAMPLE {
                j = j.max(i);
                while j + 1 < SAMPLE && (sample[j + 1] as i128 - sample[i] as i128) < w {
                    j += 1;
                }
                if j + 1 - i > best {
                    best = j + 1 - i;
                    bi = i;
                    bj = j;
                }
            }
            if 4 * best < 3 * SAMPLE {
                return false;
            }
            let (slo, shi) = (sample[bi] as i128, sample[bj] as i128);
            let width = (2 * (shi - slo + 1)).max(256).min(limit as i128);
            let lo = (slo - (width - (shi - slo + 1)) / 2).max(<$t>::MIN as i128);
            let hi = (lo + width - 1).min(<$t>::MAX as i128);
            // The inside keys expected from the sample must fill the window
            // as densely as a narrow range (`RANGE_KEYS_PER_COUNTER`):
            // otherwise counting them costs more than a radix sort.
            // In u128: `best * n` overflows a 32-bit usize from 89 million keys.
            let inside = best as u128 * n as u128;
            if inside < (RANGE_KEYS_PER_COUNTER * SAMPLE) as u128 * (hi - lo + 1) as u128 {
                return false;
            }
            let (lo, hi) = (lo as $t, hi as $t);
            // 3-way partition, [0, a) below, [a, i) inside, [b, n) above
            // (branches: the inside keys are the predicted majority; a
            // branch-free split into a buffer was slower).
            let (mut a, mut i, mut b) = (0, 0, n);
            while i < b {
                let v = values[i];
                if v < lo {
                    values.swap(a, i);
                    a += 1;
                    i += 1;
                } else if v > hi {
                    b -= 1;
                    values.swap(i, b);
                } else {
                    i += 1;
                }
            }
            if 2 * (b - a) < n {
                return false;
            }
            exact_count(
                bits_of(&mut values[a..b]),
                $encode(lo as $uint),
                (hi as i128 - lo as i128 + 1) as usize,
                $encode,
                $decode,
            );
            <$t as DevourSort>::devour_sort_impl(&mut values[..a]);
            <$t as DevourSort>::devour_sort_impl(&mut values[b..]);
            true
        }

        /// Trial (feature `ab`, `AB_DENSE_PRE` = 1): whether `dense` can
        /// still accept this sample, read before sorting it. `dense` needs
        /// 3 / 4 of the sample inside a window narrower than `w`: then at
        /// most `SAMPLE / 4` keys lie outside, so at most `SAMPLE / 4` of
        /// the `SAMPLE / 2` pairs of neighbours hold one of them, and the
        /// other `SAMPLE / 4` pairs or more have both keys inside, less
        /// than `w` apart. Fewer close pairs: `dense` would refuse, and
        /// the sample need not be sorted.
        #[cfg(any(feature = "ab", test))]
        #[allow(dead_code)]
        pub(crate) fn dense_possible(n: usize, sample: &[$t; SAMPLE]) -> bool {
            let w = (RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) / 2) as u128;
            let (pairs, _) = sample.as_chunks::<2>();
            let close = pairs.iter().filter(|p| (p[0].abs_diff(p[1]) as u128) < w).count();
            4 * close >= SAMPLE
        }

        /// Trial (feature `ab`, `AB_DENSE_PRE` = 2): the same question
        /// answered by two selections. A window holding 3 / 4 of the
        /// sorted sample holds its keys of rank `SAMPLE / 4` to
        /// `3 * SAMPLE / 4 - 1`: their distance is below `w`.
        #[cfg(any(feature = "ab", test))]
        #[allow(dead_code)]
        pub(crate) fn dense_possible_quartiles(n: usize, sample: &[$t; SAMPLE]) -> bool {
            let w = (RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) / 2) as u128;
            let mut s = *sample;
            let (_, q1, above) = s.select_nth_unstable(SAMPLE / 4);
            let q1 = *q1;
            let (_, q3, _) = above.select_nth_unstable(SAMPLE / 2 - 2);
            (q3.abs_diff(q1) as u128) < w
        }
    };
}
