//! Unit tests of `v2/types/mod.rs` (a child module: sees its private items).

use crate::testing::*;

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
            crate::pipelines::ravenous::$f::sort(&mut got);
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
    use crate::testing::*;
    for &n in [0usize, 1, 2, 100, 70_000].iter() {
        for (shape, raw) in shapes(n, n as u64) {
            let a: Vec<u16> = raw.iter().map(|&x| x as u16).collect();
            let mut got = a.clone();
            crate::pipelines::devour::narrow16::nu16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "count_all16 u16 {} n={}", shape, n);
            let mut got = a.clone();
            crate::pipelines::devour::narrow16::ni16::count_all16(&mut got);
            let mut want = a.clone();
            want.sort_unstable_by_key(|&x| x as i16);
            assert!(got == want, "count_all16 i16 {} n={}", shape, n);
        }
    }
}

/// The all-equal test of the 32-bit chains (ARM: blocks of 256 keys on 16
/// accumulators, of 1024 from 1M keys): an array equal but for one key, at
/// each edge of the blocks and accumulator rows, is still sorted (u32,
/// i32, char).
#[test]
fn equal_but_one_key() {
    for &n in [255usize, 256, 257, 1023, 1024, 1025, 4097, 1_000_003].iter() {
        let at = [1, 15, 16, 17, 255, 256, 257, 1023, 1024, n / 2 - 1, n - 2];
        for &i in at.iter().filter(|&&i| i < n) {
            for odd in [3u32, 9] {
                let mut a = vec![5u32; n];
                a[i] = odd;
                let mut want = a.clone();
                want.sort_unstable();
                crate::pipelines::devour::devour_sort(&mut a);
                assert!(a == want, "u32 n {} odd key at {}", n, i);
                let mut b: Vec<i32> =
                    (0..n).map(|j| if j == i { odd as i32 - 6 } else { -1 }).collect();
                let mut want = b.clone();
                want.sort_unstable();
                crate::pipelines::devour::devour_sort(&mut b);
                assert!(b == want, "i32 n {} odd key at {}", n, i);
                let mut c: Vec<char> = (0..n).map(|j| if j == i { 'z' } else { 'm' }).collect();
                let mut want = c.clone();
                want.sort_unstable();
                crate::pipelines::devour::devour_sort(&mut c);
                assert!(c == want, "char n {} odd key at {}", n, i);
            }
        }
    }
}

/// The 16-bit domain count called directly, small enough for Miri: its
/// word reads (four keys per 64-bit load) give the same result on a
/// big-endian target (`make test-miri-be`, s390x); `from_le_bytes` swapped
/// each key there up to 2.1.9.
#[test]
fn miri_domain_count16() {
    use crate::testing::*;
    // Under Miri each call walks the 65 536 counters (s390x: ~30 min for
    // every shape): a tail of 1 key after the words, a few shapes.
    let (sizes, shapes_kept): (&[usize], usize) =
        if cfg!(miri) { (&[0, 5, 301], 3) } else { (&[0, 1, 3, 4, 5, 9, 300, 5000], usize::MAX) };
    for &n in sizes {
        for (shape, raw) in shapes(n, n as u64 + 1).into_iter().take(shapes_kept) {
            let a: Vec<u16> = raw.iter().map(|&x| (x ^ (x >> 16)) as u16).collect();
            let mut got = a.clone();
            crate::pipelines::devour::narrow16::nu16::domain_count16(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "domain_count16 u16 {} n={}", shape, n);
            let mut got = a.clone();
            crate::pipelines::devour::narrow16::ni16::domain_count16(&mut got);
            let mut want = a.clone();
            want.sort_unstable_by_key(|&x| x as i16);
            assert!(got == want, "domain_count16 i16 {} n={}", shape, n);
        }
    }
}

/// The domain count on small-L2 x86 cores: one load per key there
/// (`keys_by_loads16` with a small L2 forced on x86-64 only, not with a large
/// one), and the count right on narrow spans (the 32-bit table) of every size,
/// u16 and i16.
#[test]
fn domain_count16_small_l2() {
    use crate::pipelines::devour::narrow16::{ni16, nu16};
    {
        let _small = ForcedCache::new(256 << 10);
        assert_eq!(nu16::keys_by_loads16(), cfg!(target_arch = "x86_64"));
        let mut r = Rng(11);
        for &n in [2usize, 3, 4, 5, 300, 5000, 70_000].iter() {
            // A span of 1024 values: narrow, the 32-bit table.
            let a: Vec<u16> = (0..n).map(|_| 30_000 + (r.next() % 1024) as u16).collect();
            let mut got = a.clone();
            nu16::domain_count16(&mut got);
            let mut want = a.clone();
            want.sort_unstable();
            assert!(got == want, "u16 n={}", n);
            let mut got = a.clone();
            ni16::domain_count16(&mut got);
            let mut want = a.clone();
            want.sort_unstable_by_key(|&x| x as i16);
            assert!(got == want, "i16 n={}", n);
        }
    }
    let _large = ForcedCache::new(2 << 20);
    assert!(!nu16::keys_by_loads16());
}

