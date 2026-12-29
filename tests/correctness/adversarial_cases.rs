//! The adversarial generators (`src/adversarial`) through the public API:
//! every standalone shape at the sizes next to the code's limits, every
//! ordinary generator of the type made adversarial (a far key, the smallest
//! key moved to the end), and the planted values that made the heavy and
//! dominant steps recurse, on a 1 MiB stack. Against the standard sort.

// `voracious_mt_sort`, deprecated since 2.2, is still called here on purpose.
#![allow(deprecated)]

#[cfg(feature = "voracious_multithread")] use voracious_radix_sort::RadixSort;
use voracious_radix_sort::{devour_sort, ravenous_sort, Voracious};

use crate::adversarial::{
    adversarialize, cases, char_block_outliers, char_far, dlsd_ladder, heavy_per_level, planted,
    sizes, unsampled_tail_far,
};
use crate::quick_max;

/// Sizes of the ordinary generators made adversarial.
const ADVERSARIALIZED: [usize; 8] = [97, 400, 513, 600, 4_097, 8_193, 65_537, 200_000];

/// Runs `f` on a thread with a 1 MiB stack (the main thread of Windows): a
/// sort recursing once per planted level overflowed it.
fn on_small_stack(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(1 << 20).spawn(f).unwrap().join().unwrap();
}

macro_rules! integers {
    ($test:ident, $t:ty, $width:expr, $gens:path) => {
        #[test]
        fn $test() {
            let from = |x: u128| x as $t;
            let to = |x: $t| (x as u128) & voracious_radix_sort_mask($width);
            let max = quick_max().min(1 << 20);
            for n in sizes(max) {
                for (name, raw) in cases(n, $width, n as u64) {
                    let mut a: Vec<$t> = raw.iter().map(|&x| from(x)).collect();
                    let mut e = a.clone();
                    e.sort_unstable();
                    devour_sort(&mut a);
                    assert!(a == e, "{} {} n={}", stringify!($t), name, n);
                }
            }
            for (gen, gname) in $gens() {
                for &n in ADVERSARIALIZED.iter().filter(|&&n| n <= quick_max()) {
                    let base: Vec<u128> = gen(n).into_iter().map(to).collect();
                    for (name, raw) in adversarialize(&base, $width, n as u64) {
                        let mut a: Vec<$t> = raw.iter().map(|&x| from(x)).collect();
                        let mut e = a.clone();
                        e.sort_unstable();
                        a.voracious().sort();
                        assert!(a == e, "{} {} {} n={}", stringify!($t), gname, name, n);
                    }
                }
            }
            // Heavy (16 of the 64 sample keys) and dominant (9 of the first
            // 16) values planted level by level (16 bits and more: 8-bit
            // keys are counted, and hold too few distinct values).
            let plants: &[(usize, usize, usize)] =
                if $width >= 16 { &[(16, 64, 30_000), (9, 16, 8_192)] } else { &[] };
            for &(k, window, top) in plants {
                let a: Vec<$t> =
                    planted(600, top, k, window, $width, 23).into_iter().map(from).collect();
                on_small_stack(move || {
                    let mut e = a.clone();
                    e.sort_unstable();
                    let mut a = a;
                    devour_sort(&mut a);
                    assert!(a == e, "{} planted k={}", stringify!($t), k);
                });
            }
            // Values holding a quarter of the rest at every level: the
            // bounded recursion at its deepest, on the small stack.
            let deep: &[(usize, usize)] = if $width >= 16 { &[(16, 64), (9, 16)] } else { &[] };
            for &(k, window) in deep {
                let top = quick_max().min(1 << 20);
                let a: Vec<$t> = heavy_per_level(600, top, k, window, $width, 29)
                    .into_iter()
                    .map(from)
                    .collect();
                on_small_stack(move || {
                    let mut e = a.clone();
                    e.sort_unstable();
                    let mut a = a;
                    devour_sort(&mut a);
                    assert!(a == e, "{} heavy per level k={}", stringify!($t), k);
                });
            }
            // The DLSD's ladder of nested outliers (64 bits and more).
            if $width >= 64 {
                for n in [400usize, 1000, 2047, 2048, 4000] {
                    let a: Vec<$t> =
                        dlsd_ladder(n, $width, n as u64).into_iter().map(from).collect();
                    on_small_stack(move || {
                        let mut e = a.clone();
                        e.sort_unstable();
                        let mut a = a;
                        devour_sort(&mut a);
                        assert!(a == e, "{} dlsd ladder n={}", stringify!($t), n);
                    });
                }
            }
            // Far keys where the big arrays' regular sample never reads
            // (the reduced and big LSD gates).
            for n in [50_001usize, 65_535, 262_145, 524_289, 1 << 20, (1 << 22) + 1] {
                if n > quick_max() {
                    continue;
                }
                for (name, raw) in unsampled_tail_far(n, $width.max(16), n as u64) {
                    let mut a: Vec<$t> = raw.iter().map(|&x| from(x)).collect();
                    let mut e = a.clone();
                    e.sort_unstable();
                    devour_sort(&mut a);
                    assert!(a == e, "{} {} n={}", stringify!($t), name, n);
                }
            }
        }
    };
}

