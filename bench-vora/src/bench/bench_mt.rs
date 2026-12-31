//! The official benchmark of the multithread sort (`make bench-mt`, `make bench-mt T=u32`):
//! `voracious_mt()` as called against the crates that sort on several threads (rayon, rdst,
//! tessera-order) and voracious 1.2.2, each where it takes the type. No low memory mode, ours
//! nor another's.
//!
//! Decided with the library's author on 2026-12-31:
//! - types: every integer and float of 32 and 64 bits; `char`, up to 100 million keys; the
//!   arrays of a fixed length (`BENCH_TYPES=arrays`), up to 100 million arrays;
//! - sizes: tiny (50 000 to 400 000), small (500 000 to 30 million), medium (50 to 800 million),
//!   giant (1 to 5 billion, and 10 billion), as far as the memory allows;
//! - shapes: all of the generators up to a billion keys; over it eight of them, made in place
//!   (`GIANT`): even, two bells, Zipf, few values, nearly sorted, dates, clusters;
//! - as many threads as physical cores, the same pool for every sort but that of 1.x, which starts
//!   its own at each call, in its time; the multithread sort asks
//!   for no number and takes fewer on small arrays, by its own rule;
//! - generic build only (what a user of the crate gets).
//!
//! The same two files as `bench_cpu` (see there), one pair per type. Up to a billion keys each
//! sort takes a fresh copy of the same arrays, made outside the timer, the sorts in an order that
//! turns; over it each sort has the array made again, where it is. Each result is checked in the
//! first measurement: its order and the sum of its keys, mixed. `v1` gets no time where it
//! fails (it mixes -0.0 and 0.0).
//!
//! Settings: `BENCH_TYPES` (`u32,u64,...`, `arrays`), `BENCH_SIZES` (instead of the list),
//! `BENCH_MAX` (the largest one),
//! `BENCH_THREADS` (instead of the physical cores), `BENCH_REPS` (measurements at most),
//! `BENCH_MEM_MB` (instead of nine tenths of the RAM), `BENCH_OUT`, `BENCH_NAME`, `BENCH_FILE`
//! (as `bench_cpu`), `FRESH=1`.
//!
//! A run may be stopped at any moment: started again with the same `BENCH_FILE`, it goes on after
//! the sizes that the file holds (only the one being measured is lost).

use std::cmp::Ordering;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::{Duration, Instant};

use rayon::prelude::*;
use rdst::RadixSort as _;
use voracious_radix_sort::Voracious;
use voracious_v1::{RadixSort as V1, Radixable};

use super::fresh_pages::{peak, reset_peak};

use super::bench_cpu::{
    all, cpu_details, fresh_pages, machine, open_report, short_name, thousands, total_ram,
    trim_heap, write_rows, Gens, Report, Row,
};
use crate::generators as g;
use crate::generators::arrays::{bits, made, normal, zipf, Element, SHAPES};

/// The sizes, tiny, small, medium, giant.
const SIZES: [usize; 21] = [
    50_000,
    100_000,
    200_000,
    400_000,
    500_000,
    1_000_000,
    5_000_000,
    10_000_000,
    20_000_000,
    30_000_000,
    50_000_000,
    100_000_000,
    200_000_000,
    500_000_000,
    800_000_000,
    1_000_000_000,
    2_000_000_000,
    3_000_000_000,
    4_000_000_000,
    5_000_000_000,
    10_000_000_000,
];
/// Keys up to which every shape is measured, on copies (`BENCH_COPIED` to try the shapes of the
/// giant arrays on small ones).
const COPIED: usize = 1_000_000_000;
/// The most keys of `char` and of the arrays of a fixed length.
const MOST_OTHERS: usize = 100_000_000;

/// The shapes over `COPIED` keys; the wide bell by the keys' width.
const GIANT: [&str; 8] = [
    "Unif",
    "Normale 10",
    "Normale wide",
    "Zipf",
    "Few 16",
    "Almost Asc",
    "Timestamps",
    "Clusters",
];

/// The shapes of the low memory bench: those that no detector settles by itself, so that the
/// sorts move every key.
const WORKED: [&str; 8] = [
    "Unif",
    "Normale mid",
    "Normale wide",
    "Bimodal",
    "Zipf",
    "Clusters",
    "Composite",
    "Exponential",
];

/// Measurements, the median kept: fewer of the arrays that take longer.
fn measurements(size: usize) -> usize {
    let up_to = [(1_000_000, 7), (30_000_000, 5), (200_000_000, 3)];
    let reps = up_to.iter().find(|&&(most, _)| size <= most).map_or(1, |&(_, reps)| reps);
    reps.min(number("BENCH_REPS").unwrap_or(reps)).max(1)
}

