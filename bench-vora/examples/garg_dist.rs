//! Dev only (feature `ab`): gargantua multithread on every distribution of
//! the generators, next to `voracious_mt()` with a low memory (`mt`) and the single-thread
//! sort (`one`).
//!
//! Env: T=a primitive type, pair ([u64; 2]), three or four words (default u32); RIVALS=1:
//! rayon's sort (`rayon`), rdst's (`rdst`) and tessera-order's (`tessera`) too, each in a pool of
//! THREADS threads made before the timer starts, as gargantua's variants with `R` (the caller's
//! pool) (always for the arrays, which have no `mt`; their `one`: std's);
//! SIZES (keys, comma-separated); THREADS;
//! LIBS=name+name=library,...: sorts of shared libraries too, a C function
//! `<name>_<T>(keys, n, threads)` each (left out for the types it has not);
//! VARIANTS (gargantua's letters; empty: none); RULE=threads: the sort as called
//! (`voracious_mt().sort()`) outside of any pool, the global one having so many threads,
//! whatever THREADS (`auto`), and as it was before the rule on the size (`before`: one thread
//! under 1 MiB of keys, then the split through slots, a thread per 512 KiB); ASK=2,4,...: the
//! same with so many threads asked for (`ask2`, `ask4`...); REPS (5); GENS=a,b (only these,
//! names as printed); ONE=0 (no single-thread column); CHECK=full (each result against
//! `sort_unstable`; default: the order of successive keys and their sum, mixed). Each sort on a
//! fresh copy made outside the timer, the columns in a new random order every round. Output: one
//! line per cell, `column=ns` per key (median).

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

use rayon::slice::ParallelSliceMut;
use rdst::RadixSort as _;
use std::time::Instant;
use voracious_radix_sort::Voracious;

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
ordered!(cmp: u8, i8, u16, i16, u32, i32, u64, i64, bool, char, u128, i128);
impl<const N: usize> Ordered for [u64; N] {
    fn order(&self, other: &Self) -> std::cmp::Ordering { self.cmp(other) }
}
ordered!(total_cmp: f32, f64);

/// The arrays of narrower words: rayon's sort only.
macro_rules! narrow {
    ($($w:ty),*) => {$(
        impl<const N: usize> Ordered for [$w; N] {
            fn order(&self, other: &Self) -> std::cmp::Ordering { self.cmp(other) }
        }
        impl<const N: usize> Rivals for [$w; N] {
            fn rayon(keys: &mut [Self]) { keys.par_sort_unstable() }
            const RDST: Option<fn(&mut [Self])> = None;
        }
    )*};
}
narrow!(u32, u16, u8);

/// The other multithread sorts.
trait Rivals: Ordered + Send + Sync {
    /// `par_sort_unstable`, in the keys' order.
    fn rayon(keys: &mut [Self]) { keys.par_sort_unstable_by(Self::order) }
    /// `rdst`'s sort, `None` if it has no such keys.
    const RDST: Option<fn(&mut [Self])>;
    /// `tessera-order`'s sort, the same.
    const TESSERA: Option<fn(&mut [Self])> = None;
}
macro_rules! rivals {
    ($($t:ty),*) => {$(
        impl Rivals for $t {
            fn rayon(keys: &mut [Self]) { keys.par_sort_unstable() }
            const RDST: Option<fn(&mut [Self])> = Some(|keys| keys.radix_sort_unstable());
            const TESSERA: Option<fn(&mut [Self])> = Some(tessera_order::par_sort);
        }
    )*};
}
rivals!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128);
impl Rivals for f32 {
    const RDST: Option<fn(&mut [Self])> = Some(|keys| keys.radix_sort_unstable());
    const TESSERA: Option<fn(&mut [Self])> = Some(tessera_order::par_sort);
}
impl Rivals for f64 {
    const RDST: Option<fn(&mut [Self])> = Some(|keys| keys.radix_sort_unstable());
    const TESSERA: Option<fn(&mut [Self])> = Some(tessera_order::par_sort);
}
impl Rivals for bool {
    const RDST: Option<fn(&mut [Self])> = None;
}
impl Rivals for char {
    const RDST: Option<fn(&mut [Self])> = None;
}

