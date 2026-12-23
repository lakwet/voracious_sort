//! Dev only (feature `ab`): gargantua multithread on every distribution of
//! the generators, next to `voracious_mt_sort` (`mt`) and the single-thread
//! sort (`one`).
//!
//! Env: T=a primitive type (default u32); SIZES (keys, comma-separated); THREADS;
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

/// The keys' order (the floats': `total_cmp`).
trait Ordered: Copy + PartialEq + PartialOrd + 'static {
    fn order(&self, other: &Self) -> std::cmp::Ordering;
}
macro_rules! ordered {
    ($cmp:ident: $($t:ty),*) => {$(
        impl Ordered for $t {
            fn order(&self, other: &Self) -> std::cmp::Ordering { self.$cmp(other) }
        }
    )*};
}
ordered!(cmp: u8, i8, u16, i16, u32, i32, u64, i64, bool, char);
ordered!(total_cmp: f32, f64);

fn same<T: Ordered>(a: &[T], b: &[T]) -> bool { a.iter().zip(b).all(|(x, y)| x.order(y).is_eq()) }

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
fn sorted_runs<T: Ordered>(n: usize, k: usize, key: fn(u64) -> T) -> Vec<T> {
    let mut s = k as u64;
    let mut keys: Vec<T> = (0..n).map(|_| key(rng(&mut s))).collect();
    keys.chunks_mut(n.div_ceil(k).max(1)).for_each(|run| run.sort_unstable_by(T::order));
    keys
}

/// Random keys of `bits` bits, over a constant that is no power of two.
fn narrow<T>(n: usize, bits: u32, key: fn(u64) -> T) -> Vec<T> {
    let mut s = u64::from(bits);
    (0..n).map(|_| key(1_000_003 + (rng(&mut s) >> (64 - bits)))).collect()
}

/// One value for all keys but one in `rare`, those random.
fn mostly<T: Copy>(n: usize, rare: u64, key: fn(u64) -> T) -> Vec<T> {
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
fn cell<T: Ordered>(input: &[T], cols: &[Column<T>], reps: usize, s: &mut u64) -> Vec<f64> {
    let mut want = Vec::new();
    if env("CHECK", "order") == "full" {
        want = input.to_vec();
        want.sort_unstable_by(T::order);
    }
    let mut ns = vec![Vec::new(); cols.len()];
    for _ in 0..reps {
        for c in order(cols.len(), s) {
            let mut a = input.to_vec();
            let t = Instant::now();
            cols[c].1(&mut a);
            ns[c].push(t.elapsed().as_nanos() as f64 / input.len() as f64);
            let sorted = a.is_sorted_by(|x, y| x.order(y).is_le());
            assert!(sorted && (want.is_empty() || same(&a, &want)), "wrong: {}", cols[c].0);
        }
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    ns.into_iter().map(median).collect()
}

fn run<T: Ordered>(name: &str, gens: Gens<T>,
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

/// The generators' lists of a type, and those of the multithread sort's detectors, keys
/// made from 64 random bits by `key`, small integers by `int`.
fn with_own<T: Ordered>(mut gens: Gens<T>, key: fn(u64) -> T, int: fn(u64) -> T) -> Gens<T> {
    macro_rules! own {
        ($make:ident, $key:ident: $($k:expr => $name:expr),*) => {
            $(gens.push((Box::leak(Box::new(move |n| $make(n, $k, $key))), $name));)*
        };
    }
    own!(sorted_runs, key: 2 => "2_runs", 4 => "4_runs", 16 => "16_runs", 32 => "32_runs");
    own!(narrow, int: 16 => "16_bits", 20 => "20_bits", 24 => "24_bits");
    own!(mostly, key: 2 => "One_in_2", 10 => "One_in_10", 20 => "One_in_20", 40 => "One_in_40",
         200 => "One_in_200");
    gens
}

fn main() {
    use generators::*;
    use voracious_radix_sort as v;
    macro_rules! bench {
        ($name:expr, $garg:ident, $first:expr, [$($more:expr),*], $key:expr, $int:expr) => {{
            let mut gens = $first;
            $(gens.extend($more);)*
            run($name, with_own(gens, $key, $int), v::$garg, |a, t| a.voracious_mt_sort(t),
                |a| a.voracious_sort());
        }};
    }
    match env("T", "u32").as_str() {
        "u32" => bench!("u32", ab_gargantua_mt_u32, unsigned_u32::generators_u32(),
            [int_extra::extra_u32::generators()], |x| x as u32, |x| x as u32),
        "u64" => bench!("u64", ab_gargantua_mt_u64, unsigned_u64::generators_u64(),
            [int_extra::extra_u64::generators(), wide64_extra::generators_u64()], |x| x, |x| x),
        "i32" => bench!("i32", ab_gargantua_mt_i32, signed_i32::generators_i32(),
            [int_extra::extra_i32::generators(), signed_cross::cross_i32::generators()],
            |x| x as i32, |x| x as i32),
        "i64" => bench!("i64", ab_gargantua_mt_i64, signed_i64::generators_i64(),
            [int_extra::extra_i64::generators(), wide64_extra::generators_i64(),
             signed_cross::cross_i64::generators()], |x| x as i64, |x| x as i64),
        // Random keys: of both signs, up to 1.
        "f32" => bench!("f32", ab_gargantua_mt_f32, float_32::generators_f32(),
            [float_extra::extra_f32::generators()],
            |x| (x as i64 as f64 / i64::MAX as f64) as f32, |x| x as f32),
        "f64" => bench!("f64", ab_gargantua_mt_f64, float_64::generators_f64(),
            [float_extra::extra_f64::generators()],
            |x| x as i64 as f64 / i64::MAX as f64, |x| x as f64),
        "u16" => bench!("u16", ab_gargantua_mt_u16, unsigned_u16::generators_u16(),
            [narrow_extra::extra_u16::generators()], |x| x as u16, |x| x as u16),
        "i16" => bench!("i16", ab_gargantua_mt_i16, signed_i16::generators_i16(),
            [narrow_extra::extra_i16::generators(), signed_cross::cross_i16::generators()],
            |x| x as i16, |x| x as i16),
        "u8" => bench!("u8", ab_gargantua_mt_u8, unsigned_u8::generators_u8(),
            [narrow_extra::extra_u8::generators()], |x| x as u8, |x| x as u8),
        "i8" => bench!("i8", ab_gargantua_mt_i8, signed_i8::generators_i8(),
            [narrow_extra::extra_i8::generators(), signed_cross::cross_i8::generators()],
            |x| x as i8, |x| x as i8),
        "bool" => bench!("bool", ab_gargantua_mt_bool, boolean::generators_bool(), [],
            |x| x % 2 == 1, |x| x % 2 == 1),
        "char" => bench!("char", ab_gargantua_mt_char, r#char::generators_char(),
            [narrow_extra::extra_char::generators()],
            |x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('a'),
            |x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('a')),
        other => panic!("no type {other}"),
    }
}
