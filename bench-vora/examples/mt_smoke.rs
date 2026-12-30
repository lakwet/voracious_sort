//! Dev only (feature `mt`): the multithread sorts side by side, cold (a fresh copy of the input
//! for each sort, outside the timer), median of `REPS` (default 5): `v2mt` (this library's
//! `voracious_mt()` with a low memory), `v1mt` (voracious 1.2.2's), `rayon` (`par_sort_unstable`),
//! `rdst` (rdst's multithread sort), `v2` (the single-thread sort, the reference). Each result
//! checked against `sort_unstable` (floats: `total_cmp`). Env: `T` (u32, u64, i64, f64, f32),
//! `SIZES` (keys, comma-separated), `THREADS` (0: all), `SHAPES` (random, normal, few, sorted).

use rayon::prelude::*;
use std::time::Instant;
use voracious_radix_sort::Voracious;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn raw(shape: &str, n: usize, r: &mut Rng) -> Vec<u64> {
    match shape {
        "random" => (0..n).map(|_| r.next()).collect(),
        // Sum of 4 uniform 16-bit values: a bell of about 2^18 values.
        "normal" => (0..n).map(|_| (0..4).map(|_| r.next() & 0xFFFF).sum::<u64>() << 20).collect(),
        "few" => {
            let v: Vec<u64> = (0..16).map(|_| r.next()).collect();
            (0..n).map(|_| v[(r.next() % 16) as usize]).collect()
        },
        "sorted" => (0..n as u64).map(|i| i << 8).collect(),
        _ => panic!("shape"),
    }
}

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

trait Key:
    Copy
    + Send
    + Sync
    + voracious_radix_sort::Sortable
    + voracious_radix_sort::MtSortable
    + PartialOrd
{
    fn v1mt(a: &mut [Self], threads: usize);
    fn of(x: u64) -> Self;
    fn want(a: &mut Vec<Self>);
    fn same(a: &[Self], b: &[Self]) -> bool;
    fn rdst(a: &mut Vec<Self>);
}
macro_rules! key {
    ($t:ty, $of:expr) => {
        impl Key for $t {
            fn of(x: u64) -> Self { ($of)(x) }
            fn want(a: &mut Vec<Self>) { a.sort_unstable_by(|x, y| x.partial_cmp(y).unwrap()) }
            fn same(a: &[Self], b: &[Self]) -> bool { a.iter().zip(b).all(|(x, y)| x == y) }
            fn rdst(a: &mut Vec<Self>) {
                use rdst::RadixSort as _;
                a.radix_sort_unstable();
            }
            fn v1mt(a: &mut [Self], threads: usize) {
                voracious_v1::RadixSort::voracious_mt_sort(a, threads);
            }
        }
    };
}
key!(u32, |x: u64| (x >> 32) as u32);
key!(u64, |x: u64| x);
key!(i64, |x: u64| x as i64);
key!(f64, |x: u64| f64::from_bits((x >> 2) | 0x3000_0000_0000_0000)
    * if x & 1 == 1 { -1.0 } else { 1.0 });
key!(f32, |x: u64| f32::from_bits(((x >> 34) as u32) | 0x3000_0000)
    * if x & 1 == 1 { -1.0 } else { 1.0 });

fn time<T: Copy>(
    src: &[T],
    reps: usize,
    f: &dyn Fn(&mut Vec<T>),
    check: &dyn Fn(&[T]) -> bool,
) -> f64 {
    let mut ts = Vec::new();
    for _ in 0..reps {
        let mut a = src.to_vec();
        let t = Instant::now();
        f(&mut a);
        ts.push(t.elapsed().as_secs_f64());
        assert!(check(&a), "wrong result");
    }
    ts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    ts[ts.len() / 2]
}

fn run<T: Key>() {
    let threads: usize = env("THREADS", "0").parse().unwrap();
    let reps: usize = env("REPS", "5").parse().unwrap();
    let sizes: Vec<usize> =
        env("SIZES", "1000000,10000000,100000000").split(',').map(|s| s.parse().unwrap()).collect();
    let shapes: Vec<String> =
        env("SHAPES", "random,normal,few,sorted").split(',').map(String::from).collect();
    let n_threads = if threads == 0 { rayon::current_num_threads() } else { threads };
    println!("type {} threads {} (ms, median of {})", std::any::type_name::<T>(), n_threads, reps);
    println!(
        "{:>10} {:8} {:>9} {:>9} {:>9} {:>9} {:>9}",
        "size", "shape", "v2mt", "v1mt", "rayon", "rdst", "v2"
    );
    let mut r = Rng(7);
    for &n in &sizes {
        for shape in &shapes {
            let src: Vec<T> = raw(shape, n, &mut r).into_iter().map(T::of).collect();
            let mut want = src.clone();
            T::want(&mut want);
            let ok = |a: &[T]| T::same(a, &want);
            let ms = |f: &dyn Fn(&mut Vec<T>)| time(&src, reps, f, &ok) * 1e3;
            let v2mt = ms(&|a| a.voracious_mt().threads(threads).low_memory(true).sort());
            let v1mt = ms(&|a| T::v1mt(a.as_mut_slice(), n_threads));
            let pool = rayon::ThreadPoolBuilder::new().num_threads(n_threads).build().unwrap();
            let ray = ms(&|a| {
                pool.install(|| {
                    a.par_sort_unstable_by(|x, y| {
                        x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal)
                    })
                })
            });
            let rd = ms(&|a| pool.install(|| T::rdst(a)));
            let st = ms(&|a| a.voracious().sort());
            println!(
                "{:>10} {:8} {:>9.2} {:>9.2} {:>9.2} {:>9.2} {:>9.2}",
                n, shape, v2mt, v1mt, ray, rd, st
            );
        }
    }
}

fn main() {
    match env("T", "u64").as_str() {
        "u32" => run::<u32>(),
        "u64" => run::<u64>(),
        "i64" => run::<i64>(),
        "f64" => run::<f64>(),
        "f32" => run::<f32>(),
        _ => panic!("T"),
    }
}
