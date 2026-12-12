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
            crate::v2::pipelines::ravenous::$f::sort(&mut got);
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
            crate::v2::pipelines::devour::narrow16::nu16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "count_all16 u16 {} n={}", shape, n);
            let mut got = a.clone();
            crate::v2::pipelines::devour::narrow16::ni16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable_by_key(|&x| x as i16);
            assert!(got == want, "count_all16 i16 {} n={}", shape, n);
        }
    }
}

/// The 16-bit chain's route to `count_all16` (beyond `u32::MAX` keys in the
/// library), its limit lowered for this thread: arrays above it (the chain
/// itself starts above 65 536 keys) counted by that path (its calls
/// counted), arrays at the limit not; the std order.
#[test]
fn huge16_route() {
    use crate::v2::pipelines::devour::narrow16::{COUNT_ALL16_CALLS, HUGE16_TEST};
    struct Limit;
    impl Drop for Limit {
        fn drop(&mut self) { HUGE16_TEST.with(|c| c.set(0)); }
    }
    let _limit = Limit;
    HUGE16_TEST.with(|c| c.set(65_536));
    for &n in [65_536usize, 65_537, 70_000].iter() {
        for (shape, raw) in shapes(n, n as u64) {
            let a: Vec<u16> = raw.iter().map(|&x| x as u16).collect();
            let before = COUNT_ALL16_CALLS.with(|c| c.get());
            let mut got = a.clone();
            super::u16::sort(&mut got);
            let routed = COUNT_ALL16_CALLS.with(|c| c.get()) > before;
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "huge16 u16 {} n={}", shape, n);
            // The route comes first in the chain, before its order checks.
            assert!(routed == (n > 65_536), "huge16 route u16 {} n={}", shape, n);
            let b: Vec<i16> = a.iter().map(|&x| x as i16).collect();
            let mut got = b.clone();
            super::i16::sort(&mut got);
            let mut want = b.clone();
            want.sort_unstable();
            assert!(got == want, "huge16 i16 {} n={}", shape, n);
        }
    }
}

/// The 32-bit chain's profile switches: their values per profile, and each
/// on the helper it guards at its limits: `BOUNDS_FIX` (a low bound below
/// 0 clamped instead of dropped), the probes' span for `SKIP_SCAN` (at
/// least n values) and `NET_NARROW` (under `NARROW_SPAN` values).
#[test]
#[allow(clippy::assertions_on_constants)]
fn profile32_switches() {
    use crate::v2::pipelines::devour::chain32::{cf32, cu32};
    use crate::v2::pipelines::devour::profile32::int32;
    use crate::v2::pipelines::ravenous::f32::profile as fp;
    assert!(int32::BOUNDS_FIX && int32::SKIP_SCAN && int32::NET_NARROW && int32::DOM_ASIDE);
    assert!(!int32::REPAIR_LOCAL);
    assert!(fp::BOUNDS_FIX && fp::SKIP_SCAN && fp::NET_NARROW && fp::REPAIR_LOCAL);
    assert!(!fp::DOM_ASIDE);
    assert_eq!(int32::ROLLER_MIN, usize::MAX);
    // f32: two thirds of the L2 in 4-byte keys, times the page's multiple of
    // 4 KiB (ARM only).
    assert_eq!(fp::roller_keys(12 << 20, 4096), 1 << 21, "Surface: 12 MiB L2, 4 KiB pages");
    assert_eq!(fp::roller_keys(16 << 20, 16_384), 11_184_810, "M2: 16 MiB L2, 16 KiB pages");
    assert_eq!(fp::roller_keys(12 << 20, 2048), 1 << 21, "pages under 4 KiB count as 4 KiB");
    let _cache = ForcedCache::new(12 << 20);
    let page = (crate::v2::cache::page_bytes() / 4096).max(1);
    let arm_small_pages = cfg!(target_arch = "aarch64") && !crate::v2::cache::large_pages();
    let roller = if arm_small_pages { (1 << 21) * page } else { usize::MAX };
    assert_eq!(fp::roller_min(), roller, "f32 roller_min from the L2");
    // First key 37, keys down to 0 (distance 37: 64 after rounding) and up to
    // 99 (distance 62: 63).
    assert_eq!(cu32::short_bounds(62, 37, 37, true), Some((0, 100)), "u32: low bound clamped");
    assert_eq!(cf32::short_bounds(62, 37, 37, true), Some((0, 100)), "f32: low bound clamped");
    for b in [cu32::short_bounds(62, 37, 1000, true), cf32::short_bounds(62, 37, 1000, true)] {
        assert_eq!(b, Some((936, 1063)), "bounds without underflow");
    }
    assert_eq!(cu32::short_bounds(62, 0, 0, false), Some((0, 63)), "no key below the first");
    // Probes at 0, 8, ..., 56 of 64 keys: the span set by the key at 56.
    let probes = |last: u32| -> Vec<u32> {
        let mut v = vec![0u32; 64];
        v[56] = last;
        v
    };
    assert!(
        !cu32::probes_wide(&probes(63)) && cu32::probes_wide(&probes(64)),
        "probes_wide u32: n - 1 / n"
    );
    assert!(
        !cf32::probes_wide(&probes(63)) && cf32::probes_wide(&probes(64)),
        "probes_wide f32: n - 1 / n"
    );
    let span = cf32::NARROW_SPAN as u32;
    assert!(cf32::net_narrow(&probes(span - 1)), "net_narrow f32: span - 1");
    assert!(!cf32::net_narrow(&probes(span)), "net_narrow f32: span");
    assert!(cu32::net_narrow(&probes(span - 1)), "net_narrow u32: span - 1");
    assert!(!cu32::net_narrow(&probes(span)), "net_narrow u32: span");
}

/// `dominant_aside` sorts whatever the value set aside: the smallest, the
/// largest, one in the middle, a value absent from the keys, the array made
/// of it only or holding it once, at the light chain's and `short32`'s sizes;
/// u32 and i32 (the sign flip).
#[test]
fn dominant_aside_sorts() {
    use crate::v2::pipelines::devour::chain32::{ci32, cu32};
    for &n in &[1usize, 2, 17, 300, 599, 600, 601, 1000, 4097] {
        let mut x = n as u64 | 1;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let base: Vec<u32> = (0..n).map(|_| (rnd() % 1000) as u32).collect();
        let sparse: Vec<u32> =
            base.iter().map(|&k| if k % 10 != 0 { 500 } else { k * 7 }).collect();
        let mut once = vec![3u32; n];
        once[n / 2] = 9;
        for (shape, keys) in [("random", base), ("sparse", sparse), ("once", once)] {
            for v in [0u32, 500, 999, 3, 9, u32::MAX, 0x8000_0000] {
                let mut want = keys.clone();
                want.sort_unstable();
                let mut got = keys.clone();
                cu32::dominant_aside(&mut got, v);
                assert!(got == want, "u32 {} n={} v={}", shape, n, v);
                let signed: Vec<i32> = keys.iter().map(|&k| k.wrapping_sub(500) as i32).collect();
                let mut want = signed.clone();
                want.sort_unstable();
                let mut got = signed.clone();
                ci32::dominant_aside(&mut got, v.wrapping_sub(500) as i32);
                assert!(got == want, "i32 {} n={} v={}", shape, n, v);
            }
        }
    }
}