fn number(name: &str) -> Option<usize> { std::env::var(name).ok()?.replace('_', "").parse().ok() }

const EXPLAINED: &str = "How to read this report
-----------------------
For each key type and array size, one line per distribution of the keys
and one column per sort. Each cell gives the duration of one sort, the ns
per key, and the ratio of that sort to voracious (> 1: voracious is
faster). The last lines of each table: the geometric mean and the median
over the distributions, and on how many of them voracious is faster (a
tie: within 3 %, or 2 ns per sort).

The sorts, all on several threads: voracious (`voracious_mt().sort()`),
rayon (`par_sort_unstable`), rdst, tessera-order, and voracious 1.2.2 (v1).

How it is measured:
  - one pool of as many threads as the machine has physical cores, for
    every sort but v1, which starts as many of its own at each call, in its
    time; voracious takes fewer of them on small arrays, by itself;
  - every sort sorts the same arrays, on fresh copies made outside the
    timer; over a billion keys, the array is made again for each sort;
  - no buffer is kept from one sort to the next: each pays its own memory;
  - the order of the sorts changes at each measurement, the median is kept;
    the largest arrays are measured once, in the order of the table;
  - each result is checked: a sort that fails, or panics, has no time (NaN);
  - the crates are compiled as a user compiles them (release, no
    CPU-specific flags).
";

const EXPLAINED_LOW: &str = "How to read this report
-----------------------
Large arrays sorted on several threads with little memory beside them. Per
type and size, first the memory: the most that each sort held beside the
array, in MiB; then its time: the duration of one sort, the ns per key, the
ratio to voracious (> 1: voracious is faster). The memory counts the blocks of
128 KiB or more: a sort that takes smaller ones holds some MiB more, on top of
what is written (two sorts under 10 MiB are not to be ranked by it).

The sorts: voracious (`voracious_mt().low_memory(true).sort()`), the same
without `low_memory` (default), rdst with its low memory tuner, tessera-order,
voracious 1.2.2 (v1) and rayon (`par_sort_unstable`), which have no such mode.

How it is measured: one pool of as many threads as physical cores (v1 starts
its own at each call); the array is made again, in place, for each sort; the median of 7 measurements to 1
by the size; each result is checked (its order, the sum of its keys). The
kinds of keys are those that make a sort move every key.
";

/// The low memory bench (`make bench-mt-low`, `BENCH_LOW=1`): the sorts that hold little beside
/// large arrays, their time and that memory, on the shapes that make them work (`WORKED`); from
/// 500 000 keys on, where what the threads need shows beside a small array.
fn low_memory(r: &mut Report) {
    const SIZES: [usize; 11] = [
        500_000,
        5_000_000,
        50_000_000,
        100_000_000,
        500_000_000,
        1_000_000_000,
        2_000_000_000,
        3_000_000_000,
        4_000_000_000,
        5_000_000_000,
        10_000_000_000,
    ];
    let types = std::env::var("BENCH_TYPES").unwrap_or_default();
    let given = sizes(usize::MAX);
    let most = number("BENCH_MAX").unwrap_or(usize::MAX);
    let sizes = match std::env::var("BENCH_SIZES").is_ok() {
        true => given,
        false => SIZES.iter().copied().filter(|&n| n <= most).collect(),
    };
    macro_rules! low {
        ($name:literal, $t:ty, $rayon:expr, $rdst:expr, $tessera:expr, $v1:expr) => {
            if types.is_empty() || types.split(',').any(|t| t.trim() == $name) {
                let sorts: Vec<Sort<$t>> = vec![
                    ("voracious", |a| a.voracious_mt().low_memory(true).sort()),
                    ("default", |a| a.voracious_mt().sort()),
                    ("rdst", $rdst),
                    ("tessera", $tessera),
                    ("v1", $v1),
                    ("rayon", $rayon),
                ];
                let (label, memory) = (concat!($name, " low"), concat!($name, " low MiB"));
                title(r, label, WORKED.len(), &sorts);
                title(r, memory, WORKED.len(), &sorts);
                giant_sizes(r, label, Some(memory), &WORKED, &sorts, &sizes);
            }
        };
    }
    macro_rules! numbers {
        ($($name:literal $t:ty, $rayon:expr;)*) => {$(
            low!(
                $name, $t, $rayon,
                |a| a.radix_sort_builder().with_low_mem_tuner().sort(),
                |a| tessera_order::par_sort(a),
                |a| V1::voracious_mt_sort(a, threads())
            );
        )*};
    }
    numbers!(
        "u64" u64, |a| a.par_sort_unstable();
        "u32" u32, |a| a.par_sort_unstable();
        "f64" f64, |a| a.par_sort_unstable_by(f64::total_cmp);
        "f32" f32, |a| a.par_sort_unstable_by(f32::total_cmp);
        "u128" u128, |a| a.par_sort_unstable();
    );
    low!(
        "f64x2",
        [f64; 2],
        |a| a.par_sort_unstable_by(Key::order),
        |a| Whole::of(a).radix_sort_builder().with_low_mem_tuner().sort(),
        |a| tessera_order::par_sort_by_key(a, |k| (k[0], k[1])),
        |a| V1::voracious_mt_sort(Whole::of(a), threads())
    );
    low!(
        "u64x2",
        [u64; 2],
        |a| a.par_sort_unstable(),
        |a| Whole::of(a).radix_sort_builder().with_low_mem_tuner().sort(),
        |a| tessera_order::par_sort_by_key(a, |k| (k[0], k[1])),
        |a| V1::voracious_mt_sort(Whole::of(a), threads())
    );
}

