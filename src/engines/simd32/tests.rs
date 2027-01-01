//! Unit tests of `v2/engines/simd32.rs`: the networks called directly (the
//! chains reach them only on some CPUs and sizes; a `sort` that did nothing
//! went unseen by every other test on x86, cargo-mutants 2026-12-14).

use super::*;
use crate::testing::Rng;

/// Inputs of `n` keys: random, few values, sorted, reversed, all equal, both
/// ends of the range (the padding value among them), a narrow range far from
/// 0 and one across the sign bit (narrow unsigned, wide once flipped).
fn shapes(n: usize, rng: &mut Rng) -> Vec<(&'static str, Vec<u32>)> {
    vec![
        ("random", (0..n).map(|_| rng.next() as u32).collect()),
        ("few", (0..n).map(|_| (rng.next() % 4) as u32 * 0x4000_0001).collect()),
        ("sorted", (0..n as u32).collect()),
        ("reversed", (0..n as u32).rev().collect()),
        ("equal", vec![7; n]),
        ("extremes", (0..n).map(|i| [0, u32::MAX, 0x8000_0000, 0x7FFF_FFFF][i % 4]).collect()),
        ("offset", (0..n).map(|_| 0x9000_0000 + (rng.next() % 12) as u32).collect()),
        ("straddle", (0..n as u32).map(|i| 0x7FFF_FFF8 + i % 16).collect()),
    ]
}

/// The keys of `a` in the order of `k ^ flip`.
fn expected(a: &[u32], flip: u32) -> Vec<u32> {
    let mut e = a.to_vec();
    e.sort_unstable_by_key(|&k| k ^ flip);
    e
}

/// Without AVX2 (x86-64) the networks are never called: said, not passed
/// silently.
fn skipped() -> bool {
    if !available() {
        eprintln!("simd32 tests skipped: no AVX2");
        return true;
    }
    false
}

/// Sizes of `sort`: around the blocks of 8 and 64 keys, the direct forms
/// (64 / 128 keys), the merges of 128-key runs (an odd number of runs, 257 to
/// 384, copies the last run), partial last blocks, up to `BUF`.
const SORT_SIZES: &[usize] = &[
    0, 1, 2, 7, 8, 9, 31, 32, 33, 63, 64, 65, 80, 96, 127, 128, 129, 192, 200, 255, 256, 257, 300,
    320, 384, 400, 511, 512, 1000, 2049, BUF,
];

/// Sizes of `sort_or_range` (from 1 key: it is never called on an empty
/// array), up to its limit: 128 keys on NEON, `SIMD_MAX` with AVX2 (above
/// 128 keys, whole registers then a scalar tail: 129, 200, 300, 511).
fn range_sizes() -> Vec<usize> {
    let max = if cfg!(target_arch = "aarch64") { 128 } else { SIMD_MAX };
    let all = [1usize, 7, 8, 9, 33, 64, 65, 80, 96, 127, 128, 129, 200, 300, 511, SIMD_MAX];
    all.iter().copied().filter(|&n| n <= max).collect()
}

/// `sort` gives the order of `k ^ flip` and keeps every key.
fn check_sort(n: usize, shape: &str, a: &[u32], flip: u32) {
    let mut got = a.to_vec();
    sort(&mut got, flip);
    assert!(got == expected(a, flip), "{} n={} flip={:#x}", shape, n, flip);
}

/// `sort_or_range`: the exact range of the encoded keys when it is narrower
/// than `narrow` (nothing written), else the keys sorted and `None`.
fn check_range(n: usize, shape: &str, a: &[u32], flip: u32, narrow: usize) {
    let mut got = a.to_vec();
    let what = format!("{} n={} flip={:#x} narrow={}", shape, n, flip, narrow);
    let enc = a.iter().map(|&k| k ^ flip);
    let (kmin, kmax) = (enc.clone().min().unwrap(), enc.max().unwrap());
    let r = sort_or_range(&mut got, flip, narrow);
    if ((kmax - kmin) as usize) < narrow {
        assert!(r == Some((kmin, kmax)), "{}: {:?}, not the range", what, r);
        assert!(got == a, "{}: written though a range came back", what);
    } else {
        assert!(r.is_none(), "{}: {:?} though the range is wide", what, r);
        assert!(got == expected(a, flip), "{}: not sorted", what);
    }
}