/// An array of words as a key of rdst's.
#[derive(Clone, Copy)]
#[repr(transparent)]
struct Words<const N: usize>([u64; N]);
impl<const N: usize> rdst::RadixKey for Words<N> {
    const LEVELS: usize = 8 * N;
    #[inline]
    fn get_level(&self, level: usize) -> u8 { (self.0[N - 1 - level / 8] >> (level % 8 * 8)) as u8 }
}
impl<const N: usize> Rivals for [u64; N]
where
    [u64; N]: Ordered,
{
    fn rayon(keys: &mut [Self]) { keys.par_sort_unstable() }
    const RDST: Option<fn(&mut [Self])> = Some(|keys| {
        // SAFETY: a transparent array of the same type; same borrow.
        unsafe { &mut *(keys as *mut [[u64; N]] as *mut [Words<N>]) }.radix_sort_unstable()
    });
}

/// Shared libraries (`LIBS`), kept loaded to the end.
mod libs {
    use std::ffi::{c_char, c_void, CString};

    #[cfg(windows)]
    #[link(name = "kernel32")]
    extern "system" {
        #[link_name = "LoadLibraryA"]
        fn open(path: *const c_char) -> *mut c_void;
        #[link_name = "GetProcAddress"]
        fn symbol(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    #[cfg(unix)]
    extern "C" {
        fn dlopen(path: *const c_char, flags: i32) -> *mut c_void;
        #[link_name = "dlsym"]
        fn symbol(library: *mut c_void, name: *const c_char) -> *mut c_void;
    }
    /// RTLD_NOW.
    #[cfg(unix)]
    unsafe fn open(path: *const c_char) -> *mut c_void { unsafe { dlopen(path, 2) } }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn TerminateProcess(process: *mut c_void, code: u32) -> i32;
    }
    #[cfg(unix)]
    extern "C" {
        fn _exit(code: i32) -> !;
    }

    /// Ends the process without the libraries' destructors, which may wait for threads that
    /// the system has ended.
    pub fn leave() {
        use std::io::Write;
        std::io::stdout().flush().unwrap();
        // SAFETY: nothing of the bench is left to do.
        #[cfg(windows)]
        unsafe {
            TerminateProcess(GetCurrentProcess(), 0)
        };
        #[cfg(unix)]
        unsafe {
            _exit(0)
        };
    }

    pub type Sort = unsafe extern "C" fn(*mut c_void, usize, usize);

    /// The function `name` of the library at `path`, if it has one.
    pub fn sort(path: &str, name: &str) -> Option<Sort> {
        let c = |s: &str| CString::new(s).unwrap();
        // SAFETY: the libraries are those of the person who runs the bench; a pointer that
        // is not null is that of a function of this type (`LIBS`).
        unsafe {
            let library = open(c(path).as_ptr());
            assert!(!library.is_null(), "no library {}", path);
            let at = symbol(library, c(name).as_ptr());
            (!at.is_null()).then(|| std::mem::transmute::<*mut c_void, Sort>(at))
        }
    }
}

/// The columns of `LIBS` for the type `name`.
fn external<T: Copy + 'static>(name: &str, t: usize) -> Vec<Column<T>> {
    let list = env("LIBS", "");
    let libraries = list.split(',').filter_map(|l| l.split_once('='));
    let sorts = libraries.flat_map(|(names, path)| names.split('+').map(move |n| (n, path)));
    sorts
        .filter_map(|(sort, path)| {
            let f = libs::sort(path, &format!("{sort}_{name}"))?;
            // SAFETY: the keys of the slice, whose type is that of the function's name.
            let run = move |a: &mut [T]| unsafe { f(a.as_mut_ptr().cast(), a.len(), t) };
            Some((sort.to_string(), Box::new(run) as Box<dyn Fn(&mut [T])>))
        })
        .collect()
}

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
    (0..n)
        .map(|_| match rng(&mut s) {
            r if r % rare == 0 => key(rng(&mut s)),
            _ => key(0x7654_3210_7654_3210),
        })
        .collect()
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