/// The 16-bit chain's route to `count_all16` (beyond `u32::MAX` keys in the
/// library), its limit lowered for this thread: arrays above it (the chain
/// itself starts above 65 536 keys) counted by that path (its calls
/// counted), arrays at the limit not; the std order.
#[test]
fn huge16_route() {
    use crate::pipelines::devour::narrow16::{COUNT_ALL16_CALLS, HUGE16_TEST};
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
    use crate::pipelines::devour::chain32::{cf32, cu32};
    use crate::pipelines::devour::profile32::int32;
    use crate::pipelines::ravenous::f32::profile as fp;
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
    let page = (crate::cache::page_bytes() / 4096).max(1);
    let arm_small_pages = cfg!(target_arch = "aarch64") && !crate::cache::large_pages();
    let roller = if arm_small_pages { (1 << 21) * page } else { usize::MAX };
    assert_eq!(fp::roller_min(), roller, "f32 roller_min from the L2");
    // First key 37, keys down to 0 (distance 37: 64 after rounding) and up to
    // 99 (distance 62: 63).
    assert_eq!(cu32::short_bounds(62, 37, 37, true, 99), Some((0, 100)), "u32: low bound clamped");
    assert_eq!(cf32::short_bounds(62, 37, 37, true, 99), Some((0, 100)), "f32: low bound clamped");
    for b in
        [cu32::short_bounds(62, 37, 1000, true, 1062), cf32::short_bounds(62, 37, 1000, true, 1062)]
    {
        assert_eq!(b, Some((936, 1063)), "bounds without underflow");
    }
    assert_eq!(cu32::short_bounds(62, 0, 0, false, 62), Some((0, 63)), "no key below the first");
    assert_eq!(cu32::short_bounds(62, 0, 0, false, 63), Some((0, 63)), "largest key on the bound");
    // First key 5, one key u32::MAX: its distance wraps and it counts as
    // below (distance 5, low bound clamped at 0); the largest key drops the
    // bounds (2.1.9 and 2.1.10 kept (0, 132) and lost the key).
    assert_eq!(cu32::short_bounds(127, 5, 5, true, u32::MAX), None, "key 2^31 above the first");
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
    use crate::pipelines::devour::chain32::{ci32, cu32};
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

/// 16-bit short sort, dominant values: a run among the first keys is not a
/// dominant value (Plateaus: nothing set aside, nothing moved); one value
/// holding 90 % of the keys is set aside and the keys sorted; the x86 gate
/// (`cheap_dominant`) sorts or leaves the keys as they were.
#[test]
fn short16_dominant_values() {
    use crate::pipelines::devour::narrow16::nu16;
    let mut r = Rng(0x5eed_0016);
    for &n in &[65usize, 300, 500, 1000, 1099] {
        let plateaus: Vec<u16> = (0..n).map(|i| ((i / 50) as u16).wrapping_mul(977)).collect();
        let mut got = plateaus.clone();
        assert!(!nu16::tiny_dominant(&mut got) || n < 300, "plateaus taken as dominant n={}", n);
        if n >= 300 {
            assert!(got == plateaus, "plateaus moved n={}", n);
        }
        let sparse: Vec<u16> = (0..n)
            .map(|_| if !r.next().is_multiple_of(10) { 7 } else { r.next() as u16 })
            .collect();
        let mut want = sparse.clone();
        want.sort_unstable();
        let mut got = sparse.clone();
        assert!(nu16::tiny_dominant(&mut got), "sparse 90 % not set aside n={}", n);
        assert!(got == want, "sparse 90 % n={}", n);
        let mut got = sparse.clone();
        let s = nu16::probe18(&got);
        if nu16::cheap_dominant(&mut got, &s) {
            assert!(got == want, "cheap_dominant sorted wrong n={}", n);
        } else {
            assert!(got == sparse, "cheap_dominant gave up but moved keys n={}", n);
        }
    }
}

/// An input built so that every level of the short sort's dominant value is
/// confirmed (a new small value at the first 16 keys, the middle, the last
/// and the 18 spread keys of what remains, level after level): it recursed
/// ~150 times before the bound (a value held a quarter of the keys at least
/// to ask again); now at most a few levels, and sorted.
#[test]
fn short16_dominant_recursion_bounded() {
    use crate::pipelines::devour::narrow16::{nu16, TINY_DOM_LEVELS};
    let mut r = Rng(0xadd_0016);
    let mut a: Vec<u16> = (0..40).map(|_| 40_000 + (r.next() % 20_000) as u16).collect();
    let mut v = 1u16;
    loop {
        // The probed positions of an array of m keys (first 16, middle, last,
        // 18 spread): grow m until it holds exactly |positions| new keys.
        let probed = |m: usize| -> Vec<usize> {
            let mut p: Vec<usize> = (0..16).chain([m / 2, m - 1]).collect();
            p.extend((0..18).map(|i| i * (m - 1) / 17));
            p.sort_unstable();
            p.dedup();
            p
        };
        let Some(m) = (a.len() + 16..a.len() + 40).find(|&m| probed(m).len() == m - a.len()) else {
            break;
        };
        if m >= 1100 {
            break;
        }
        let pos = probed(m);
        let mut rest = a.iter();
        let b: Vec<u16> = (0..m)
            .map(|i| if pos.binary_search(&i).is_ok() { v } else { *rest.next().unwrap() })
            .collect();
        a = b;
        v += 1;
    }
    assert!(v > 10, "the adversary has too few levels ({})", v);
    let mut want = a.clone();
    want.sort_unstable();
    TINY_DOM_LEVELS.with(|l| l.set(0));
    let mut got = a.clone();
    if !nu16::tiny_dominant(&mut got) {
        nu16::sort(&mut got);
    }
    let levels = TINY_DOM_LEVELS.with(|l| l.get());
    assert!(got == want, "adversary of the dominant value: wrong order");
    assert!(levels <= 2, "adversary of the dominant value: {} levels", levels);
}

/// The 32-bit light chain's early few4 / range: spans around the limit of
/// the 16 spread keys' test (one counter per `RANGE_KEYS_PER_COUNTER` keys),
/// sorted on both sides of it.
#[test]
fn light32_early_range_boundary() {
    use crate::detectors::special::{RANGE_KEYS_PER_COUNTER, RANGE_MAX};
    let mut r = Rng(0x11_6417);
    for &n in &[601usize, 1000, 2048, 4096, 8192] {
        let limit = RANGE_MAX.min(n / RANGE_KEYS_PER_COUNTER) as u64;
        for span in [2, 4, limit.saturating_sub(1).max(2), limit, limit + 1, 2 * limit + 3] {
            for base in [0u32, 1 << 31, u32::MAX - span as u32] {
                let a: Vec<u32> =
                    (0..n).map(|_| base.wrapping_add((r.next() % span) as u32)).collect();
                let mut want = a.clone();
                want.sort_unstable();
                let mut got = a.clone();
                crate::pipelines::devour::chain32::cu32::sort(&mut got);
                assert!(got == want, "u32 n={} span={} base={}", n, span, base);
                let ai: Vec<i32> = a.iter().map(|&x| x as i32).collect();
                let mut want = ai.clone();
                want.sort_unstable();
                let mut got = ai.clone();
                crate::pipelines::devour::chain32::ci32::sort(&mut got);
                assert!(got == want, "i32 n={} span={} base={}", n, span, base);
            }
        }
    }
}

/// The short arrays' bounds (`short_scan` / `short_bounds`) with one key 2^31
/// or more above the first key: its wrapped distance counted it below the
/// first key, the low bound clamped at 0 left it outside both bounds, and
/// the count paths lost it (513-600 keys) or the radix of `short_radix` wrote
/// out of its tables (97-400 keys without AVX2). Every type of the chain,
/// every size of the short path, the outlier at the end, in the middle, next
/// to the first key.
#[test]
fn short_bounds_outlier_far_above() {
    let mut r = Rng(43);
    for n in [97usize, 100, 128, 300, 400, 512, 513, 550, 600] {
        for at in [1, n / 2, n - 1] {
            let mut u: Vec<u32> = (0..n).map(|_| (r.next() % 101) as u32).collect();
            u[0] = 5;
            u[at] = u32::MAX - (r.next() % 3) as u32;
            let mut e = u.clone();
            e.sort_unstable();
            let mut got = u.clone();
            crate::pipelines::devour::devour_sort(&mut got);
            assert!(got == e, "u32 n={} outlier at {}", n, at);
            let i: Vec<i32> = u.iter().map(|&x| (x ^ 0x8000_0000) as i32).collect();
            let mut e = i.clone();
            e.sort_unstable();
            let mut got = i.clone();
            crate::pipelines::devour::devour_sort(&mut got);
            assert!(got == e, "i32 n={} outlier at {}", n, at);
            let f: Vec<f32> = u.iter().map(|&x| x as f32 - 1e9).collect();
            let mut e = f.clone();
            e.sort_unstable_by(|a, b| a.total_cmp(b));
            let mut got = f.clone();
            crate::pipelines::ravenous::ravenous_sort(&mut got);
            assert!(
                got.iter().zip(&e).all(|(a, b)| a.to_bits() == b.to_bits()),
                "f32 n={} outlier at {}",
                n,
                at
            );
        }
    }
}

/// The all-equal test (`all_equal_xor`, shared by chain32 and char) called
/// directly around its block sizes: blocks of 256 below 1M keys, of 1024
/// from 1M (999 999, 1 000 000, 1 000 001 keys), one key different at the
/// ends, in the middle, at the block edges and in the tail out of the blocks.
#[test]
fn all_equal_xor_every_block_size() {
    use crate::pipelines::devour::chain32::cu32;
    for n in [2usize, 255, 256, 257, 1000, 999_999, 1_000_000, 1_000_001] {
        let mut b = vec![7u32; n];
        assert!(cu32::all_equal_xor(&b), "n={} all equal", n);
        let tail = n / 1024 * 1024;
        for at in [1, n / 2, n - 1, 255, 256, 1023, 1024, tail, n - 2] {
            if at == 0 || at >= n {
                continue;
            }
            b[at] = 8;
            assert!(!cu32::all_equal_xor(&b), "n={} one key different at {}", n, at);
            b[at] = 7;
        }
    }
}

/// Keys `lo..lo + width` in two shapes: random, and runs of 4 equal
/// neighbours (the char chain's `repeats_near` sends them to the 4 lanes).
fn counted_keys(n: usize, lo: u32, width: usize, r: &mut Rng) -> Vec<(&'static str, Vec<u32>)> {
    let random = (0..n).map(|_| lo + (r.next() % width as u64) as u32).collect();
    let mut runs = Vec::with_capacity(n);
    while runs.len() < n {
        let v = lo + (r.next() % width as u64) as u32;
        runs.extend(std::iter::repeat_n(v, 4.min(n - runs.len())));
    }
    // One value on half the keys, the others beside it.
    let heavy = (0..n)
        .map(|i| lo + if i % 2 == 0 { width / 2 } else { r.next() as usize % width } as u32)
        .collect();
    vec![("random", random), ("runs", runs), ("heavy", heavy)]
}

/// The counting sorts on the stack meeting their contract (every key in
/// `lo..lo + width`, `width` at most 256): widths at the edges of the
/// comparison count (4), the lanes (5) and the tables (255, 256), bounds at
/// 0 and at the top of the domain; the keys sorted, none lost. The 32-bit
/// chain's `count_stack`, the char chain's `count_stack` and its 4 lanes
/// (`count_stack4`) called directly.
#[test]
fn count_stack_sorts_within_its_width() {
    use crate::pipelines::devour::chain32::cu32;
    use crate::pipelines::devour::char::cchar;
    let mut r = Rng(83);
    for width in [1usize, 2, 4, 5, 17, 255, 256] {
        for lo in [0u32, 1000, u32::MAX - 255] {
            for n in [1usize, 2, 3, 4, 5, 31, 34, 35, 100, 510, 511, 512, 513, 600] {
                for (shape, keys) in counted_keys(n, lo, width, &mut r) {
                    let mut want = keys.clone();
                    want.sort_unstable();
                    let what = format!("{} width={} lo={} n={}", shape, width, lo, n);
                    let mut got = keys.clone();
                    // SAFETY (the three calls): every key in lo..lo + width,
                    // width <= 256.
                    unsafe { cu32::count_stack(&mut got, lo, width) };
                    assert!(got == want, "u32 count_stack {}", what);
                    let mut got = keys.clone();
                    unsafe { cchar::count_stack(&mut got, lo, width) };
                    assert!(got == want, "char count_stack {}", what);
                    let mut got = keys.clone();
                    unsafe { cchar::count_stack4(&mut got, lo, width) };
                    assert!(got == want, "count_stack4 {}", what);
                }
            }
        }
    }
}

/// The x86 short radix sort of 32-bit keys called directly (it runs on
/// every target): one pass (span up to 8 bits) or two (up to 12), keys at
/// both bounds, up to its limit; past `SHORT_MAX` keys it panics (beyond
/// 2047 its two digits would index past their tables of 128).
#[test]
fn short_radix_sorts_up_to_its_limit() {
    use crate::pipelines::devour::chain32::cu32;
    let mut r = Rng(89);
    for n in [1usize, 2, 17, 100, 255, 256, 257, cu32::SHORT_MAX - 1, cu32::SHORT_MAX] {
        for span in [1u32, 200, 1 << 12, 1 << 20, u32::MAX] {
            for lo in [0u32, u32::MAX - span] {
                let hi = lo + span;
                let mut keys: Vec<u32> =
                    (0..n).map(|_| lo + (r.next() % (span as u64 + 1)) as u32).collect();
                keys[0] = lo;
                keys[n - 1] = hi;
                let mut want = keys.clone();
                want.sort_unstable();
                cu32::short_radix(&mut keys, lo, hi);
                assert!(keys == want, "n={} span={} lo={}", n, span, lo);
            }
        }
    }
}

#[test]
#[should_panic(expected = "short_radix")]
fn short_radix_checks_its_length() {
    use crate::pipelines::devour::chain32::cu32;
    let mut keys: Vec<u32> = (0..cu32::SHORT_MAX as u32 + 1).rev().collect();
    cu32::short_radix(&mut keys, 0, cu32::SHORT_MAX as u32);
}

/// The half buffer LSD of code points meeting its contract (keys below
/// 2^21): every first digit (8 to 13 bits: sizes around 2^14, 2^16 and
/// `HALF_BIG_DIGIT`, with a small and a large L2), keys at 0 and 2^21 - 1,
/// all equal; the keys sorted, none lost.
#[test]
fn half_buffer_lsd_sorts_code_points() {
    use crate::engines::char::half_buffer_lsd;
    let mut r = Rng(97);
    for l2 in [256 << 10, 4 << 20] {
        let _cache = ForcedCache::new(l2);
        for n in [0usize, 1, 2, 3, 100, 4095, 16_384, 65_535, 65_536, 786_431, 786_432] {
            let random: Vec<u32> = (0..n).map(|_| (r.next() % (1 << 21)) as u32).collect();
            let mut edges = random.clone();
            if n > 1 {
                edges[0] = (1 << 21) - 1;
                edges[n - 1] = 0;
            }
            let equal = vec![0x1F600u32; n];
            for (shape, keys) in [("random", random), ("edges", edges), ("equal", equal)] {
                let mut want = keys.clone();
                want.sort_unstable();
                let mut got = keys;
                // SAFETY: every key is below 2^21.
                unsafe { half_buffer_lsd(&mut got) };
                assert!(got == want, "{} n={} l2={}", shape, n, l2);
            }
        }
    }
}

/// Integer keys whose hashes all fall in one slot of the few-values table
/// (`special/few.rs`, 256 values, 9 and 11 bits): sorted; the time printed
/// next to as many values that do not collide.
#[test]
fn few_values_hash_collisions() {
    use crate::adversarial::{draw, hash_collide};
    let n = 1 << 20;
    for (width, bits) in [(64u32, 9u32), (64, 11), (32, 9), (32, 11)] {
        let collide = hash_collide(256, width, bits, 5);
        let mut r = crate::adversarial::Rng(13);
        let plain: Vec<u128> =
            (0..256).map(|_| (r.next() as u128) & crate::adversarial::mask(width)).collect();
        for (what, values) in [("colliding", collide), ("plain", plain)] {
            let keys = draw(&values, n, 9);
            if width == 64 {
                let mut a: Vec<u64> = keys.iter().map(|&x| x as u64).collect();
                let mut e = a.clone();
                e.sort_unstable();
                let t = std::time::Instant::now();
                super::u64::sort(&mut a);
                eprintln!("few u64 {} bits={}: {:?}", what, bits, t.elapsed());
                assert!(a == e, "u64 {} bits={}", what, bits);
            } else {
                let mut a: Vec<u32> = keys.iter().map(|&x| x as u32).collect();
                let mut e = a.clone();
                e.sort_unstable();
                let t = std::time::Instant::now();
                super::u32::sort(&mut a);
                eprintln!("few u32 {} bits={}: {:?}", what, bits, t.elapsed());
                assert!(a == e, "u32 {} bits={}", what, bits);
            }
        }
    }
}

/// Every adversarial shape through the integer chains with a small L2
/// forced (the paths of the small caches: Haswell-like 256 KiB), up to
/// 2^18 keys.
#[test]
fn adversarial_cases_small_l2() {
    let _cache = ForcedCache::new(256 << 10);
    for n in crate::adversarial::sizes(1 << 18) {
        for width in [16u32, 32, 64] {
            for (shape, raw) in crate::adversarial::cases(n, width, n as u64) {
                match width {
                    16 => {
                        let mut a: Vec<u16> = raw.iter().map(|&x| x as u16).collect();
                        let mut e = a.clone();
                        e.sort_unstable();
                        super::u16::sort(&mut a);
                        assert!(a == e, "u16 {} n={}", shape, n);
                    },
                    32 => {
                        let mut a: Vec<i32> = raw.iter().map(|&x| x as u32 as i32).collect();
                        let mut e = a.clone();
                        e.sort_unstable();
                        super::i32::sort(&mut a);
                        assert!(a == e, "i32 {} n={}", shape, n);
                    },
                    _ => {
                        let mut a: Vec<u64> = raw.iter().map(|&x| x as u64).collect();
                        let mut e = a.clone();
                        e.sort_unstable();
                        super::u64::sort(&mut a);
                        assert!(a == e, "u64 {} n={}", shape, n);
                    },
                }
            }
        }
    }
}

/// `sorted_sample_pays` of each chain: never below `HEAVY_MIN` keys; below
/// `DENSE_MIN` the answer of `may_be_heavy`; from `DENSE_MIN` yes on a
/// sample `dense` would take (48 keys in a narrow window), yes on a sample
/// holding a value 8 times, no on distinct spread keys.
#[test]
fn sorted_sample_pays_when_a_step_can_fire() {
    use crate::detectors::special::heavy::{may_be_heavy, HEAVY_MIN};
    use crate::detectors::special::{DENSE_MIN, SAMPLE};
    use crate::pipelines::devour::chain32::{ci32, cu32};
    use crate::pipelines::devour::chain64::{ci64, cu64};
    macro_rules! chain {
        ($m:ident, $t:ty) => {{
            let spread_keys: [$t; SAMPLE] = std::array::from_fn(|i| {
                ((i as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 34) as $t
            });
            let mut dense = spread_keys;
            for (i, slot) in dense.iter_mut().enumerate().take(3 * SAMPLE / 4) {
                *slot = 1000 + i as $t;
            }
            let mut heavy = spread_keys;
            for k in 0..SAMPLE / 8 {
                heavy[k * 8 + 3] = 77;
            }
            let what = stringify!($m);
            for sample in [&spread_keys, &dense, &heavy] {
                assert!(
                    !$m::sorted_sample_pays(HEAVY_MIN - 1, sample),
                    "{}: below the minimum",
                    what
                );
                for n in [HEAVY_MIN, DENSE_MIN - 1] {
                    assert_eq!(
                        $m::sorted_sample_pays(n, sample),
                        may_be_heavy(sample, |x, y| x == y),
                        "{} n={}",
                        what,
                        n
                    );
                }
            }
            for n in [DENSE_MIN, 8192, 1 << 20] {
                assert!(!$m::sorted_sample_pays(n, &spread_keys), "{} n={}: spread keys", what, n);
                assert!($m::sorted_sample_pays(n, &dense), "{} n={}: dense sample", what, n);
                assert!($m::sorted_sample_pays(n, &heavy), "{} n={}: heavy sample", what, n);
            }
        }};
    }
    chain!(cu32, u32);
    chain!(ci32, i32);
    chain!(cu64, u64);
    chain!(ci64, i64);
}

/// The scan of `short32` (no count of the descents) against its facts
/// computed key by key, and `short32` called directly on the arrays the
/// order steps return on before it (sorted, reversed, constant, reversed
/// with equal keys): it still sorts them.
#[test]
fn short_scan_facts_and_short32_on_ordered_arrays() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    let mut r = Rng(77);
    for n in [2usize, 97, 300, 600] {
        for span in [50u64, 1 << 20, 1 << 32] {
            let bits: Vec<u32> = (0..n).map(|_| (r.next() % span) as u32).collect();
            let (up, down, e0, any_below, max) = cu32::short_scan(&bits);
            assert_eq!(e0, bits[0]);
            assert_eq!(max, *bits.iter().max().unwrap());
            let wrapped = |b: u32| b.wrapping_sub(e0);
            let below = |b: u32| wrapped(b) >> 31 == 1;
            assert_eq!(any_below, bits.iter().any(|&b| below(b)), "n={} span={}", n, span);
            let ors = |keep: bool| {
                bits[1..]
                    .iter()
                    .filter(|&&b| below(b) != keep)
                    .fold(0u32, |a, &b| a | if keep { wrapped(b) } else { !wrapped(b) })
            };
            assert_eq!(up, ors(true), "n={} span={}", n, span);
            assert_eq!(down, ors(false), "n={} span={}", n, span);
            let (_, _, e0, _, max) = ci32::short_scan(&bits);
            assert_eq!(e0, bits[0] ^ 0x8000_0000);
            assert_eq!(max, bits.iter().map(|&b| b ^ 0x8000_0000).max().unwrap());
        }
    }
    for n in [97usize, 128, 129, 300, 512, 600] {
        let asc: Vec<u32> = (0..n as u32).map(|i| i * 3).collect();
        let desc: Vec<u32> = asc.iter().rev().copied().collect();
        let steps: Vec<u32> = (0..n as u32).map(|i| (n as u32 - i) / 7).collect();
        let wide: Vec<u32> = (0..n as u32).rev().map(|i| i << 20).collect();
        for (name, a) in [
            ("asc", asc),
            ("desc", desc),
            ("constant", vec![9; n]),
            ("steps", steps),
            ("wide desc", wide),
        ] {
            let mut e = a.clone();
            e.sort_unstable();
            let mut got = a.clone();
            cu32::short32(&mut got);
            assert!(got == e, "u32 {} n={}", name, n);
            let i: Vec<i32> = a.iter().map(|&x| x as i32 - 1000).collect();
            let mut e = i.clone();
            e.sort_unstable();
            let mut got = i.clone();
            ci32::short32(&mut got);
            assert!(got == e, "i32 {} n={}", name, n);
        }
    }
}

/// `detect` and `light` of each chain called directly on every test case
/// of their sizes: `light` sorts; `detect` sorts when it says so and keeps
/// every key otherwise. Also the heavy arms of the 128-bit and `f64` chains
/// and `char`'s `heavy_try` (their counter slots), through arrays where one
/// value holds half the keys.
#[test]
fn detect_and_light_called_directly() {
    use crate::detectors::inspect::presorted::Unsorted;
    use crate::pipelines::devour::chain32::{ci32, cu32};
    use crate::pipelines::devour::chain64::{ci64, cu64};
    let mut lights = 0;
    macro_rules! chain {
        ($t:ty, $u:ty, $detect:expr, $light:expr) => {
            for_each_case::<$u>(|shape, raw| {
                let a: Vec<$t> = raw.iter().map(|&x| x as $t).collect();
                let n = a.len();
                if n < 601 {
                    return;
                }
                let mut expected = a.clone();
                expected.sort_unstable();
                let mut got = a.clone();
                let done = ($detect)(&mut got);
                if !done {
                    got.sort_unstable();
                }
                assert!(got == expected, "{} detect {} n={}", stringify!($t), shape, n);
                if n <= 8192 {
                    let mut got = a.clone();
                    ($light)(&mut got);
                    assert!(got == expected, "{} light {} n={}", stringify!($t), shape, n);
                    lights += 1;
                }
            });
        };
    }
    chain!(u32, u32, |a: &mut [u32]| cu32::detect(a, 0), |a: &mut [u32]| cu32::light(
        a,
        Unsorted::default()
    ));
    chain!(i32, u32, |a: &mut [i32]| ci32::detect(a, 0), |a: &mut [i32]| ci32::light(
        a,
        Unsorted::default()
    ));
    chain!(u64, u64, |a: &mut [u64]| cu64::detect(a, 0), |a: &mut [u64]| cu64::light(
        a,
        &|c: &mut [u64]| c.sort_unstable()
    ));
    chain!(i64, u64, |a: &mut [i64]| ci64::detect(a, 0), |a: &mut [i64]| ci64::light(
        a,
        &|c: &mut [i64]| c.sort_unstable()
    ));
    chain!(u8, u8, |a: &mut [u8]| super::u8::detect(a, 0), |a: &mut [u8]| a.sort_unstable());
    chain!(i8, u8, |a: &mut [i8]| super::i8::detect(a, 0), |a: &mut [i8]| a.sort_unstable());
    assert!(lights > 0);
    let mut r = Rng(91);
    for n in [4096usize, 30_000] {
        let half: Vec<u64> =
            (0..n).map(|_| if r.next().is_multiple_of(2) { 42 } else { r.next() }).collect();
        let wide: Vec<u128> = half.iter().map(|&x| (x as u128) << 40 | x as u128).collect();
        let mut expected = wide.clone();
        expected.sort_unstable();
        let mut got = wide.clone();
        super::u128::sort(&mut got);
        assert!(got == expected, "u128 n={}", n);
        let signed: Vec<i128> = wide.iter().map(|&x| x as i128 - (1 << 100)).collect();
        let mut expected = signed.clone();
        expected.sort_unstable();
        let mut got = signed.clone();
        super::i128::sort(&mut got);
        assert!(got == expected, "i128 n={}", n);
        let floats: Vec<f64> = half.iter().map(|&x| (x >> 11) as f64 - 1e15).collect();
        let mut expected = floats.clone();
        expected.sort_unstable_by(|a, b| a.total_cmp(b));
        let mut got = floats.clone();
        crate::pipelines::ravenous::ravenous_sort(&mut got);
        assert!(got.iter().zip(&expected).all(|(a, b)| a.to_bits() == b.to_bits()), "f64 n={}", n);
        let text: Vec<char> =
            half.iter().map(|&x| std::char::from_u32((x % 0xD000) as u32).unwrap_or('a')).collect();
        let mut expected = text.clone();
        expected.sort_unstable();
        let mut got = text.clone();
        super::char::sort(&mut got);
        assert!(got == expected, "char n={}", n);
    }
}

/// `tiny_range` at the limit of its counters: 65 535 keys on 16-bit counters
/// (random keys within 256 values, and one value holding them all), 65 536
/// on 32-bit ones; a wider range is refused, nothing written.
#[test]
fn tiny_range_at_the_limit_of_its_counters() {
    use crate::pipelines::devour::narrow16::{ni16, nu16};
    let mut r = Rng(11);
    for (n, wide) in [(65_535usize, false), (65_536, true), (767, false), (768, false)] {
        for equal in [false, true] {
            let keys: Vec<u16> =
                (0..n).map(|_| if equal { 1000 } else { 1000 + (r.next() % 256) as u16 }).collect();
            let mut expected = keys.clone();
            expected.sort_unstable();
            for signed in [false, true] {
                let mut got = keys.clone();
                let done = match (signed, wide) {
                    (false, false) => nu16::tiny_range_test::<false>(&mut got),
                    (false, true) => nu16::tiny_range_test::<true>(&mut got),
                    (true, false) => ni16::tiny_range_test::<false>(&mut got),
                    (true, true) => ni16::tiny_range_test::<true>(&mut got),
                };
                assert!(done && got == expected, "n={} equal={} signed={}", n, equal, signed);
            }
        }
    }
    let mut far: Vec<u16> = (0..1000).map(|i| 1000 + (i % 257) as u16).collect();
    let before = far.clone();
    assert!(!nu16::tiny_range_test::<false>(&mut far) && far == before);
}

/// Past the limit of 16-bit counters, `tiny_range` refuses in debug builds.
#[cfg(debug_assertions)]
#[test]
#[should_panic]
fn tiny_range_past_its_counters() {
    let mut keys = vec![7u16; 65_536];
    crate::pipelines::devour::narrow16::nu16::tiny_range_test::<false>(&mut keys);
}

/// The dev steps of the 32-bit chain (`ab_step`): each leaves the keys as
/// they were or sorted (a test that fires may sort), the two engines sort,
/// an unknown step does nothing.
#[cfg(feature = "ab")]
#[test]
fn ab_step_keeps_or_sorts_the_keys() {
    use crate::pipelines::devour::chain32::cu32::ab_step;
    let mut r = Rng(5);
    let random = |r: &mut Rng, n: usize| (0..n).map(|_| r.next() as u32).collect::<Vec<u32>>();
    let few = |r: &mut Rng, n: usize| (0..n).map(|_| (r.next() % 3) as u32).collect::<Vec<u32>>();
    let short = ["eqxor", "presorted", "order", "scan", "probe8", "pairs", "spread", "nothing"];
    let long = [
        "eqxor",
        "presorted",
        "order",
        "pairs",
        "spread",
        "few4",
        "range",
        "few",
        "fewalways",
        "dominant16",
        "dense",
        "trend",
        "narrow16",
        "sstat",
        "lightall",
        "nothing",
    ];
    for (n, steps) in [(500usize, &short[..]), (5000, &long[..])] {
        for keys in [random(&mut r, n), few(&mut r, n), (0..n as u32).collect()] {
            let mut expected = keys.clone();
            expected.sort_unstable();
            for &step in steps {
                let mut got = keys.clone();
                ab_step(step, &mut got);
                assert!(got == keys || got == expected, "step {} n={}", step, n);
                assert!(step != "nothing" || got == keys);
            }
        }
    }
    let keys = random(&mut r, 200);
    let mut expected = keys.clone();
    expected.sort_unstable();
    let mut engines = vec!["short32"];
    if crate::engines::simd32::available() {
        engines.push("direct");
    }
    for step in engines {
        let mut got = keys.clone();
        ab_step(step, &mut got);
        assert!(got == expected, "engine {}", step);
    }
}

/// The mark of narrowed keys: set while a `Narrowing` lives, the mark found
/// at its start put back at its end (a nested one leaves the outer one's),
/// after a panic too.
#[test]
fn narrowing_puts_back_the_mark_it_found() {
    use crate::pipelines::devour::narrow64::{narrowed, Narrowing};
    assert!(!narrowed());
    {
        let _outer = Narrowing::start();
        assert!(narrowed());
        {
            let _inner = Narrowing::start();
            assert!(narrowed());
        }
        assert!(narrowed(), "the nested mark cleared the outer one");
        let unwound = std::panic::catch_unwind(|| {
            let _inner = Narrowing::start();
            panic!("unwinding through a mark");
        });
        assert!(unwound.is_err() && narrowed());
    }
    assert!(!narrowed());
    let unwound = std::panic::catch_unwind(|| {
        let _mark = Narrowing::start();
        panic!("unwinding through a mark");
    });
    assert!(unwound.is_err() && !narrowed());
}

/// `few_values_seen_twice` (64-bit chain; x86 counts by comparisons only
/// then): up to 4 values each seen twice pass; a fifth value, or a value seen
/// once, does not; a constant sample passes.
#[test]
fn few_values_seen_twice_rule() {
    use crate::pipelines::devour::chain64::cu64::few_values_seen_twice as twice;
    let s = |v: &[u64]| v.to_vec();
    assert!(twice(&s(&[7, 7, 7, 7])));
    assert!(twice(&s(&[1, 2, 3, 4, 1, 2, 3, 4])));
    assert!(!twice(&s(&[1, 2, 3, 4, 5, 1, 2, 3, 4, 5])), "five values");
    assert!(!twice(&s(&[0, 0, 0, 0, 0, 9])), "a value seen once (a tail)");
    assert!(!twice(&s(&[9, 0, 0, 0, 0, 0])), "seen once, first");
    assert!(twice(&s(&[2, 1, 2, 1])));
}

/// `count_equal_sse2` (x86): the counts of each value against a plain
/// count, at lengths around the pairs of a register, with keys equal to a
/// value in one 32-bit half only (the other half differs: not counted).
#[cfg(target_arch = "x86_64")]
#[test]
fn count_equal_sse2_matches_the_plain_count() {
    use crate::pipelines::devour::chain64::cu64::count_equal_sse2;
    let mut r = Rng(29);
    let reps: [u64; 4] = [5, 1 << 40, u64::MAX, (3 << 32) | 7];
    for n in [0usize, 1, 2, 3, 4, 5, 63, 64, 65, 1000] {
        let keys: Vec<u64> = (0..n)
            .map(|_| match r.next() % 6 {
                0..=3 => reps[(r.next() % 4) as usize],
                4 => (r.next() << 32) | 7, // low half of reps[3], high half random
                _ => r.next(),
            })
            .collect();
        let plain = |k: usize| -> [usize; 4] {
            std::array::from_fn(|j| {
                if j < k {
                    keys.iter().filter(|&&x| x == reps[j]).count()
                } else {
                    0
                }
            })
        };
        let c4 = count_equal_sse2::<4>(&keys, &reps);
        assert_eq!(c4, plain(4), "n={}", n);
        let c2 = count_equal_sse2::<2>(&keys, &reps);
        assert_eq!(c2[..], plain(2)[..2], "n={}", n);
    }
}

/// `global_trend` (64-bit chain; also the gate of `range_whole`): 17 keys at
/// even positions, 12 of their 16 pairs one way: ascending or descending
/// arrays with a few keys moved pass; random keys, a saw of short teeth and
/// 11 pairs one way do not.
#[test]
fn global_trend_rule() {
    use crate::pipelines::devour::chain64::cu64::global_trend;
    let n = 1700;
    let mut r = Rng(53);
    let mut asc: Vec<u64> = (0..n as u64).collect();
    for _ in 0..5 {
        let (i, j) = ((r.next() % n as u64) as usize, (r.next() % n as u64) as usize);
        asc.swap(i, j);
    }
    assert!(global_trend(&asc));
    let desc: Vec<u64> = (0..n as u64).rev().collect();
    assert!(global_trend(&desc));
    let random: Vec<u64> = (0..n).map(|_| r.next()).collect();
    assert!(!global_trend(&random));
    let saw: Vec<u64> = (0..n as u64).map(|i| i % 37).collect();
    assert!(!global_trend(&saw));
    // The 17 positions read: 11 pairs up, 5 down.
    let mut eleven = vec![0u64; n];
    let at = |i: usize| i * n / 17;
    for i in 0..17 {
        eleven[at(i)] = if i <= 11 { i as u64 * 10 } else { 100 - i as u64 };
    }
    assert!(!global_trend(&eleven));
    eleven[at(12)] = 500;
    assert!(global_trend(&eleven), "12 pairs up");
}

/// `few4_k` (32-bit chain), called directly: 1 to 4 values around its blocks of 8 keys,
/// every order; another value anywhere, `false` and nothing written.
#[test]
fn few4_k32_counts_or_leaves_the_keys() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    let mut r = Rng(97);
    let values = [3u32, 1 << 20, 0x7FFF_FFFF, u32::MAX];
    let run = |k: usize, keys: &mut [u32]| match k {
        1 => cu32::few4_k::<1>(keys, &values),
        2 => cu32::few4_k::<2>(keys, &values),
        3 => cu32::few4_k::<3>(keys, &values),
        _ => cu32::few4_k::<4>(keys, &values),
    };
    for n in (0..=40usize).chain([255, 256, 257, 1000]) {
        for k in 1..=4usize {
            let keys: Vec<u32> = (0..n).map(|_| values[r.next() as usize % k]).collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            assert!(run(k, &mut got) && got == want, "{} keys of {} values", n, k);
            for at in [0, n / 2, n.saturating_sub(1)] {
                if at < n {
                    let mut other = keys.clone();
                    other[at] = 4;
                    let before = other.clone();
                    assert!(!run(k, &mut other) && other == before, "{} keys, {} at {}", n, k, at);
                }
            }
        }
    }
    let signed = [i32::MIN, -1, 0, 7];
    let mut keys: Vec<i32> = (0..100).map(|_| signed[r.next() as usize % 4]).collect();
    let mut want = keys.clone();
    want.sort_unstable();
    assert!(ci32::few4_k::<4>(&mut keys, &signed) && keys == want);
}

