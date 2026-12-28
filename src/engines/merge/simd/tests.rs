//! Unit tests of `v2/engines/merge/simd/mod.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// Two sorted runs of every length pair up to 40 and a few long ones,
/// merged in each mode (0 unsigned, 1 signed, 2 float bits) against
/// the merged order of the same keys.
macro_rules! check {
    ($u:ty, $merge:expr, $key:expr) => {{
        let key: fn($u) -> $u = $key;
        let mut r = Rng(19);
        let lens: Vec<usize> = (0..40).chain([255, 1000, 20_000].iter().copied()).collect();
        for &la in lens.iter() {
            for &lb in [0usize, 1, 3, 4, 5, 17, 39, 1000].iter() {
                let mut a: Vec<$u> = (0..la).map(|_| r.next() as $u).collect();
                let mut b: Vec<$u> = (0..lb).map(|_| r.next() as $u).collect();
                a.sort_unstable_by_key(|&x| key(x));
                b.sort_unstable_by_key(|&x| key(x));
                let mut dst = vec![0 as $u; la + lb];
                $merge(&a, &b, &mut dst);
                let mut expected: Vec<$u> = a.iter().chain(&b).copied().collect();
                expected.sort_unstable_by_key(|&x| key(x));
                let same = dst.iter().zip(&expected).all(|(&x, &y)| key(x) == key(y));
                assert!(same, "{} {} {}+{}", stringify!($merge), stringify!($key), la, lb);
            }
        }
    }};
}

#[test]
fn merges() {
    check!(u32, merge_u32::<0>, |x| x);
    check!(u32, merge_u32::<1>, |x| x ^ 1 << 31);
    check!(u32, merge_u32::<2>, float_key_32);
    check!(u64, merge_u64::<0>, |x| x);
    check!(u64, merge_u64::<1>, |x| x ^ 1 << 63);
    check!(u64, merge_u64::<2>, float_key_64);
}