/// The sum of a mix of each key's bytes: the same for the same keys in any order, another
/// one (but once in 2^64) when a key is lost, there twice, or has a bit changed: what the
/// order of successive keys does not tell.
fn total<T: Copy>(keys: &[T]) -> u64 {
    let word = |k: &T| {
        // SAFETY: the bytes of a plain key without padding, read as bytes.
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts((k as *const T).cast(), size_of::<T>()) };
        let mut mixed = 0u64;
        for part in bytes.chunks(8) {
            let mut eight = [0; 8];
            eight[..part.len()].copy_from_slice(part);
            mixed = (mixed ^ u64::from_ne_bytes(eight)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            mixed ^= mixed >> 29;
        }
        mixed
    };
    keys.iter().map(word).fold(0, u64::wrapping_add)
}

/// The median ns per key of each column on fresh copies of `input`.
fn cell<T: Ordered>(input: &[T], cols: &[Column<T>], reps: usize, s: &mut u64) -> Vec<f64> {
    let mut want = Vec::new();
    if env("CHECK", "order") == "full" {
        want = input.to_vec();
        want.sort_unstable_by(T::order);
    }
    let keys = total(input);
    let mut ns = vec![Vec::new(); cols.len()];
    for _ in 0..reps {
        for c in order(cols.len(), s) {
            let mut a = input.to_vec();
            let t = Instant::now();
            cols[c].1(&mut a);
            ns[c].push(t.elapsed().as_nanos() as f64 / input.len() as f64);
            let sorted = a.is_sorted_by(|x, y| x.order(y).is_le());
            assert!(total(&a) == keys, "keys lost or changed: {}", cols[c].0);
            assert!(sorted && (want.is_empty() || same(&a, &want)), "wrong: {}", cols[c].0);
        }
    }
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    ns.into_iter().map(median).collect()
}

/// One call of `sort` (gargantua), in milliseconds: `name:alone` for what one thread did
/// alone, `alone>job*tasks` for each job of several tasks (the time alone before it).
fn steps<T: Rivals>(input: &[T], sort: &dyn Fn(&mut [T])) -> String {
    let mut a = input.to_vec();
    voracious_radix_sort::ab_gargantua_steps();
    voracious_radix_sort::ab_gargantua_routes();
    voracious_radix_sort::ab_gargantua_watch_routes(true);
    sort(&mut a);
    voracious_radix_sort::ab_gargantua_watch_routes(false);
    let ms = |x: u64| x as f64 / 1e6;
    // The routes first (`ROUTES=1` alone: only them): the share of the keys on each and
    // the thread nanoseconds per key there.
    let share = |keys: u64| 100.0 * keys as f64 / input.len().max(1) as f64;
    let routes: String = voracious_radix_sort::ab_gargantua_routes()
        .iter()
        .map(|&(name, keys, ns)| {
            format!(" {name}={:.0}%@{:.2}", share(keys), ns as f64 / keys.max(1) as f64)
        })
        .collect();
    let steps = voracious_radix_sort::ab_gargantua_steps();
    if env("ROUTES", "0") == "1" {
        return format!(" routes:{routes}");
    }
    let steps: String = steps
        .iter()
        .map(|&(name, alone, job, tasks)| match tasks {
            0 => format!(" {name}:{:.3}", ms(alone)),
            _ => format!(" {:.2}>{:.2}*{tasks}", ms(alone), ms(job)),
        })
        .collect();
    format!("{steps} routes:{routes}")
}