/// `few4_k` (64-bit chain): the keys of 4 values counted; keys of other
/// values set aside when at most one in 64 (below, between and above the
/// values, one as the last key), sorted with the runs; more, refused with
/// nothing written; u64 and i64 around zero.
#[test]
fn few4_k_sets_aside_the_missed_keys() {
    use crate::pipelines::devour::chain64::{ci64, cu64};
    let mut r = Rng(59);
    let n = 6400;
    let reps: [u64; 4] = [10, 20, 30, 40];
    for misses in [0usize, 1, 3, n / 64] {
        let mut a: Vec<u64> = (0..n).map(|_| reps[(r.next() % 4) as usize]).collect();
        let others = [5u64, 25, 99, u64::MAX];
        for k in 0..misses {
            let at = if k == 0 { n - 1 } else { (r.next() % n as u64) as usize };
            a[at] = others[k % 4];
        }
        let mut got = a.clone();
        assert!(cu64::few4_k::<4>(&mut got, &reps), "misses={}", misses);
        let mut want = a.clone();
        want.sort_unstable();
        assert!(got == want, "misses={}", misses);
    }
    // One in 63: refused, untouched.
    let mut a: Vec<u64> = (0..n).map(|_| reps[(r.next() % 4) as usize]).collect();
    for k in 0..n / 63 + 1 {
        a[k * 63] = 1000 + k as u64;
    }
    let mut got = a.clone();
    assert!(!cu64::few4_k::<4>(&mut got, &reps) && got == a);
    // i64 around zero, two values, a miss below both.
    let sreps: [i64; 4] = [-5, 7, 7, 7];
    let mut s: Vec<i64> = (0..1000).map(|i| if i % 3 == 0 { -5 } else { 7 }).collect();
    s[999] = i64::MIN;
    let mut got = s.clone();
    assert!(ci64::few4_k::<2>(&mut got, &sreps));
    let mut want = s.clone();
    want.sort_unstable();
    assert!(got == want);
}

