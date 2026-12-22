//! Dev only (feature `ab`): gargantua multithread on every distribution of
//! the generators, next to `voracious_mt_sort` (`mt`) and the single-thread
//! sort (`one`).
//!
//! Env: T=u32|u64 (default u32); SIZES (keys, comma-separated); THREADS;
//! VARIANTS (gargantua's letters); REPS (5); GENS=a,b (only these, names as
//! printed); ONE=0 (no single-thread column); CHECK=full (each result
//! against `sort_unstable`; default: the order of successive keys).
//! Each sort on a fresh copy made outside the timer, the columns in a new
//! random order every round. Output: one line per cell, `column=ns` per key
//! (median).

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

use std::time::Instant;
use voracious_radix_sort::RadixSort;

type Gens<T> = Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>;
type Column<T> = (String, Box<dyn Fn(&mut [T])>);

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn numbers(k: &str, d: &str) -> Vec<usize> {
    env(k, d).split(',').map(|x| x.trim().parse().unwrap()).collect()
}

fn rng(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Random keys in `k` sorted runs of about n / k keys each.
fn sorted_runs<T: Ord>(n: usize, k: usize, key: fn(u64) -> T) -> Vec<T> {
    let mut s = k as u64;
    let mut keys: Vec<T> = (0..n).map(|_| key(rng(&mut s))).collect();
    keys.chunks_mut(n.div_ceil(k).max(1)).for_each(|run| run.sort_unstable());
    keys
}

/// Random keys of `bits` bits, over a constant that is no power of two.
fn narrow<T>(n: usize, bits: u32, key: fn(u64) -> T) -> Vec<T> {
    let mut s = u64::from(bits);
    (0..n).map(|_| key(1_000_003 + (rng(&mut s) >> (64 - bits)))).collect()
}

/// One value for all keys but one in `rare`, those random.
fn mostly<T>(n: usize, rare: u64, key: fn(u64) -> T) -> Vec<T> {
    let mut s = rare;
    (0..n).map(|_| match rng(&mut s) {
        r if r % rare == 0 => key(rng(&mut s)),
        _ => key(0x7654_3210_7654_3210),
    }).collect()
}

/// The columns' order of a round (a multithread sort just after a
/// single-thread one finds the cores asleep: no column keeps that place).
fn order(columns: usize, s: &mut u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..columns).collect();
    for i in (1..columns).rev() {
        order.swap(i, (rng(s) % (i as u64 + 1)) as usize);
    }
    order
}

fn name_of(title: &str) -> String {
    title.trim_start_matches("--").trim().trim_end_matches(':').trim().replace(' ', "_")
}

/// The median ns per key of each column on fresh copies of `input`.
fn cell<T: Copy + Ord>(input: &[T], cols: &[Column<T>], reps: usize, s: &mut u64) -> Vec<f64> {
    let mut want = Vec::new();
    if env("CHECK", "order") == "full" {
        want = input.to_vec();
        want.sort_unstable();
    }
    let mut ns = vec![Vec::new(); cols.len()];
    for _ in 0..reps {
        for c in order(cols.len(), s) {
            let mut a = input.to_vec();
            let t = Instant::now();
            cols[c].1(&mut a);
            ns[c].push(t.elapsed().as_nanos() as f64 / input.len() as f64);
            assert!(a.is_sorted() && (want.is_empty() || a == want), "wrong: {}", cols[c].0);
        }
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    ns.into_iter().map(median).collect()
}

fn run<T: Copy + Ord + 'static>(name: &str, gens: Gens<T>,
    garg: fn(&str, &mut [T], usize, bool) -> bool, mt: fn(&mut [T], usize), one: fn(&mut [T])) {
    let (reps, only) = (numbers("REPS", "5")[0], env("GENS", ""));
    // A name of no generator would be left out without a word.
    for wanted in only.split(',').filter(|g| !g.is_empty()) {
        if !gens.iter().any(|(_, t)| name_of(t) == wanted) {
            println!("# {name}: no generator {wanted}");
        }
    }
    let mut s = 1;
    for n in numbers("SIZES", "1000000,10000000") {
        for (gen, title) in &gens {
            let title = name_of(title);
            if !only.is_empty() && !only.split(',').any(|g| g == title) {
                continue;
            }
            let input = gen(n);
            for t in numbers("THREADS", "8") {
                let mut cols: Vec<Column<T>> = Vec::new();
                for v in env("VARIANTS", "a24slmgbonew").split(',').map(String::from) {
                    let sort = move |a: &mut [T]| assert!(garg(&v, a, t, true));
                    cols.push((format!("garg{}", cols.len()), Box::new(sort)));
                }
                cols.push(("mt".into(), Box::new(move |a| mt(a, t))));
                if env("ONE", "1") == "1" {
                    cols.push(("one".into(), Box::new(one)));
                }
                let ns = cell(&input, &cols, reps, &mut s);
                print!("{name} {n} t{t} {title}");
                cols.iter().zip(ns).for_each(|((c, _), x)| print!(" {c}={x:.2}"));
                println!();
            }
        }
    }
}