/// How the threads of `sort` (gargantua) spend three calls: the share of the jobs' thread
/// time spent waiting for a job's last task, and the share of the calls outside any job
/// (one thread works).
fn waiting<T: Rivals>(input: &[T], sort: &dyn Fn(&mut [T])) -> String {
    voracious_radix_sort::ab_gargantua_waits();
    let mut wall = 0;
    for _ in 0..3 {
        let mut a = input.to_vec();
        let t = Instant::now();
        sort(&mut a);
        wall += t.elapsed().as_nanos() as u64;
    }
    let [busy, span, jobs, coming] = voracious_radix_sort::ab_gargantua_waits().map(|x| x as f64);
    let wall = wall as f64;
    format!(
        "wait={:.0}% coming={:.0}% serial={:.0}%",
        100.0 * (1.0 - busy / span.max(1.0)),
        100.0 * coming / span.max(1.0),
        100.0 * (1.0 - jobs / wall)
    )
}

fn run<T: Rivals>(
    name: &str,
    gens: Gens<T>,
    garg: fn(&str, &mut [T], usize) -> bool,
    mt: Option<fn(&mut [T], usize)>,
    auto: Option<fn(&mut [T], usize)>,
    one: fn(&mut [T]),
) {
    let (reps, only) = (numbers("REPS", "5")[0], env("GENS", ""));
    // The threads of the global pool, for the sort as called (`RULE`).
    let rule = numbers("RULE", "0")[0];
    if rule > 0 {
        rayon::ThreadPoolBuilder::new().num_threads(rule).build_global().unwrap();
    }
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
                // The pool of `t` threads of the sorts that take the caller's: the variants
                // of gargantua with `R` (called in it), rayon, rdst.
                let pool = rayon::ThreadPoolBuilder::new().num_threads(t).build().unwrap();
                let pool = std::sync::Arc::new(pool);
                let variants = env("VARIANTS", "a24slmgbonew");
                for v in variants.split(',').filter(|v| !v.is_empty()).map(String::from) {
                    // `OFF`: the same variant with steps in front of the engine left out.
                    for off in numbers("OFF", "0") {
                        let (v, pool) = (v.clone(), pool.clone());
                        let sort = move |a: &mut [T]| {
                            let mut work = || {
                                voracious_radix_sort::ab_gargantua_steps_off(off as u32);
                                assert!(garg(&v, a, t));
                                voracious_radix_sort::ab_gargantua_steps_off(0);
                            };
                            if v.contains('R') {
                                pool.install(work)
                            } else {
                                work()
                            }
                        };
                        let name = match off {
                            0 => format!("garg{}", cols.len()),
                            off => format!("off{off}"),
                        };
                        cols.push((name, Box::new(sort)));
                    }
                }
                if let Some(auto) = auto.filter(|_| rule > 0) {
                    cols.push(("auto".into(), Box::new(move |a| auto(a, 0))));
                    // `ASK`: the same sort with these numbers of threads asked for.
                    for asked in numbers("ASK", "0").into_iter().filter(|&asked| asked > 0) {
                        cols.push((format!("ask{asked}"), Box::new(move |a| auto(a, asked))));
                    }
                    let before = move |a: &mut [T]| match std::mem::size_of_val(a) {
                        bytes if bytes < 1 << 20 => one(a),
                        bytes => {
                            let threads = rule.min(bytes >> 19);
                            assert!(garg("a24slmgbonewARU", a, threads))
                        },
                    };
                    cols.push(("before".into(), Box::new(before)));
                }
                if let Some(mt) = mt {
                    cols.push(("mt".into(), Box::new(move |a| mt(a, t))));
                }
                if mt.is_none() || env("RIVALS", "0") == "1" {
                    let of = |sort: fn(&mut [T])| -> Box<dyn Fn(&mut [T])> {
                        let pool = pool.clone();
                        Box::new(move |a| pool.install(|| sort(a)))
                    };
                    cols.push(("rayon".into(), of(T::rayon)));
                    cols.extend(T::RDST.map(|sort| ("rdst".into(), of(sort))));
                    cols.extend(T::TESSERA.map(|sort| ("tessera".into(), of(sort))));
                }
                cols.extend(external(name, t));
                if env("ONE", "1") == "1" {
                    cols.push(("one".into(), Box::new(one)));
                }
                let ns = cell(&input, &cols, reps, &mut s);
                print!("{name} {n} t{t} {title}");
                cols.iter().zip(ns).for_each(|((c, _), x)| print!(" {c}={x:.2}"));
                if env("STEPS", "0") == "1" || env("ROUTES", "0") == "1" {
                    print!(" steps:{}", steps(&input, &cols[0].1));
                }
                if env("WAIT", "0") == "1" {
                    print!(" {}", waiting(&input, &cols[0].1));
                }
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

/// The generators of 128-bit keys, each key made another one by `of`.
fn made_of<T: 'static>(gens: Gens<u128>, of: fn(u128) -> T) -> Gens<T> {
    gens.into_iter()
        .map(|(gen, name)| -> (&'static dyn Fn(usize) -> Vec<T>, _) {
            (Box::leak(Box::new(move |n| gen(n).into_iter().map(of).collect())), name)
        })
        .collect()
}