/// What the bench asks of the keys: their order, their bits mixed for the check.
trait Key: Copy + Send + Sync + 'static {
    fn order(&self, other: &Self) -> Ordering;
    fn mixed(&self) -> u64;
}
macro_rules! keys {
    ($($t:ty: $order:expr, $bits:expr;)*) => {$(
        impl Key for $t {
            #[inline(always)]
            fn order(&self, other: &Self) -> Ordering { $order(self, other) }
            #[inline(always)]
            fn mixed(&self) -> u64 { bits($bits(*self)) }
        }
    )*};
}
keys!(
    u32: u32::cmp, |x| x as u64;
    i32: i32::cmp, |x| x as u64;
    u64: u64::cmp, |x| x;
    u128: u128::cmp, |x| bits((x >> 64) as u64) ^ x as u64;
    i64: i64::cmp, |x| x as u64;
    char: char::cmp, |x| x as u64;
    f32: f32::total_cmp, |x: f32| u64::from(x.to_bits());
    f64: f64::total_cmp, |x: f64| x.to_bits();
);

/// The elements of the arrays, as whole numbers in their order.
trait Coded: Element {
    fn coded(self) -> u64;
}
macro_rules! coded {
    ($($t:ty: $coded:expr;)*) => {$(
        impl Coded for $t {
            #[inline(always)]
            fn coded(self) -> u64 { $coded(self) }
        }
    )*};
}
coded!(
    u8: |x| x as u64;
    u16: |x| x as u64;
    u32: |x| x as u64;
    u64: |x| x;
    i32: |x: i32| (x as u32 ^ 1 << 31) as u64;
    i64: |x: i64| x as u64 ^ 1 << 63;
    f32: |x: f32| {
        let bits = x.to_bits();
        u64::from(bits ^ (((bits as i32 >> 31) as u32) | 1 << 31))
    };
    f64: |x: f64| {
        let bits = x.to_bits();
        bits ^ (((bits as i64 >> 63) as u64) | 1 << 63)
    };
);
impl<E: Coded, const N: usize> Key for [E; N] {
    #[inline(always)]
    fn order(&self, other: &Self) -> Ordering { g::arrays::order(self, other) }
    #[inline(always)]
    fn mixed(&self) -> u64 { self.iter().fold(0, |all, x| bits(all ^ x.coded())) }
}

/// An array as a key of the crates whose trait is to be implemented.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Whole<E, const N: usize>([E; N]);

impl<E: Coded, const N: usize> Whole<E, N> {
    fn of(arrays: &mut [[E; N]]) -> &mut [Self] {
        // SAFETY: a transparent struct of the same array; same borrow.
        unsafe { &mut *(arrays as *mut [[E; N]] as *mut [Self]) }
    }

    /// The array as one integer (of 16 bytes at most), in its order.
    #[inline(always)]
    fn packed(&self) -> u128 {
        let bits = 8 * std::mem::size_of::<E>() as u32;
        self.0.iter().fold(0, |all, x| all.unbounded_shl(bits) | u128::from(x.coded()))
    }
}
impl<E: Coded, const N: usize> PartialEq for Whole<E, N> {
    fn eq(&self, other: &Self) -> bool { self.0.order(&other.0).is_eq() }
}
impl<E: Coded, const N: usize> PartialOrd for Whole<E, N> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.0.order(&other.0)) }
}
impl<E: Coded, const N: usize> rdst::RadixKey for Whole<E, N> {
    const LEVELS: usize = N * std::mem::size_of::<E>();
    #[inline(always)]
    fn get_level(&self, level: usize) -> u8 {
        let size = std::mem::size_of::<E>();
        (self.0[N - 1 - level / size].coded() >> (8 * (level % size))) as u8
    }
}
impl<E: Coded, const N: usize> Radixable<u128> for Whole<E, N> {
    type Key = u128;
    #[inline(always)]
    fn key(&self) -> u128 { self.packed() }
}

