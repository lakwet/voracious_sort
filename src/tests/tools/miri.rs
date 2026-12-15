//! Memory checks of the v2 sorts under Miri: `cargo +nightly miri test
//! miri_` (`make miri`). Small arrays, and the cache sizes forced small
//! (`L2_OVERRIDE`) so that the engines meant for large arrays (rollercoaster,
//! LSD beyond the cache, DLSD, merges, detectors) run on a few thousand
//! keys. Without Miri these are ordinary (fast) tests.

use crate::v2::cache::L2_OVERRIDE;
use crate::v2::pipelines::devour::devour_sort;
use crate::v2::pipelines::famished::{famished_sort_by_key, famished_sort_unstable_by_key};
use crate::v2::pipelines::ravenous::ravenous_sort;

/// Forced L2 (and largest cache) in bytes: thresholds of a few hundred to a
/// few thousand keys.
const SMALL_CACHE: usize = 16 * 1024;

fn sizes() -> &'static [usize] {
    if cfg!(miri) {
        &[0, 1, 2, 3, 17, 33, 64, 65, 200, 700, 1500, 3000]
    } else {
        &[0, 1, 2, 3, 17, 33, 64, 65, 200, 700, 1500, 3000, 20_000, 100_000]
    }
}

/// xorshift64*: no generator crate (they run on rayon), same keys under Miri.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

/// Shapes that reach the detectors and the run handling: random, narrow,
/// few values, sorted, reversed, saw, sorted with a random tail, equal.
fn shapes(n: usize, seed: u64) -> Vec<(&'static str, Vec<u64>)> {
    let mut r = Rng(seed | 1);
    let rand: Vec<u64> = (0..n).map(|_| r.next()).collect();
    let mut asc = rand.clone();
    asc.sort_unstable();
    let mut tail = asc.clone();
    for x in tail.iter_mut().skip(n * 9 / 10) {
        *x = r.next();
    }
    vec![
        ("random", rand.clone()),
        ("narrow", rand.iter().map(|x| x % 1000).collect()),
        ("few", rand.iter().map(|x| (x % 5) << 40).collect()),
        ("asc", asc.clone()),
        ("desc", asc.iter().rev().copied().collect()),
        ("saw", (0..n as u64).map(|i| (i % 97) << 20).collect()),
        ("tail", tail),
        ("equal", vec![42; n]),
    ]
}

fn with_small_cache(f: impl Fn()) {
    L2_OVERRIDE.store(SMALL_CACHE, std::sync::atomic::Ordering::Relaxed);
    f();
    L2_OVERRIDE.store(0, std::sync::atomic::Ordering::Relaxed);
}

macro_rules! check_ints {
    ($($t:ty),*) => {$(
        for &n in sizes() {
            for (name, keys) in shapes(n, n as u64 + 7) {
                let mut a: Vec<$t> = keys.iter().map(|&k| k as $t).collect();
                let mut e = a.clone();
                e.sort_unstable();
                devour_sort(&mut a);
                assert!(a == e, "{} n {} {}", stringify!($t), n, name);
            }
        }
    )*};
}

#[test]
fn miri_devour() {
    with_small_cache(|| {
        check_ints!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, usize, isize);
        for &n in sizes() {
            for (name, keys) in shapes(n, 3) {
                let mut a: Vec<char> =
                    keys.iter().map(|&k| char::from_u32((k % 0xD000) as u32).unwrap()).collect();
                let mut e = a.clone();
                e.sort_unstable();
                devour_sort(&mut a);
                assert!(a == e, "char n {} {}", n, name);
            }
        }
    });
}

