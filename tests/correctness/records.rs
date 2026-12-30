//! Records sorted by key: `voracious().stable().sort_by_key` and
//! `voracious().sort_by_key`.

use rayon::slice::ParallelSliceMut;
use voracious_radix_sort::Voracious;

use crate::{quick_max, BENCH_SIZES};

/// Sizes for the record tests: small ones, the thresholds of the sort
/// (few-keys count from 128, Verge from 4096, the cache limit of the record
/// size: half the L2 on common L2 sizes), the benchmark sizes up to `max`.
fn record_sizes(record: usize, max: usize) -> Vec<usize> {
    // The cache limit of the record size (half the L2) on common L2 sizes.
    let cache: Vec<usize> = [256 << 10, 512 << 10, 1 << 20, 2 << 20, 12 << 20]
        .iter()
        .flat_map(|&l2: &usize| {
            let n = l2 / 2 / record;
            [n - 1, n, n + 1]
        })
        .collect();
    let mut sizes: Vec<usize> = (0..=40)
        .chain(
            [64, 65, 127, 128, 129, 255, 256, 257, 1_000, 4_095, 4_096, 4_097, 65_536]
                .iter()
                .copied(),
        )
        .chain(cache)
        .chain(BENCH_SIZES.iter().copied())
        .filter(|&n| n <= max)
        .collect();
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

/// The same records in the same order: equal by `==`, or, for records whose
/// float fields hold NaN (never equal to itself), printed the same.
fn same_records<T: PartialEq + std::fmt::Debug>(a: &[T], b: &[T]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| x == y || format!("{:?}", x) == format!("{:?}", y))
}

/// `voracious().stable().sort_by_key` checked against the stable `sort_by` on the key
/// (records carry their original index, so any reordering of equal keys
/// fails).
fn check_by_key<T: Clone + PartialEq + std::fmt::Debug + Send, K: voracious_radix_sort::SortKey>(
    gens: &crate::generators::records::Gens<T>,
    key: fn(&T) -> K,
    sizes: &[usize],
    ty: &str,
) {
    for &size in sizes.iter().filter(|&&n| n <= quick_max()) {
        for (gen, name) in gens.iter() {
            let mut arr = gen(size);
            let mut expected = arr.clone();
            expected.par_sort_by(|a, b| key(a).encode().cmp(&key(b).encode()));
            arr.voracious().stable().sort_by_key(key);
            assert!(same_records(&arr, &expected), "{} {} size {}", ty, name, size);
        }
    }
}

/// `records`: the stable sort equal to the stable `sort_by` on the key; the
/// unstable sort with the keys in order and the same records (both sides
/// put in one order: key, then the record, whose payload holds its
/// original index).
fn check_records<
    T: Clone + PartialEq + PartialOrd + std::fmt::Debug + Send,
    K: voracious_radix_sort::SortKey,
>(
    gens: &crate::generators::records::Gens<T>,
    key: fn(&T) -> K,
    sizes: &[usize],
    ty: &str,
) {
    let total = |a: &T, b: &T| {
        key(a)
            .encode()
            .cmp(&key(b).encode())
            // Records holding NaN do not compare: their printed form decides
            // (it holds the payload, so both sides get one order).
            .then_with(|| {
                a.partial_cmp(b).unwrap_or_else(|| format!("{:?}", a).cmp(&format!("{:?}", b)))
            })
    };
    for &size in sizes.iter().filter(|&&n| n <= quick_max()) {
        for (gen, name) in gens.iter() {
            let arr = gen(size);
            let mut expected = arr.clone();
            expected.par_sort_by(|a, b| key(a).encode().cmp(&key(b).encode()));
            let mut stable = arr.clone();
            stable.voracious().stable().sort_by_key(key);
            assert!(same_records(&stable, &expected), "stable {} {} size {}", ty, name, size);
            let mut unstable = arr;
            unstable.voracious().sort_by_key(key);
            assert!(
                unstable.windows(2).all(|w| key(&w[0]).encode() <= key(&w[1]).encode()),
                "unstable order {} {} size {}",
                ty,
                name,
                size
            );
            unstable.par_sort_by(total);
            expected.par_sort_by(total);
            assert!(
                same_records(&unstable, &expected),
                "unstable records {} {} size {}",
                ty,
                name,
                size
            );
        }
    }
}

