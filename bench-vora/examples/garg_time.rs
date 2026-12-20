//! Dev only (feature `ab`): gargantua's time in full and without its un-scramble (the part the
//! page remapping is meant to remove), next to the crate's LSD, `voracious_sort` and
//! `sort_unstable`. Cold: a fresh copy of the input for each sort (outside the timer), uniform
//! keys, median of `REPS` (default 3). Each result checked against `sort_unstable`. Env: `SIZES`
//! (keys, comma-separated, default 10M,100M for u32 and 10M,50M for u64), `T` (u32, u64, both).

use std::time::Instant;
use voracious_radix_sort::RadixSort;

fn rng(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Times `f` on fresh copies of `input`, checks each result; returns the median ns per key and,
/// for gargantua, the median ns per key without the un-scramble.
fn time<T: Copy + Ord>(input: &[T], want: &[T], reps: usize, garg: bool, f: &dyn Fn(&mut [T]))
-> (f64, f64) {
    let n = input.len() as f64;
    let (mut all, mut core) = (Vec::new(), Vec::new());
    for _ in 0..reps {
        let mut a = input.to_vec();
        let t = Instant::now();
        f(&mut a);
        let ns = t.elapsed().as_nanos() as f64;
        assert!(a == want, "wrong result");
        all.push(ns / n);
        let un = if garg { voracious_radix_sort::ab_gargantua_unscramble_ns() as f64 } else { 0.0 };
        core.push((ns - un) / n);
    }
    (median(all), median(core))
}

fn run<T: Copy + Ord + std::fmt::Debug>(name: &str, sizes: &str, reps: usize, from: fn(u64) -> T,
    garg: fn(&mut [T]), lsd: fn(&mut [T]), vora: fn(&mut [T])) {
    for n in sizes.split(',').map(|s| s.trim().replace('M', "000000").parse::<usize>().unwrap()) {
        let mut s = n as u64;
        let input: Vec<T> = (0..n).map(|_| from(rng(&mut s))).collect();
        let mut want = input.clone();
        want.sort_unstable();
        let (g, gc) = time(&input, &want, reps, true, &|a| garg(a));
        let (l, _) = time(&input, &want, reps, false, &|a| lsd(a));
        let (v, _) = time(&input, &want, reps, false, &|a| vora(a));
        let (u, _) = time(&input, &want, reps, false, &|a| a.sort_unstable());
        println!("{name} {n}: gargantua {g:.2} (without un-scramble {gc:.2}, un-scramble {:.2}) \
                  | lsd {l:.2} | voracious_sort {v:.2} | sort_unstable {u:.2} ns/key",
                 g - gc);
    }
}

fn main() {
    let reps: usize = env("REPS", "3").parse().unwrap();
    let t = env("T", "both");
    if t == "u32" || t == "both" {
        run::<u32>("u32", &env("SIZES", "10M,100M"), reps, |x| x as u32,
                   voracious_radix_sort::ab_gargantua_u32, voracious_radix_sort::ab_u32_lsd,
                   |a| a.voracious_sort());
    }
    if t == "u64" || t == "both" {
        run::<u64>("u64", &env("SIZES", "10M,50M"), reps, |x| x,
                   voracious_radix_sort::ab_gargantua_u64,
                   |a| voracious_radix_sort::ab_u64_engine("lsd", a),
                   |a| a.voracious_sort());
    }
}
