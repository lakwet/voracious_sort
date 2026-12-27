//! Unit tests of `v2/api.rs` (a child module: sees its private items).

// `voracious_mt_sort`, deprecated since 2.2, is still called here on purpose.
#![allow(deprecated)]

use super::*;
use crate::testing::Rng;

/// The multithread sort of floats in the order of the other sorts
/// (`total_cmp`): -0.0 before +0.0, on two keys, on keys in order for a `<=`
/// check, on arrays left to one thread and on arrays sorted by several.
#[test]
fn mt_sort_orders_signed_zeros() {
    let mut r = Rng(101);
    for n in [2usize, 3, 1000, 100_000, 900_000] {
        for threads in [1, 4] {
            let mut a: Vec<f64> = (0..n)
                .map(|_| match r.next() % 4 {
                    0 => 0.0,
                    1 => -0.0,
                    _ => (r.next() % 100) as f64 - 50.0,
                })
                .collect();
            a[0] = 0.0;
            a[n - 1] = -0.0;
            let mut want = a.clone();
            want.sort_unstable_by(|x, y| x.total_cmp(y));
            let mut got = a.clone();
            got.voracious_mt_sort(threads);
            assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f64 n={}", n);
            let a32: Vec<f32> = a.iter().map(|&x| x as f32).collect();
            let mut want = a32.clone();
            want.sort_unstable_by(|x, y| x.total_cmp(y));
            let mut got = a32.clone();
            got.voracious_mt_sort(threads);
            assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f32 n={}", n);
        }
    }
}

/// `voracious().sort()` and `voracious().in_place().sort()`: the standard sort's result for
/// integers, `char`, `bool` and floats (in `total_cmp` order, to the bit), at sizes on both
/// sides of the small sorts.
#[test]
fn api_voracious_sort() {
    let mut r = Rng(401);
    for n in [0usize, 1, 2, 33, 1000, 70_000] {
        let ints: Vec<i64> = (0..n).map(|_| r.next() as i64 >> (r.next() % 40)).collect();
        let mut want = ints.clone();
        want.sort_unstable();
        let (mut got, mut in_place) = (ints.clone(), ints.clone());
        got.voracious().sort();
        in_place.voracious().in_place().sort();
        assert!(got == want && in_place == want, "i64 n={}", n);
        let mut stable = ints.clone();
        stable.voracious().stable().sort();
        assert!(stable == want, "i64 stable n={}", n);
        let floats: Vec<f32> = (0..n)
            .map(|i| match i % 7 {
                0 => -0.0,
                1 => 0.0,
                2 => f32::NAN,
                _ => (r.next() % 2000) as f32 - 1000.5,
            })
            .collect();
        let mut want = floats.clone();
        want.sort_unstable_by(f32::total_cmp);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let (mut got, mut in_place) = (floats.clone(), floats.clone());
        got.voracious().sort();
        in_place.voracious().in_place().sort();
        assert!(bits(&got) == bits(&want) && bits(&in_place) == bits(&want), "f32 n={}", n);
        let chars: Vec<char> =
            (0..n).map(|_| char::from_u32((r.next() % 0xD000) as u32).unwrap()).collect();
        let mut want = chars.clone();
        want.sort_unstable();
        let (mut got, mut in_place) = (chars.clone(), chars);
        got.voracious().sort();
        in_place.voracious().in_place().sort();
        assert!(got == want && in_place == want, "char n={}", n);
        let mut bools: Vec<bool> = (0..n).map(|_| r.next() % 3 == 0).collect();
        bools.voracious().in_place().sort();
        assert!(bools.is_sorted(), "bool n={}", n);
    }
}

/// `voracious().sort_by_key`: with `stable()` the standard stable sort's order; without,
/// and in place, the same elements in the keys' order.
#[test]
fn api_voracious_sort_by_key() {
    let mut r = Rng(409);
    for n in [0usize, 1, 2, 500, 40_000] {
        for values in [2u64, 300, 1 << 40] {
            let input: Vec<(i64, u32)> =
                (0..n).map(|at| ((r.next() % values) as i64 - 100, at as u32)).collect();
            let mut want = input.clone();
            want.sort_by_key(|pair| pair.0);
            let mut stable = input.clone();
            stable.voracious().stable().sort_by_key(|pair| pair.0);
            assert!(stable == want, "stable n={} values={}", n, values);
            for in_place in [false, true] {
                let mut got = input.clone();
                match in_place {
                    false => got.voracious().sort_by_key(|pair| pair.0),
                    true => got.voracious().in_place().sort_by_key(|pair| pair.0),
                }
                assert!(got.is_sorted_by_key(|pair| pair.0), "n={} in place {}", n, in_place);
                // The same elements: each key's elements are those of the stable sort.
                got.sort_unstable();
                let mut all = want.clone();
                all.sort_unstable();
                assert!(got == all, "elements n={} in place {}", n, in_place);
            }
        }
    }
}
