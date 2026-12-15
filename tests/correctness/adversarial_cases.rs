//! The adversarial generators (`src/adversarial`) through the public API:
//! every standalone shape at the sizes next to the code's limits, every
//! ordinary generator of the type made adversarial (a far key, the smallest
//! key moved to the end), and the planted values that made the heavy and
//! dominant steps recurse, on a 1 MiB stack. Against the standard sort.

use voracious_radix_sort::{devour_sort, ravenous_sort, RadixSort};

use crate::adversarial::{adversarialize, cases, planted, sizes};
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
                        a.voracious_sort();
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
            a.voracious_sort();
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
            a.voracious_sort();
            assert!(a == e, "char {} n={}", name, n);
            let mut r: Vec<(u32, u32)> =
                raw.iter().enumerate().map(|(i, &x)| (x as u32, i as u32)).collect();
            let mut e = r.clone();
            e.sort_by_key(|x| x.0);
            r.voracious_sort_by_key(|x| x.0);
            assert!(r == e, "records {} n={}", name, n);
        }
    }
}