/// `records`, stable and unstable, on the key distributions: keys of 16 to
/// 64 bits and char, records of 8 to 128 bytes (none of 8 bytes when `$w8`
/// is 0), key first or last; up to 1M. One test per key
/// type, so that they run in parallel (in one test they took 3 h under the
/// coverage instrumentation of the CI's deep checks).
macro_rules! records_by_key {
    (
        $test:ident, $keys:ident, $k:ty,
        $w8:literal, $w16:literal, $w32:literal, $w128:literal, $name:literal
    ) => {
        #[test]
        fn $test() {
            use crate::generators::records::*;
            if $w8 > 0 {
                check_records(
                    &wrap($keys(), rec::<$k, $w8>),
                    |r| r.key,
                    &record_sizes(8, 1_000_000),
                    concat!($name, " 8 B"),
                );
            }
            check_records(
                &wrap($keys(), rec::<$k, $w16>),
                |r| r.key,
                &record_sizes(16, 1_000_000),
                concat!($name, " 16 B"),
            );
            check_records(
                &wrap($keys(), rec::<$k, $w32>),
                |r| r.key,
                &record_sizes(32, 1_000_000),
                concat!($name, " 32 B"),
            );
            check_records(
                &wrap($keys(), rec::<$k, $w128>),
                |r| r.key,
                &record_sizes(128, 1_000_000),
                concat!($name, " 128 B"),
            );
            check_records(
                &wrap($keys(), rec_end::<$k, 3>),
                |r| r.key,
                &record_sizes(16, 1_000_000),
                concat!($name, " key last"),
            );
        }
    };
}

records_by_key!(records_by_key_u16, keys_u16, u16, 1, 3, 7, 31, "u16");
records_by_key!(records_by_key_i16, keys_i16, i16, 1, 3, 7, 31, "i16");
records_by_key!(records_by_key_u32, keys_u32, u32, 1, 3, 7, 31, "u32");
records_by_key!(records_by_key_i32, keys_i32, i32, 1, 3, 7, 31, "i32");
records_by_key!(records_by_key_f32, keys_f32, f32, 1, 3, 7, 31, "f32");
records_by_key!(records_by_key_char, keys_char, char, 1, 3, 7, 31, "char");
records_by_key!(records_by_key_u64, keys_u64, u64, 0, 2, 6, 30, "u64");
records_by_key!(records_by_key_i64, keys_i64, i64, 0, 2, 6, 30, "i64");
records_by_key!(records_by_key_f64, keys_f64, f64, 0, 2, 6, 30, "f64");

/// `records` on a `String` record and on a composite key.
#[test]
fn records_by_key_string_pair() {
    use crate::generators::records::*;
    check_records(&wrap(keys_u64(), rec_string), |r| r.key, &record_sizes(32, 1_000_000), "string");
    check_records(&wrap(keys_u64(), rec_pair), |r| r.key(), &record_sizes(16, 1_000_000), "pair");
}

/// Stability on keys built for it (many equal keys in every shape the sort
/// treats apart), every key type and record size, every size up to 1M. One
/// test per key type, as `records_by_key`.
macro_rules! sort_by_key_stability {
    ($test:ident, $k:ty, $conv:expr, $w8:literal, $w32:literal, $w128:literal, $name:literal) => {
        #[test]
        fn $test() {
            use crate::generators::records::stability::as_keys;
            use crate::generators::records::*;
            let keys = || as_keys::<$k>($conv);
            if $w8 > 0 {
                check_by_key(
                    &wrap(keys(), rec::<$k, $w8>),
                    |r| r.key,
                    &record_sizes(8, 1_000_000),
                    concat!($name, " 8 B"),
                );
            }
            check_by_key(
                &wrap(keys(), rec::<$k, $w32>),
                |r| r.key,
                &record_sizes(32, 1_000_000),
                concat!($name, " 32 B"),
            );
            check_by_key(
                &wrap(keys(), rec::<$k, $w128>),
                |r| r.key,
                &record_sizes(128, 1_000_000),
                concat!($name, " 128 B"),
            );
            check_by_key(
                &wrap(keys(), rec_end::<$k, 3>),
                |r| r.key,
                &record_sizes(16, 1_000_000),
                concat!($name, " key last"),
            );
        }
    };
}

