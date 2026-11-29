//! Histograms of all the digits in one read of the keys. `at(t)` gives
//! digit `t` (a plain window in the library, see `digit.rs`).

macro_rules! lsd_histograms {
    ($uint:ty) => {
        /// Byte histograms of the `P` digits of the keys, on the stack, in
        /// 2 lanes (consecutive keys alternate, so that the near-constant
        /// top byte of floats does not chain every increment on one
        /// counter), for short arrays.
        #[inline(always)]
        pub(crate) fn hist_stack<C, const P: usize, const ENC: bool, D, F>(
            bits: &[$uint],
            at: F,
        ) -> [[C; 256]; P]
        where
            C: Counter,
            D: Digit<$uint>,
            F: Fn(usize) -> D + Copy,
        {
            let mut a = [[C::ZERO; 256]; P];
            let mut b = [[C::ZERO; 256]; P];
            let mut pairs = bits.chunks_exact(2);
            for pr in &mut pairs {
                let (x, y) = if ENC { (encode(pr[0]), encode(pr[1])) } else { (pr[0], pr[1]) };
                for t in 0..P {
                    a[t][at(t).get::<256>(x)] += C::ONE;
                    b[t][at(t).get::<256>(y)] += C::ONE;
                }
            }
            for &v in pairs.remainder() {
                let x = if ENC { encode(v) } else { v };
                for t in 0..P {
                    a[t][at(t).get::<256>(x)] += C::ONE;
                }
            }
            for t in 0..P {
                for d in 0..256 {
                    a[t][d] += b[t][d];
                }
            }
            a
        }

        /// Histograms of the `P` digits (`R` buckets) of the encoded keys,
        /// in `L` lanes (key `i` counted in lane `i % L`, so that
        /// consecutive keys sharing a digit do not wait on the same
        /// counter). Digits constant on 16 spread keys are counted by
        /// blocks of 8 keys sharing the digit.
        pub(crate) fn hist_const<C, const R: usize, const P: usize, const L: usize, const ENC: bool, D, F>(
            bits: &[$uint],
            at: F,
        ) -> Vec<[C; R]>
        where
            C: Counter,
            D: Digit<$uint>,
            F: Fn(usize) -> D + Copy,
        {
            let mut lanes = vec![[[C::ZERO; R]; P]; L];
            let diff = sample_diff::<ENC>(bits);
            let flat: [bool; P] = std::array::from_fn(|t| at(t).get::<R>(diff) == 0);
            if L <= 8 && 8 % L == 0 && flat.iter().any(|&f| f) {
                count_blocks::<C, R, P, L, ENC, D, F>(bits, at, flat, &mut lanes);
            } else {
                count_lanes::<C, R, P, L, ENC, D, F>(bits, at, &mut lanes);
            }
            sum_lanes(&lanes)
        }

        /// Bits varying among 16 spread keys (encoded), relative to the first.
        #[inline(always)]
        fn sample_diff<const ENC: bool>(bits: &[$uint]) -> $uint {
            let encode = |v: $uint| if ENC { encode(v) } else { v };
            let first = encode(bits[0]);
            bits.iter()
                .step_by((bits.len() / 16).max(1))
                .take(16)
                .fold(0, |acc: $uint, &v| acc | (encode(v) ^ first))
        }

        /// Counts by blocks of 8 keys: on a `flat` digit, a block sharing it
        /// adds 8 at once (instead of 8 increments waiting on each other);
        /// the other digits key by key. Inlined into `hist_const`: as a
        /// separate function the LSD was 1.3-1.4x slower on keys with a
        /// constant digit (Normale 16, EightDup, Surface 5k-1M).
        #[inline(always)]
        fn count_blocks<C, const R: usize, const P: usize, const L: usize, const ENC: bool, D, F>(
            bits: &[$uint],
            at: F,
            flat: [bool; P],
            lanes: &mut Vec<[[C; R]; P]>,
        ) where
            C: Counter,
            D: Digit<$uint>,
            F: Fn(usize) -> D + Copy,
        {
            let encode = |v: $uint| if ENC { encode(v) } else { v };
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
                    let d: [usize; 8] = std::array::from_fn(|i| at(t).get::<R>(keys[i]));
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
                    lanes[0][t][at(t).get::<R>(key)] += C::ONE;
                }
            }
        }

        /// Counts key by key, key `i` in lane `i % L`.
        #[inline(never)]
        fn count_lanes<C, const R: usize, const P: usize, const L: usize, const ENC: bool, D, F>(
            bits: &[$uint],
            at: F,
            lanes: &mut Vec<[[C; R]; P]>,
        ) where
            C: Counter,
            D: Digit<$uint>,
            F: Fn(usize) -> D + Copy,
        {
            let encode = |v: $uint| if ENC { encode(v) } else { v };
            let mut chunks = bits.chunks_exact(L);
            for chunk in &mut chunks {
                for l in 0..L {
                    let key = encode(chunk[l]);
                    let table = &mut lanes[l];
                    for t in 0..P {
                        table[t][at(t).get::<R>(key)] += C::ONE;
                    }
                }
            }
            for &value in chunks.remainder() {
                let key = encode(value);
                for t in 0..P {
                    lanes[0][t][at(t).get::<R>(key)] += C::ONE;
                }
            }
        }

        /// The lanes summed: one table per digit.
        #[inline(always)]
        fn sum_lanes<C: Counter, const R: usize, const P: usize>(lanes: &[[[C; R]; P]]) -> Vec<[C; R]> {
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