/// `detectors_skipped` (64-bit path): up to `SEPARATE_MAX` keys whose 16
/// spread keys span n or more; a narrower span (a count's) or more keys keep
/// the detectors.
#[test]
fn detectors_skipped_rule() {
    use crate::pipelines::devour::chain64::cu64::{detectors_skipped, SEPARATE_MAX};
    let mut r = Rng(67);
    let n = SEPARATE_MAX;
    let mut wide: Vec<u64> = (0..n).map(|_| r.next()).collect();
    assert!(detectors_skipped(&mut wide));
    let mut narrow: Vec<u64> = (0..n as u64).map(|i| i % 37).collect();
    assert!(!detectors_skipped(&mut narrow));
    let mut exact: Vec<u64> = (0..n as u64).map(|i| i * n as u64 / (n as u64 - 1)).collect();
    exact[n - 1] = 0;
    exact[0] = n as u64;
    assert!(detectors_skipped(&mut exact), "a span of n");
    let mut long: Vec<u64> = (0..n + 1).map(|_| r.next()).collect();
    assert!(!detectors_skipped(&mut long));
}

/// Where the 64-bit chains take the engine of the large arrays: integers alike, the
/// raw bits of f64 keys earlier on ARM with 4 KiB pages, the same as i64
/// elsewhere.
#[test]
fn split_from_per_instance() {
    use super::chain64::{cf64, ci64, cu64};
    assert_eq!(ci64::split_from(), cu64::split_from());
    if cfg!(target_arch = "aarch64") {
        assert_eq!(cu64::split_from(), 5 << 16);
        let large = crate::cache::large_pages();
        assert_eq!(cf64::split_from(), if large { 5 << 16 } else { 1 << 17 });
    } else {
        assert_eq!(cf64::split_from(), ci64::split_from());
        {
            let _small = ForcedCache::new(256 << 10);
            assert_eq!(cf64::split_from(), 1 << 18);
        }
        // A large L2: earlier on Intel, from 2^17 keys or L2 / 12, whichever is more.
        #[cfg(target_arch = "x86_64")]
        for (l2, intel) in [((1 << 20) - 1, 1 << 18), (1 << 20, 1 << 17), (2 << 20, (2 << 20) / 12)]
        {
            let _forced = ForcedCache::new(l2);
            let want = if crate::engines::vendor::intel() { intel } else { 1 << 18 };
            assert_eq!(cu64::split_from(), want, "L2 of {} bytes", l2);
        }
    }
}