fn voracious_radix_sort_mask(width: u32) -> u128 { crate::adversarial::mask(width) }

use crate::generators::{signed_i128::generators_i128, unsigned_u128::generators_u128};
use crate::generators::{
    signed_i16::generators_i16, signed_i32::generators_i32, signed_i64::generators_i64,
    signed_i8::generators_i8, unsigned_u16::generators_u16, unsigned_u32::generators_u32,
    unsigned_u64::generators_u64, unsigned_u8::generators_u8,
};

integers!(adversarial_u8, u8, 8, generators_u8);
integers!(adversarial_u16, u16, 16, generators_u16);
integers!(adversarial_u32, u32, 32, generators_u32);
integers!(adversarial_u64, u64, 64, generators_u64);
integers!(adversarial_u128, u128, 128, generators_u128);
integers!(adversarial_i8, i8, 8, generators_i8);
integers!(adversarial_i16, i16, 16, generators_i16);
integers!(adversarial_i32, i32, 32, generators_i32);
integers!(adversarial_i64, i64, 64, generators_i64);
integers!(adversarial_i128, i128, 128, generators_i128);

/// Floats from the raw bits of every shape (NaN, -0.0 and infinities
/// among them), bit for bit the `total_cmp` order.
#[test]
fn adversarial_floats() {
    let max = quick_max().min(1 << 20);
    for n in sizes(max) {
        for (name, raw) in cases(n, 32, n as u64) {
            let mut a: Vec<f32> = raw.iter().map(|&x| f32::from_bits(x as u32)).collect();
            let mut e = a.clone();
            e.sort_unstable_by(|x, y| x.total_cmp(y));
            ravenous_sort(&mut a);
            assert!(
                a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()),
                "f32 {} n={}",
                name,
                n
            );
        }
        for (name, raw) in cases(n, 64, n as u64) {
            let mut a: Vec<f64> = raw.iter().map(|&x| f64::from_bits(x as u64)).collect();
            let mut e = a.clone();
            e.sort_unstable_by(|x, y| x.total_cmp(y));
            a.voracious().sort();
            assert!(
                a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()),
                "f64 {} n={}",
                name,
                n
            );
        }
    }
}

/// `char` (code points below 0x110000, surrogates mapped out) and records
/// by key, stable, on the same shapes.
#[test]
fn adversarial_char_and_records() {
    let max = quick_max().min(1 << 18);
    for n in sizes(max) {
        for (name, raw) in cases(n, 32, n as u64) {
            let mut a: Vec<char> = raw
                .iter()
                .map(|&x| char::from_u32((x % 0x11_0000) as u32).unwrap_or('\u{E000}'))
                .collect();
            let mut e = a.clone();
            e.sort_unstable();
            a.voracious().sort();
            assert!(a == e, "char {} n={}", name, n);
            let mut r: Vec<(u32, u32)> =
                raw.iter().enumerate().map(|(i, &x)| (x as u32, i as u32)).collect();
            let mut e = r.clone();
            e.sort_by_key(|x| x.0);
            r.voracious().stable().sort_by_key(|x| x.0);
            assert!(r == e, "records {} n={}", name, n);
        }
    }
}

