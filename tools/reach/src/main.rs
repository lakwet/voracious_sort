//! `make reach`: the user-space instructions of each sort, one line per cell
//! (type, size, shape), to compare two versions of the library without
//! timing (`reach.sh` builds this tool against both and diffs the counts).
//! A cell whose count changes runs different code: the reach of a change,
//! including what the decision trace cannot see (an engine's or a
//! detector's inside). Blind to code placement, cache misses and bandwidth
//! (same instructions, other time): the A/B in two placements measures those.
//!
//! Works on Linux only, x86-64 and ARM64 (`perf_event_open`, the hardware
//! counter of retired instructions; the kernel must expose the PMU and allow
//! it: `kernel.perf_event_paranoid` <= 2). Not on Windows or macOS, which
//! give no simple user-space instruction counter: of our machines, the Ryzen
//! and the Haswell run it, not the Surface or the M2 (ARM there needs the
//! coverage of the changed lines instead).
//!
//! Inputs: generated here from fixed seeds (the same on both sides, whatever
//! the library's generators became), shapes covering what the chains
//! detect. Each count is the median of `RUNS` sorts of the same input. Both versions
//! have `voracious()`: 3.0 on.

use std::os::raw::{c_int, c_long, c_ulong, c_void};
use voracious_radix_sort::{Sortable, Voracious};

/// Sorts counted per cell (median kept: an interrupt or a first call's
/// one-time set-up shows on one of them only).
const RUNS: usize = 3;

#[cfg(not(target_os = "linux"))]
compile_error!("make reach: Linux only (perf_event_open); see the module comment");

extern "C" {
    fn syscall(num: c_long, ...) -> c_long;
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, n: usize) -> isize;
}

#[cfg(target_arch = "x86_64")]
const SYS_PERF_EVENT_OPEN: c_long = 298;
#[cfg(target_arch = "aarch64")]
const SYS_PERF_EVENT_OPEN: c_long = 241;
const IOC_ENABLE: c_ulong = 0x2400;
const IOC_DISABLE: c_ulong = 0x2401;
const IOC_RESET: c_ulong = 0x2403;

/// `perf_event_attr` in its first published size (64 bytes, accepted by
/// every kernel since 2.6.31).
#[repr(C)]
#[derive(Default)]
struct Attr {
    kind: u32,
    size: u32,
    config: u64,
    sample_period: u64,
    sample_type: u64,
    read_format: u64,
    flags: u64,
    wakeup_events: u32,
    bp_type: u32,
    config1: u64,
}

/// The retired instructions of this thread in user space.
struct Counter(c_int);

impl Counter {
    fn open() -> Counter {
        // PERF_TYPE_HARDWARE, PERF_COUNT_HW_INSTRUCTIONS; disabled,
        // exclude_kernel, exclude_hv.
        let attr = Attr { kind: 0, size: 64, config: 1, flags: 1 | 1 << 5 | 1 << 6, ..Attr::default() };
        let fd = unsafe { syscall(SYS_PERF_EVENT_OPEN, &attr as *const Attr, 0, -1, -1, 0u64) };
        if fd < 0 {
            eprintln!("reach: perf_event_open refused (kernel.perf_event_paranoid > 2, or no PMU)");
            std::process::exit(2);
        }
        Counter(fd as c_int)
    }

    /// Instructions retired while `f` runs.
    fn count(&self, f: impl FnOnce()) -> u64 {
        let mut v = 0u64;
        unsafe {
            ioctl(self.0, IOC_RESET, 0);
            ioctl(self.0, IOC_ENABLE, 0);
        }
        f();
        unsafe {
            ioctl(self.0, IOC_DISABLE, 0);
            read(self.0, &mut v as *mut u64 as *mut c_void, 8);
        }
        v
    }
}

/// xorshift64*: the same inputs on both sides.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
}

/// Shapes, as values in `0..=max` (`max` = 2^bits - 1 of the key's domain).
const SHAPES: [&str; 20] = [
    "unif", "range100", "range_n", "few4", "few16", "sorted", "reversed", "front", "middle",
    "near_sorted", "runs8", "runs64", "pipe_organ", "saw", "equal", "sparse90", "heavy_tail",
    "bimodal", "timestamps", "dup2",
];