/// A sorted prefix of n / 2 keys rounded down, then a descending tail one
/// key longer (odd n): the 64-bit path's asc / desc merge takes only a tail
/// at most as long as the prefix (it panicked there: its run longer than the
/// prefix), so this one goes through the tail path and a merge. u64, i64
/// (around zero) and f64 (positive: no float step takes it), with an L2
/// large enough for the merge's band and with the machine's own.
#[test]
fn asc_desc_tail_longer_than_prefix() {
    use crate::Voracious;
    for big_l2 in [true, false] {
        let _cache = big_l2.then(|| ForcedCache::new(4 << 20));
        for n in [16_385usize, 16_386, 20_001, 32_767] {
            let p = n / 2;
            let shape = |i: usize| -> u64 {
                // The tail starts just below the prefix's last key, then descends
                // through the prefix's values.
                if i < p {
                    10 + 2 * i as u64
                } else {
                    (2 * p + 7 - (i - p)) as u64
                }
            };
            let mut a: Vec<u64> = (0..n).map(shape).collect();
            let mut want = a.clone();
            want.sort_unstable();
            a.voracious().sort();
            assert_eq!(a, want, "u64 n={} big_l2={}", n, big_l2);
            let mut b: Vec<i64> = (0..n).map(|i| shape(i) as i64 - n as i64).collect();
            let mut want = b.clone();
            want.sort_unstable();
            b.voracious().sort();
            assert_eq!(b, want, "i64 n={} big_l2={}", n, big_l2);
            let mut c: Vec<f64> = (0..n).map(|i| shape(i) as f64 * 0.5).collect();
            let mut want = c.clone();
            want.sort_by(|x, y| x.total_cmp(y));
            c.voracious().sort();
            assert!(c.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f64 n={}", n);
        }
    }
}

/// The integers' 64-bit profile changes nothing: no hook, the ARM
/// threshold of the large integer arrays.
#[test]
fn profile64_int64_is_neutral() {
    use super::profile64::int64;
    let mut a = [3u64, 1, 2];
    assert!(!int64::hook(&mut a, true));
    assert_eq!(a, [3, 1, 2]);
    assert_eq!(int64::split_from_arm(), 5 << 16);
}

/// `repeated_values`: sorts a few values (16 values, 1000 keys) and a dominant
/// value, refuses spread keys with the array untouched.
#[test]
fn separate_repeated_values() {
    use super::chain64::cf64;
    let mut r = Rng(41);
    let values: Vec<i64> = (0..16).map(|_| r.next() as i64).collect();
    let few: Vec<i64> = (0..1000).map(|_| values[(r.next() % 16) as usize]).collect();
    let dominant: Vec<i64> =
        (0..1000).map(|j| if j % 8 == 0 { r.next() as i64 } else { 7 }).collect();
    for a in [few, dominant] {
        let mut got = a.clone();
        assert!(cf64::repeated_values(&mut got));
        let mut want = a;
        want.sort_unstable();
        assert_eq!(got, want);
    }
    let spread: Vec<i64> = (0..1000).map(|_| r.next() as i64).collect();
    let mut got = spread.clone();
    assert!(!cf64::repeated_values(&mut got));
    assert_eq!(got, spread);
}

/// The 64-bit separate small sort's prefix refusal stops at 1024 keys,
/// except with a small L2 (the whole band, as ARM).
#[test]
fn prefix_refusal_capped_by_l2() {
    use super::chain64::prefix_refusal_capped;
    {
        let _small = ForcedCache::new(256 << 10);
        assert!(!prefix_refusal_capped(1024));
        assert!(!prefix_refusal_capped(1025));
        assert!(!prefix_refusal_capped(3000));
    }
    let _large = ForcedCache::new(2 << 20);
    assert!(!prefix_refusal_capped(1024));
    assert!(prefix_refusal_capped(1025));
    assert!(prefix_refusal_capped(3000));
}

/// `count_block` (private, reached through `few4_k`, its only caller; on
/// x86-64 its SSE2 kernel, elsewhere its scalar loop): u64 and i64, 1 to 4
/// values, at the block limits of the count (`FEW_BLOCK` 1024: 1023, 1024,
/// 1025, 2047, 2048, 2049 keys) and at odd lengths (a key left out of the
/// SSE2 pairs). Keys of other values, some equal to a value in one 32-bit
/// half only, placed at a block's first or last key or as the last key:
/// `n / 64` of them set aside and sorted (as `sort_unstable`), one more
/// refused with nothing written; none, the runs written.
#[test]
fn few4_k_counts_at_block_limits() {
    use crate::pipelines::devour::chain64::{ci64, cu64};
    let mut r = Rng(61);
    let vals: [u64; 4] = [7, 1 << 32, (1 << 32) | 7, u64::MAX - 1];
    // Other values: one half of a value each, and values between and above.
    let others: [u64; 5] = [(9 << 32) | 7, 1 << 33, 8, u64::MAX, (1 << 32) | 6];
    for n in [1usize, 2, 3, 63, 64, 65, 1023, 1024, 1025, 2047, 2048, 2049, 6401] {
        let edges = [0, 1023, 1024, 1025, 2047, 2048, n - 1];
        for kn in 1..=4usize {
            for misses in [0, n / 64, n / 64 + 1] {
                let mut a: Vec<u64> =
                    (0..n).map(|_| vals[(r.next() % kn as u64) as usize]).collect();
                let mut spots: Vec<usize> = edges.iter().copied().filter(|&e| e < n).collect();
                spots.dedup();
                while spots.len() < misses {
                    spots.push((r.next() % n as u64) as usize);
                    spots.sort_unstable();
                    spots.dedup();
                }
                for (m, &at) in spots.iter().rev().take(misses).enumerate() {
                    a[at] = others[m % others.len()];
                }
                let missed = a.iter().filter(|x| !vals[..kn].contains(x)).count();
                let refuse = missed > n / 64;
                let what = format!("n={} kn={} missed={}", n, kn, missed);
                let mut got = a.clone();
                let ok = match kn {
                    1 => cu64::few4_k::<1>(&mut got, &vals),
                    2 => cu64::few4_k::<2>(&mut got, &vals),
                    3 => cu64::few4_k::<3>(&mut got, &vals),
                    _ => cu64::few4_k::<4>(&mut got, &vals),
                };
                let mut want = a.clone();
                want.sort_unstable();
                assert_eq!(ok, !refuse, "u64 {}", what);
                assert!(got == if refuse { a.clone() } else { want }, "u64 {}", what);
                // i64: the same bits, the values in the i64 order.
                let s: Vec<i64> = a.iter().map(|&x| x as i64).collect();
                let mut sv: [i64; 4] = std::array::from_fn(|j| vals[j] as i64);
                sv[..kn].sort_unstable();
                let mut got = s.clone();
                let ok = match kn {
                    1 => ci64::few4_k::<1>(&mut got, &sv),
                    2 => ci64::few4_k::<2>(&mut got, &sv),
                    3 => ci64::few4_k::<3>(&mut got, &sv),
                    _ => ci64::few4_k::<4>(&mut got, &sv),
                };
                let mut want = s.clone();
                want.sort_unstable();
                let refuse = s.iter().filter(|x| !sv[..kn].contains(x)).count() > n / 64;
                assert_eq!(ok, !refuse, "i64 {}", what);
                assert!(got == if refuse { s.clone() } else { want }, "i64 {}", what);
            }
        }
    }
}

/// The 64-bit path's asc / desc merge guards (`path`, private: through the
/// chain's `sort`), an L2 forced large enough for the merge's band: a sorted
/// prefix of p keys then a descending tail of t keys, t = p - 1, p, p + 1
/// (the guard `n - p <= p`: one key longer, the tail path and a merge), at
/// n = 16 383 / 16 384 / 16 385 (`FRESH_BUFFER` bytes), and t = n / 4 - 1 /
/// n / 4 (the quarter). u64 and i64 against `sort_unstable`; with
/// `v2_trace`, the merge taken exactly where every guard holds.
#[test]
fn asc_desc_merge_guard_at_its_limit() {
    use super::chain64::{ci64, cu64};
    use crate::cache::{budget, Budget, FRESH_BUFFER};
    let _cache = ForcedCache::new(4 << 20);
    let fresh = FRESH_BUFFER / 8;
    let mut cases = Vec::new();
    for p in [fresh / 2, 10_000] {
        cases.extend([(p, p - 1), (p, p), (p, p + 1)]);
    }
    cases.extend([(15_001, 5000), (15_000, 5000), (3 * fresh / 4, fresh / 4)]);
    for (p, t) in cases {
        let n = p + t;
        let shape = |i: usize| -> u64 {
            if i < p {
                10 + 2 * i as u64
            } else {
                (2 * p + 7 - (i - p)) as u64
            }
        };
        let a: Vec<u64> = (0..n).map(shape).collect();
        let mut got = a.clone();
        let steps = steps_of(|| cu64::sort(&mut got));
        let mut want = a.clone();
        want.sort_unstable();
        assert!(got == want, "u64 p={} t={}", p, t);
        let s: Vec<i64> = a.iter().map(|&k| k as i64 - n as i64).collect();
        let mut got = s.clone();
        ci64::sort(&mut got);
        let mut want = s.clone();
        want.sort_unstable();
        assert!(got == want, "i64 p={} t={}", p, t);
        let bytes = 8 * n;
        let merge = t <= p
            && 4 * t >= n
            && bytes >= FRESH_BUFFER
            && bytes <= budget(Budget::MergeTwoWay) / 2;
        if let Some(steps) = steps {
            assert_eq!(steps.contains(&"asc_desc_merge"), merge, "p={} t={}", p, t);
        }
    }
}

/// Log-uniform keys: a random bit length from 1 to 64, random bits below.
fn log_uniform64(r: &mut Rng, n: usize) -> Vec<u64> {
    (0..n)
        .map(|_| {
            let low = 1u64 << (r.next() % 64);
            low | (r.next() & (low - 1))
        })
        .collect()
}

/// `sort_chunk`'s magnitude branches (private: through the chain's `sort`),
/// u64 and i64 (halved, from -2^62 on) against `sort_unstable`: log-uniform
/// keys at `split_from() - 1`, `split_from()` and `+ 1` (the first branch
/// from there), at `DENSE_MIN - 1`, `DENSE_MIN`, `+ 1` and 10 000 (the
/// clustered sample's branch from `DENSE_MIN`), the gate's adversary
/// (`magnitude_late`), uniform keys at the size of pantagruel and tight
/// clusters (not by magnitude: the whole-key LSD). With `v2_trace`: the
/// magnitude classes on log-uniform keys from 10 000 keys and on the
/// adversary from `split_from()` on, none on uniform keys or the clusters;
/// 10 000 clustered keys in packets or by the LSD; pantagruel on uniform keys.
#[test]
fn sort_chunk_magnitude_branches() {
    use super::chain64::{ci64, cu64};
    use crate::detectors::special::DENSE_MIN;
    let mut r = Rng(71);
    // The paths of a buffer whose pages are not new; of the others:
    // `few_keys_when_the_pages_are_new`.
    crate::cache::fresh::FORCED.with(|forced| forced.set(Some(false)));
    let large = cu64::split_from();
    let sizes = [DENSE_MIN - 1, DENSE_MIN, DENSE_MIN + 1, 10_000, large - 1, large, large + 1];
    for n in sizes {
        let log = log_uniform64(&mut r, n);
        let late: Vec<u64> =
            crate::adversarial::magnitude_late(n, 64, n as u64).iter().map(|&k| k as u64).collect();
        let uniform: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let centers: Vec<u64> = (0..64).map(|_| r.next()).collect();
        let clusters: Vec<u64> =
            (0..n).map(|_| centers[(r.next() % 64) as usize] ^ (r.next() & 0xFFF)).collect();
        let cases =
            [("log", &log), ("late", &late), ("uniform", &uniform), ("clusters", &clusters)];
        for &(what, keys) in cases.iter() {
            let mut got = keys.clone();
            let steps = steps_of(|| cu64::sort(&mut got));
            let mut want = keys.clone();
            want.sort_unstable();
            assert!(got == want, "u64 {} n={}", what, n);
            // i64 across zero, `key - min` unchanged (the classes too).
            let s: Vec<i64> = keys.iter().map(|&k| (k >> 1) as i64 + i64::MIN / 2).collect();
            let mut got = s.clone();
            let steps_i = steps_of(|| ci64::sort(&mut got));
            let mut want = s.clone();
            want.sort_unstable();
            assert!(got == want, "i64 {} n={}", what, n);
            let (Some(steps), Some(steps_i)) = (steps, steps_i) else { continue };
            let magnitude = steps.contains(&"magnitude");
            assert_eq!(magnitude, steps_i.contains(&"magnitude"), "u64 / i64 {} n={}", what, n);
            match what {
                // The first branch from `split_from()`; the clustered
                // sample's from 10 000 keys (at 4096-4097 the sample is not
                // clustered: the DLSD), none below `DENSE_MIN`.
                "log" | "late" if n >= large => assert!(magnitude, "{} n={}", what, n),
                "log" if n >= 10_000 => assert!(magnitude, "n={}: {:?}", n, steps),
                "uniform" | "clusters" => assert!(!magnitude, "{} n={}", what, n),
                _ => {},
            }
            // Clustered, not by magnitude: cut in packets, or by the whole-key LSD.
            if what == "clusters" && n == 10_000 {
                let apart = steps.contains(&"packets") || steps.contains(&"lsd_clustered");
                assert!(apart, "n={}: {:?}", n, steps);
            }
            if what == "uniform" && n >= large {
                assert!(steps.contains(&"pantagruel"), "n={}: {:?}", n, steps);
            }
        }
    }
    crate::cache::fresh::FORCED.with(|forced| forced.set(None));
}

/// The short-tail step of the 8- and 16-bit chains: sorted keys
/// of the whole domain (both signs for i8 / i16) with 1, `INSERT_MAX` and
/// one more keys after them (Front: the smallest key; Middle: the median;
/// random), at the sizes of each part of the chains (short sort, light
/// chain, chain, block scan); the std order.
#[test]
fn short_tail_8_16_bits() {
    let mut r = Rng(83);
    macro_rules! check {
        ($($t:ident),*) => {$(
            for n in [65usize, 300, 600, 601, 1000, 4096, 5000, 8193, 70_000] {
                let mut s: Vec<$t> = (0..n).map(|_| r.next() as $t).collect();
                s.sort_unstable();
                for t in [1usize, 16, 17] {
                    for kind in 0..3 {
                        let mut a = s.clone();
                        for i in n - t..n {
                            a[i] = match kind {
                                0 => s[0],
                                1 => s[n / 2],
                                _ => r.next() as $t,
                            };
                        }
                        let mut want = a.clone();
                        want.sort_unstable();
                        let mut got = a.clone();
                        super::$t::sort(&mut got);
                        assert!(got == want, "{} n={} t={} kind={}", stringify!($t), n, t, kind);
                    }
                }
            }
        )*};
    }
    check!(u8, i8, u16, i16);
}

/// `sort_with`: ordered, equal and mostly equal keys never reach the engine; random
/// ones do, whole; a sorted half beside random keys: these alone; always
/// sorted.
#[test]
fn chains_with_another_engine() {
    use std::cell::Cell;
    let n = 300_000u64;
    let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29) ^ i << 7;
    let inputs: [(Vec<u64>, u64); 6] = [
        ((0..n).collect(), 0),
        ((0..n).rev().collect(), 0),
        (vec![7; n as usize], 0),
        ((0..n).map(|i| if mix(i) % 40 == 0 { mix(i) } else { 1 << 31 }).collect(), 0),
        ((0..n).map(mix).collect(), n),
        ((0..n).map(|i| if i < n / 2 { i } else { mix(i) }).collect(), n / 2),
    ];
    for (i, (keys, left)) in inputs.iter().enumerate() {
        let mut want = keys.clone();
        want.sort_unstable();
        let (mut got, given) = (keys.clone(), Cell::new(0));
        super::chain64::cu64::sort_with(&mut got, &|part| {
            given.set(given.get() + part.len() as u64);
            part.sort_unstable();
        });
        assert!(got == want && given.get().abs_diff(*left) < 10, "u64 {}: {:?}", i, given);
        let keys: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        let (mut got, given) = (keys, Cell::new(0));
        super::chain32::cu32::sort_with(&mut got, &|part| {
            given.set(given.get() + part.len() as u64);
            part.sort_unstable();
        });
        assert!(got == want && given.get().abs_diff(*left) < 10, "u32 {}: {:?}", i, given);
    }
}

