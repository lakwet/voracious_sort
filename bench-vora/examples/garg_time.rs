//! Dev only (feature `ab`): gargantua's variants, time in full and without the un-scramble (the
//! part the page remapping is meant to remove), next to the crate's LSD, `voracious()` and
//! `sort_unstable`. Cold: a fresh copy of the input for each sort (outside the timer), the
//! columns interleaved within each round, median of `REPS` rounds (default 3). Each result
//! checked against `sort_unstable` (`CHECK=order`: only its order, for smoke tests). Stops
//! before the next cell if a file `STOP_GARG` exists in
//! the working directory.
//!
//! Env: `SIZES` (keys, comma-separated, default 10M,100M for u32 and 10M,50M for u64), `T` (u32,
//! u64, both), `VARIANTS` (gargantua variants, `ab_gargantua_cfg_u32` names, default
//! u,a,a2,a24,u2), `SHAPES` (uniform: random keys; runs16: each random key 16 times in a
//! row; rr16: random keys whose low byte is 16 i mod 256, a round-robin over 16 buckets; default
//! all three), `OTHERS` (1: also the LSD, voracious(), sort_unstable; default 1).
//!
//! `MT=1`: the multithread version instead, uniform keys (`SIZES` default 100M for u32, 50M for
//! u64), on each of `THREADS` (default 1,2,4,6,8,12) for each of `VARIANTS` (default a24,a24sl);
//! next to voracious(), voracious_mt() and rayon's par_sort_unstable on as many threads.

use rayon::prelude::*;
use std::time::Instant;
use voracious_radix_sort::Voracious;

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

/// The input of shape `shape`, n keys from 64-bit draws.
fn input<T>(shape: &str, n: usize, from: fn(u64) -> T) -> Vec<T> {
    let mut s = n as u64;
    match shape {
        "uniform" => (0..n).map(|_| from(rng(&mut s))).collect(),
        "runs16" => {
            let mut x = 0;
            (0..n)
                .map(|i| {
                    if i % 16 == 0 {
                        x = rng(&mut s)
                    }
                    from(x)
                })
                .collect()
        },
        "rr16" => (0..n).map(|i| from(rng(&mut s) & !0xFF | (16 * i as u64 % 256))).collect(),
        // Typhoon's "normal" (D4): mean of the 32-bit range, deviation a third of it (Box-Muller),
        // rounded and clamped to 32 bits; for u64 keys the same value in the high half.
        "normal" => (0..n)
            .map(|_| {
                let u1 = ((rng(&mut s) >> 11) as f64 + 1.0) / (1u64 << 53) as f64;
                let u2 = (rng(&mut s) >> 11) as f64 / (1u64 << 53) as f64;
                let z = (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos();
                let mu = (u32::MAX >> 1) as f64;
                let v = (mu + z * mu / 3.0).round().clamp(0.0, u32::MAX as f64) as u64;
                from(if std::mem::size_of::<T>() == 8 { v << 32 } else { v })
            })
            .collect(),
        _ => panic!("unknown shape {}", shape),
    }
}

/// A fresh copy of `input` and where it starts in its buffer: as the allocator places it, or
/// `OFF` bytes past a 64-byte line (a multiple of the key's size).
fn copy_at<T: Copy>(input: &[T]) -> (Vec<T>, usize) {
    let off = env("OFF", "");
    if off.is_empty() {
        return (input.to_vec(), 0);
    }
    let off: usize = off.parse().unwrap();
    let mut buf = Vec::with_capacity(input.len() + 128 / size_of::<T>());
    let at = (buf.as_ptr() as usize).wrapping_neg() % 64 + off;
    buf.resize(at / size_of::<T>(), input[0]);
    buf.extend_from_slice(input);
    (buf, at / size_of::<T>())
}

/// A column: its name, the sort, whether it is gargantua (un-scramble timed).
type Column<'a, T> = (String, Box<dyn Fn(&mut [T]) + 'a>, bool);

/// The columns' order in round `r`, drawn anew each time: a multithread sort just after
/// single-thread ones finds the other cores asleep (up to twice slower on the Snapdragon X), so
/// no column may keep that place.
fn order(columns: usize, r: usize) -> Vec<usize> {
    let mut s = r as u64;
    let mut order: Vec<usize> = (0..columns).collect();
    for i in (1..columns).rev() {
        order.swap(i, (rng(&mut s) % (i as u64 + 1)) as usize);
    }
    order
}

