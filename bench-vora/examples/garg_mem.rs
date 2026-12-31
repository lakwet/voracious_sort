//! Dev only (feature `ab`): the memory a sort takes beside its array, on every
//! distribution: the peak of the bytes allocated during the sort, in parts of
//! the array's.
//!
//! Env: T=u32|u64 (default u32); SIZES; THREADS; VARIANTS; GENS=a,b; CLASSES=1: after
//! each variant, the allocations it made by size (powers of two from 16 KiB: their
//! number and their bytes over the array's, all of them added, freed or not).

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use voracious_radix_sort::Voracious;

static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
/// The allocations by the power of two of their size: their number, their bytes.
static CLASSES: [(AtomicUsize, AtomicUsize); 48] =
    [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 48];

/// Counts an allocation of `size` bytes.
fn count(size: usize) {
    PEAK.fetch_max(NOW.fetch_add(size, Relaxed) + size, Relaxed);
    let (number, bytes) = &CLASSES[size.max(1).ilog2().min(47) as usize];
    number.fetch_add(1, Relaxed);
    bytes.fetch_add(size, Relaxed);
}

/// The system's allocator, its bytes counted.
struct Counted;

// SAFETY: the system's allocator, called with the same arguments.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size());
        System.alloc(l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count(l.size());
        System.alloc_zeroed(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn numbers(k: &str, d: &str) -> Vec<usize> {
    env(k, d).split(',').map(|x| x.trim().parse().unwrap()).collect()
}

/// The peak of the memory taken by `sort` on a copy of `input`, over its bytes.
fn peak<T: Copy + Ord>(input: &[T], sort: impl Fn(&mut [T])) -> f64 {
    let mut keys = input.to_vec();
    let before = NOW.load(Relaxed);
    PEAK.store(before, Relaxed);
    for (number, bytes) in &CLASSES {
        number.store(0, Relaxed);
        bytes.store(0, Relaxed);
    }
    sort(&mut keys);
    let taken = PEAK.load(Relaxed) - before;
    assert!(keys.is_sorted());
    if env("CLASSES", "0") == "1" {
        let all = size_of_val(input) as f64;
        let class = |(i, (number, bytes)): (usize, &(AtomicUsize, AtomicUsize))| {
            let (number, bytes) = (number.load(Relaxed), bytes.load(Relaxed));
            (i >= 14 && number > 0).then(|| format!("2^{i}:{number}x={:.3}", bytes as f64 / all))
        };
        let classes: Vec<String> = CLASSES.iter().enumerate().filter_map(class).collect();
        print!(" [{}]", classes.join(" "));
    }
    taken as f64 / all_bytes(input)
}

/// The bytes of `input`.
fn all_bytes<T>(input: &[T]) -> f64 { size_of_val(input) as f64 }

fn run<T: Copy + Ord>(
    name: &str,
    gens: Vec<(&'static dyn Fn(usize) -> Vec<T>, &'static str)>,
    garg: fn(&str, &mut [T], usize) -> bool,
    one: fn(&mut [T]),
) {
    let only = env("GENS", "");
    for n in numbers("SIZES", "5000000") {
        for (gen, title) in &gens {
            let title = title.trim_start_matches("--").trim().trim_end_matches(':').trim();
            let title = title.replace(' ', "_");
            if !only.is_empty() && !only.split(',').any(|g| g == title) {
                continue;
            }
            let input = gen(n);
            for t in numbers("THREADS", "8") {
                print!("{name} {n} t{t} {title}");
                for (i, v) in env("VARIANTS", "a24slmgbonewA").split(',').enumerate() {
                    print!(" garg{i}={:.3}", peak(&input, |a| assert!(garg(v, a, t))));
                }
                println!(" one={:.3}", peak(&input, one));
            }
        }
    }
}

fn main() {
    use voracious_radix_sort::{ab_gargantua_mt_u32, ab_gargantua_mt_u64};
    if env("T", "u32") == "u32" {
        let mut gens = generators::unsigned_u32::generators_u32();
        gens.extend(generators::int_extra::extra_u32::generators());
        run("u32", gens, ab_gargantua_mt_u32, |a| a.voracious().sort());
    } else {
        let mut gens = generators::unsigned_u64::generators_u64();
        gens.extend(generators::int_extra::extra_u64::generators());
        run("u64", gens, ab_gargantua_mt_u64, |a| a.voracious().sort());
    }
}