/// A sort to measure: its name, its call.
type Sort<T> = (&'static str, fn(&mut [T]));

/// The threads of the pool, which the 1.x sort asks for.
fn threads() -> usize { rayon::current_num_threads() }

/// The memory that a cell takes beside the sorts' buffers fits in the machine's.
fn fits(bytes: usize) -> bool {
    let ram = || total_ram().unwrap_or(16 << 30) / 100 * 90;
    bytes < number("BENCH_MEM_MB").map_or_else(ram, |mib| mib << 20)
}

/// The sum of the keys, mixed: the same once sorted, unless one is lost or changed.
fn sum<T: Key>(keys: &[T]) -> u64 {
    keys.par_iter().with_min_len(1 << 16).map(Key::mixed).reduce(|| 0, u64::wrapping_add)
}

/// `keys` in order, with this sum.
fn right<T: Key>(keys: &[T], want: u64) -> bool {
    let sorted = |w: &[T]| w.windows(2).all(|w| w[0].order(&w[1]).is_le());
    let last = keys.len().saturating_sub(1);
    let ranges = (0..last.div_ceil(1 << 20)).into_par_iter();
    ranges.map(|r| &keys[r << 20..keys.len().min(((r + 1) << 20) + 1)]).all(sorted)
        && sum(keys) == want
}

/// The time of `sort` on `keys`, `None` if it panicked.
fn timed<T>(sort: fn(&mut [T]), keys: &mut [T]) -> Option<Duration> {
    let keys = std::hint::black_box(keys);
    let start = Instant::now();
    let done = catch_unwind(AssertUnwindSafe(|| sort(&mut *keys)));
    let time = start.elapsed();
    std::hint::black_box(&keys);
    done.ok().map(|()| time)
}

/// Where a sort failed.
struct Cell<'a> {
    label: &'a str,
    size: usize,
    shape: String,
}
impl Cell<'_> {
    fn failed(&self, report: &mut Report, what: &str, sort: &str) {
        report.line(&format!("{},{},{},{},{}", what, self.label, self.size, self.shape, sort));
    }
}

/// The ns per key of each sort on copies of `arrays`: the median of `reps` measurements, each
/// the sum of the sorts of every array, timed one by one.
fn on_copies<T: Key>(
    report: &mut Report,
    cell: &Cell<'_>,
    arrays: &[Vec<T>],
    sorts: &[Sort<T>],
    reps: usize,
) -> Vec<f64> {
    let sums: Vec<u64> = arrays.iter().map(|a| sum(a)).collect();
    let mut work = arrays[0].clone();
    let mut times = vec![Vec::new(); sorts.len()];
    let mut failed = vec![false; sorts.len()];
    for rep in 0..reps {
        for turn in 0..sorts.len() {
            let at = (turn + rep) % sorts.len();
            if failed[at] {
                continue;
            }
            trim_heap();
            let mut total = Duration::ZERO;
            for (array, &want) in arrays.iter().zip(&sums) {
                let parts = work.par_chunks_mut(1 << 20).zip(array.par_chunks(1 << 20));
                parts.for_each(|(to, from)| to.copy_from_slice(from));
                let time = timed(sorts[at].1, &mut work);
                let good = time.is_some() && (rep > 0 || right(&work, want));
                if !good {
                    let what = if time.is_none() { "SORT PANICKED" } else { "CHECK FAILED" };
                    cell.failed(report, what, sorts[at].0);
                    failed[at] = true;
                    break;
                }
                total += time.unwrap_or_default();
            }
            times[at].push(total.as_nanos() as f64 / (arrays.len() * cell.size) as f64);
        }
    }
    let median = |times: &mut Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times[times.len() / 2]
    };
    times.iter_mut().zip(failed).map(|(t, f)| if f { f64::NAN } else { median(t) }).collect()
}

/// The keys of the giant arrays, the key `i` of `n` of a shape.
trait Giant: Key {
    /// The standard deviation of the wide bell, by its name in `GIANT`'s place.
    const WIDE: &'static str;
    /// The one of the bell between it and the narrow one.
    const MID: &'static str;
    fn giant(shape: &str, i: usize, n: usize) -> Self;
}
macro_rules! giants {
    ($mid:literal, $wide:literal: $($t:ty),*) => {$(
        impl Giant for $t {
            const WIDE: &'static str = $wide;
            const MID: &'static str = $mid;
            fn giant(shape: &str, i: usize, n: usize) -> Self { giant(shape, i, n) }
        }
    )*};
}
giants!("Normale 24", "Normale 30": u32, i32, f32);
giants!("Normale 40", "Normale 51": u64, i64, f64);
/// The shape in the first half, the second one even.
impl Giant for [f64; 2] {
    const WIDE: &'static str = "Normale 51";
    const MID: &'static str = "Normale 40";
    fn giant(shape: &str, i: usize, n: usize) -> Self {
        [giant(shape, i, n), f64::of(bits(7 << 50 | i as u64))]
    }
}
impl Giant for [u64; 2] {
    const WIDE: &'static str = "Normale 51";
    const MID: &'static str = "Normale 40";
    fn giant(shape: &str, i: usize, n: usize) -> Self {
        [giant(shape, i, n), bits(7 << 50 | i as u64)]
    }
}
impl Giant for u128 {
    const WIDE: &'static str = "Normale 51";
    const MID: &'static str = "Normale 40";
    fn giant(shape: &str, i: usize, n: usize) -> Self {
        let [high, low] = <[u64; 2]>::giant(shape, i, n);
        u128::from(high) << 64 | u128::from(low)
    }
}

