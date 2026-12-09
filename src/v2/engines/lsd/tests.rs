//! Unit tests of `v2/engines/lsd/mod.rs` (a child module: sees its private items).

use std::mem::MaybeUninit;

use crate::v2::testing::*;

/// Every module: `lsd` sorts raw bits in the codec's order, the codec
/// round-trips, and `lsd_encoded` sorts encoded keys into the same
/// result (twice with the same buffer: a reused buffer is not trusted).
macro_rules! check {
    ($m:ident, $u:ty, $key:expr) => {{
        use super::$m as w;
        let key: fn($u) -> $u = $key;
        for_each_case::<$u>(|shape, a| {
            let mut got = a.clone();
            w::lsd(&mut got);
            let what = format!("{} {} n={}", stringify!($m), shape, a.len());
            assert!(sorted_by(&got, key), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
            let mut buffer: Vec<MaybeUninit<$u>> = Vec::new();
            for _ in 0..2 {
                let mut keys: Vec<$u> = a.iter().map(|&b| w::encode_key(b)).collect();
                assert!(keys.iter().zip(&a).all(|(&k, &b)| w::decode_key(k) == b));
                w::lsd_encoded(&mut keys, &mut buffer);
                assert!(keys == got, "{}: lsd_encoded differs", what);
            }
        });
    }};
}

#[test]
fn floats() {
    check!(w32, u32, float_key_32);
    check!(w64, u64, float_key_64);
}

#[test]
fn unsigned() {
    check!(wu8, u8, |b| b);
    check!(wu16, u16, |b| b);
    check!(wu32, u32, |b| b);
    check!(wu64, u64, |b| b);
    check!(wu128, u128, |b| b);
}

#[test]
fn signed() {
    check!(wi8, u8, |b| b ^ 1 << 7);
    check!(wi16, u16, |b| b ^ 1 << 15);
    check!(wi32, u32, |b| b ^ 1 << 31);
    check!(wi64, u64, |b| b ^ 1 << 63);
    check!(wi128, u128, |b| b ^ 1 << 127);
}

/// The short 16-bit LSD: every shape and size up to `SHORT_MAX`, in both
/// orders (u16 bits, i16 bits with the sign bit flipped), and smooth keys
/// (the two-table count) every 7 sizes from 16 to `STACK_MAX` (the stack
/// buffer), then a few sizes up to `SHORT_MAX` (the heap one).
#[test]
fn short16() {
    use super::short16::{lsd_short, SHORT_MAX, STACK_MAX};
    let check = |a: &[u16], what: &str| {
        for f in [0u16, 0x8000] {
            let mut got = a.to_vec();
            if f == 0 {
                lsd_short::<0>(&mut got);
            } else {
                lsd_short::<0x8000>(&mut got);
            }
            let mut want = a.to_vec();
            want.sort_unstable_by_key(|&k| k ^ f);
            assert!(got == want, "short16 {} F={:#x} n={}", what, f, a.len());
        }
    };
    for_each_case::<u16>(|shape, a| {
        if a.len() <= SHORT_MAX {
            check(&a, shape);
        }
    });
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for n in (16..STACK_MAX).step_by(7).chain([STACK_MAX, STACK_MAX + 1, 20_000, SHORT_MAX]) {
        let mut x = 0u16;
        let a: Vec<u16> = (0..n)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                x = x.wrapping_add((seed % 64) as u16);
                x
            })
            .collect();
        check(&a, "smooth");
    }
}

/// `lsd_bytes` (i32 order on raw bits): every shape built both ways
/// (`FromRaw`) and random bits around `LSD_MIN`, `SHORT_MAX` and the stack
/// buffer's `STACK_LSD_KEYS` (4096 keys of 4 bytes: 4095, 4096, 4097);
/// sorted, same values.
#[test]
fn bytes_stack() {
    use super::wi32 as w;
    let mut r = Rng(11);
    let sizes = [0usize, 1, 2, 127, 128, 129, 500, 1023, 1024, 1025, 4095, 4096, 4097];
    for &n in sizes.iter() {
        let mut cases: Vec<(&str, Vec<u32>)> = Vec::new();
        for (shape, raw) in shapes(n, n as u64) {
            for way in 0..2 {
                cases.push((shape, raw.iter().map(|&x| u32::from_raw(x)[way]).collect()));
            }
        }
        cases.push(("bits", (0..n).map(|_| r.next() as u32).collect()));
        for (shape, a) in cases {
            let mut got = a.clone();
            w::lsd_bytes(&mut got);
            let what = format!("lsd_bytes {} n={}", shape, n);
            assert!(sorted_by(&got, |b: u32| b ^ 1 << 31), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
        }
    }
}

/// The 11-bit digits taken exactly when they save a pass: random 32-bit
/// keys varying on their low `b` bits (16 to 32), 10 000 keys (from
/// `WIDE_MIN`, under the cache bound with a forced large L2): wide when
/// ceil(b / 11) < ceil(b / 8) (17-22 and 25-32 bits; not 16, 23, 24); the
/// keys sorted either way.
#[test]
fn wide_digits_rule() {
    use super::wu32 as w;
    let _cache = ForcedCache::new(16 << 20);
    let mut r = Rng(17);
    for b in 16..=32u32 {
        let mask = if b == 32 { u32::MAX } else { (1u32 << b) - 1 };
        let a: Vec<u32> = (0..10_000).map(|_| r.next() as u32 & mask).collect();
        let want = b.div_ceil(11) < b.div_ceil(8);
        assert_eq!(w::wide_pays::<true>(&a), want, "wide digits for {} varying bits", b);
        let mut got = a.clone();
        w::lsd(&mut got);
        let mut sorted = a.clone();
        sorted.sort_unstable();
        assert!(got == sorted, "lsd, {} varying bits", b);
    }
}
