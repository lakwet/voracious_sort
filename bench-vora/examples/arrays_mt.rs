//! Slices of arrays of a fixed length (`[u32; 2]`, `[f64; 3]`...) in dictionary order: ours on
//! THREADS threads (`mt`) and on one (`one`), against rayon's `par_sort_unstable` and rdst's
//! sort in a pool of THREADS threads, and the standard library's `sort_unstable` (`std`, up to
//! ONE keys, as `one`). ns per array, medians of REPS sorts, the order checked; the columns take
//! turns on the same arrays. SIZES, TYPES, SHAPES, THREADS, REPS (5), ONE;
//! FRESH=1: buffers on new pages, as in a program's only sort.
//! cargo run --release --example arrays_mt --features mt
#[path = "common/fresh_pages.rs"] mod fresh_pages;
#[global_allocator]
static ALLOC: fresh_pages::Fresh = fresh_pages::Fresh;

use rayon::prelude::*;
use rdst::RadixSort as _;
use std::cmp::Ordering;
use std::time::Instant;
use voracious_radix_sort::Voracious;

fn env(name: &str, default: &str) -> String { std::env::var(name).unwrap_or(default.into()) }

fn list(name: &str, default: &str) -> Vec<String> {
    env(name, default).split(',').map(|x| x.trim().to_string()).collect()
}

/// `i` scrambled: 64 even bits.
fn bits(i: u64) -> u64 {
    let z = i.wrapping_add(55).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The elements of the arrays.
trait Element: Copy + Send + Sync + 'static {
    /// The element of 64 even bits.
    fn of(bits: u64) -> Self;
    /// The element of a small whole number.
    fn small(x: u64) -> Self;
    fn order(&self, other: &Self) -> Ordering;
    /// Its bytes in its order, `level` 0 the lowest.
    fn byte(&self, level: usize) -> u8;
}
macro_rules! element {
    ($($t:ty, $u:ty, $of:expr, $small:expr, $order:expr, $coded:expr;)*) => {$(
        impl Element for $t {
            fn of(bits: u64) -> Self { $of(bits) }
            fn small(x: u64) -> Self { $small(x) }
            #[inline(always)]
            fn order(&self, other: &Self) -> Ordering { $order(self, other) }
            #[inline(always)]
            fn byte(&self, level: usize) -> u8 { ($coded(*self) as $u >> (8 * level)) as u8 }
        }
    )*};
}
/// A float's bits in the order of `total_cmp`.
#[inline(always)]
fn coded_32(x: f32) -> u32 {
    let bits = x.to_bits();
    bits ^ (((bits as i32 >> 31) as u32) | 1 << 31)
}
#[inline(always)]
fn coded_64(x: f64) -> u64 {
    let bits = x.to_bits();
    bits ^ (((bits as i64 >> 63) as u64) | 1 << 63)
}
element!(
    u8, u8, |b| b as u8, |x| x as u8, u8::cmp, |x| x;
    u32, u32, |b| b as u32, |x| x as u32, u32::cmp, |x| x;
    u64, u64, |b| b, |x| x, u64::cmp, |x| x;
    i32, u32, |b| b as i32, |x| x as i32 - 50, i32::cmp, |x: i32| x ^ i32::MIN;
    i64, u64, |b| b as i64, |x| x as i64 - 50, i64::cmp, |x: i64| x ^ i64::MIN;
    f32, u32, |b| (b as i64 >> 32) as f32 / 1e6, |x| x as f32 - 50.0, f32::total_cmp, coded_32;
    f64, u64, |b| b as i64 as f64 / 1e15, |x| x as f64 - 50.0, f64::total_cmp, coded_64;
);

/// An array as a key of rdst's.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Key<E, const N: usize>([E; N]);
impl<E: Element, const N: usize> rdst::RadixKey for Key<E, N> {
    const LEVELS: usize = N * size_of::<E>();
    #[inline(always)]
    fn get_level(&self, level: usize) -> u8 {
        self.0[N - 1 - level / size_of::<E>()].byte(level % size_of::<E>())
    }
}

fn order<E: Element, const N: usize>(a: &[E; N], b: &[E; N]) -> Ordering {
    let unequal = |(x, y): (&E, &E)| Some(x.order(y)).filter(|o| o.is_ne());
    a.iter().zip(b).find_map(unequal).unwrap_or(Ordering::Equal)
}

