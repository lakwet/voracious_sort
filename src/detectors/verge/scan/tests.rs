//! Unit tests of `v2/detectors/verge/scan.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// The block scans against a plain one, from every start, on short
/// arrays of few values (many runs and plateaus of every length).
#[test]
fn against_plain_scans() {
    let mut r = Rng(23);
    for &n in [1usize, 2, 5, 16, 17, 40, 100].iter() {
        let a: Vec<u8> = (0..n).map(|_| (r.next() % 3) as u8).collect();
        let fwd = |s: usize, ok: &dyn Fn(u8, u8) -> bool| {
            let mut i = s;
            while i + 1 < n && ok(a[i], a[i + 1]) {
                i += 1;
            }
            i + 1
        };
        let back = |s: usize, min: usize, ok: &dyn Fn(u8, u8) -> bool| {
            let mut i = s;
            while i > min && ok(a[i - 1], a[i]) {
                i -= 1;
            }
            i
        };
        for s in 0..n {
            assert_eq!(explore_forward_asc(&a, s), fwd(s, &|x, y| x <= y), "asc n={} s={}", n, s);
            assert_eq!(explore_forward_desc(&a, s), fwd(s, &|x, y| x >= y), "desc n={} s={}", n, s);
            assert_eq!(
                explore_forward_plateau(&a, s),
                fwd(s, &|x, y| x == y),
                "eq n={} s={}",
                n,
                s
            );
            for min in 0..=s {
                assert_eq!(explore_backward_asc(&a, s, min), back(s, min, &|x, y| x <= y));
                assert_eq!(explore_backward_desc(&a, s, min), back(s, min, &|x, y| x >= y));
                assert_eq!(explore_backward_plateau(&a, s, min), back(s, min, &|x, y| x == y));
            }
        }
    }
}

/// Long runs, which the AVX2 twins go on with on x86-64: broken at every place or nowhere, from
/// several starts, on keys compared with and without a sign, and floats.
#[test]
fn long_runs_end_where_they_break() {
    macro_rules! check {
        ($t:ty, $low:expr) => {{
            // Over the fewest keys of the AVX2 scans (`LONGER`), whatever the start.
            let n = 1400;
            for broken in (1..n).chain([n]) {
                // The second run starts under the first key.
                let at =
                    |i: usize| if i < broken { i as i64 } else { i as i64 - broken as i64 - 1 };
                // (Wrapping: `u64` keys go on over 2^63.)
                let key = |i: usize| i64::wrapping_add($low, at(i)) as $t;
                let up: Vec<$t> = (0..n).map(key).collect();
                let down: Vec<$t> = up.iter().rev().copied().collect();
                for start in [0, 1, 63, 64, 65, 300] {
                    let end = if start < broken { broken } else { n };
                    assert_eq!(explore_forward_asc(&up, start), end, "{} {}", broken, start);
                    assert_eq!(explore_forward_asc_by::<16, _>(&up, start), end);
                    let end = if start < n - broken { n - broken } else { n };
                    assert_eq!(explore_forward_desc(&down, start), end, "{} {}", broken, start);
                    assert_eq!(explore_forward_desc_by::<16, _>(&down, start), end);
                }
            }
        }};
    }
    check!(u32, (1i64 << 31) - 300);
    check!(i32, -300);
    check!(u64, i64::MAX - 1000);
    check!(i64, -300);
    check!(f32, -300);
    check!(f64, -300);
}

/// The types whose scans have a twin for AVX2: the numbers of 8 bytes at most.
#[cfg(target_arch = "x86_64")]
#[test]
fn twins_for_numbers_only() {
    const {
        assert!(in_registers::<u8>() && in_registers::<i16>() && in_registers::<char>());
        assert!(in_registers::<f32>() && in_registers::<u64>() && in_registers::<f64>());
        assert!(!in_registers::<[f32; 2]>() && !in_registers::<[u16; 2]>());
        assert!(!in_registers::<[u8; 8]>() && !in_registers::<u128>());
    }
}