#[test]
fn miri_ravenous() {
    with_small_cache(|| {
        for &n in sizes() {
            for (name, keys) in shapes(n, 11) {
                let mut a: Vec<f64> =
                    keys.iter().map(|&k| (k >> 11) as f64 * 1e-3 - 4e12).collect();
                if n > 3 {
                    a[1] = f64::NAN;
                    a[2] = -0.0;
                    a[3] = f64::INFINITY;
                }
                let mut e = a.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                ravenous_sort(&mut a);
                let same = a.iter().zip(e.iter()).all(|(x, y)| x.to_bits() == y.to_bits());
                assert!(same, "f64 n {} {}", n, name);
                let mut b: Vec<f32> = keys.iter().map(|&k| (k >> 40) as f32 - 5e6).collect();
                let mut e = b.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                ravenous_sort(&mut b);
                let same = b.iter().zip(e.iter()).all(|(x, y)| x.to_bits() == y.to_bits());
                assert!(same, "f32 n {} {}", n, name);
            }
        }
    });
}

macro_rules! check_records {
    ($($w:literal),*) => {$(
        for &n in sizes() {
            for (name, keys) in shapes(n, 5) {
                // Key, original position (stability check), $w more words.
                let recs: Vec<(u64, u32, [u32; $w])> = keys
                    .iter()
                    .enumerate()
                    .map(|(i, &k)| (k, i as u32, [7; $w]))
                    .collect();
                let bytes = std::mem::size_of::<(u64, u32, [u32; $w])>();
                let mut a = recs.clone();
                famished_sort_by_key(&mut a, |r| r.0);
                let mut e = recs.clone();
                e.sort_by_key(|r| r.0);
                assert!(a == e, "stable {}B n {} {}", bytes, n, name);
                let mut a = recs.clone();
                famished_sort_unstable_by_key(&mut a, |r| r.0);
                let ka: Vec<u64> = a.iter().map(|r| r.0).collect();
                let ke: Vec<u64> = e.iter().map(|r| r.0).collect();
                let mut pa: Vec<u32> = a.iter().map(|r| r.1).collect();
                pa.sort_unstable();
                assert!(ka == ke, "unstable {}B n {} {}", bytes, n, name);
                assert!(pa.iter().enumerate().all(|(i, &p)| p == i as u32), "lost");
            }
        }
    )*};
}

#[test]
fn miri_records() {
    with_small_cache(|| {
        // 16, 24, 32 and 128 bytes.
        check_records!(0, 2, 4, 28);
        // Float keys with NaN (both signs), -0.0, infinities: total order.
        for &n in sizes() {
            for (name, keys) in shapes(n, 13) {
                let mut recs: Vec<(f64, u32)> = keys
                    .iter()
                    .enumerate()
                    .map(|(i, &k)| ((k >> 12) as f64 - 1e15, i as u32))
                    .collect();
                for (j, v) in [f64::NAN, -f64::NAN, -0.0, 0.0, f64::NEG_INFINITY].iter().enumerate()
                {
                    if j < n {
                        recs[j * n / 5].0 = *v;
                    }
                }
                let mut a = recs.clone();
                famished_sort_by_key(&mut a, |r| r.0);
                let mut e = recs.clone();
                e.sort_by(|x, y| x.0.total_cmp(&y.0));
                let same = a
                    .iter()
                    .zip(e.iter())
                    .all(|(x, y)| x.0.to_bits() == y.0.to_bits() && x.1 == y.1);
                assert!(same, "f64 key n {} {}", n, name);
            }
        }
        // Keys narrower than the record (u32 key in 8 bytes, u16 in 4).
        for &n in sizes() {
            for (name, keys) in shapes(n, 9) {
                let recs: Vec<(u32, u32)> =
                    keys.iter().enumerate().map(|(i, &k)| (k as u32, i as u32)).collect();
                let mut a = recs.clone();
                famished_sort_by_key(&mut a, |r| r.0);
                let mut e = recs.clone();
                e.sort_by_key(|r| r.0);
                assert!(a == e, "u32 key n {} {}", n, name);
            }
        }
    });
}