sort_by_key_stability!(sort_by_key_stability_u16, u16, |v| v as u16, 1, 7, 31, "u16");
sort_by_key_stability!(
    sort_by_key_stability_i16,
    i16,
    |v| (v as i16).wrapping_sub(1000),
    1,
    7,
    31,
    "i16"
);
sort_by_key_stability!(sort_by_key_stability_u32, u32, |v| v as u32, 1, 7, 31, "u32");
sort_by_key_stability!(sort_by_key_stability_i32, i32, |v| v as i32 - 1000, 1, 7, 31, "i32");
sort_by_key_stability!(sort_by_key_stability_f32, f32, |v| v as f32 - 0.5, 1, 7, 31, "f32");
sort_by_key_stability!(
    sort_by_key_stability_char,
    char,
    |v| char::from_u32((v % 0xD000) as u32).unwrap(),
    1,
    7,
    31,
    "char"
);
sort_by_key_stability!(sort_by_key_stability_u64, u64, |v| v, 0, 6, 30, "u64");
sort_by_key_stability!(sort_by_key_stability_i64, i64, |v| v as i64 - 1000, 0, 6, 30, "i64");
sort_by_key_stability!(sort_by_key_stability_f64, f64, |v| v as f64 * -0.25, 0, 6, 30, "f64");

/// Stability on a `String` record and on a composite key.
#[test]
fn sort_by_key_stability_string_pair() {
    use crate::generators::records::stability::as_keys;
    use crate::generators::records::*;
    check_by_key(
        &wrap(as_keys::<u64>(|v| v), rec_string),
        |r| r.key,
        &record_sizes(32, 1_000_000),
        "stab string",
    );
    check_by_key(
        &wrap(as_keys::<u64>(|v| v), rec_pair),
        |r| r.key(),
        &record_sizes(16, 1_000_000),
        "stab pair",
    );
}

/// Stability at the largest benchmark sizes (3M, 10M), records of 8 and 32
/// bytes.
#[test]
fn sort_by_key_stability_large() {
    use crate::generators::records::stability::as_keys;
    use crate::generators::records::*;
    let large: Vec<usize> = BENCH_SIZES.iter().copied().filter(|&n| n > 1_000_000).collect();
    check_by_key(
        &wrap(as_keys::<u32>(|v| v as u32), rec::<u32, 1>),
        |r| r.key,
        &large,
        "stab u32 8 B",
    );
    check_by_key(&wrap(as_keys::<u64>(|v| v), rec::<u64, 6>), |r| r.key, &large, "stab u64 32 B");
    check_by_key(
        &wrap(as_keys::<f64>(|v| v as f64), rec::<f64, 2>),
        |r| r.key,
        &large,
        "stab f64 16 B",
    );
}

/// Environment variable of the child process of `key_fn_aborts`: the first
/// case of `key_fn_cases` to run.
const KEY_FN_CHILD: &str = "VORACIOUS_KEY_FN_CHILD";

/// A key function: a random key on every call (`Draw`), the true key for
/// the first 2n calls then random keys (`Late`), the true key with a panic
/// at call `k * n / 2` (`PanicAt(k)`).
#[derive(Clone, Copy, Debug)]
enum KeyFn {
    Draw,
    Late,
    PanicAt(usize),
}

/// The cases of `key_fn_child`: record kind (0: `(u64, String)`, 32 bytes;
/// 1: `(u32, u32)`, 8 bytes), size, shape, key function, unstable. Sizes
/// up to beyond the cache for each record size.
fn key_fn_cases() -> Vec<(usize, usize, usize, KeyFn, bool)> {
    let mut cases = Vec::new();
    for (kind, sizes) in [(0, &[1_000, 5_000, 40_000, 400_000][..]), (1, &[5_000, 1_000_000][..])] {
        for &n in sizes {
            for shape in 0..5 {
                let fns: &[KeyFn] = if kind == 0 {
                    &[
                        KeyFn::Draw,
                        KeyFn::Late,
                        KeyFn::PanicAt(1),
                        KeyFn::PanicAt(3),
                        KeyFn::PanicAt(6),
                    ]
                } else {
                    &[KeyFn::Draw, KeyFn::Late]
                };
                for &f in fns {
                    for unstable in [false, true] {
                        cases.push((kind, n, shape, f, unstable));
                    }
                }
            }
        }
    }
    cases
}

/// Keys of shape `s`: random, five values, one heavy value (60 %), sorted
/// with a random tail, five sorted runs.
fn key_fn_keys(n: usize, s: usize) -> Vec<u64> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ (n as u64);
    let mut next = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    let run = n / 5 + 1;
    (0..n)
        .map(|i| match s {
            0 => next(),
            1 => next() % 5,
            2 if next() % 10 < 6 => 7,
            2 => next() % 1000,
            3 if i < n * 7 / 8 => i as u64 * 3,
            3 => next() % (3 * n as u64 + 1),
            _ => ((i % run) * 11 + i / run) as u64,
        })
        .collect()
}

