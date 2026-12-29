//! Giant arrays next to other sorts (dev): as `garg_big` (uniform keys made in place, no
//! copy of the input, the result checked by its order and its sum), each sort in turn:
//! SORTS (`auto,low,v1,rdst,rayon`: the sort as called and in low memory, the 1.x multithread
//! sort, rdst's, rayon's unstable sort; `garg,mt`: a variant of the engine, the method of 2.0) and
//! LIBS (`name=library,...`: C functions `<name>_<T>(keys, n, threads)`, as in `garg_dist`).
//! Env: T (u32 | u64), N (keys: `5G`, `500M`), THREADS (16), VARIANT (gargantua's letters),
//! REPS (2).

// `voracious_mt_sort`, deprecated since 2.2, is still called here on purpose.
#![allow(deprecated)]

use rayon::slice::ParallelSliceMut;
use rdst::RadixSort as _;
use std::time::Instant;
use voracious_radix_sort as v;
use voracious_radix_sort::{RadixSort, Voracious};
use voracious_v1::RadixSort as V1;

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
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
        #[cfg(unix)]
        unsafe { _exit(0) };
    }

    pub type Sort = unsafe extern "C" fn(*mut c_void, usize, usize);

    /// The function `name` of the library at `path`, if it has one.
    pub fn sort(path: &str, name: &str) -> Option<Sort> {
        let c = |s: &str| CString::new(s).unwrap();
        // SAFETY: the libraries are those of the person who runs the bench; a pointer that
        // is not null is that of a function of this type (`LIBS`).
        unsafe {
            let library = open(c(path).as_ptr());
            assert!(!library.is_null(), "no library {path}");
            let at = symbol(library, c(name).as_ptr());
            (!at.is_null()).then(|| std::mem::transmute::<*mut c_void, Sort>(at))
        }
    }
}

fn env(k: &str, d: &str) -> String { std::env::var(k).unwrap_or(d.into()) }

fn count(s: &str) -> usize {
    let s = s.trim();
    let (digits, unit) = match s.as_bytes().last() {
        Some(b'G') => (&s[..s.len() - 1], 1_000_000_000),
        Some(b'M') => (&s[..s.len() - 1], 1_000_000),
        _ => (s, 1),
    };
    digits.parse::<usize>().expect("N") * unit
}