/// Every size of `SORT_SIZES`, every shape, unsigned and signed orders.
#[test]
fn sort_orders_every_size() {
    if skipped() {
        return;
    }
    let mut rng = Rng(0x5EED_0032);
    for &n in SORT_SIZES {
        for (shape, a) in shapes(n, &mut rng) {
            for flip in [0u32, 0x8000_0000] {
                check_sort(n, shape, &a, flip);
            }
        }
    }
}

/// `sort_or_range` at every size up to its limit, every shape, both orders,
/// a range always wide (0), narrow for few values (16) and nearly always
/// narrow (2^20).
#[test]
fn sort_or_range_sorts_or_reports() {
    if skipped() {
        return;
    }
    let mut rng = Rng(0x5EED_0033);
    for n in range_sizes() {
        for (shape, a) in shapes(n, &mut rng) {
            for flip in [0u32, 0x8000_0000] {
                for narrow in [0usize, 16, 1 << 20] {
                    check_range(n, shape, &a, flip, narrow);
                }
            }
        }
    }
}

/// Under Miri (the CI's `miri_` runs, NEON and x86 with AVX2): the loads of
/// 4 or 8 keys at a time and the padded registers past the end, on small
/// arrays.
#[test]
fn miri_simd32() {
    if skipped() {
        return;
    }
    let mut rng = Rng(0x5EED_0034);
    let max = if cfg!(target_arch = "aarch64") { 128 } else { SIMD_MAX };
    for &n in [0usize, 1, 7, 9, 33, 65, 127, 129, 300].iter() {
        let a: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        check_sort(n, "random", &a, 0x8000_0000);
        if n >= 1 && n <= max {
            check_range(n, "random", &a, 0x8000_0000, 1 << 31);
        }
    }
}

/// `sort_or_range`'s hard check: an empty array (no range) and one key past
/// its limit panic; one key and the limit are taken.
#[test]
fn sort_or_range_checks_its_length() {
    if !available() {
        return;
    }
    let max = if cfg!(target_arch = "aarch64") { 128 } else { SIMD_MAX };
    assert!(std::panic::catch_unwind(|| sort_or_range(&mut [], 0, 16)).is_err());
    let mut over = vec![1u32; max + 1];
    assert!(std::panic::catch_unwind(move || sort_or_range(&mut over, 0, 16)).is_err());
    assert_eq!(sort_or_range(&mut [5], 0, 16), Some((5, 5)));
    let mut full: Vec<u32> = (0..max as u32).rev().collect();
    let _ = sort_or_range(&mut full, 0, 16);
}

/// `x86_detected!`: under `--cfg voracious_scalar` the networks are never
/// available; otherwise they follow the CPU.
#[cfg(target_arch = "x86_64")]
#[test]
fn scalar_build_hides_avx2() {
    if cfg!(voracious_scalar) {
        assert!(!available());
    } else {
        assert_eq!(available(), std::arch::is_x86_feature_detected!("avx2"));
    }
}

/// The networks on columns: every length up to 256, both orders, random keys, few values,
/// one value, sorted, reversed, the extremes; as the standard sort.
#[test]
fn columns_sort_every_length() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as u32
    };
    for n in 0..=COLUMNS_MAX {
        let random: Vec<u32> = (0..n).map(|_| next()).collect();
        let shapes: [Vec<u32>; 6] = [
            random.clone(),
            random.iter().map(|k| k % 3 * 0x7FFF_FFFF).collect(),
            vec![u32::MAX; n],
            (0..n as u32).collect(),
            (0..n as u32).rev().map(|i| i << 24 | i).collect(),
            random.iter().map(|k| [0, u32::MAX, 1 << 31, *k][*k as usize % 4]).collect(),
        ];
        for (shape, keys) in shapes.iter().enumerate() {
            for flip in [0, 1 << 31] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable_by_key(|k| k ^ flip);
                if !sort_columns(&mut got, flip) {
                    return;
                }
                assert!(got == want, "{} keys, shape {}, flip {:x}", n, shape, flip);
            }
        }
    }
}