/// `char` generators of their own (code points, not folded far keys): far
/// code points around a block of 256 at the short sizes, outliers of a text
/// block past the widening and the give-up of the block count, and the
/// planted values (heavy, dominant, a quarter per level) as code points.
#[test]
fn adversarial_char_own() {
    let as_chars =
        |a: &[u32]| -> Vec<char> { a.iter().map(|&c| char::from_u32(c).unwrap()).collect() };
    let check = |what: &str, a: Vec<char>| {
        let mut e = a.clone();
        e.sort_unstable();
        let mut a = a;
        a.voracious().sort();
        assert!(a == e, "{}", what);
    };
    for n in sizes(1100) {
        for (name, a) in char_far(n, n as u64) {
            check(&format!("{} n={}", name, n), as_chars(&a));
        }
    }
    for n in [1024usize, 8193, 50_000, 262_144] {
        for (name, a) in char_block_outliers(n, n as u64) {
            check(&format!("{} n={}", name, n), as_chars(&a));
        }
    }
    // Planted as code points: distinct raw values folded below 0x110000
    // stay distinct enough (a fold may merge two values: still a valid
    // input).
    let fold = |x: u128| {
        let c = (x % 0x11_0000) as u32;
        char::from_u32(c).unwrap_or('\u{E000}')
    };
    for (k, window, top) in [(16usize, 64usize, 30_000usize), (9, 16, 8_192)] {
        let a: Vec<char> = planted(600, top, k, window, 32, 31).into_iter().map(fold).collect();
        let b: Vec<char> =
            heavy_per_level(600, 1 << 18, k, window, 32, 37).into_iter().map(fold).collect();
        on_small_stack(move || {
            for (what, a) in [("planted", a), ("heavy per level", b)] {
                let mut e = a.clone();
                e.sort_unstable();
                let mut a = a;
                a.voracious().sort();
                assert!(a == e, "char {} k={}", what, k);
            }
        });
    }
}

/// Floats and records the planted values never reached: f32 / f64 from the
/// raw bits (heavy, dominant, a quarter per level), the 16-bit heavy step
/// (32 of 64), and records by key (stable and unstable, keys of 32 and 64
/// bits) on the planted keys.
#[test]
fn adversarial_planted_floats_records() {
    let plants = [(16usize, 64usize, 30_000usize), (9, 16, 8_192), (32, 64, 30_000)];
    for (k, window, top) in plants {
        for deep in [false, true] {
            let raw32 = if deep {
                heavy_per_level(600, top, k, window, 32, 41)
            } else {
                planted(600, top, k, window, 32, 41)
            };
            let raw64 = if deep {
                heavy_per_level(600, top, k, window, 64, 43)
            } else {
                planted(600, top, k, window, 64, 43)
            };
            let raw16 = if deep {
                heavy_per_level(600, top.min(20_000), k, window, 16, 47)
            } else {
                planted(600, top.min(20_000), k, window, 16, 47)
            };
            on_small_stack(move || {
                let what = format!("k={} deep={}", k, deep);
                let mut a: Vec<f32> = raw32.iter().map(|&x| f32::from_bits(x as u32)).collect();
                let mut e = a.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                a.voracious().sort();
                assert!(a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()), "f32 {}", what);
                let mut a: Vec<f64> = raw64.iter().map(|&x| f64::from_bits(x as u64)).collect();
                let mut e = a.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                a.voracious().sort();
                assert!(a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()), "f64 {}", what);
                let mut a: Vec<u16> = raw16.iter().map(|&x| x as u16).collect();
                let mut e = a.clone();
                e.sort_unstable();
                a.voracious().sort();
                assert!(a == e, "u16 {}", what);
                let mut a: Vec<i16> = raw16.iter().map(|&x| x as u16 as i16).collect();
                let mut e = a.clone();
                e.sort_unstable();
                a.voracious().sort();
                assert!(a == e, "i16 {}", what);
                let r: Vec<(u32, u32)> =
                    raw32.iter().enumerate().map(|(i, &x)| (x as u32, i as u32)).collect();
                let mut e = r.clone();
                e.sort_by_key(|x| x.0);
                let mut a = r.clone();
                a.voracious().stable().sort_by_key(|x| x.0);
                assert!(a == e, "records (u32, u32) stable {}", what);
                let mut a = r;
                a.voracious().sort_by_key(|x| x.0);
                assert!(a.iter().map(|x| x.0).eq(e.iter().map(|x| x.0)), "unstable {}", what);
                let r: Vec<(u64, u32)> =
                    raw64.iter().enumerate().map(|(i, &x)| (x as u64, i as u32)).collect();
                let mut e = r.clone();
                e.sort_by_key(|x| x.0);
                let mut a = r.clone();
                a.voracious().stable().sort_by_key(|x| x.0);
                assert!(a == e, "records (u64, u32) stable {}", what);
                let mut a = r;
                a.voracious().sort_by_key(|x| x.0);
                assert!(a.iter().map(|x| x.0).eq(e.iter().map(|x| x.0)), "unstable {}", what);
            });
        }
    }
}