/// The reduced-buffer LSD engine of the 32-bit chain called directly (the
/// chain takes it from 50,000 keys only, too many for Miri): each digit
/// split, 17 to 22 bits, near the top of the domain too.
#[test]
fn miri_reduced_lsd() {
    let n = if cfg!(miri) { 700 } else { 20_000 };
    let mut r = Rng(5);
    for bits in 17..=22u32 {
        for &min in [0u32, 12_345, u32::MAX - (1 << bits) + 1].iter() {
            let mut a: Vec<u32> =
                (0..n).map(|_| min + (r.next() as u32 & ((1 << bits) - 1))).collect();
            let span = a.iter().max().unwrap() - min;
            let mut e = a.clone();
            e.sort_unstable();
            crate::v2::engines::lsd::reduced::sort_span(&mut a, min, span);
            assert!(a == e, "bits {} min {}", bits, min);
        }
    }
}

/// Key functions that change their mind or panic (`famished::tests`), on
/// records of 8 bytes (plain, and counting their drops) and of 16 bytes
/// counting their drops, in the cache and beyond it: no undefined
/// behaviour (the aborts run as panics here).
#[test]
fn miri_records_liar_keys() {
    use crate::v2::pipelines::famished::tests::{entries_with, Counted, Liar};
    let sizes: &[usize] = if cfg!(miri) { &[1500] } else { &[300, 1500, 3000] };
    let lies = |_| vec![Liar::Draw, Liar::Late];
    let panics = |n: usize| vec![Liar::Late, Liar::PanicAt(n as u64), Liar::PanicAt(2 * n as u64)];
    entries_with::<(u32, u16)>("8 B", sizes, lies);
    entries_with::<Counted<u32>>("counted 8 B", sizes, panics);
    entries_with::<Counted<u64>>("counted 16 B", sizes, panics);
}

/// A key 2^31 or more above the first key of a short 32-bit array (2.1.9 and
/// 2.1.10 lost it at 513-600 keys and wrote past the short radix's tables at
/// 97-400 keys on targets without the SIMD networks: this run reaches that
/// radix on s390x and on x86-64 without AVX2).
#[test]
fn miri_short_bounds_outlier() {
    let mut r = Rng(59);
    for n in [97usize, 200, 400, 550] {
        let mut u: Vec<u32> = (0..n).map(|_| (r.next() % 101) as u32).collect();
        u[0] = 5;
        u[n - 1] = u32::MAX;
        let mut e = u.clone();
        e.sort_unstable();
        let mut got = u.clone();
        devour_sort(&mut got);
        assert!(got == e, "u32 n {}", n);
        let i: Vec<i32> = u.iter().map(|&x| (x ^ 0x8000_0000) as i32).collect();
        let mut e = i.clone();
        e.sort_unstable();
        let mut got = i.clone();
        devour_sort(&mut got);
        assert!(got == e, "i32 n {}", n);
        let f: Vec<f32> = u.iter().map(|&x| x as f32 - 1e9).collect();
        let mut e = f.clone();
        e.sort_unstable_by(|a, b| a.total_cmp(b));
        let mut got = f.clone();
        ravenous_sort(&mut got);
        assert!(got.iter().zip(&e).all(|(a, b)| a.to_bits() == b.to_bits()), "f32 n {}", n);
    }
}

