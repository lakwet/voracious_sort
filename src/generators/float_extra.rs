//! Generators shared by f32 and f64, appended to each type's own list:
//! shapes missing from one or both lists (heavy tails, timestamps, values at
//! both ends, magnitudes spread over many exponents, signed zeros, missing
//! values (NaN), half precision converted up, random bit patterns, mixed
//! signs, infinities and subnormals).

use rand::RngExt;
use rand_distr::{Distribution, Pareto};
use rayon::prelude::*;

macro_rules! float_extra {
    ($t:ty, $bits:ty, $name:ident, $pareto_set:expr) => {
        pub mod $name {
            use super::*;

            fn pareto(size: usize, shape: f64) -> Vec<$t> {
                let p = Pareto::new(0.1, shape).unwrap();
                (0..size)
                    .into_par_iter()
                    .map(|_| p.sample(&mut crate::generators::rng()) as $t)
                    .collect()
            }

            // Heavy-tailed sizes, prices, populations.
            pub fn pareto_075(size: usize) -> Vec<$t> { pareto(size, 0.75) }

            pub fn pareto_100(size: usize) -> Vec<$t> { pareto(size, 1.0) }

            pub fn pareto_200(size: usize) -> Vec<$t> { pareto(size, 2.0) }

            pub fn pareto_150(size: usize) -> Vec<$t> { pareto(size, 1.5) }

            // Times in seconds with a fraction, increasing with jitter: Unix
            // times on f64; on f32, times since a start (an epoch of 1.7e9 s
            // has a resolution of 128 s in f32: small arrays held 1 or 2
            // values).
            pub fn timestamps(size: usize) -> Vec<$t> {
                let base = if std::mem::size_of::<$t>() == 4 { 0.0 } else { 1.7e9 };
                (0..size)
                    .into_par_iter()
                    .map(|i| {
                        (base + i as f64 * 0.01 + crate::generators::rng().random_range(0.0..0.05))
                            as $t
                    })
                    .collect()
            }

            // Values at both ends: half near -10^6, half near +10^6.
            pub fn bimodal(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|i| {
                        let v = 1e6 + crate::generators::rng().random_range(0.0..1000.0);
                        (if i % 2 == 0 { -v } else { v }) as $t
                    })
                    .collect()
            }

            // Signed magnitudes spread over 20 decades (10^-10 to 10^10).
            pub fn magnitudes(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut rng = crate::generators::rng();
                        let v = 10f64.powf(rng.random_range(-10.0..10.0));
                        (if rng.random::<bool>() { -v } else { v }) as $t
                    })
                    .collect()
            }

            // Sensor readings: 20 +- 5 with a 0.01 resolution.
            pub fn sensor(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        (crate::generators::rng().random_range(1500..2500) as f64 / 100.0) as $t
                    })
                    .collect()
            }

            // 90 % signed zeros (-0.0 and +0.0), 10 % random.
            pub fn zeros(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut rng = crate::generators::rng();
                        match rng.random_range(0..20) {
                            0 | 1 => rng.random_range(-1e3..1e3) as $t,
                            k if k % 2 == 0 => -0.0,
                            _ => 0.0,
                        }
                    })
                    .collect()
            }

            // Bits of the mantissa (23 / 52).
            const MANTISSA: u32 = <$t>::MANTISSA_DIGITS - 1;

            // Mixed signs, within +-10^6 (the base of the shapes below).
            fn signed_value(rng: &mut impl RngExt) -> $t { rng.random_range(-1e6..1e6) as $t }

            // Missing values: 5 % NaN (both signs, several payloads), the
            // rest within +-10^6 (data frames: Polars, Arrow).
            pub fn nan_5(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut rng = crate::generators::rng();
                        if rng.random_range(0..20) == 0 {
                            let nan = <$t>::from_bits(<$t>::NAN.to_bits() | rng.random_range(0..8));
                            if rng.random::<bool>() {
                                -nan
                            } else {
                                nan
                            }
                        } else {
                            signed_value(&mut rng)
                        }
                    })
                    .collect()
            }

            // Values within +-1000 kept to `kept` mantissa bits, the low ones
            // zero: half precision data converted up (ML weights, sensors).
            fn narrowed(size: usize, kept: u32) -> Vec<$t> {
                let mask: $bits = !((1 << (MANTISSA - kept)) - 1);
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let v: $t = crate::generators::rng().random_range(-1e3..1e3) as $t;
                        <$t>::from_bits(v.to_bits() & mask)
                    })
                    .collect()
            }

            // f16 converted up: 10 mantissa bits.
            pub fn f16_up(size: usize) -> Vec<$t> { narrowed(size, 10) }

            // bfloat16 converted up: 7 mantissa bits.
            pub fn bf16_up(size: usize) -> Vec<$t> { narrowed(size, 7) }

            // Random bit patterns: every sign, exponent and mantissa (NaN
            // patterns turned into finite values), every bit varies.
            pub fn bits(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let x = <$t>::from_bits(crate::generators::rng().random::<$bits>());
                        if x.is_nan() {
                            <$t>::from_bits(x.to_bits() & !(1 << (MANTISSA + 1)))
                        } else {
                            x
                        }
                    })
                    .collect()
            }

            // Uniform over [-1, 1): half the keys negative.
            pub fn unif_signed(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| crate::generators::rng().random_range(-1.0..1.0) as $t)
                    .collect()
            }

            // Edge values among ordinary ones: 5 % +-infinity, 5 %
            // subnormals (both signs), the rest within +-10^6.
            pub fn edges(size: usize) -> Vec<$t> {
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut rng = crate::generators::rng();
                        let negative = rng.random::<bool>();
                        let v = match rng.random_range(0..20) {
                            0 => <$t>::INFINITY,
                            1 => <$t>::from_bits(rng.random_range(1..(1 as $bits) << MANTISSA)),
                            _ => return signed_value(&mut rng),
                        };
                        if negative {
                            -v
                        } else {
                            v
                        }
                    })
                    .collect()
            }

            // Both signs, sorted in the float order: a series kept sorted
            // (deltas, temperatures, coordinates) sorted again. The raw bits
            // read as signed integers run the other way on the negatives.
            pub fn asc_signed(size: usize) -> Vec<$t> {
                let mut v = unif_signed(size);
                v.par_sort_unstable_by(|a, b| a.total_cmp(b));
                v
            }

            // The same in decreasing order.
            pub fn desc_signed(size: usize) -> Vec<$t> {
                let mut v = asc_signed(size);
                v.reverse();
                v
            }

            // Ordered series of both signs disturbed as the ordered
            // generators of the integers are: the raw bits read as signed
            // integers run the other way on the negatives, so each of these
            // is a descent then a rise there.

            // Sorted across zero, then the smallest key written again last.
            pub fn front_signed(size: usize) -> Vec<$t> {
                let mut v = asc_signed(size);
                if size > 1 {
                    v[size - 1] = v[0];
                }
                v
            }

            // Sorted across zero, then the median key written again last.
            pub fn middle_signed(size: usize) -> Vec<$t> {
                let mut v = asc_signed(size);
                if size > 1 {
                    v[size - 1] = v[size / 2];
                }
                v
            }

            /// `v` with log2(n) random pairs swapped (as Almost Asc).
            fn swapped(mut v: Vec<$t>) -> Vec<$t> {
                let n = v.len();
                let mut rng = crate::generators::rng();
                for _ in 0..(n.max(1).ilog2() as usize) {
                    v.swap(rng.random_range(0..n), rng.random_range(0..n));
                }
                v
            }

            // Sorted across zero, log2(n) pairs swapped.
            pub fn almost_signed(size: usize) -> Vec<$t> { swapped(asc_signed(size)) }

            // Reversed across zero, log2(n) pairs swapped.
            pub fn almost_desc_signed(size: usize) -> Vec<$t> { swapped(desc_signed(size)) }

            // Pipe organ across zero (twice): the even ranks rising, then the
            // odd ranks falling.
            pub fn organ_signed(size: usize) -> Vec<$t> {
                let s = asc_signed(size);
                let mut v: Vec<$t> = s.iter().step_by(2).copied().collect();
                v.extend(s.iter().skip(1).step_by(2).rev());
                v
            }

            // Saw teeth of n / (0.9 log2 n) keys (as Asc Saw), each tooth
            // sorted across zero.
            pub fn saw_signed(size: usize) -> Vec<$t> {
                let mut v = unif_signed(size);
                let tooth = (size as f64 / ((size.max(2) as f64).log2() * 0.9)).max(1.0);
                v.chunks_mut(tooth as usize).for_each(|c| c.sort_by(|a, b| a.total_cmp(b)));
                v
            }

            // Sorted across zero for 90 %, then random keys of both signs.
            pub fn asc_tail_signed(size: usize) -> Vec<$t> {
                let mut v = asc_signed(size * 9 / 10);
                v.extend(unif_signed(size - v.len()));
                v
            }

            // Negatives only, sorted (a series below zero: losses, depths).
            pub fn asc_negative(size: usize) -> Vec<$t> {
                let mut v: Vec<$t> =
                    unif_signed(size).iter().map(|x| -x.abs().max(<$t>::MIN_POSITIVE)).collect();
                v.sort_by(|a, b| a.total_cmp(b));
                v
            }

            // Two values of opposite signs, each spread over its 1000
            // nearest floats (bits + 0..1000), in random order: two tight
            // clusters, at both ends of the raw bits read as integers.
            pub fn bimodal_tight(size: usize) -> Vec<$t> {
                let mut rng = crate::generators::rng();
                let a = -(rng.random_range(1.0..1e6) as $t);
                let b = rng.random_range(1.0..1e6) as $t;
                (0..size)
                    .into_par_iter()
                    .map(|_| {
                        let mut r = crate::generators::rng();
                        let base = if r.random::<bool>() { a } else { b };
                        <$t>::from_bits(base.to_bits() + r.random_range(0..1000) as $bits)
                    })
                    .collect()
            }

            pub fn generators() -> Vec<(&'static dyn Fn(usize) -> Vec<$t>, &'static str)> {
                let mut v: Vec<(&'static dyn Fn(usize) -> Vec<$t>, &'static str)> = Vec::new();
                // The full Pareto set where the type's own list lacks it.
                if $pareto_set {
                    v.push((&pareto_075, "-- Pareto 0.75:"));
                    v.push((&pareto_100, "-- Pareto 1.00:"));
                    v.push((&pareto_200, "-- Pareto 2.00:"));
                }
                v.extend::<Vec<(&'static dyn Fn(usize) -> Vec<$t>, &'static str)>>(vec![
                    (&pareto_150, "-- Pareto 1.50:"),
                    (&timestamps, "-- Timestamps :"),
                    (&bimodal, "-- Bimodal    :"),
                    (&magnitudes, "-- Magnitudes :"),
                    (&sensor, "-- Sensor     :"),
                    (&zeros, "-- Zeros +-   :"),
                    (&nan_5, "-- NaN 5%     :"),
                    (&f16_up, "-- F16 up     :"),
                    (&bf16_up, "-- BF16 up    :"),
                    (&bits, "-- Unif bits  :"),
                    (&unif_signed, "-- Unif +-    :"),
                    (&asc_signed, "-- Asc +-     :"),
                    (&desc_signed, "-- Desc +-    :"),
                    (&front_signed, "-- Front +-   :"),
                    (&middle_signed, "-- Middle +-  :"),
                    (&almost_signed, "-- Almost +-  :"),
                    (&almost_desc_signed, "-- AlmDesc +- :"),
                    (&organ_signed, "-- Organ +-   :"),
                    (&saw_signed, "-- Saw +-     :"),
                    (&asc_tail_signed, "-- AscTail +- :"),
                    (&asc_negative, "-- Asc -      :"),
                    (&bimodal_tight, "-- Bimod tight:"),
                    (&edges, "-- Inf subn   :"),
                ]);
                v
            }
        }
    };
}

float_extra!(f32, u32, extra_f32, false);
float_extra!(f64, u64, extra_f64, true);