/// 64 mixed bits of `i` (splitmix64's finish).
fn mix(i: u64) -> u64 {
    let mut z = i.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

trait Big: Copy + Send + Sync + PartialOrd + Default {
    fn of(x: u64) -> Self;
    fn wide(self) -> u64;
    fn sort(name: &str, keys: &mut [Self], t: usize) -> bool;
    fn old(keys: &mut [Self], t: usize);
    /// The sort as called, in low memory or not.
    fn called(keys: &mut [Self], t: usize, low: bool);
    fn v1(keys: &mut [Self], t: usize);
    fn rdst(keys: &mut [Self]);
}

/// The sorts that every type calls by the same name.
macro_rules! others {
    () => {
        fn old(keys: &mut [Self], t: usize) { RadixSort::voracious_mt_sort(keys, t) }
        fn called(keys: &mut [Self], t: usize, low: bool) {
            keys.voracious_mt().threads(t).low_memory(low).sort()
        }
        fn v1(keys: &mut [Self], t: usize) { V1::voracious_mt_sort(keys, t) }
        fn rdst(keys: &mut [Self]) { keys.radix_sort_unstable() }
    };
}

impl Big for u32 {
    fn of(x: u64) -> Self { x as u32 }
    fn wide(self) -> u64 { self as u64 }
    fn sort(name: &str, keys: &mut [Self], t: usize) -> bool {
        v::ab_gargantua_mt_u32(name, keys, t, true)
    }
    others!();
}

impl Big for u64 {
    fn of(x: u64) -> Self { x }
    fn wide(self) -> u64 { self }
    fn sort(name: &str, keys: &mut [Self], t: usize) -> bool {
        v::ab_gargantua_mt_u64(name, keys, t, true)
    }
    others!();
}

/// Calls `work` on the chunks of `keys`, one thread each, with the first index of each;
/// the sum of its results.
fn chunks<T: Big>(keys: &mut [T], t: usize, work: impl Fn(usize, &mut [T]) -> u64 + Sync) -> u64 {
    let size = keys.len().div_ceil(t).max(1);
    std::thread::scope(|s| {
        let work = &work;
        let hands: Vec<_> = keys.chunks_mut(size).enumerate()
            .map(|(i, c)| s.spawn(move || work(i * size, c))).collect();
        hands.into_iter().map(|h| h.join().unwrap()).fold(0, u64::wrapping_add)
    })
}

/// Fills `keys` with the keys of round `round`; their sum.
fn fill<T: Big>(keys: &mut [T], t: usize, round: u64) -> u64 {
    chunks(keys, t, |first, c| {
        let mut sum = 0u64;
        for (i, k) in c.iter_mut().enumerate() {
            *k = T::of(mix((first + i) as u64 ^ round << 56));
            sum = sum.wrapping_add(k.wide());
        }
        sum
    })
}

/// Whether `keys` are in order, and their sum.
fn checked<T: Big>(keys: &mut [T], t: usize) -> (bool, u64) {
    let size = keys.len().div_ceil(t).max(1);
    let joints = keys.chunks(size).zip(keys.chunks(size).skip(1))
        .all(|(a, b)| a.last() <= b.first());
    let bad = std::sync::atomic::AtomicBool::new(false);
    let sum = chunks(keys, t, |_, c| {
        if !c.is_sorted() {
            bad.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        c.iter().fold(0u64, |s, k| s.wrapping_add(k.wide()))
    });
    (joints && !bad.into_inner(), sum)
}

type Sort<T> = Box<dyn Fn(&mut [T])>;

/// The sorts asked for: `SORTS`, then the functions of `LIBS`.
fn sorts<T: Big + Ord + 'static>(name: &str, t: usize) -> Vec<(String, Sort<T>)> {
    let variant = env("VARIANT", "a24slmgbonewA");
    let mut out: Vec<(String, Sort<T>)> = Vec::new();
    for sort in env("SORTS", "garg").split(',').filter(|s| !s.is_empty()) {
        let variant = variant.clone();
        out.push((sort.to_string(), match sort {
            "garg" => Box::new(move |a| assert!(T::sort(&variant, a, t), "no variant")),
            "mt" => Box::new(move |a| T::old(a, t)),
            "auto" => Box::new(move |a| T::called(a, t, false)),
            "low" => Box::new(move |a| T::called(a, t, true)),
            "v1" => Box::new(move |a| T::v1(a, t)),
            "rdst" => {
                let pool = rayon::ThreadPoolBuilder::new().num_threads(t).build().unwrap();
                Box::new(move |a| pool.install(|| T::rdst(a)))
            }
            "rayon" => {
                let pool = rayon::ThreadPoolBuilder::new().num_threads(t).build().unwrap();
                Box::new(move |a| pool.install(|| a.par_sort_unstable()))
            }
            other => panic!("no sort {}", other),
        }));
    }
    let list = env("LIBS", "");
    for (sort, path) in list.split(',').filter_map(|l| l.split_once('=')) {
        let f = libs::sort(path, &format!("{sort}_{name}")).expect("library function");
        // SAFETY: the keys of the slice, whose type is that of the function's name.
        out.push((sort.to_string(),
                  Box::new(move |a: &mut [T]| unsafe { f(a.as_mut_ptr().cast(), a.len(), t) })));
    }
    out
}

fn run<T: Big + Ord + 'static>(name: &str) {
    let n = count(&env("N", "500M"));
    let t: usize = env("THREADS", "16").parse().unwrap();
    let sorts = sorts::<T>(name, t);
    let mut keys = vec![T::default(); n];
    for round in 0..env("REPS", "2").parse::<u64>().unwrap() {
        for (title, sort) in &sorts {
            let sum = fill(&mut keys, t, round);
            let at = Instant::now();
            sort(&mut keys);
            let s = at.elapsed().as_secs_f64();
            let (sorted, after) = checked(&mut keys, t);
            println!("{name} {n} t{t} {title} {s:.2} s {:.2} ns/key sorted={sorted} sum={}",
                     s * 1e9 / n as f64, sum == after);
            assert!(sorted && sum == after, "wrong result: {title}");
        }
    }
}

fn main() {
    match env("T", "u64").as_str() {
        "u32" => run::<u32>("u32"),
        _ => run::<u64>("u64"),
    }
    libs::leave();
}