fn shape(name: &str, n: usize, bits: u32, seed: u64) -> Vec<u64> {
    let max = if bits >= 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let mut r = Rng(seed | 1);
    let unif = |r: &mut Rng| r.next() & max;
    let step = (max / n.max(1) as u64).max(1);
    let sorted = |i: usize| (i as u64).wrapping_mul(step) & max;
    let mut v: Vec<u64> = match name {
        "unif" => (0..n).map(|_| unif(&mut r)).collect(),
        "range100" => (0..n).map(|_| (r.next() % 100).min(max)).collect(),
        "range_n" => (0..n).map(|_| (r.next() % n as u64).min(max)).collect(),
        "few4" | "few16" => {
            let k = if name == "few4" { 4 } else { 16 };
            let vals: Vec<u64> = (0..k).map(|_| unif(&mut r)).collect();
            (0..n).map(|_| vals[(r.next() % k as u64) as usize]).collect()
        },
        "sorted" | "front" | "middle" | "near_sorted" => (0..n).map(sorted).collect(),
        "reversed" => (0..n).rev().map(sorted).collect(),
        "runs8" | "runs64" => {
            let len = if name == "runs8" { 8 } else { 64 };
            let mut v: Vec<u64> = (0..n).map(|_| unif(&mut r)).collect();
            v.chunks_mut(len).for_each(|c| c.sort_unstable());
            v
        },
        "pipe_organ" => (0..n).map(|i| sorted(if i < n / 2 { 2 * i } else { 2 * (n - i) - 1 })).collect(),
        "saw" => (0..n).map(|i| ((i % 1000) as u64).wrapping_mul(max / 1000) & max).collect(),
        "equal" => vec![unif(&mut r); n],
        "sparse90" => (0..n).map(|_| if r.next() % 10 == 0 { unif(&mut r) } else { 0 }).collect(),
        "heavy_tail" => (0..n).map(|_| max >> (r.next() % bits as u64)).collect(),
        "bimodal" => {
            let (a, b) = (unif(&mut r), unif(&mut r));
            (0..n).map(|_| (if r.next() & 1 == 0 { a } else { b }).wrapping_add(r.next() % 1000) & max).collect()
        },
        "timestamps" => {
            let mut t = unif(&mut r) >> 1;
            (0..n).map(|_| { t = t.wrapping_add(r.next() % 16) & max; t }).collect()
        },
        "dup2" => (0..n).map(|_| r.next() % (n as u64 / 2).max(1) * step & max).collect(),
        _ => unreachable!(),
    };
    match name {
        "front" if n > 0 => v[n - 1] = 0,
        "middle" if n > 0 => v[n - 1] = sorted(n / 2),
        "near_sorted" => {
            for _ in 0..n / 100 {
                let (i, j) = ((r.next() % n as u64) as usize, (r.next() % n as u64) as usize);
                v.swap(i, j);
            }
        },
        _ => {},
    }
    v
}

/// A key type: its domain's bits and the order-preserving map from
/// `0..=max` (signed: the sign bit flipped; floats: from the signed value).
trait Key: Copy + Sortable + 'static {
    const NAME: &'static str;
    const BITS: u32;
    fn from_u64(v: u64) -> Self;
}

macro_rules! int_key {
    ($t:ty, $name:expr, $bits:expr, $signed:expr) => {
        impl Key for $t {
            const NAME: &'static str = $name;
            const BITS: u32 = $bits;
            fn from_u64(v: u64) -> Self {
                if $signed { (v ^ 1 << ($bits - 1)) as $t } else { v as $t }
            }
        }
    };
}
int_key!(u8, "u8", 8, false);
int_key!(i8, "i8", 8, true);
int_key!(u16, "u16", 16, false);
int_key!(i16, "i16", 16, true);
int_key!(u32, "u32", 32, false);
int_key!(i32, "i32", 32, true);
int_key!(u64, "u64", 64, false);
int_key!(i64, "i64", 64, true);

impl Key for u128 {
    const NAME: &'static str = "u128";
    const BITS: u32 = 64;
    fn from_u64(v: u64) -> Self { (v as u128) << 32 | (v >> 32) as u128 }
}
impl Key for i128 {
    const NAME: &'static str = "i128";
    const BITS: u32 = 64;
    fn from_u64(v: u64) -> Self { ((v ^ 1 << 63) as i64 as i128) << 32 | (v & 0xffff) as i128 }
}
impl Key for f32 {
    const NAME: &'static str = "f32";
    const BITS: u32 = 32;
    fn from_u64(v: u64) -> Self { ((v as u32 ^ 1 << 31) as i32) as f32 / 1024.0 }
}
impl Key for f64 {
    const NAME: &'static str = "f64";
    const BITS: u32 = 64;
    fn from_u64(v: u64) -> Self { ((v ^ 1 << 63) as i64) as f64 / 1024.0 }
}
impl Key for char {
    const NAME: &'static str = "char";
    const BITS: u32 = 20;
    fn from_u64(v: u64) -> Self {
        let c = v as u32;
        char::from_u32(if c >= 0xD800 { c + 0x800 } else { c }).unwrap()
    }
}

const SIZES: [usize; 8] = [100, 500, 1000, 3000, 10_000, 30_000, 100_000, 1_000_000];

fn cells<T: Key>(c: &Counter) {
    for (s, &name) in SHAPES.iter().enumerate() {
        for &n in SIZES.iter() {
            let seed = 0x9e37_79b9 ^ (s as u64) << 40 ^ n as u64;
            let keys: Vec<T> = shape(name, n, T::BITS, seed).into_iter().map(T::from_u64).collect();
            let mut counts: Vec<u64> = (0..RUNS)
                .map(|_| {
                    let mut v = keys.clone();
                    c.count(|| v.voracious().sort())
                })
                .collect();
            counts.sort_unstable();
            println!("{} {} {} {}", T::NAME, n, name, counts[RUNS / 2]);
        }
    }
}

fn main() {
    let c = Counter::open();
    let only: Option<Vec<String>> =
        std::env::var("REACH_TYPES").ok().map(|s| s.split(',').map(String::from).collect());
    let want = |t: &str| only.as_ref().map_or(true, |o| o.iter().any(|x| x == t));
    macro_rules! go {
        ($($t:ty),*) => {$(if want(<$t as Key>::NAME) { cells::<$t>(&c); })*};
    }
    go!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, f32, f64, char);
}