/// Verifies `merge_u64` (and `avx2_64::merge_split` directly on x86-64 AVX2
/// across `k = 1, 2, 4`) against `scalar::<u64, M>` on boundary lengths around
/// `W = 8` and `STREAMS * SPLIT_MIN = 1024`, skewed splits, duplicates,
/// extremes, and IEEE-754 special `f64` bit patterns.
#[test]
fn merge_u64_edge_cases_and_parity() {
    let mut r = Rng(2026);
    let edge_u64 =
        [0u64, 1, 2, (1u64 << 63) - 1, 1u64 << 63, (1u64 << 63) + 1, u64::MAX - 1, u64::MAX];
    let edge_f64 = [
        f64::NEG_INFINITY.to_bits(),
        f64::MIN.to_bits(),
        (-1.0f64).to_bits(),
        (-f64::MIN_POSITIVE).to_bits(),
        0x8000_0000_0000_0001u64, // -subnormal min
        (-0.0f64).to_bits(),
        (0.0f64).to_bits(),
        0x0000_0000_0000_0001u64, // +subnormal min
        f64::MIN_POSITIVE.to_bits(),
        1.0f64.to_bits(),
        f64::MAX.to_bits(),
        f64::INFINITY.to_bits(),
    ];

    let check_pair = |a: &[u64], b: &[u64], tag: &str| {
        let check_mode = |m: u8| {
            let mut want = vec![0u64; a.len() + b.len()];
            let mut got = vec![0u64; a.len() + b.len()];
            match m {
                0 => {
                    scalar::<u64, 0>(a, b, &mut want);
                    merge_u64::<0>(a, b, &mut got);
                },
                1 => {
                    scalar::<u64, 1>(a, b, &mut want);
                    merge_u64::<1>(a, b, &mut got);
                },
                _ => {
                    scalar::<u64, 2>(a, b, &mut want);
                    merge_u64::<2>(a, b, &mut got);
                },
            }
            assert_eq!(got, want, "merge_u64::<{}> {} {}+{}", m, tag, a.len(), b.len());

            #[cfg(target_arch = "x86_64")]
            if a.len() >= 8 && b.len() >= 8 && avx2::on() {
                for k in [1usize, 2, 4] {
                    got.fill(0);
                    // SAFETY: AVX2 detected in `on`; lengths >= 8; dst len matches.
                    unsafe {
                        match m {
                            0 => avx2_64::merge_split::<0>(a, b, &mut got, k),
                            1 => avx2_64::merge_split::<1>(a, b, &mut got, k),
                            _ => avx2_64::merge_split::<2>(a, b, &mut got, k),
                        }
                    }
                    assert_eq!(
                        got,
                        want,
                        "avx2_64::<{}> k={} {} {}+{}",
                        m,
                        k,
                        tag,
                        a.len(),
                        b.len()
                    );
                }
            }
        };
        let key_of = |x: u64, m: u8| match m {
            0 => x,
            1 => x ^ (1 << 63),
            _ => float_key_64(x),
        };
        for m in 0..=2u8 {
            if a.windows(2).all(|w| key_of(w[0], m) <= key_of(w[1], m))
                && b.windows(2).all(|w| key_of(w[0], m) <= key_of(w[1], m))
            {
                check_mode(m);
            }
        }
    };

    // Boundary length pairs around W=4, W=8, and STREAMS * SPLIT_MIN = 1024.
    let lens = [
        0usize, 1, 3, 4, 5, 7, 8, 9, 15, 16, 17, 31, 32, 33, 63, 64, 127, 255, 511, 512, 513, 1023,
        1024, 1025,
    ];
    for &la in &lens {
        for &lb in &[0usize, 3, 4, 7, 8, 9, 15, 16, 33, 513, 1024] {
            for mode in 0..=2u8 {
                let mut a: Vec<u64> = (0..la)
                    .map(|i| {
                        if i < edge_u64.len() && mode != 2 {
                            edge_u64[i]
                        } else if i < edge_f64.len() && mode == 2 {
                            edge_f64[i]
                        } else {
                            r.next()
                        }
                    })
                    .collect();
                let mut b: Vec<u64> = (0..lb).map(|_| r.next()).collect();
                let key = |x: u64| match mode {
                    0 => x,
                    1 => x ^ (1 << 63),
                    _ => float_key_64(x),
                };
                a.sort_unstable_by_key(|&x| key(x));
                b.sort_unstable_by_key(|&x| key(x));
                let mut want = vec![0u64; la + lb];
                let mut got = vec![0u64; la + lb];
                match mode {
                    0 => {
                        scalar::<u64, 0>(&a, &b, &mut want);
                        merge_u64::<0>(&a, &b, &mut got);
                    },
                    1 => {
                        scalar::<u64, 1>(&a, &b, &mut want);
                        merge_u64::<1>(&a, &b, &mut got);
                    },
                    _ => {
                        scalar::<u64, 2>(&a, &b, &mut want);
                        merge_u64::<2>(&a, &b, &mut got);
                    },
                }
                assert_eq!(got, want, "mode={} {}+{}", mode, la, lb);
                #[cfg(target_arch = "x86_64")]
                if la >= 8 && lb >= 8 && avx2::on() {
                    for k in [1usize, 2, 4] {
                        got.fill(0);
                        // SAFETY: AVX2 detected in `on`; lengths >= 8; dst len matches.
                        unsafe {
                            match mode {
                                0 => avx2_64::merge_split::<0>(&a, &b, &mut got, k),
                                1 => avx2_64::merge_split::<1>(&a, &b, &mut got, k),
                                _ => avx2_64::merge_split::<2>(&a, &b, &mut got, k),
                            }
                        }
                        assert_eq!(got, want, "avx2_64 mode={} k={} {}+{}", mode, k, la, lb);
                    }
                }
            }
        }
    }

    // Heavy duplicates, disjoint runs, and strict interleaving.
    for &n in &[9usize, 16, 31, 129, 513, 1025] {
        let dup_a: Vec<u64> = (0..n).map(|i| (i / (n / 4).max(1)) as u64).collect();
        let dup_b: Vec<u64> = (0..n + 3).map(|i| (i / (n / 4).max(1)) as u64).collect();
        check_pair(&dup_a, &dup_b, "dups");

        let all_eq = vec![0xDEAD_BEEF_CAFE_BABEu64; n];
        check_pair(&all_eq, &all_eq, "all_eq");

        let lo: Vec<u64> = (0..n as u64).collect();
        let hi: Vec<u64> = (n as u64..2 * n as u64 + 5).collect();
        check_pair(&hi, &lo, "disjoint_swapped");
        check_pair(&lo, &hi, "disjoint_ordered");

        let evens: Vec<u64> = (0..n as u64).map(|i| 2 * i).collect();
        let odds: Vec<u64> = (0..n as u64).map(|i| 2 * i + 1).collect();
        check_pair(&evens, &odds, "interleaved");
    }

    // End-to-end RadixSort parity across 0..=1024 (including reverse, duplicates,
    // and two sorted runs) for u64, i64, u32, and f64.
    use crate::Voracious;
    for n in (0..=65usize).chain([127, 128, 129, 255, 511, 513, 1023, 1024]) {
        // Two sorted runs of u64 & i64 (reverse-constructed second run, duplicates, random).
        let mut u: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let mid = n / 2;
        u[..mid].sort_unstable();
        u[mid..].sort_unstable();
        let mut want_u = u.clone();
        want_u.sort_unstable();
        u.voracious().sort();
        assert_eq!(u, want_u, "voracious_sort u64 runs n={}", n);

        let mut rev_u: Vec<u64> = (0..n as u64).rev().collect();
        let mut want_rev_u = rev_u.clone();
        want_rev_u.sort_unstable();
        rev_u.voracious().sort();
        assert_eq!(rev_u, want_rev_u, "voracious_sort u64 rev n={}", n);

        let mut dup_u: Vec<u64> = (0..n).map(|_| r.next() % 5).collect();
        let mut want_dup_u = dup_u.clone();
        want_dup_u.sort_unstable();
        dup_u.voracious().sort();
        assert_eq!(dup_u, want_dup_u, "voracious_sort u64 dups n={}", n);

        let mut s: Vec<i64> = (0..n).map(|_| r.next() as i64).collect();
        s[..mid].sort_unstable();
        s[mid..].sort_unstable();
        let mut want_s = s.clone();
        want_s.sort_unstable();
        s.voracious().sort();
        assert_eq!(s, want_s, "voracious_sort i64 runs n={}", n);

        let mut u32v: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
        u32v[..mid].sort_unstable();
        u32v[mid..].sort_unstable();
        let mut want_u32 = u32v.clone();
        want_u32.sort_unstable();
        u32v.voracious().sort();
        assert_eq!(u32v, want_u32, "voracious_sort u32 runs n={}", n);

        let mut fv: Vec<f64> = (0..n)
            .map(|i| {
                if i < edge_f64.len() {
                    f64::from_bits(edge_f64[i])
                } else {
                    let bits = r.next();
                    let v = f64::from_bits(bits);
                    if v.is_nan() {
                        0.0
                    } else {
                        v
                    }
                }
            })
            .collect();
        let mut want_f = fv.clone();
        want_f.sort_unstable_by(|a, b| a.total_cmp(b));
        fv.voracious().sort();
        assert!(
            fv.iter().zip(&want_f).all(|(a, b)| a.to_bits() == b.to_bits()),
            "voracious_sort f64 n={}",
            n
        );
    }
}
