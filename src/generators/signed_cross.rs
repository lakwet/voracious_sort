//! Ordered shapes of both signs for the signed integers, appended to each
//! signed type's own list: the ordered generators of those lists hold
//! non-negative keys only (Asc, Almost Asc, Pipe Organ, Front, Middle) or
//! non-positive ones (Desc), while real series cross zero (deltas,
//! balances, offsets, temperatures). The keys are drawn from the whole
//! domain of the type, so each shape crosses zero.

use rand::RngExt;
use rayon::prelude::*;

macro_rules! signed_cross {
    ($t:ty, $name:ident) => {
        pub mod $name {
            use super::*;

            fn unif(size: usize) -> Vec<$t> {
                (0..size).into_par_iter().map(|_| crate::generators::rng().random::<$t>()).collect()
            }

            // Sorted keys of both signs.
            pub fn asc(size: usize) -> Vec<$t> {
                let mut v = unif(size);
                v.par_sort_unstable();
                v
            }

            // The same, decreasing.
            pub fn desc(size: usize) -> Vec<$t> {
                let mut v = asc(size);
                v.reverse();
                v
            }

            // Sorted, then the smallest key written again last.
            pub fn front(size: usize) -> Vec<$t> {
                let mut v = asc(size);
                if size > 1 {
                    v[size - 1] = v[0];
                }
                v
            }

            // Sorted, then the median key written again last.
            pub fn middle(size: usize) -> Vec<$t> {
                let mut v = asc(size);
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

            // Sorted, log2(n) pairs swapped.
            pub fn almost(size: usize) -> Vec<$t> { swapped(asc(size)) }

            // Decreasing, log2(n) pairs swapped.
            pub fn almost_desc(size: usize) -> Vec<$t> { swapped(desc(size)) }

            // Pipe organ: the even ranks rising, then the odd ranks falling.
            pub fn organ(size: usize) -> Vec<$t> {
                let s = asc(size);
                let mut v: Vec<$t> = s.iter().step_by(2).copied().collect();
                v.extend(s.iter().skip(1).step_by(2).rev());
                v
            }

            // Saw teeth of n / (0.9 log2 n) keys (as Asc Saw), each sorted
            // over both signs.
            pub fn saw(size: usize) -> Vec<$t> {
                let mut v = unif(size);
                let tooth = (size as f64 / ((size.max(2) as f64).log2() * 0.9)).max(1.0);
                v.chunks_mut(tooth as usize).for_each(|c| c.sort_unstable());
                v
            }

            // Sorted for 90 %, then random keys.
            pub fn asc_tail(size: usize) -> Vec<$t> {
                let mut v = asc(size * 9 / 10);
                v.extend(unif(size - v.len()));
                v
            }

            // Negatives only, sorted.
            pub fn asc_negative(size: usize) -> Vec<$t> {
                let mut v: Vec<$t> =
                    unif(size).iter().map(|&x| if x < 0 { x } else { !x }).collect();
                v.par_sort_unstable();
                v
            }

            pub fn generators() -> Vec<(&'static dyn Fn(usize) -> Vec<$t>, &'static str)> {
                vec![
                    (&asc, "-- Asc +-     :"),
                    (&desc, "-- Desc +-    :"),
                    (&front, "-- Front +-   :"),
                    (&middle, "-- Middle +-  :"),
                    (&almost, "-- Almost +-  :"),
                    (&almost_desc, "-- AlmDesc +- :"),
                    (&organ, "-- Organ +-   :"),
                    (&saw, "-- Saw +-     :"),
                    (&asc_tail, "-- AscTail +- :"),
                    (&asc_negative, "-- Asc -      :"),
                ]
            }
        }
    };
}

signed_cross!(i8, cross_i8);
signed_cross!(i16, cross_i16);
signed_cross!(i32, cross_i32);
signed_cross!(i64, cross_i64);