/// `two_digits`: 22 bits that differ, together or apart, or a span of 2^22 across any limit of
/// the keys' bits; more of them are too many.
#[test]
fn chain32_two_digits() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    // Enough keys for the sample to meet every bit both ways.
    let mut rng = crate::testing::Rng(347);
    let random: Vec<u32> = (0..5000).map(|_| rng.next() as u32).collect();
    let keys = |key: &dyn Fn(u32) -> u32| random.iter().map(|&r| key(r)).collect::<Vec<u32>>();
    let low = (1 << 22) - 1;
    assert!(cu32::two_digits(&[]) && cu32::two_digits(&[7]) && !cu32::two_digits(&[0, u32::MAX]));
    assert!(cu32::two_digits(&keys(&|r| r & low)) && cu32::two_digits(&keys(&|r| r << 10 | 5)));
    assert!(cu32::two_digits(&keys(&|r| r & 0xFFE0_07FF)));
    // Around 2^31: a narrow span, whatever the bits; the signed keys around 0 as well.
    assert!(cu32::two_digits(&keys(&|r| (1 << 31) - (1 << 21) + (r & low))));
    let around = keys(&|r| (r & low).wrapping_sub(1 << 21));
    assert!(ci32::two_digits(&around) && !cu32::two_digits(&around));
    assert!(!cu32::two_digits(&random) && !ci32::two_digits(&random));
    assert!(!cu32::two_digits(&keys(&|r| r & ((1 << 25) - 1))));
}

