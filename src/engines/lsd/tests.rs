//! Unit tests of `v2/engines/lsd/mod.rs` (a child module: sees its private items).

use std::mem::MaybeUninit;

use crate::testing::*;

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

/// x86-64 generic builds on a CPU with BMI2: the twins of the 32-bit LSDs,
/// called directly (the plain modules take them on Intel cores). Every case
/// through `lsd`, `lsd_bytes` and `lsd_encoded` (as `check!`), and random
/// keys around `WIDE_MIN` (8191, 8192, 8193) and beyond, varying on 20 and
/// 32 bits with a large L2 forced, so that the 11-bit digits are taken too.
#[cfg(all(target_arch = "x86_64", not(target_feature = "bmi2")))]
#[test]
fn bmi2_twins() {
    if !std::arch::is_x86_feature_detected!("bmi2") {
        return;
    }
    macro_rules! twin {
        ($m:ident, $key:expr) => {{
            use super::$m as w;
            let key: fn(u32) -> u32 = $key;
            let check = |what: String, a: &[u32]| {
                let mut got = a.to_vec();
                // SAFETY: the CPU has BMI2 (checked above).
                unsafe { w::lsd(&mut got) };
                assert!(sorted_by(&got, key), "{} lsd {}: not sorted", stringify!($m), what);
                assert!(same_values(&got, a), "{} lsd {}: values", stringify!($m), what);
                let mut bytes = a.to_vec();
                // SAFETY: as above.
                unsafe { w::lsd_bytes(&mut bytes) };
                assert!(bytes == got, "{} lsd_bytes {}: differs", stringify!($m), what);
                let mut buffer: Vec<MaybeUninit<u32>> = Vec::new();
                let mut keys: Vec<u32> = a.iter().map(|&b| w::encode_key(b)).collect();
                // SAFETY: as above.
                unsafe { w::lsd_encoded(&mut keys, &mut buffer) };
                assert!(keys == got, "{} lsd_encoded {}: differs", stringify!($m), what);
            };
            for_each_case::<u32>(|shape, a| check(format!("{} n={}", shape, a.len()), &a));
            let _cache = ForcedCache::new(16 << 20);
            let mut r = Rng(23);
            for &n in [8191usize, 8192, 8193, 30_000].iter() {
                for &b in [20u32, 32].iter() {
                    let mask = if b == 32 { u32::MAX } else { (1u32 << b) - 1 };
                    let a: Vec<u32> = (0..n).map(|_| r.next() as u32 & mask).collect();
                    check(format!("random {} bits n={}", b, n), &a);
                }
            }
        }};
    }
    twin!(w32_bmi2, float_key_32);
    twin!(wu32_bmi2, |b| b);
    twin!(wi32_bmi2, |b| b ^ 1 << 31);
}

/// The 11-bit bound of 32-bit keys: the cache bound with 4 KiB pages, none
/// with large pages; `wide_max_32` agrees with the pages of this machine.
#[test]
fn wide_bound() {
    assert_eq!(super::wide_bound_32(786_432, false), 786_432, "4 KiB pages: the cache bound");
    assert_eq!(super::wide_bound_32(786_432, true), usize::MAX, "large pages: no bound");
    let large = crate::cache::large_pages();
    assert_eq!(super::wide_max_32() == usize::MAX, large, "wide_max_32 and the pages");
}

/// Digits in runs (counted by blocks of 8 in the histograms): keys rising
/// by a step with jitter (timestamps), sorted stretches, a run digit broken
/// at one key of a block; around the 128 keys from which the runs are
/// looked for (127, 128, 129) and on larger arrays (u32, i32, u64).
#[test]
fn run_digits() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1Du64);
    let mut next = move || rng.next();
    for &n in [127usize, 128, 129, 1000, 20_000, 100_000].iter() {
        let shapes: Vec<(&str, Vec<u64>)> = vec![
            ("timestamps", (0..n as u64).map(|i| 1_700_000_000 + 16 * i + next() % 256).collect()),
            ("stretches", (0..n as u64).map(|i| ((i / 64) << 20) | (next() % 64)).collect()),
            ("broken", (0..n as u64).map(|i| if i % 97 == 3 { next() } else { i << 11 }).collect()),
        ];
        for (shape, keys) in shapes {
            let mut a: Vec<u32> = keys.iter().map(|&k| k as u32).collect();
            let mut want = a.clone();
            want.sort_unstable();
            super::wu32::lsd(&mut a);
            assert!(a == want, "u32 {} n={}", shape, n);
            let mut b: Vec<u64> = keys.clone();
            let mut want = b.clone();
            want.sort_unstable();
            super::wu64::lsd(&mut b);
            assert!(b == want, "u64 {} n={}", shape, n);
            let mut c: Vec<i32> = keys.iter().map(|&k| k as i32).collect();
            let mut want = c.clone();
            want.sort_unstable();
            crate::pipelines::devour::devour_sort(&mut c);
            assert!(c == want, "i32 {} n={}", shape, n);
        }
    }
}

