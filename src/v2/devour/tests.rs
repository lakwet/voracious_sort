//! Unit tests of `v2/types/mod.rs` (a child module: sees its private items).

use crate::v2::testing::*;

/// The chain of each key type (`sort`), on every shape and size: the
/// std order (floats: `total_cmp`, NaN and -0.0 included). The crate's
/// tests in src/tests do more (records, every threshold); these also
/// run in the default build.
macro_rules! ints {
    ($($t:ident: $u:ty),*) => {$(
        for_each_case::<$u>(|shape, raw| {
            let a: Vec<$t> = raw.iter().map(|&x| x as $t).collect();
            let mut got = a.clone();
            super::$t::sort(&mut got);
            let mut expected = a.clone();
            expected.sort_unstable();
            assert!(got == expected, "{} {} n={}", stringify!($t), shape, a.len());
        });
    )*};
}

#[test]
fn integer_chains() {
    ints!(u8: u8, i8: u8, u16: u16, i16: u16, u32: u32, i32: u32);
    ints!(u64: u64, i64: u64, u128: u128, i128: u128);
}

#[test]
fn char_chain() {
    for_each_case::<u32>(|shape, raw| {
        let a: Vec<char> =
            raw.iter().map(|&x| std::char::from_u32(x % 0x11_0000).unwrap_or('\u{D7FF}')).collect();
        let mut got = a.clone();
        super::char::sort(&mut got);
        let mut expected = a.clone();
        expected.sort_unstable();
        assert!(got == expected, "char {} n={}", shape, a.len());
    });
}

#[test]
fn bool_chain() {
    // Low bit (about half true), and few true (shapes kept in order).
    for map in [|x: u8| x & 1 == 1, |x: u8| x > 250] {
        for_each_case::<u8>(|shape, raw| {
            let a: Vec<bool> = raw.iter().map(|&x| map(x)).collect();
            let mut got = a.clone();
            super::bool::sort(&mut got);
            let mut expected = a.clone();
            expected.sort_unstable();
            assert!(got == expected, "bool {} n={}", shape, a.len());
        });
    }
}

macro_rules! floats {
    ($f:ident, $u:ty) => {
        for_each_case::<$u>(|shape, raw| {
            let a: Vec<$f> = raw.iter().map(|&x| <$f>::from_bits(x)).collect();
            let mut got = a.clone();
            crate::v2::ravenous::$f::sort(&mut got);
            let mut expected = a.clone();
            expected.sort_unstable_by(|x, y| x.total_cmp(y));
            let same = got.iter().zip(&expected).all(|(x, y)| x.to_bits() == y.to_bits());
            assert!(same, "{} {} n={}", stringify!($f), shape, a.len());
        });
    };
}

#[test]
fn float_chains() {
    floats!(f32, u32);
    floats!(f64, u64);
}

/// The 16-bit count for more keys than a u32 counter holds, on arrays a test
/// can hold: the same result as a reference sort, for u16 and i16 bits.
#[test]
fn count_all16_matches() {
    use crate::v2::testing::*;
    for &n in [0usize, 1, 2, 100, 70_000].iter() {
        for (shape, raw) in shapes(n, n as u64) {
            let a: Vec<u16> = raw.iter().map(|&x| x as u16).collect();
            let mut got = a.clone();
            crate::v2::devour::narrow16::nu16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "count_all16 u16 {} n={}", shape, n);
            let mut got = a.clone();
            crate::v2::devour::narrow16::ni16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable_by_key(|&x| x as i16);
            assert!(got == want, "count_all16 i16 {} n={}", shape, n);
        }
    }
}

/// The 16-bit chain's route to `count_all16` (beyond `u32::MAX` keys in the
/// library), its limit lowered for the test: arrays above it sorted by that
/// path, the std order.
#[test]
fn huge16_route() {
    use std::sync::atomic::Ordering::Relaxed;
    use crate::v2::devour::narrow16::HUGE16_TEST;
    HUGE16_TEST.store(1000, Relaxed);
    for &n in [999usize, 1000, 1001, 5000].iter() {
        for (shape, raw) in shapes(n, n as u64) {
            let a: Vec<u16> = raw.iter().map(|&x| x as u16).collect();
            let mut got = a.clone();
            super::u16::sort(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "huge16 u16 {} n={}", shape, n);
            let b: Vec<i16> = a.iter().map(|&x| x as i16).collect();
            let mut got = b.clone();
            super::i16::sort(&mut got);
            let mut want = b.clone();
            want.sort_unstable();
            assert!(got == want, "huge16 i16 {} n={}", shape, n);
        }
    }
    HUGE16_TEST.store(0, Relaxed);
}

/// The 32-bit chain's profile switches, each on the helper it guards:
/// `BOUNDS_FIX` (f32 only: a low bound below 0 clamped instead of dropped),
/// the probes' span for `SKIP_SCAN` and `NET_NARROW`.
#[test]
fn profile32_switches() {
    use crate::v2::devour::chain32::{cf32, cu32};
    // First key 37, keys down to 0 (distance 37: 64 after rounding) and up to
    // 99 (distance 62: 63).
    assert_eq!(cu32::short_bounds(62, 37, 37, true), None, "u32: bounds dropped");
    assert_eq!(cf32::short_bounds(62, 37, 37, true), Some((0, 100)), "f32: low bound clamped");
    // No underflow: the same bounds for both.
    for b in [cu32::short_bounds(62, 37, 1000, true), cf32::short_bounds(62, 37, 1000, true)] {
        assert_eq!(b, Some((936, 1063)), "bounds without underflow");
    }
    // No key below the first one: the first key is the low bound.
    assert_eq!(cu32::short_bounds(62, 0, 0, false), Some((0, 63)));
    // 8 probes spanning at least n values (no count path can apply).
    let wide: Vec<u32> = (0..64u32).map(|i| i * 100).collect();
    let narrow: Vec<u32> = (0..64u32).collect();
    assert!(cu32::probes_wide(&wide) && cf32::probes_wide(&wide), "probes_wide: span 5600");
    assert!(!cu32::probes_wide(&narrow) && !cf32::probes_wide(&narrow), "probes_wide: span 56");
    // Rule A: the probes' span under 1024 values.
    let under: Vec<u32> = (0..64u32).map(|i| i * 18).collect();
    let over: Vec<u32> = (0..64u32).map(|i| i * 19).collect();
    assert!(cf32::net_narrow(&under), "net_narrow: span 1008");
    assert!(!cf32::net_narrow(&over), "net_narrow: span 1064");
}