/// The adversarial shapes (`src/adversarial`) under Miri, small cache
/// forced: integers of 32 and 64 bits, f64, records by key (stable and
/// unstable). Sizes around the short arrays' limits.
#[test]
fn miri_adversarial() {
    use crate::adversarial::cases;
    let sizes: &[usize] = if cfg!(miri) { &[65, 300, 700] } else { &[65, 300, 700, 1500, 3000] };
    with_small_cache(|| {
        for &n in sizes {
            for (name, raw) in cases(n, 32, n as u64) {
                let mut a: Vec<u32> = raw.iter().map(|&x| x as u32).collect();
                let mut e = a.clone();
                e.sort_unstable();
                devour_sort(&mut a);
                assert!(a == e, "u32 {} n {}", name, n);
                let mut a: Vec<i32> = raw.iter().map(|&x| x as u32 as i32).collect();
                let mut e = a.clone();
                e.sort_unstable();
                devour_sort(&mut a);
                assert!(a == e, "i32 {} n {}", name, n);
            }
            for (name, raw) in cases(n, 64, n as u64) {
                let mut a: Vec<u64> = raw.iter().map(|&x| x as u64).collect();
                let mut e = a.clone();
                e.sort_unstable();
                devour_sort(&mut a);
                assert!(a == e, "u64 {} n {}", name, n);
                let mut a: Vec<f64> = raw.iter().map(|&x| f64::from_bits(x as u64)).collect();
                let mut e = a.clone();
                e.sort_unstable_by(|x, y| x.total_cmp(y));
                ravenous_sort(&mut a);
                assert!(
                    a.iter().zip(&e).all(|(x, y)| x.to_bits() == y.to_bits()),
                    "f64 {} {}",
                    name,
                    n
                );
                let r: Vec<(u64, u32)> =
                    raw.iter().enumerate().map(|(i, &x)| (x as u64, i as u32)).collect();
                let mut e = r.clone();
                e.sort_by_key(|x| x.0);
                let mut a = r.clone();
                famished_sort_by_key(&mut a, |x| x.0);
                assert!(a == e, "records stable {} n {}", name, n);
                let mut a = r;
                famished_sort_unstable_by_key(&mut a, |x| x.0);
                assert!(a.iter().map(|x| x.0).eq(e.iter().map(|x| x.0)), "unstable {} {}", name, n);
            }
        }
    });
}

/// A record whose key function changes it (rebuilds its `String` through a
/// `RefCell`) while telling the truth: legal safe code. 2.0.0 to 2.1.10
/// called it on records already moved (use after free); under Miri (and
/// AddressSanitizer at full sizes) any stale read shows.
#[derive(Debug)]
struct Rebuilt {
    key: u64,
    s: std::cell::RefCell<String>,
}

/// The public entries, stable and unstable, with the key function that
/// rebuilds each record's `String`: sorted by key (stable: in order of
/// arrival among equal keys), every string intact. Shapes of the merges
/// (runs) and of the adversarial generators.
#[test]
fn miri_rebuilding_key_entries() {
    let sizes: &[usize] = if cfg!(miri) { &[300, 1500] } else { &[300, 1500, 5000, 40_000] };
    let key = |r: &Rebuilt| {
        *r.s.borrow_mut() = format!("{}", r.key);
        r.key
    };
    with_small_cache(|| {
        for &n in sizes {
            let mut shapes = shapes(n, 17);
            let run = n / 5 + 1;
            shapes.push(("runs", (0..n).map(|i| ((i % run) * 11 + i / run) as u64).collect()));
            for (name, raw) in crate::adversarial::far_keys(n, 64, 3) {
                shapes.push((name, raw.iter().map(|&x| x as u64).collect()));
            }
            for (name, keys) in shapes {
                for unstable in [false, true] {
                    let mut v: Vec<Rebuilt> = keys
                        .iter()
                        .map(|&k| Rebuilt { key: k, s: std::cell::RefCell::new(String::new()) })
                        .collect();
                    if unstable {
                        famished_sort_unstable_by_key(&mut v, key);
                    } else {
                        famished_sort_by_key(&mut v, key);
                    }
                    let mut e = keys.clone();
                    e.sort_unstable();
                    assert!(v.iter().map(|r| r.key).eq(e.iter().copied()), "{} n {}", name, n);
                    let intact = v.iter().all(|r| {
                        let s = r.s.borrow();
                        s.is_empty() || *s == format!("{}", r.key)
                    });
                    assert!(intact, "{} n {} unstable {}: a string changed", name, n, unstable);
                }
            }
        }
    });
}