fn main() {
    use voracious_radix_sort::{ab_gargantua_mt_u32, ab_gargantua_mt_u64};
    if env("T", "u32") == "u32" {
        let mut gens = generators::unsigned_u32::generators_u32();
        gens.extend(generators::int_extra::extra_u32::generators());
        gens.push((&|n| sorted_runs(n, 2, |x| x as u32), "2_runs"));
        gens.push((&|n| sorted_runs(n, 4, |x| x as u32), "4_runs"));
        gens.push((&|n| sorted_runs(n, 16, |x| x as u32), "16_runs"));
        gens.push((&|n| sorted_runs(n, 32, |x| x as u32), "32_runs"));
        gens.push((&|n| narrow(n, 16, |x| x as u32), "16_bits"));
        gens.push((&|n| narrow(n, 20, |x| x as u32), "20_bits"));
        gens.push((&|n| narrow(n, 24, |x| x as u32), "24_bits"));
        gens.push((&|n| mostly(n, 2, |x| x as u32), "One_in_2"));
        gens.push((&|n| mostly(n, 10, |x| x as u32), "One_in_10"));
        gens.push((&|n| mostly(n, 20, |x| x as u32), "One_in_20"));
        gens.push((&|n| mostly(n, 40, |x| x as u32), "One_in_40"));
        gens.push((&|n| mostly(n, 200, |x| x as u32), "One_in_200"));
        run("u32", gens, ab_gargantua_mt_u32, |a, t| a.voracious_mt_sort(t), |a| a.voracious_sort());
    } else {
        let mut gens = generators::unsigned_u64::generators_u64();
        gens.extend(generators::int_extra::extra_u64::generators());
        gens.extend(generators::wide64_extra::generators_u64());
        gens.push((&|n| sorted_runs(n, 2, |x| x), "2_runs"));
        gens.push((&|n| sorted_runs(n, 4, |x| x), "4_runs"));
        gens.push((&|n| sorted_runs(n, 16, |x| x), "16_runs"));
        gens.push((&|n| sorted_runs(n, 32, |x| x), "32_runs"));
        gens.push((&|n| narrow(n, 16, |x| x), "16_bits"));
        gens.push((&|n| narrow(n, 20, |x| x), "20_bits"));
        gens.push((&|n| narrow(n, 24, |x| x), "24_bits"));
        gens.push((&|n| mostly(n, 2, |x| x), "One_in_2"));
        gens.push((&|n| mostly(n, 10, |x| x), "One_in_10"));
        gens.push((&|n| mostly(n, 20, |x| x), "One_in_20"));
        gens.push((&|n| mostly(n, 40, |x| x), "One_in_40"));
        gens.push((&|n| mostly(n, 200, |x| x), "One_in_200"));
        run("u64", gens, ab_gargantua_mt_u64, |a, t| a.voracious_mt_sort(t), |a| a.voracious_sort());
    }
}