/// The networks on columns on a few lengths, for Miri (x86-64 with AVX2).
#[test]
fn miri_simd32_columns() {
    for n in [0usize, 1, 7, 64, 65, 129, 256].iter().copied().filter(|&n| n <= COLUMNS_MAX) {
        let mut keys: Vec<u32> = (0..n as u32).map(|i| i.wrapping_mul(2_654_435_761)).collect();
        let mut want = keys.clone();
        want.sort_unstable();
        if sort_columns(&mut keys, 0) {
            assert_eq!(keys, want);
        }
    }
}

/// The networks written out are Batcher's merge exchange, and each sorts every input of
/// zeros and ones (so every input) for 8 and 16 registers.
#[test]
fn simd32_written_networks() {
    for n in [8usize, 16, 32] {
        let Some((written, computed)) = column_networks(n) else { return };
        assert_eq!(written, computed, "{} registers", n);
        assert!(written.iter().all(|&(a, b)| a < b && (b as usize) < n));
        if n <= 16 {
            for input in 0u32..1 << n {
                let mut bits = input;
                for &(a, b) in &written {
                    if bits >> a & 1 > bits >> b & 1 {
                        bits ^= 1 << a | 1 << b;
                    }
                }
                let ones = input.count_ones();
                let sorted = !0u32 << (n as u32 - ones) & (u32::MAX >> (32 - n));
                assert_eq!(bits, sorted, "{:b}", input);
            }
        }
    }
}

/// The AVX-512 networks on columns, every length up to `WIDE_MAX`, both orders: random
/// keys, few values, one value, sorted, reversed, the ends of both orders (the padding is
/// the largest key).
#[test]
fn wide_columns_sort_every_length() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as u32
    };
    for n in 0..=WIDE_MAX {
        let random: Vec<u32> = (0..n).map(|_| next()).collect();
        let shapes: [Vec<u32>; 6] = [
            random.clone(),
            random.iter().map(|k| k % 3 * 0x7FFF_FFFF).collect(),
            vec![u32::MAX; n],
            (0..n as u32).collect(),
            (0..n as u32).rev().map(|i| i << 22 | i).collect(),
            random.iter().map(|k| [0, u32::MAX, 1 << 31, *k][*k as usize % 4]).collect(),
        ];
        for (shape, keys) in shapes.iter().enumerate() {
            for flip in [0, 1 << 31] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable_by_key(|k| k ^ flip);
                if !sort_columns_wide(&mut got, flip) {
                    return;
                }
                assert!(got == want, "{} keys, shape {}, flip {:x}", n, shape, flip);
            }
        }
    }
}

/// Past `WIDE_MAX` keys: refused.
#[test]
#[should_panic(expected = "simd32::sort_columns_wide")]
fn wide_columns_too_many() { sort_columns_wide(&mut [0; WIDE_MAX + 1], 0); }

/// `sort_or_range` at every length of the NEON form, both orders: sorted when the range is
/// wide, untouched and reported when narrow.
#[test]
fn sort_or_range_every_size_to_128() {
    if !available() {
        return;
    }
    let mut seed = 0x1234_5678_9ABC_DEF1u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as u32
    };
    for n in 1..=128usize {
        for flip in [0, 1 << 31] {
            let keys: Vec<u32> = (0..n).map(|_| next()).collect();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable_by_key(|k| k ^ flip);
            let (lo, hi) = (want[0] ^ flip, want[n - 1] ^ flip);
            match sort_or_range(&mut got, flip, 2) {
                None => assert!(got == want, "{} keys, flip {:x}", n, flip),
                range => assert!(range == Some((lo, hi)) && hi - lo < 2 && got == keys),
            }
            let mut narrow: Vec<u32> = keys.iter().map(|k| (k % 7 + 100) ^ flip).collect();
            let before = narrow.clone();
            let bounds = before.iter().map(|k| k ^ flip);
            let want = (bounds.clone().min().unwrap(), bounds.max().unwrap());
            assert!(sort_or_range(&mut narrow, flip, 1000) == Some(want) && narrow == before);
        }
    }
}