/// The key `i` of `n` of a giant array.
fn giant<T: Element>(shape: &str, i: usize, n: usize) -> T {
    let own = |k: u64| bits(k << 50 | i as u64);
    let (narrow, i64) = (std::mem::size_of::<T>() == 4, i as u64);
    let unsigned = T::whole(-1).order(&T::whole(0)).is_gt();
    // Bells around 0: of unsigned keys, their upper half.
    let bell = |deviation: f64| {
        let x = normal(own(0), own(1)) * deviation;
        T::whole(if unsigned { x.abs() } else { x } as i64)
    };
    // As far apart as the keys' width lets `n` whole numbers be.
    let spread = |x: u64, most: u64| match narrow {
        true => x >> (64 - (most >> 31).leading_zeros()),
        false => x,
    };
    match shape {
        "Unif" => T::of(own(0)),
        "Normale 10" => bell(1024.0),
        "Normale 24" => bell((1u64 << 24) as f64),
        "Normale 40" => bell((1u64 << 40) as f64),
        "Normale 30" => bell((1u64 << 30) as f64),
        "Normale 51" => bell((1u64 << 51) as f64),
        // The value of rank r about once in r times the logarithm of n, in no order.
        "Zipf" => T::of(bits(zipf(own(0), n as u64))),
        "Few 16" => T::of(bits(own(0) % 16)),
        "Almost Asc" => {
            let at = if own(0) % 100 == 0 { own(1) % n as u64 } else { i64 };
            T::whole(spread(at, n as u64) as i64)
        },
        // One every 16 ms, late by up to 256.
        "Timestamps" => {
            let from = if narrow { 0 } else { 1_700_000_000_000 };
            T::whole(from + spread(i64 * 16 + own(0) % 256, n as u64 * 17) as i64)
        },
        "Clusters" => {
            let (place, own) = (bits(own(0) % 1000), own(1));
            T::whole(match narrow {
                true => (place >> 34) + own % (1 << 12),
                false => (place >> 2) + own % (1 << 20),
            } as i64)
        },
        // Two bells far apart.
        "Bimodal" => {
            let unit = if narrow { 1u64 << 26 } else { 1 << 48 } as f64;
            let center = if own(2) % 2 == 0 { 6.0 } else { 20.0 };
            T::whole(((center + normal(own(0), own(1))).max(0.0) * unit) as i64)
        },
        // 64 values on top (a tenant), the others even.
        "Composite" => {
            let (tenant, own) = (own(0) % 64, own(1));
            T::whole(match narrow {
                true => (tenant << 25) + own % (1 << 25),
                false => (tenant << 57) + own % (1 << 57),
            } as i64)
        },
        // As many keys in each power of two.
        "Exponential" => {
            let even = (own(0) >> 11) as f64 / (1u64 << 53) as f64;
            T::whole((even * if narrow { 31.0 } else { 62.0 }).exp2() as i64)
        },
        _ => panic!("no giant shape {}", shape),
    }
}

/// The ns per key of each sort on `keys`, made again for each, in place, the median of `reps`;
/// and the most memory it held beside them, in MiB (with `FRESH=1`).
fn in_place<T: Giant>(
    report: &mut Report,
    cell: &Cell<'_>,
    keys: &mut [T],
    sorts: &[Sort<T>],
    reps: usize,
) -> (Vec<f64>, Vec<f64>) {
    let n = keys.len();
    let (mut times, mut beside) = (vec![Vec::new(); sorts.len()], vec![0.0f64; sorts.len()]);
    for turn in 0..reps * sorts.len() {
        let at = (turn + turn / sorts.len()) % sorts.len();
        let (name, sort) = sorts[at];
        keys.par_iter_mut().enumerate().for_each(|(i, k)| *k = T::giant(&cell.shape, i, n));
        let want = sum(keys);
        trim_heap();
        let held = reset_peak();
        let time = timed(sort, keys);
        beside[at] = beside[at].max((peak() - held) as f64 / (1 << 20) as f64);
        let good = time.is_some() && right(keys, want);
        if !good {
            let what = if time.is_none() { "SORT PANICKED" } else { "CHECK FAILED" };
            cell.failed(report, what, name);
        }
        let time = time.filter(|_| good).map(|t| t.as_nanos() as f64 / n as f64);
        times[at].push(time.unwrap_or(f64::NAN));
    }
    // A sort that failed once (NaN, the last in this order) has no time.
    let median = |mut times: Vec<f64>| {
        times.sort_by(f64::total_cmp);
        times.last().filter(|t| t.is_nan()).copied().unwrap_or(times[times.len() / 2])
    };
    (times.into_iter().map(median).collect(), beside)
}

