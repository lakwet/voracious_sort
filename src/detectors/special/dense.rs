//! Dense range with outliers: a 3-way partition, the inside counted.

macro_rules! int_dense {
    ($t:ty, $uint:ty, $encode:expr, $decode:expr) => {
        /// Most keys in a narrow range, a minority spread (text with a
        /// few rare characters, sparse data, sensors with outliers): when
        /// 3 / 4 of the sample fit in a window of half the counting
        /// limit, a 3-way partition (below / inside / above), the inside
        /// counted, the two minorities sorted recursively: nothing to
        /// merge. Tried after the few-values count (cheaper when it
        /// applies). Other spread keys confirm the window before a key moves
        /// (`confirmed`): a sample that was misled costs that question, not a
        /// partition. Gives up (array permuted, unsorted) when less than
        /// half the keys fall inside all the same.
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
            let span = (hi as $uint).wrapping_sub(lo as $uint);
            if !confirmed(values, lo as $uint, span) {
                unmislead(values);
                return false;
            }
            let (a, b) = apart(values, lo, hi);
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

        /// 3-way partition: `values` below `lo` in [0, a), above `hi` in [b, n), the others
        /// between (branches: the inside keys are the predicted majority; a branch-free
        /// split into a buffer was slower). A function of its own: what `dense` does before
        /// does not change its loop.
        #[inline(never)]
        fn apart(values: &mut [$t], lo: $t, hi: $t) -> (usize, usize) {
            let (mut a, mut i, mut b) = (0, 0, values.len());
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
            (a, b)
        }

        /// The keys of a sample that misled change places with others, so that the next
        /// questions asked at the same positions get other answers. Without it the prefix of
        /// the DLSD, asked there too, took digits for keys closer than they are (i64, 20 000
        /// keys made for it, Ryzen 9 3950X: 13.8 ns per key against 6.5 at random).
        fn unmislead(values: &mut [$t]) {
            // The first of the spread positions that nothing asks: more than the largest
            // sample, the 1024 keys of `confirmed` after these.
            const OTHERS: usize = 1 << 11;
            let n = values.len();
            for i in 0..SAMPLE {
                let (asked, other) = (spread_at(i, n), spread_at(OTHERS + i, n));
                values.swap(asked, other);
            }
        }

        /// Whether half of other spread keys at least lie in `[lo, lo + span]` (wrapping
        /// difference: signed keys too), the window that the sample saw. One key in 32 is
        /// read, so that the question costs little next to the partition it may save, from
        /// 128 keys (the share inside known within a tenth) to 1024 (within 3 %: more
        /// would not change the answer).
        #[inline(never)]
        pub(crate) fn confirmed(values: &[$t], lo: $uint, span: $uint) -> bool {
            let n = values.len();
            let asked = (n / 32).clamp(128, 1024);
            // The positions after those of the sample, until half of them have the same answer.
            let (mut inside, mut read) = (0, 0);
            while 2 * inside < asked && 2 * (read - inside) <= asked {
                let next = (read + SAMPLE).min(asked);
                inside += (SAMPLE + read..SAMPLE + next)
                    .map(|i| values[spread_at(i, n)] as $uint)
                    .filter(|k| k.wrapping_sub(lo) <= span)
                    .count();
                read = next;
            }
            2 * inside >= asked
        }

        /// Whether `dense` can still accept this sample, read before
        /// sorting it (an exact refusal: it says no only where `dense`
        /// would). `dense` needs 3 / 4 of the sample inside a window
        /// narrower than `w`: then at most `SAMPLE / 4` keys lie outside,
        /// so at most `SAMPLE / 4` of the `SAMPLE / 2` pairs of neighbours
        /// hold one of them, and the other `SAMPLE / 4` pairs or more have
        /// both keys inside, less than `w` apart. Fewer close pairs:
        /// `dense` would refuse, and the sample need not be sorted for it
        /// (sorting it costs 385 ns on a Snapdragon X, this test 4; the
        /// same question asked of the two quartiles, by two selections,
        /// cost as much as the sort).
        pub(crate) fn dense_possible(n: usize, sample: &[$t; SAMPLE]) -> bool {
            let w = (RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) / 2) as u128;
            let (pairs, _) = sample.as_chunks::<2>();
            let close = pairs.iter().filter(|p| (p[0].abs_diff(p[1]) as u128) < w).count();
            4 * close >= SAMPLE
        }
    };
}
