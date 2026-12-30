//! One sort of a giant array of random integers, on every thread, with its time and its peak
//! memory: the array fills most of the memory if asked to, no copy of it is kept.
//!
//! cargo run --release --example giant_mt --features mt
//! Env: T (`u32`, `u64`, `u128`, `u64x2`: arrays `[u64; 2]`; default `u64`), N (keys: `10G`, `500M`;
//! default `1G`), SORT (`low`, the default: ours with `low_memory(true)`; `ours`; `rayon`; `rdst`;
//! `rdst-low`: with its low-memory tuner; `tessera`; `v1`: voracious 1.2.2), REPS (1). One sort per
//! process: the system keeps the peak of the whole process. The result is checked: its order, and
//! the sum of its keys, mixed.

use rayon::prelude::*;
use rdst::RadixSort as _;
use std::time::Instant;
use voracious_radix_sort::Voracious;
use voracious_v1::{RadixSort as V1, Radixable};

fn env(name: &str, default: &str) -> String { std::env::var(name).unwrap_or(default.into()) }

/// `10G`, `500M`, `2000`.
fn count(text: &str) -> usize {
    let (digits, times) = match text.chars().last() {
        Some('G') => (&text[..text.len() - 1], 1_000_000_000),
        Some('M') => (&text[..text.len() - 1], 1_000_000),
        _ => (text, 1),
    };
    digits.parse::<usize>().expect("N: a number of keys") * times
}

/// `i` scrambled: 64 even bits.
fn bits(i: u64) -> u64 {
    let z = i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The most memory the process has held so far, in bytes (Linux; 0 elsewhere).
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    line.and_then(|line| line.split_whitespace().next()?.parse::<usize>().ok()).unwrap_or(0) << 10
}

/// A key: made from a number, mixed in a sum, sorted by the other crates in the way each asks for.
trait Key: Copy + Default + Ord + Send + Sync {
    fn made(i: u64) -> Self;
    fn mixed(self) -> u64;
    fn sort(keys: &mut [Self], sort: &str);
}

macro_rules! integer {
    ($t:ty, $made:expr) => {
        impl Key for $t {
            fn made(i: u64) -> Self { $made(i) }
            fn mixed(self) -> u64 { bits(self as u64 ^ (self as u128 >> 64) as u64) }
            fn sort(keys: &mut [Self], sort: &str) {
                match sort {
                    "low" => keys.voracious_mt().low_memory(true).sort(),
                    "ours" => keys.voracious_mt().sort(),
                    "rayon" => keys.par_sort_unstable(),
                    "rdst" => keys.radix_sort_unstable(),
                    "rdst-low" => keys.radix_sort_builder().with_low_mem_tuner().sort(),
                    "tessera" => tessera_order::par_sort(keys),
                    "v1" => V1::voracious_mt_sort(keys, rayon::current_num_threads()),
                    other => panic!("no sort {}", other),
                }
            }
        }
    };
}
integer!(u32, |i| (bits(i) >> 32) as u32);
integer!(u64, bits);
integer!(u128, |i| u128::from(bits(i)) << 64 | u128::from(bits(!i)));

/// `[u64; 2]` for the crates whose trait is to be implemented.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Pair([u64; 2]);

impl Pair {
    #[inline(always)]
    fn whole(&self) -> u128 { u128::from(self.0[0]) << 64 | u128::from(self.0[1]) }

    fn of(keys: &mut [[u64; 2]]) -> &mut [Self] {
        // SAFETY: `Pair` is a transparent `[u64; 2]`; same borrow.
        unsafe { &mut *(keys as *mut [[u64; 2]] as *mut [Self]) }
    }
}
impl PartialEq for Pair {
    fn eq(&self, other: &Self) -> bool { self.0 == other.0 }
}
impl PartialOrd for Pair {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(&other.0)
    }
}
impl rdst::RadixKey for Pair {
    const LEVELS: usize = 16;
    #[inline(always)]
    fn get_level(&self, level: usize) -> u8 { (self.whole() >> (8 * level)) as u8 }
}
impl Radixable<u128> for Pair {
    type Key = u128;
    #[inline(always)]
    fn key(&self) -> u128 { self.whole() }
}

impl Key for [u64; 2] {
    fn made(i: u64) -> Self { [bits(i), bits(!i)] }
    fn mixed(self) -> u64 { bits(self[0] ^ bits(self[1])) }
    fn sort(keys: &mut [Self], sort: &str) {
        match sort {
            "low" => keys.voracious_mt().low_memory(true).sort(),
            "ours" => keys.voracious_mt().sort(),
            "rayon" => keys.par_sort_unstable(),
            "rdst" => Pair::of(keys).radix_sort_unstable(),
            "rdst-low" => Pair::of(keys).radix_sort_builder().with_low_mem_tuner().sort(),
            "tessera" => tessera_order::par_sort_by_key(keys, |key| (key[0], key[1])),
            "v1" => V1::voracious_mt_sort(Pair::of(keys), rayon::current_num_threads()),
            other => panic!("no sort {}", other),
        }
    }
}

fn run<T: Key>(name: &str) {
    let (n, sort) = (count(&env("N", "1G")), env("SORT", "low"));
    let mut keys = vec![T::default(); n];
    let sum = |keys: &[T]| keys.par_iter().map(|&k| k.mixed()).reduce(|| 0, u64::wrapping_add);
    for round in 0..env("REPS", "1").parse::<u64>().unwrap() {
        let from = round * n as u64;
        keys.par_iter_mut().enumerate().for_each(|(i, k)| *k = T::made(from + i as u64));
        let (want, before) = (sum(&keys), peak());
        let start = Instant::now();
        T::sort(&mut keys, &sort);
        let time = start.elapsed().as_secs_f64();
        let right = keys.par_windows(2).all(|w| w[0] <= w[1]) && sum(&keys) == want;
        println!(
            "{} {} keys ({:.1} GB) {} threads {}: {:.2} s, {:.2} ns per key; peak memory beside the \
             array {:.0} MiB; {}",
            name,
            n,
            size_of_val(&keys[..]) as f64 / 1e9,
            rayon::current_num_threads(),
            sort,
            time,
            time * 1e9 / n as f64,
            peak().saturating_sub(before) as f64 / (1 << 20) as f64,
            if right { "right" } else { "WRONG" }
        );
    }
}

fn main() {
    let name = env("T", "u64");
    match name.as_str() {
        "u32" => run::<u32>(&name),
        "u64" => run::<u64>(&name),
        "u128" => run::<u128>(&name),
        "u64x2" => run::<[u64; 2]>(&name),
        other => panic!("no keys {}", other),
    }
}