/// The sizes to measure: `BENCH_SIZES`, else the list up to `most`.
fn sizes(most: usize) -> Vec<usize> {
    let given = |list: String| list.split(',').map(|n| n.trim().parse().unwrap()).collect();
    let all: Vec<usize> = std::env::var("BENCH_SIZES").map_or_else(|_| SIZES.to_vec(), given);
    let most = most.min(number("BENCH_MAX").unwrap_or(usize::MAX));
    all.into_iter().filter(|&n| n <= most).collect()
}

/// The shapes of a type: a name, the array of so many keys.
type Shapes<T> = Vec<(String, Box<dyn Fn(usize) -> Vec<T>>)>;

fn shapes_of<T: 'static>(gens: Gens<T>) -> Shapes<T> {
    let boxed = |(f, name): (&'static dyn Fn(usize) -> Vec<T>, &str)| {
        (short_name(name), Box::new(f) as Box<dyn Fn(usize) -> Vec<T>>)
    };
    gens.into_iter().map(boxed).collect()
}

/// A line for the sizes left out.
fn skipped(report: &mut Report, label: &str, size: usize) {
    report.line(&format!("skip,{},{},memory", label, size));
    report.text(&format!("{}, {} keys: skipped (memory)\n", label, thousands(size)));
}

/// The sizes of `COPIED` keys at most of one type: every shape, on copies.
fn copied_sizes<T: Key>(
    report: &mut Report,
    label: &str,
    shapes: &Shapes<T>,
    sorts: &[Sort<T>],
    sizes: &[usize],
) {
    let names: Vec<&str> = sorts.iter().map(|s| s.0).collect();
    for &size in sizes {
        // The arrays, the copy, a buffer as large as one of them.
        let count = super::cold::arrays::<T>(size);
        if report.holds(label, size) {
            continue;
        }
        if !fits((count + 2) * size * std::mem::size_of::<T>()) {
            skipped(report, label, size);
            continue;
        }
        let (started, reps) = (Instant::now(), measurements(size));
        let mut rows: Vec<Row> = Vec::new();
        for (shape, make) in shapes {
            let arrays: Vec<Vec<T>> = (0..count).map(|_| make(size)).collect();
            let cell = Cell { label, size, shape: shape.clone() };
            rows.push((shape.clone(), on_copies(report, &cell, &arrays, sorts, reps)));
        }
        write_rows(report, label, size, &names, &rows, (count, reps), started);
    }
}

/// Sizes of one type, the keys made in place: these shapes of `Giant`. `memory`: the label of the
/// memory's rows, if they are asked for.
fn giant_sizes<T: Giant>(
    report: &mut Report,
    label: &str,
    memory: Option<&str>,
    shapes: &[&str],
    sorts: &[Sort<T>],
    sizes: &[usize],
) {
    let names: Vec<&str> = sorts.iter().map(|s| s.0).collect();
    for &size in sizes {
        // The array, and what the sorts that take the most take beside it.
        let bytes = size * std::mem::size_of::<T>();
        if report.holds(label, size) {
            continue;
        }
        if !fits(bytes + bytes / 20 + (2 << 30)) {
            skipped(report, label, size);
            continue;
        }
        let started = Instant::now();
        let mut keys = vec![T::giant("Unif", 0, size); size];
        let (mut rows, mut held): (Vec<Row>, Vec<Row>) = (Vec::new(), Vec::new());
        let reps = measurements(size);
        for &shape in shapes {
            let shape = match shape {
                "Normale mid" => T::MID,
                "Normale wide" => T::WIDE,
                shape => shape,
            };
            let cell = Cell { label, size, shape: shape.into() };
            let (times, beside) = in_place(report, &cell, &mut keys, sorts, reps);
            rows.push((shape.into(), times));
            held.push((shape.into(), beside));
        }
        if let Some(label) = memory {
            memory_table(report, label, size, &names, &held);
        }
        write_rows(report, label, size, &names, &rows, (1, reps), started);
    }
}