/// The top digit's pass through each of its two forms (position resolution
/// or plain), chosen from a sample of one block of 4 keys per 128 keys (64
/// blocks from 8192 keys): high values among a few met in short stretches
/// (resolved), clusters in runs and spread keys (plain), two high values
/// alternating by blocks of 4 or key by key; from 5 keys, around 256 and
/// 8192 keys and on larger arrays (u32, u64, i32, f32).
#[test]
fn top_digit_shortcut() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15u64);
    let mut next = move || rng.next();
    let highs: Vec<u64> = (0..64).map(|_| next() >> 48 << 48).collect();
    for &n in [5usize, 255, 256, 257, 1000, 8191, 8192, 8193, 20_000, 300_000].iter() {
        let shapes: Vec<(&str, Vec<u64>)> = vec![
            ("few highs", (0..n).map(|_| highs[(next() % 64) as usize] | next() >> 32).collect()),
            ("clusters", (0..n as u64).map(|i| ((i % 25) << 52) | (next() % 1024)).collect()),
            ("spread", (0..n).map(|_| next()).collect()),
            ("two by blocks", (0..n as u64).map(|i| (i / 4 % 2) << 62 | next() >> 8).collect()),
            ("two by keys", (0..n as u64).map(|i| (i % 2) << 63 | next() >> 8).collect()),
        ];
        for (shape, keys) in shapes {
            let mut a: Vec<u32> = keys.iter().map(|&k| (k >> 32) as u32).collect();
            let mut want = a.clone();
            want.sort_unstable();
            super::wu32::lsd(&mut a);
            assert!(a == want, "u32 {} n={}", shape, n);
            let mut b: Vec<u64> = keys.clone();
            let mut want = b.clone();
            want.sort_unstable();
            super::wu64::lsd(&mut b);
            assert!(b == want, "u64 {} n={}", shape, n);
            let mut c: Vec<i32> = keys.iter().map(|&k| (k >> 32) as i32).collect();
            let mut want = c.clone();
            want.sort_unstable();
            crate::pipelines::devour::devour_sort(&mut c);
            assert!(c == want, "i32 {} n={}", shape, n);
            let mut f: Vec<f32> = keys
                .iter()
                .map(|&k| f32::from_bits((k >> 32) as u32))
                .filter(|x| !x.is_nan())
                .collect();
            let mut want = f.clone();
            want.sort_unstable_by(|x, y| x.total_cmp(y));
            crate::pipelines::ravenous::ravenous_sort(&mut f);
            let same = f.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits());
            assert!(same && f.len() == want.len(), "f32 {} n={}", shape, n);
        }
    }
}

/// `hist_const` counts exactly what a key-by-key count gives, around the
/// 128 keys from which it looks for run digits (127 / 128 / 129) and on
/// inputs that send digits through blocks of 8 (runs, constant digits) or
/// key by key (spread keys), every lane count.
#[test]
fn hist_const_counts_runs() {
    use super::digit::Shift;
    fn naive(bits: &[u32]) -> Vec<[u32; 256]> {
        let mut t = vec![[0u32; 256]; 4];
        for &k in bits {
            for (p, table) in t.iter_mut().enumerate() {
                table[((k >> (8 * p)) & 0xFF) as usize] += 1;
            }
        }
        t
    }
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut next = move || rng.next() as u32;
    for &n in [127usize, 128, 129, 135, 1000, 4099].iter() {
        let spread: Vec<u32> = (0..n).map(|_| next()).collect();
        // Timestamps: the middle bytes stay for runs of keys.
        let runs: Vec<u32> = (0..n as u32).map(|i| 1_700_000_000 + i * 3 + (next() & 1)).collect();
        // Runs broken at one key, and blocks of equal keys.
        let mut broken = runs.clone();
        broken[n / 2] = next();
        let blocks: Vec<u32> = (0..n).map(|i| (i as u32 / 8) << 16).collect();
        for (shape, bits) in
            [("spread", &spread), ("runs", &runs), ("broken", &broken), ("blocks", &blocks)]
        {
            let want = naive(bits);
            let at = |t: usize| Shift(8 * t as u32);
            let got1 = super::wu32::hist_const::<u32, 256, 4, 1, false, _, _>(bits, at);
            let got2 = super::wu32::hist_const::<u32, 256, 4, 2, false, _, _>(bits, at);
            let got4 = super::wu32::hist_const::<u32, 256, 4, 4, false, _, _>(bits, at);
            for (lanes, got) in [(1, got1), (2, got2), (4, got4)] {
                assert!(got == want, "{} n={} lanes={}: counts differ", shape, n, lanes);
            }
        }
    }
}