/// Sorts records made of `keys` and an id with a key function `f`, a panic
/// caught: every record there once, in key order when no panic came and
/// the key function told the truth.
fn key_fn_run<R>(
    keys: &[u64],
    make: impl Fn(u64, usize) -> R,
    key: impl Fn(&R) -> u64,
    id: impl Fn(&R) -> usize,
    f: KeyFn,
    unstable: bool,
) {
    let n = keys.len();
    let mut v: Vec<R> = keys.iter().enumerate().map(|(i, &k)| make(k, i)).collect();
    let calls = std::cell::Cell::new(0usize);
    let seed = std::cell::Cell::new(0x2545_F491_4F6C_DD1Du64);
    let k = |r: &R| {
        let c = calls.get();
        calls.set(c + 1);
        let draw = || {
            let mut x = seed.get();
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            seed.set(x);
            x
        };
        match f {
            KeyFn::Draw => draw(),
            KeyFn::Late if c >= 2 * n => draw(),
            KeyFn::PanicAt(p) if c == p * n / 2 => panic!("key function: call {}", c),
            _ => key(r),
        }
    };
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if unstable {
            v.voracious().sort_by_key(k)
        } else {
            v.voracious().stable().sort_by_key(k)
        }
    }))
    .is_ok();
    let mut ids: Vec<usize> = v.iter().map(&id).collect();
    ids.sort_unstable();
    assert!(ids.iter().enumerate().all(|(i, &d)| d == i), "records lost or duplicated");
    if done && matches!(f, KeyFn::PanicAt(_)) {
        assert!(v.windows(2).all(|w| key(&w[0]) <= key(&w[1])), "not in order");
    }
}

/// The child of `key_fn_aborts` (does nothing unless `KEY_FN_CHILD` is
/// set): runs the cases from the one named, printing each before it runs.
#[test]
fn key_fn_child() {
    let Some(from) = std::env::var(KEY_FN_CHILD).ok().and_then(|s| s.parse::<usize>().ok()) else {
        return;
    };
    // The panics of the key functions are expected.
    std::panic::set_hook(Box::new(|_| {}));
    for (i, &(kind, n, shape, f, unstable)) in key_fn_cases().iter().enumerate().skip(from) {
        println!("key_fn_child case {}", i);
        let keys = key_fn_keys(n, shape);
        if kind == 0 {
            let make = |k: u64, i: usize| (k, i.to_string());
            let id = |r: &(u64, String)| r.1.parse::<usize>().unwrap();
            key_fn_run(&keys, make, |r| r.0, id, f, unstable);
        } else {
            let make = |k: u64, i: usize| (k as u32, i as u32);
            key_fn_run(&keys, make, |r: &(u32, u32)| r.0 as u64, |r| r.1 as usize, f, unstable);
        }
    }
    println!("key_fn_child: all cases done");
}

/// Key functions that change their mind or panic, on records holding a
/// `String` (and 8-byte records beyond the cache): each case either leaves
/// every record there once, or aborts the process with the library's
/// message (never a crash, a double free, a lost record). The cases run in
/// a child process (this test binary, `key_fn_child`), started again after
/// each abort.
#[test]
fn key_fn_aborts() {
    let exe = std::env::current_exe().unwrap();
    let (mut from, mut aborts) = (0usize, 0usize);
    loop {
        let out = std::process::Command::new(&exe)
            .args(["--exact", "records::key_fn_child", "--nocapture", "--test-threads=1"])
            .env(KEY_FN_CHILD, from.to_string())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if out.status.success() {
            assert!(stdout.contains("key_fn_child: all cases done"), "no case ran:\n{}", stdout);
            break;
        }
        let last = stdout
            .lines()
            .rev()
            // The first case shares its line with the harness's "test ... ".
            .find_map(|l| l.split("key_fn_child case ").nth(1))
            .and_then(|s| s.trim().parse::<usize>().ok());
        let case = last.map(|i| key_fn_cases()[i]);
        assert!(
            stderr.contains("voracious_radix_sort: ") && stderr.contains("aborting"),
            "case {:?} {:?} failed without the library's abort ({}):\n{}",
            last,
            case,
            out.status,
            stderr
        );
        from = last.expect("aborted before any case") + 1;
        aborts += 1;
    }
    println!("key_fn_aborts: {} cases, {} aborts", key_fn_cases().len(), aborts);
}