/// The most memory held beside the array by each sort, MiB: raw lines (`row`), then a table.
fn memory_table(report: &mut Report, label: &str, size: usize, names: &[&str], held: &[Row]) {
    let line =
        |cells: Vec<String>| cells.iter().map(|c| format!(" | {:>10}", c)).collect::<String>();
    report.text(&format!("{}, {} keys: MiB held beside the array", label, thousands(size)));
    let head = line(names.iter().map(|n| n.to_string()).collect());
    report.text(&format!("{:<16}{}", "distribution", head));
    for (shape, mib) in held {
        let raw: Vec<String> = mib.iter().map(|x| format!("{:.1}", x)).collect();
        report.line(&format!("row,{},{},{},{}", label, size, shape, raw.join(",")));
        report.text(&format!("{:<16}{}", shape, line(raw)));
    }
    report.text("");
}

/// The lines before a type's rows.
fn title<T>(report: &mut Report, label: &str, shapes: usize, sorts: &[Sort<T>]) {
    let names: Vec<&str> = sorts.iter().map(|s| s.0).collect();
    let columns = format!("cols,{},size,gen,{}", label, names.join(","));
    if report.has(&columns) {
        return;
    }
    report.line("");
    report.line(&format!(
        "== {} ({} distributions; ns per key; ratios other / {}, > 1: {} faster)",
        label, shapes, names[0], names[0]
    ));
    report.line(&columns);
}