/// `shortcut_unpredictable` alone: false below one block of 4 keys, on
/// equal digits and on spread digits; true on blocks mixing two buckets;
/// at 8192 keys its 64 sampled blocks (one per 128 keys) say true from a
/// quarter of them mixed (16), false at 15.
#[test]
fn shortcut_rule() {
    use super::digit::Shift;
    let top = Shift(24);
    let rule = |keys: &[u32]| super::wu32::shortcut_unpredictable::<256, _>(keys, |k| k, top);
    let (a, b) = (1u32 << 24, 2u32 << 24);
    assert!(!rule(&[]));
    assert!(!rule(&[a, b, a]));
    for &n in [4usize, 255, 256, 1000, 8192, 100_000].iter() {
        let mixed: Vec<u32> = (0..n).map(|i| if i % 2 == 0 { a } else { b }).collect();
        assert!(rule(&mixed), "two buckets alternating, n={}", n);
        assert!(!rule(&vec![a; n]), "one bucket, n={}", n);
        let spread: Vec<u32> = (0..n as u32).map(|i| (i % 256) << 24).collect();
        assert!(!rule(&spread), "spread digits, n={}", n);
    }
    // 8192 keys: 2048 blocks, the sample takes blocks 0, 32, 64... (64).
    for (m, want) in [(15usize, false), (16, true)] {
        let mut keys = vec![a; 8192];
        for k in 0..m {
            let j = 32 * k;
            keys[4 * j + 1] = b;
            keys[4 * j + 3] = b;
        }
        assert!(rule(&keys) == want, "{} of 64 sampled blocks mixed", m);
    }
}

/// The 16-bit fill called directly: runs of every length around its blocks
/// of 16, one after the other, empty values anywhere (also at the end),
/// each run its value, nothing written past the slice.
#[test]
fn short16_put_fills_each_run() {
    use super::short16::put;
    for n in [0usize, 1, 15, 16, 17, 31, 32, 33, 47, 100] {
        for k in [0, 1, n / 2, n.saturating_sub(1), n] {
            let k = k.min(n);
            let mut a = vec![0u16; n + 16];
            let (body, tail) = a.split_at_mut(n);
            tail.fill(7);
            // SAFETY: 0 + k <= n, k + 0 <= n, k + (n - k) <= n, n + 0 <= n.
            unsafe {
                put(body, 0, k, 1);
                put(body, k, 0, 9);
                put(body, k, n - k, 2);
                put(body, n, 0, 9);
            }
            assert!(body[..k].iter().all(|&x| x == 1), "n={} k={}", n, k);
            assert!(body[k..].iter().all(|&x| x == 2), "n={} k={}", n, k);
            assert!(tail.iter().all(|&x| x == 7), "n={} k={}: written past", n, k);
        }
    }
}

/// `put_byte` with the counts of the slice's own keys (one byte varies):
/// the keys come out sorted.
#[test]
fn short16_put_byte_sorts_one_byte() {
    use super::short16::put_byte;
    let mut r = Rng(61);
    for n in [1usize, 2, 17, 100, 1000] {
        let mut a: Vec<u16> = (0..n).map(|_| 0x3400 | (r.next() % 256) as u16).collect();
        let mut want = a.clone();
        want.sort_unstable();
        let mut t = [0u32; 256];
        a.iter().for_each(|&x| t[(x & 255) as usize] += 1);
        // SAFETY: `t` counts the keys of `a`.
        unsafe { put_byte::<0, 0>(&mut a, &t) };
        assert!(a == want, "n={}", n);
    }
}

/// The wide-core trials (scatter by blocks of 8 keys, 4 tables for the 11-bit count, both):
/// random keys, few values, runs of one bucket, lengths around the blocks of 8.
#[cfg(feature = "ab")]
#[test]
fn lsd_wide_trials_sort() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    for n in [0usize, 1, 7, 8, 9, 15, 16, 17, 1000, 4099, 70_001] {
        let random: Vec<u32> = (0..n).map(|_| next()).collect();
        let shapes = [
            random.clone(),
            random.iter().map(|k| k % 3 * 0x0101_0101).collect(),
            (0..n as u32).map(|i| i / 5).collect(),
        ];
        for keys in &shapes {
            let mut want = keys.clone();
            want.sort_unstable();
            for trial in 1..=3 {
                let mut got = keys.clone();
                super::WIDE.store(trial, Relaxed);
                super::wu32::lsd(&mut got);
                super::WIDE.store(0, Relaxed);
                assert!(got == want, "{} keys, trial {}", n, trial);
            }
        }
    }
}
