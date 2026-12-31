//! Dev only (feature `ab`): gargantua on arrays as large as the memory holds, no
//! copy kept: the keys made again in place before each sort, the result
//! checked by its order and the keys' sums (added, and mixed then added).
//!
//! Env: T=u32|u64 (default u64); SIZES (keys, comma-separated); THREADS;
//! VARIANT (gargantua's letters); REPS (3); SHAPES=uniform,few,sorted,bimodal,expo,clusters;
//! PEEKA=1 (`voracious_mt()` with a low memory too). Output: a line per cell, each round's ns
//! per key.

use rayon::prelude::*;
use std::time::Instant;
use voracious_radix_sort::Voracious;

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn numbers(k: &str, d: &str) -> Vec<usize> {
    env(k, d).split(',').map(|x| x.trim().parse().unwrap()).collect()
}

fn mix(i: u64) -> u64 {
    let z = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Key i of a shape, its first bits those that vary.
fn key(shape: &str, i: u64, n: u64) -> u64 {
    match shape {
        "few" => mix(mix(i) % 1000),
        "sorted" => i * (u64::MAX / n),
        // Half the keys near zero, half near the top (48 bits of them vary).
        "bimodal" => {
            if i & 1 == 0 {
                mix(i) >> 16
            } else {
                !(mix(i) >> 16)
            }
        },
        // Every magnitude: a random number of leading zeros.
        "expo" => mix(i) >> (mix(i ^ 0x5555_5555) % 48),
        // n / 200 clusters on the top 22 bits, the keys of one spread on the bits under.
        "clusters" => mix(i % (n / 200 + 1)) >> 42 << 42 | mix(i) >> 22,
        _ => mix(i),
    }
}

/// The keys' sum, and that of their mixed bits: equal before and after a sort
/// that loses none.
fn sums<T: Copy + Into<u64> + Sync>(keys: &[T]) -> (u64, u64) {
    let add = |a: (u64, u64), b: (u64, u64)| (a.0.wrapping_add(b.0), a.1.wrapping_add(b.1));
    let part = |keys: &[T]| keys.iter().fold((0, 0), |s, &k| add(s, (k.into(), mix(k.into()))));
    keys.par_chunks(1 << 20).map(part).reduce(|| (0, 0), add)
}

fn run<T: Copy + Ord + Default + Send + Sync + Into<u64>>(
    name: &str,
    from: fn(u64) -> T,
    garg: fn(&str, &mut [T], usize) -> bool,
    mt: fn(&mut [T], usize),
) {
    let v = env("VARIANT", "a24slmgbonewA");
    for n in numbers("SIZES", "100000000") {
        let mut keys = vec![T::default(); n];
        for shape in env("SHAPES", "uniform").split(',') {
            for t in numbers("THREADS", "8") {
                for peeka in 0..=numbers("PEEKA", "0")[0] {
                    let mut ns = Vec::new();
                    for _ in 0..numbers("REPS", "3")[0] {
                        let fill = |(at, part): (usize, &mut [T])| {
                            for (i, k) in part.iter_mut().enumerate() {
                                *k = from(key(shape, (at << 20 | i) as u64, n as u64));
                            }
                        };
                        keys.par_chunks_mut(1 << 20).enumerate().for_each(fill);
                        let before = sums(&keys);
                        let clock = Instant::now();
                        if peeka == 1 {
                            mt(&mut keys, t)
                        } else {
                            assert!(garg(&v, &mut keys, t))
                        }
                        ns.push(format!("{:.2}", clock.elapsed().as_nanos() as f64 / n as f64));
                        assert!(
                            keys.is_sorted() && sums(&keys) == before,
                            "{} {} {} t{}",
                            name,
                            n,
                            shape,
                            t
                        );
                    }
                    let who = ["garg", "peeka"][peeka];
                    println!("{name} {n} t{t} {shape} {who} {}", ns.join(" "));
                }
            }
        }
    }
}

fn main() {
    use voracious_radix_sort::{ab_gargantua_mt_u32, ab_gargantua_mt_u64};
    if env("T", "u64") == "u32" {
        run(
            "u32",
            |x| (x >> 32) as u32,
            ab_gargantua_mt_u32,
            |a, t| a.voracious_mt().threads(t).low_memory(true).sort(),
        );
    } else {
        run(
            "u64",
            |x| x,
            ab_gargantua_mt_u64,
            |a, t| a.voracious_mt().threads(t).low_memory(true).sort(),
        );
    }
}