/// The engine of the chunks on both sides of the limits of its rule: keys that two digits tell
/// apart and others, in disorder.
#[test]
fn chain32_two_digits_sorted() {
    let mut rng = crate::testing::Rng(331);
    for n in [2048usize, 2049, 5000, 32_767, 32_768, 50_000] {
        for shift in [0, 16, 10] {
            let mask = if shift == 10 { u32::MAX } else { 0xFFFF << shift };
            let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 & mask).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            let mut got = keys.clone();
            crate::pipelines::devour::chain32::cu32::sort(&mut got);
            assert!(got == want, "u32 n {} mask {:x}", n, mask);
            let mut signed: Vec<i32> = keys.iter().map(|&k| k as i32).collect();
            let mut want = signed.clone();
            want.sort_unstable();
            crate::pipelines::devour::chain32::ci32::sort(&mut signed);
            assert!(signed == want, "i32 n {} mask {:x}", n, mask);
        }
    }
}

/// The count of one byte of `char`: only while its 32-bit counters hold every count.
#[test]
fn char_counts_fit_in_32_bits() {
    use crate::engines::char::counts_fit;
    assert!(counts_fit(0) && counts_fit(u32::MAX as usize));
    #[cfg(target_pointer_width = "64")]
    assert!(!counts_fit(u32::MAX as usize + 1) && !counts_fit(9 << 30));
}