/// 128 bits out of 64 random ones.
fn wide(x: u64) -> u128 { u128::from(x) << 64 | u128::from(x.wrapping_mul(0x9E37_79B9_7F4A_7C15)) }

fn main() {
    // TUNE=whole=2097152,uneven=4: gargantua's measured sizes given other values (a sweep).
    for given in env("TUNE", "").split(',').filter(|given| !given.is_empty()) {
        let (name, value) = given.split_once('=').expect("TUNE: name=value");
        let value = value.parse().expect("TUNE: a number");
        let known = voracious_radix_sort::ab_gargantua_tune(name, value);
        assert!(known, "TUNE: no size named {}", name);
    }
    use generators::*;
    use voracious_radix_sort as v;
    macro_rules! bench {
        ($name:expr, $garg:ident, $first:expr, [$($more:expr),*], $key:expr, $int:expr) => {{
            let gens = $first;
            $(let gens: Vec<_> = gens.into_iter().chain($more).collect();)*
            run($name, with_own(gens, $key, $int), v::$garg,
                Some(|a, t| a.voracious_mt().threads(t).low_memory(true).sort()),
                Some(|a, t| a.voracious_mt().threads(t).sort()), |a| a.voracious().sort());
        }};
    }
    let wide_gens = || {
        let mut gens = unsigned_u128::generators_u128();
        gens.extend(int128_extra::extra_u128::generators());
        gens.extend(wide128_extra::generators_u128());
        with_own(gens, wide, u128::from)
    };
    macro_rules! arrays {
        ($name:expr, $garg:ident, $of:expr) => {
            run($name, made_of(wide_gens(), $of), v::$garg, None, None, |a| a.sort_unstable())
        };
    }
    match env("T", "u32").as_str() {
        "u128" => run(
            "u128",
            wide_gens(),
            v::ab_gargantua_mt_u128,
            Some(|a, t| a.voracious_mt().threads(t).low_memory(true).sort()),
            Some(|a, t| a.voracious_mt().threads(t).sort()),
            |a| a.voracious().sort(),
        ),
        "i128" => run(
            "i128",
            made_of(wide_gens(), |x| x as i128),
            v::ab_gargantua_mt_i128,
            Some(|a, t| a.voracious_mt().threads(t).low_memory(true).sort()),
            Some(|a, t| a.voracious_mt().threads(t).sort()),
            |a| a.voracious().sort(),
        ),
        "pair" => arrays!("pair", ab_gargantua_mt_pair, |x| [(x >> 64) as u64, x as u64]),
        // The 64 high bits of the 128-bit keys in 2 or 4 words; all of them in 4 or 16.
        "u32x2" => {
            arrays!("u32x2", ab_gargantua_mt_u32x2, |x| [(x >> 96) as u32, (x >> 64) as u32])
        },
        "u16x4" => arrays!("u16x4", ab_gargantua_mt_u16x4, |x| [
            (x >> 112) as u16,
            (x >> 96) as u16,
            (x >> 80) as u16,
            (x >> 64) as u16
        ]),
        "u32x4" => arrays!("u32x4", ab_gargantua_mt_u32x4, |x| [
            (x >> 96) as u32,
            (x >> 64) as u32,
            (x >> 32) as u32,
            x as u32
        ]),
        "u8x16" => arrays!("u8x16", ab_gargantua_mt_u8x16, |x| x.to_be_bytes()),
        "three" => {
            arrays!("three", ab_gargantua_mt_three, |x| [(x >> 64) as u64, x as u64, !(x as u64)])
        },
        // The words of 128-bit keys around a constant one, a last one that says it again.
        "four" => arrays!("four", ab_gargantua_mt_four, |x| [
            (x >> 64) as u64,
            7,
            x as u64,
            x as u64 ^ (x >> 64) as u64
        ]),
        "u32" => bench!(
            "u32",
            ab_gargantua_mt_u32,
            unsigned_u32::generators_u32(),
            [int_extra::extra_u32::generators()],
            |x| x as u32,
            |x| x as u32
        ),
        "u64" => bench!(
            "u64",
            ab_gargantua_mt_u64,
            unsigned_u64::generators_u64(),
            [int_extra::extra_u64::generators(), wide64_extra::generators_u64()],
            |x| x,
            |x| x
        ),
        "i32" => bench!(
            "i32",
            ab_gargantua_mt_i32,
            signed_i32::generators_i32(),
            [int_extra::extra_i32::generators(), signed_cross::cross_i32::generators()],
            |x| x as i32,
            |x| x as i32
        ),
        "i64" => bench!(
            "i64",
            ab_gargantua_mt_i64,
            signed_i64::generators_i64(),
            [
                int_extra::extra_i64::generators(),
                wide64_extra::generators_i64(),
                signed_cross::cross_i64::generators()
            ],
            |x| x as i64,
            |x| x as i64
        ),
        // Random keys: of both signs, up to 1.
        "f32" => bench!(
            "f32",
            ab_gargantua_mt_f32,
            float_32::generators_f32(),
            [float_extra::extra_f32::generators()],
            |x| (x as i64 as f64 / i64::MAX as f64) as f32,
            |x| x as f32
        ),
        "f64" => bench!(
            "f64",
            ab_gargantua_mt_f64,
            float_64::generators_f64(),
            [float_extra::extra_f64::generators()],
            |x| x as i64 as f64 / i64::MAX as f64,
            |x| x as f64
        ),
        "u16" => bench!(
            "u16",
            ab_gargantua_mt_u16,
            unsigned_u16::generators_u16(),
            [narrow_extra::extra_u16::generators()],
            |x| x as u16,
            |x| x as u16
        ),
        "i16" => bench!(
            "i16",
            ab_gargantua_mt_i16,
            signed_i16::generators_i16(),
            [narrow_extra::extra_i16::generators(), signed_cross::cross_i16::generators()],
            |x| x as i16,
            |x| x as i16
        ),
        "u8" => bench!(
            "u8",
            ab_gargantua_mt_u8,
            unsigned_u8::generators_u8(),
            [narrow_extra::extra_u8::generators()],
            |x| x as u8,
            |x| x as u8
        ),
        "i8" => bench!(
            "i8",
            ab_gargantua_mt_i8,
            signed_i8::generators_i8(),
            [narrow_extra::extra_i8::generators(), signed_cross::cross_i8::generators()],
            |x| x as i8,
            |x| x as i8
        ),
        "bool" => bench!(
            "bool",
            ab_gargantua_mt_bool,
            boolean::generators_bool(),
            [],
            |x| x % 2 == 1,
            |x| x % 2 == 1
        ),
        "char" => bench!(
            "char",
            ab_gargantua_mt_char,
            r#char::generators_char(),
            [narrow_extra::extra_char::generators()],
            |x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('a'),
            |x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('a')
        ),
        other => panic!("no type {}", other),
    }
    if !env("LIBS", "").is_empty() {
        libs::leave();
    }
}