/// Times every column on fresh copies of `input`, interleaved within each of `reps` rounds
/// (`order`), after `REST` ms of sleep (default 0; the cores asleep for every column), checks
/// each result; prints the median ns per key (and without the un-scramble).
fn cell<T: Copy + Ord>(label: &str, input: &[T], reps: usize, cols: &[Column<'_, T>]) {
    // `CHECK=full` (default): each result against `sort_unstable`; `order`: only the order of
    // successive keys (smoke tests: no reference sort per cell; the full check in the batch
    // measure).
    let full = env("CHECK", "full") == "full";
    let mut want = Vec::new();
    if full {
        want = input.to_vec();
        want.sort_unstable();
    }
    let n = input.len() as f64;
    let mut all = vec![Vec::new(); cols.len()];
    let mut core = vec![Vec::new(); cols.len()];
    let rest = std::time::Duration::from_millis(env("REST", "0").parse().unwrap());
    for r in 0..reps {
        for c in order(cols.len(), r) {
            let (_, f, garg) = &cols[c];
            let (mut buf, at) = copy_at(input);
            let a = &mut buf[at..];
            if !rest.is_zero() {
                std::thread::sleep(rest);
            }
            let t = Instant::now();
            f(a);
            let ns = t.elapsed().as_nanos() as f64;
            if full {
                assert!(a == &want[..], "wrong result: {label} {}", cols[c].0);
            } else {
                assert!(a.is_sorted(), "unsorted result: {label} {}", cols[c].0);
            }
            let un = voracious_radix_sort::ab_gargantua_unscramble_ns() as f64;
            let un = if *garg { un } else { 0.0 };
            all[c].push(ns / n);
            core[c].push((ns - un) / n);
        }
    }
    for (c, (name, _, garg)) in cols.iter().enumerate() {
        let (a, k) = (median(all[c].clone()), median(core[c].clone()));
        if *garg {
            println!("{label} {name:>14} {a:6.2} (without un-scramble {k:6.2}) ns/key");
        } else {
            println!("{label} {name:>14} {a:6.2} ns/key");
        }
    }
}

fn stop() -> bool {
    let s = std::path::Path::new("STOP_GARG").exists();
    if s {
        println!("STOP_GARG found: stopping");
    }
    s
}

fn run<T: Copy + Ord>(
    name: &str,
    sizes: &str,
    reps: usize,
    from: fn(u64) -> T,
    garg: fn(&str, &mut [T]) -> bool,
    lsd: fn(&mut [T]),
    vora: fn(&mut [T]),
) {
    let variants = env("VARIANTS", "u,a,a2,a24,u2");
    let others = env("OTHERS", "1") == "1";
    for n in sizes.split(',').map(|s| s.trim().replace('M', "000000").parse::<usize>().unwrap()) {
        for shape in env("SHAPES", "uniform,runs16,rr16").split(',') {
            if stop() {
                std::process::exit(0);
            }
            let mut cols: Vec<Column<'_, T>> = Vec::new();
            for v in variants.split(',').map(str::trim) {
                let v = v.to_string();
                let vc = v.clone();
                cols.push((format!("garg {v}"), Box::new(move |a| assert!(garg(&vc, a))), true));
            }
            if others {
                cols.push(("lsd".into(), Box::new(lsd), false));
                cols.push(("voracious".into(), Box::new(vora), false));
                let std_sort = |a: &mut [T]| a.sort_unstable();
                cols.push(("sort_unstable".into(), Box::new(std_sort), false));
            }
            let label = format!("{name} {n:>9} {shape:>7}");
            cell(&label, &input(shape, n, from), reps, &cols);
        }
    }
}

/// Keys of `SIZES` (with an M suffix for millions).
fn sizes(list: &str) -> Vec<usize> {
    list.split(',').map(|s| s.trim().replace('M', "000000").parse::<usize>().unwrap()).collect()
}

/// The multithread mode (`MT=1`), uniform keys or the shapes of `SHAPES`.
fn run_mt<T: Copy + Ord + Send>(
    name: &str,
    list: &str,
    reps: usize,
    from: fn(u64) -> T,
    garg: fn(&str, &mut [T], usize) -> bool,
    vora: fn(&mut [T]),
    vora_mt: fn(&mut [T], usize),
) {
    let variants = env("VARIANTS", "a24,a24sl");
    let threads: Vec<usize> =
        env("THREADS", "1,2,4,6,8,12").split(',').map(|t| t.trim().parse().unwrap()).collect();
    for n in sizes(list) {
        if stop() {
            std::process::exit(0);
        }
        let mut cols: Vec<Column<'_, T>> = Vec::new();
        cols.push(("voracious".into(), Box::new(vora), false));
        for &t in &threads {
            for v in variants.split(',').map(str::trim) {
                let col = format!("t{t:<2} {v}");
                let v = v.to_string();
                let f = move |a: &mut [T]| assert!(garg(&v, a, t));
                cols.push((col, Box::new(f), true));
            }
            cols.push((format!("t{t:<2} vora_mt"), Box::new(move |a| vora_mt(a, t)), false));
            let pool = rayon::ThreadPoolBuilder::new().num_threads(t).build().unwrap();
            let ray = move |a: &mut [T]| pool.install(|| a.par_sort_unstable());
            cols.push((format!("t{t:<2} rayon"), Box::new(ray), false));
        }
        for shape in env("SHAPES", "uniform").split(',') {
            cell(&format!("{name} {n:>9} {shape}"), &input(shape, n, from), reps, &cols);
        }
    }
}

fn main() {
    let reps: usize = env("REPS", "3").parse().unwrap();
    let t = env("T", "both");
    if env("MT", "0") == "1" {
        if t == "u32" || t == "both" {
            run_mt::<u32>(
                "u32",
                &env("SIZES", "100M"),
                reps,
                |x| x as u32,
                voracious_radix_sort::ab_gargantua_mt_u32,
                |a| a.voracious().sort(),
                |a, t| a.voracious_mt().threads(t).low_memory(true).sort(),
            );
        }
        if t == "u64" || t == "both" {
            run_mt::<u64>(
                "u64",
                &env("SIZES", "50M"),
                reps,
                |x| x,
                voracious_radix_sort::ab_gargantua_mt_u64,
                |a| a.voracious().sort(),
                |a, t| a.voracious_mt().threads(t).low_memory(true).sort(),
            );
        }
        return;
    }
    if t == "u32" || t == "both" {
        run::<u32>(
            "u32",
            &env("SIZES", "10M,100M"),
            reps,
            |x| x as u32,
            voracious_radix_sort::ab_gargantua_cfg_u32,
            voracious_radix_sort::ab_u32_lsd,
            |a| a.voracious().sort(),
        );
    }
    if t == "u64" || t == "both" {
        run::<u64>(
            "u64",
            &env("SIZES", "10M,50M"),
            reps,
            |x| x,
            voracious_radix_sort::ab_gargantua_cfg_u64,
            |a| voracious_radix_sort::ab_u64_engine("lsd", a),
            |a| a.voracious().sort(),
        );
    }
}