/// The NEON networks on columns merge their 4 lanes, each already sorted: every way to split
/// 0s and 1s between the lanes, for 8, 16 and 32 registers (a merge by compare-exchanges that
/// is right on all of them is right on every input).
#[cfg(all(target_arch = "aarch64", not(miri)))]
#[test]
fn lanes_merged_from_every_split() {
    for rows in [8usize, 16, 32] {
        let n = 4 * rows;
        for split in 0..(rows + 1).pow(4) {
            let ones: [usize; 4] =
                std::array::from_fn(|l| split / (rows + 1).pow(l as u32) % (rows + 1));
            let mut keys = [0u32; 128];
            for (i, k) in keys[..n].iter_mut().enumerate() {
                *k = (i / 4 >= rows - ones[i % 4]) as u32;
            }
            assert!(sort_or_range(&mut keys[..n], 0, 0).is_none());
            let zeros = n - ones.iter().sum::<usize>();
            let right = keys[..n].iter().enumerate().all(|(i, &k)| k == (i >= zeros) as u32);
            assert!(right, "{} registers, ones by lane {:?}", rows, ones);
        }
    }
}

/// The 32-bit chain at every length up to 300 keys (the networks on the registers up to 256
/// keys on ARM, 512 on x86): random keys, sorted, reversed, equal, few values, a sorted
/// first half, both integer types.
#[test]
fn chain32_every_size_to_300() {
    use crate::pipelines::devour::chain32::{ci32, cu32};
    let mut seed = 0x0F1E_2D3C_4B5A_6978u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as u32
    };
    for n in 0..=300usize {
        let random: Vec<u32> = (0..n).map(|_| next()).collect();
        let mut head = random.clone();
        head[..n / 2 + n % 2].sort_unstable();
        let shapes: [Vec<u32>; 6] = [
            head,
            random.clone(),
            (0..n as u32).collect(),
            (0..n as u32).rev().collect(),
            vec![7; n],
            random.iter().map(|k| k % 16).collect(),
        ];
        for keys in &shapes {
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            cu32::sort(&mut got);
            assert!(got == want, "u32, {} keys", n);
            let mut signed: Vec<i32> = keys.iter().map(|&k| k as i32).collect();
            let mut want = signed.clone();
            want.sort_unstable();
            ci32::sort(&mut signed);
            assert!(signed == want, "i32, {} keys", n);
        }
    }
}

/// `sort` at every size around its three forms (the networks on columns up to half the
/// registers' keys and from three quarters of them, the blocks between and beyond): both
/// signs' flips, random keys, few values, keys in order and in reverse.
#[test]
fn simd32_sort_every_size_to_600() {
    // Where the networks exist (AVX2 detected, NEON): `sort` is only called there.
    if !super::available() {
        return;
    }
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as u32
    };
    for n in 0..=600usize {
        let random: Vec<u32> = (0..n).map(|_| next()).collect();
        let shapes: [Vec<u32>; 4] = [
            random.clone(),
            random.iter().map(|k| k % 5).collect(),
            (0..n as u32).collect(),
            (0..n as u32).rev().collect(),
        ];
        for keys in &shapes {
            for flip in [0u32, 1 << 31] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable_by_key(|k| k ^ flip);
                super::sort(&mut got, flip);
                assert!(got == want, "{} keys, flip {:x}", n, flip);
            }
        }
    }
}