/// The array `i` of `n` of a shape.
fn made<E: Element, const N: usize>(shape: &str, i: usize, n: usize) -> [E; N] {
    let at = |j: usize| (i * N + j) as u64;
    std::array::from_fn(|j| match shape {
        "Unif" => E::of(bits(at(j))),
        // A few values first (a category, a day), the others even.
        "First_100" if j == 0 => E::small(bits(at(j)) % 100),
        "First_100" => E::of(bits(at(j))),
        // Every element among a hundred values.
        "Small_100" => E::small(bits(at(j)) % 100),
        // All equal but the last element.
        "Last" if j + 1 < N => E::small(7),
        "Last" => E::of(bits(at(j))),
        // In order, one array in a hundred elsewhere.
        "Almost" if bits(i as u64) % 100 == 0 => E::of(bits(at(j))),
        "Almost" if j == 0 => E::small(i as u64 * 100 / n as u64),
        "Almost" if j == 1 => E::small(i as u64 % (n as u64 / 100).max(1) * 100 / n as u64),
        "Almost" => E::small(7),
        _ => panic!("no shape {shape}"),
    })
}

type Sort<'a, T> = (&'a str, Box<dyn Fn(&mut [T]) + 'a>);

macro_rules! run {
    ($E:ty, $N:literal) => {{
        type A = [$E; $N];
        let name = concat!("[", stringify!($E), "x", stringify!($N), "]");
        let threads: usize = env("THREADS", "8").parse().unwrap();
        let reps: usize = env("REPS", "5").parse().unwrap();
        let one: usize = env("ONE", "3000000").parse().unwrap();
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap();
        let wanted = list("TYPES", "");
        let wanted = wanted[0].is_empty() || wanted.iter().any(|t| *t == name[1..name.len() - 1]);
        for n in list("SIZES", "100000,1000000,10000000").iter().filter(|_| wanted) {
            let n: usize = n.parse().unwrap();
            for shape in list("SHAPES", "Unif,First_100,Small_100,Last,Almost") {
                let keys: Vec<A> = (0..n).map(|i| made(&shape, i, n)).collect();
                let mut sorts: Vec<Sort<A>> = vec![
                    ("mt", Box::new(|a| pool.install(|| a.voracious_mt().threads(threads).sort()))),
                    ("rayon", Box::new(|a| pool.install(|| a.par_sort_unstable_by(order)))),
                    ("rdst", Box::new(|a| {
                        // SAFETY: a transparent struct of the same array; same borrow.
                        let keys = unsafe { &mut *(a as *mut [A] as *mut [Key<$E, $N>]) };
                        pool.install(|| keys.radix_sort_unstable())
                    })),
                ];
                // WAYS=1,2,3 (feature `ab`): the way of the multithread sort forced.
                #[cfg(feature = "ab")]
                for (way, name) in [(1usize, "way1"), (2, "way2"), (3, "way3")] {
                    if list("WAYS", "").contains(&way.to_string()) {
                        let pool = &pool;
                        sorts.push((name, Box::new(move |a: &mut [A]| {
                            voracious_radix_sort::ab_gargantua_tune("way", way);
                            pool.install(|| a.voracious_mt().threads(threads).sort());
                            voracious_radix_sort::ab_gargantua_tune("way", 0);
                        })));
                    }
                }
                if n <= one {
                    sorts.push(("one", Box::new(|a| a.voracious().sort())));
                    sorts.push(("std", Box::new(|a| a.sort_unstable_by(order))));
                }
                let mut times = vec![Vec::new(); sorts.len()];
                for _ in 0..reps {
                    for ((sort, call), times) in sorts.iter().zip(&mut times) {
                        let mut got = keys.clone();
                        let start = Instant::now();
                        call(&mut got);
                        times.push(start.elapsed().as_secs_f64() * 1e9 / n as f64);
                        let right = got.windows(2).all(|w| order(&w[0], &w[1]).is_le());
                        assert!(right, "{} {} {} {}: out of order", name, n, shape, sort);
                    }
                }
                print!("{} {n} t{threads} {shape}", &name[1..name.len() - 1]);
                for ((sort, _), times) in sorts.iter().zip(&mut times) {
                    times.sort_by(f64::total_cmp);
                    print!(" {sort}={:.2}", times[times.len() / 2]);
                }
                println!();
            }
        }
    }};
}

fn main() {
    run!(u32, 2);
    run!(i32, 2);
    run!(f32, 2);
    run!(u32, 3);
    run!(f32, 3);
    run!(i32, 4);
    run!(u64, 2);
    run!(i64, 2);
    run!(f64, 2);
    run!(u64, 3);
    run!(f64, 3);
    run!(i64, 4);
    run!(f64, 4);
    run!(u8, 16);
}