/// `write_short_runs` writes 8 keys per run without looking at its length, the next runs
/// overwriting the surplus: 4 runs of every lengths that fill 40 keys, counted in two tables,
/// each run in order. (Every case, instead of a proof: the model checker did not finish this one.)
#[test]
fn short_runs_of_every_lengths() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    const N: u32 = 40;
    let mut cases = 0;
    for a in 0..=N {
        for b in 0..=N - a {
            for c in 0..=N - a - b {
                let runs = [a, b, c, N - a - b - c];
                let (one, two) = (runs.map(|r| r / 3), runs.map(|r| r - r / 3));
                let want = runs.iter().zip(7u32..).flat_map(|(&r, v)| (0..r).map(move |_| v));
                let want: Vec<u32> = want.collect();
                let mut keys = [0u32; N as usize];
                cu32::write_short_runs(&mut keys, 7, 4, &one, &two);
                assert!(keys[..] == want[..], "{:?}", runs);
                // Signed keys: `lo` is an encoded one.
                ci32::write_short_runs(&mut keys, 7 | 1 << 31, 4, &one, &two);
                assert!(keys[..] == want[..], "{:?}, signed", runs);
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 12_341);
}

/// The 64-bit sorts from the fewest keys of `pantagruel::few` to where the whole engine starts, the
/// buffer's pages said new, then not: the same order as `sort_unstable`, and with `v2_trace` the
/// few keys' engine on random keys when they are new only.
#[test]
fn few_keys_when_the_pages_are_new() {
    use super::chain64::{cf64, ci64, cu64};
    use crate::cache::fresh::FORCED;
    use crate::engines::pantagruel::FEW_FROM;
    let mut r = Rng(97);
    for n in [FEW_FROM - 1, FEW_FROM, FEW_FROM + 1, 50_000, 100_001] {
        let centers: Vec<u64> = (0..64).map(|_| r.next()).collect();
        let random: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let shapes: [(&str, Vec<u64>); 6] = [
            ("random", random.clone()),
            ("log", log_uniform64(&mut r, n)),
            ("clusters", random.iter().map(|k| centers[(k % 64) as usize] ^ (k >> 52)).collect()),
            ("zero", random.iter().map(|k| (k >> 40).wrapping_sub(1 << 23)).collect()),
            (
                "one far",
                random
                    .iter()
                    .enumerate()
                    .map(|(i, k)| if i == n / 2 { *k } else { k >> 30 })
                    .collect(),
            ),
            ("two", random.iter().map(|k| (k & 1) << 63 | k >> 20).collect()),
        ];
        for (what, keys) in &shapes {
            let mut want = keys.clone();
            want.sort_unstable();
            let signed: Vec<i64> = keys.iter().map(|&k| k as i64).collect();
            let mut want_i = signed.clone();
            want_i.sort_unstable();
            let floats: Vec<f64> = signed.iter().map(|&k| k as f64 / 7.0).collect();
            let mut want_f = floats.clone();
            want_f.sort_unstable_by(f64::total_cmp);
            for new in [true, false] {
                FORCED.with(|forced| forced.set(Some(new)));
                let (mut got, mut got_i, mut got_f) =
                    (keys.clone(), signed.clone(), floats.clone());
                let steps = steps_of(|| cu64::sort(&mut got));
                ci64::sort(&mut got_i);
                crate::pipelines::ravenous::f64::sort(&mut got_f);
                FORCED.with(|forced| forced.set(None));
                assert!(got == want, "u64 {} n={} new={}", what, n, new);
                assert!(got_i == want_i, "i64 {} n={} new={}", what, n, new);
                let same = got_f.iter().zip(&want_f).all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(same, "f64 {} n={} new={}", what, n, new);
                let few = n >= FEW_FROM && new && n < cu64::split_from();
                if let (Some(steps), "random") = (steps, *what) {
                    assert_eq!(steps.contains(&"pantagruel_few"), few, "n={}: {:?}", n, steps);
                }
            }
        }
    }
    let _ = cf64::split_from;
}

/// Long runs of one key from 1000 keys on, in the small sorts of 32 and 64 bits; 999 and 1000 keys.
#[test]
fn plateaus_in_small_arrays() {
    use super::chain32::cu32;
    use super::chain64::cu64;
    let mut r = Rng(5);
    for n in [999usize, 1000, 1001, 1500, 2048, 3000] {
        for run in [1usize, 40, 200] {
            let keys: Vec<u64> =
                (0..n).map(|i| ((i / run) as u64).wrapping_mul(0x9E37_79B9)).collect();
            for swaps in [0, 1, 30] {
                let mut keys = keys.clone();
                (0..swaps).for_each(|_| keys.swap((r.next() % n as u64) as usize, n / 3));
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable();
                cu64::sort(&mut got);
                assert!(got == want, "u64 n={} runs of {} {} swaps", n, run, swaps);
                let mut got: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
                let mut want = got.clone();
                want.sort_unstable();
                cu32::sort(&mut got);
                assert!(got == want, "u32 n={} runs of {} {} swaps", n, run, swaps);
            }
        }
    }
}

/// Keys of a narrow range at the sizes of the short sort of 32 bits, the widths on both sides of
/// what it counts, and the small sort of 64 bits from 1025 to 2048 keys likewise.
#[test]
fn narrow_ranges_counted_or_not() {
    use super::chain32::{ci32, cu32};
    use super::chain64::{ci64, cu64};
    let mut r = Rng(13);
    for n in [300usize, 400, 417, 450, 500, 512, 513, 600, 1024, 1025, 1500, 2048] {
        for width in [2, 255, 256, 257, n / 2, n - 1, n, n + 1, 1023, 1024, 5000] {
            let keys: Vec<u64> = (0..n).map(|_| (1 << 20) + r.next() % width as u64).collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            cu64::sort(&mut got);
            assert!(got == want, "u64 n={} width={}", n, width);
            macro_rules! check {
                ($t:ty, $chain:ident) => {
                    let mut got: Vec<$t> = keys
                        .iter()
                        .map(|&k| k as $t - (1 << 20) - width as $t / 2 * (<$t>::MIN != 0) as $t)
                        .collect();
                    let mut want = got.clone();
                    want.sort_unstable();
                    $chain::sort(&mut got);
                    assert!(got == want, "{} n={} width={}", stringify!($t), n, width);
                };
            }
            check!(u32, cu32);
            check!(i32, ci32);
            check!(i64, ci64);
        }
    }
}