/// Every standalone shape on records by key beyond the small ones: keys
/// of 64 and 128 bits with a 32-bit payload, stable and unstable, and
/// records of 64 bytes (unstable: the in-place MSD), against the standard
/// stable sort.
#[test]
fn adversarial_records_wide() {
    #[derive(Clone, Copy, PartialEq, Debug)]
    struct Big {
        key: u64,
        pad: [u64; 7],
    }
    let max = quick_max().min(1 << 18);
    for n in sizes(max) {
        for (name, raw) in cases(n, 64, n as u64) {
            let r: Vec<(u64, u32)> =
                raw.iter().enumerate().map(|(i, &x)| (x as u64, i as u32)).collect();
            let mut e = r.clone();
            e.sort_by_key(|x| x.0);
            let mut a = r.clone();
            a.voracious().stable().sort_by_key(|x| x.0);
            assert!(a == e, "(u64, u32) stable {} n={}", name, n);
            let mut a = r.clone();
            a.voracious().sort_by_key(|x| x.0);
            assert!(a.iter().map(|x| x.0).eq(e.iter().map(|x| x.0)), "(u64, u32) {} n={}", name, n);
            let b: Vec<Big> = r.iter().map(|&(k, i)| Big { key: k, pad: [i as u64; 7] }).collect();
            let mut a = b.clone();
            a.voracious().sort_by_key(|x| x.key);
            assert!(a.iter().map(|x| x.key).eq(e.iter().map(|x| x.0)), "64 B {} n={}", name, n);
        }
        for (name, raw) in cases(n, 128, n as u64) {
            let r: Vec<(i128, u32)> =
                raw.iter().enumerate().map(|(i, &x)| (x as i128, i as u32)).collect();
            let mut e = r.clone();
            e.sort_by_key(|x| x.0);
            let mut a = r.clone();
            a.voracious().stable().sort_by_key(|x| x.0);
            assert!(a == e, "(i128, u32) stable {} n={}", name, n);
            let mut a = r;
            a.voracious().sort_by_key(|x| x.0);
            assert!(
                a.iter().map(|x| x.0).eq(e.iter().map(|x| x.0)),
                "(i128, u32) {} n={}",
                name,
                n
            );
        }
    }
}

/// The multithreaded sort on every standalone shape (u32, u64, f64, 1 and
/// 4 threads), from the sizes where it splits the work.
#[cfg(feature = "voracious_multithread")]
#[test]
fn adversarial_multithread() {
    let max = quick_max().min(1 << 20);
    for n in sizes(max).into_iter().filter(|&n| n == 0 || n >= 1000) {
        for threads in [1usize, 4] {
            for (name, raw) in cases(n, 64, n as u64) {
                let mut a: Vec<u64> = raw.iter().map(|&x| x as u64).collect();
                let mut e = a.clone();
                e.sort_unstable();
                a.voracious_mt_sort(threads);
                assert!(a == e, "u64 mt {} {} n={}", threads, name, n);
                let mut a: Vec<f64> = raw.iter().map(|&x| f64::from_bits(x as u64)).collect();
                let mut e = a.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                a.voracious_mt_sort(threads);
                assert!(
                    a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()),
                    "f64 mt {} {} n={}",
                    threads,
                    name,
                    n
                );
                let mut a: Vec<u32> = raw.iter().map(|&x| x as u32).collect();
                let mut e = a.clone();
                e.sort_unstable();
                a.voracious_mt_sort(threads);
                assert!(a == e, "u32 mt {} {} n={}", threads, name, n);
            }
        }
    }
}

/// The argsort of 16-byte keys on every standalone shape of 128 bits (keys
/// written big-endian: their byte order is their order), against the
/// standard sort of the keys.
#[cfg(feature = "argsort")]
#[test]
fn adversarial_argsort() {
    use voracious_radix_sort::voracious_argsort;
    let max = quick_max().min(1 << 18);
    for n in sizes(max) {
        for (name, raw) in cases(n, 128, n as u64) {
            let bytes: Vec<u8> = raw.iter().flat_map(|&x| x.to_be_bytes()).collect();
            let idx = voracious_argsort(&bytes);
            assert_eq!(idx.len(), n, "{} n={}", name, n);
            let got: Vec<u128> = idx.iter().map(|&i| raw[i as usize]).collect();
            let mut e = raw.clone();
            e.sort_unstable();
            assert!(got == e, "argsort {} n={}", name, n);
            let mut seen = vec![false; n];
            idx.iter().for_each(|&i| seen[i as usize] = true);
            assert!(seen.iter().all(|&s| s), "argsort {} n={}: not a permutation", name, n);
        }
    }
}