/// A run: the files, the machine, then the types asked for.
pub fn run() {
    let details = cpu_details();
    let cores = details.split(", ").find_map(|part| part.strip_suffix(" physical cores"));
    let cores = cores.and_then(|n| n.parse().ok());
    let threads_used = number("BENCH_THREADS")
        .or(cores)
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    rayon::ThreadPoolBuilder::new().num_threads(threads_used).build_global().unwrap();
    let low = std::env::var("BENCH_LOW").is_ok_and(|v| v == "1");
    let mut report = open_report("bench-mt", if low { EXPLAINED_LOW } else { EXPLAINED }, true);
    let started = Instant::now();
    let settings = format!(
        "multithread, a pool of {} threads, fresh copies, 7 to 1 measurements by size{}",
        threads_used,
        fresh_pages()
    );
    if !report.resumed() {
        machine(&mut report, &settings);
        report.text("");
    }
    let r = &mut report;
    if low {
        low_memory(r);
        report.done(started);
        return;
    }
    let types = std::env::var("BENCH_TYPES").unwrap_or_default();
    let wants = |name: &str| types.is_empty() || types.split(',').any(|t| t.trim() == name);

    macro_rules! sorts {
        ($t:ty, $rayon:expr $(, $more:expr)*) => {{
            let sorts: Vec<Sort<$t>> = vec![
                ("voracious", |a| a.voracious_mt().sort()),
                ("rayon", $rayon),
                $($more),*
            ];
            sorts
        }};
    }
    macro_rules! numbers {
        ($t:ty, $rayon:expr, $gens:expr) => {
            if wants(stringify!($t)) {
                let (label, shapes) = (concat!(stringify!($t), " mt"), shapes_of($gens));
                let sorts = sorts!(
                    $t,
                    $rayon,
                    ("rdst", |a| a.radix_sort_unstable()),
                    ("tessera", |a| tessera_order::par_sort(a)),
                    ("v1", |a| V1::voracious_mt_sort(a, threads()))
                );
                title(r, label, shapes.len(), &sorts);
                let copied = number("BENCH_COPIED").unwrap_or(COPIED);
                let (small, large): (Vec<usize>, Vec<usize>) =
                    sizes(usize::MAX).into_iter().partition(|&n| n <= copied);
                copied_sizes(r, label, &shapes, &sorts, &small);
                giant_sizes(r, label, None, &GIANT, &sorts, &large);
            }
        };
    }
    numbers!(
        u32,
        |a| a.par_sort_unstable(),
        all(g::unsigned_u32::generators_u32(), g::int_extra::extra_u32::generators())
    );
    numbers!(
        u64,
        |a| a.par_sort_unstable(),
        all(
            all(g::unsigned_u64::generators_u64(), g::int_extra::extra_u64::generators()),
            g::wide64_extra::generators_u64()
        )
    );
    numbers!(
        f32,
        |a| a.par_sort_unstable_by(f32::total_cmp),
        all(g::float_32::generators_f32(), g::float_extra::extra_f32::generators())
    );
    numbers!(
        f64,
        |a| a.par_sort_unstable_by(f64::total_cmp),
        all(g::float_64::generators_f64(), g::float_extra::extra_f64::generators())
    );
    numbers!(
        i32,
        |a| a.par_sort_unstable(),
        all(
            all(g::signed_i32::generators_i32(), g::int_extra::extra_i32::generators()),
            g::signed_cross::cross_i32::generators()
        )
    );
    numbers!(
        i64,
        |a| a.par_sort_unstable(),
        all(
            all(
                all(g::signed_i64::generators_i64(), g::int_extra::extra_i64::generators()),
                g::wide64_extra::generators_i64()
            ),
            g::signed_cross::cross_i64::generators()
        )
    );
    if wants("char") {
        let gens = all(g::char::generators_char(), g::narrow_extra::extra_char::generators());
        let shapes = shapes_of(gens);
        let sorts = sorts!(
            char,
            |a| a.par_sort_unstable(),
            ("tessera", |a| tessera_order::par_sort(a)),
            ("v1", |a| V1::voracious_mt_sort(a, threads()))
        );
        title(r, "char mt", shapes.len(), &sorts);
        copied_sizes(r, "char mt", &shapes, &sorts, &sizes(MOST_OTHERS));
    }

    macro_rules! arrays {
        ($e:ty, $n:literal, $rayon:expr $(, $more:expr)*) => {
            if wants("arrays") {
                type A = [$e; $n];
                let label = concat!("[", stringify!($e), "; ", stringify!($n), "] mt");
                let shape = |name: &'static str| -> Box<dyn Fn(usize) -> Vec<A>> {
                    Box::new(move |n| (0..n).into_par_iter().map(|i| made(name, i, n)).collect())
                };
                let shapes: Shapes<A> =
                    SHAPES.iter().map(|&name| (name.replace('_', " "), shape(name))).collect();
                let sorts = sorts!(
                    A, $rayon,
                    ("rdst", |a| Whole::of(a).radix_sort_unstable())
                    $(, $more)*
                );
                title(r, label, shapes.len(), &sorts);
                copied_sizes(r, label, &shapes, &sorts, &sizes(MOST_OTHERS));
            }
        };
    }
    // `tessera-order` takes tuples, and voracious 1.2.2 integers: 128 bits at most.
    macro_rules! two {
        ($e:ty, $rayon:expr) => {
            arrays!(
                $e,
                2,
                $rayon,
                ("tessera", |a| tessera_order::par_sort_by_key(a, |k| (k[0], k[1]))),
                ("v1", |a| V1::voracious_mt_sort(Whole::of(a), threads()))
            )
        };
    }
    macro_rules! three {
        ($e:ty, $rayon:expr) => {
            arrays!(
                $e,
                3,
                $rayon,
                ("tessera", |a| tessera_order::par_sort_by_key(a, |k| (k[0], k[1], k[2]))),
                ("v1", |a| V1::voracious_mt_sort(Whole::of(a), threads()))
            )
        };
    }
    macro_rules! four {
        ($e:ty, $rayon:expr) => {
            arrays!(
                $e,
                4,
                $rayon,
                ("tessera", |a| tessera_order::par_sort_by_key(a, |k| (k[0], k[1], k[2], k[3]))),
                ("v1", |a| V1::voracious_mt_sort(Whole::of(a), threads()))
            )
        };
    }
    two!(u32, |a| a.par_sort_unstable());
    two!(i32, |a| a.par_sort_unstable());
    two!(f32, |a| a.par_sort_unstable_by(Key::order));
    two!(u64, |a| a.par_sort_unstable());
    two!(i64, |a| a.par_sort_unstable());
    two!(f64, |a| a.par_sort_unstable_by(Key::order));
    three!(u32, |a| a.par_sort_unstable());
    three!(f32, |a| a.par_sort_unstable_by(Key::order));
    four!(u32, |a| a.par_sort_unstable());
    four!(i32, |a| a.par_sort_unstable());
    arrays!(
        u8,
        16,
        |a| a.par_sort_unstable(),
        ("tessera", |a| tessera_order::par_sort(a)),
        ("v1", |a| V1::voracious_mt_sort(Whole::of(a), threads()))
    );
    arrays!(
        u16,
        8,
        |a| a.par_sort_unstable(),
        ("tessera", |a| tessera_order::par_sort_by_key(a, |k| {
            (k[0], k[1], k[2], k[3], k[4], k[5], k[6], k[7])
        })),
        ("v1", |a| V1::voracious_mt_sort(Whole::of(a), threads()))
    );
    arrays!(u64, 3, |a| a.par_sort_unstable());
    arrays!(f64, 3, |a| a.par_sort_unstable_by(Key::order));
    arrays!(i64, 4, |a| a.par_sort_unstable());
    arrays!(f64, 4, |a| a.par_sort_unstable_by(Key::order));
    arrays!(u8, 32, |a| a.par_sort_unstable());

    report.line("");
    report.done(started);
}
