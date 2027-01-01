//! Unit tests of the order test of keys crossing zero.

use super::*;

/// The sample of `v` (`sample_at`), as i64.
fn sample(v: &[i64]) -> [i64; ORDER_SAMPLE] { std::array::from_fn(|i| v[sample_at(i, v.len())]) }

/// The bits under the sign flipped on the negatives: the floats' order.
fn flip(x: i64) -> i64 { x ^ ((x >> 63) as u64 >> 1) as i64 }

fn across(v: &[i64]) -> bool {
    let raw = sample(v);
    ordered_across(&raw, &raw.map(flip))
}

/// The raw bits (as i64) of `n` floats from `lo` to `hi`, evenly spaced.
fn ramp(n: usize, lo: f64, hi: f64) -> Vec<i64> {
    (0..n).map(|i| (lo + (hi - lo) * i as f64 / n as f64).to_bits() as i64).collect()
}

#[test]
fn sample_positions_in_order_and_in_range() {
    for n in [64usize, 65, 127, 128, 1000, 68_174_085, usize::MAX / 2] {
        let p: Vec<usize> = (0..ORDER_SAMPLE).map(|i| sample_at(i, n)).collect();
        assert!(p.windows(2).all(|w| w[0] < w[1]), "n={}", n);
        assert!(p.iter().all(|&x| x < n), "n={}", n);
        assert_eq!(p[0], 0);
        assert!(n - p[ORDER_SAMPLE - 1] <= n / ORDER_SAMPLE + ORDER_SAMPLE, "n={}", n);
    }
    assert_eq!(sample_at(1, 6400), 100);
}

/// Sorted, reversed, pipe organ, saw teeth, zigzag, all equal, mostly ties:
/// the fewest of rises, falls and turns, and the pairs that are not ties.
#[test]
fn disorder_of_known_samples() {
    let pairs = ORDER_SAMPLE - 1;
    let up: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| i as i32);
    assert_eq!(disorder(&up), (0, pairs));
    assert_eq!(disorder(&up.map(|x| -x)), (0, pairs));
    let organ: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| 32 - (i as i32 - 32).abs());
    assert_eq!(disorder(&organ), (1, pairs));
    let saw: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| (i % 8) as i32);
    assert_eq!(disorder(&saw), (7, pairs));
    let zigzag: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| (i % 2) as i32);
    assert_eq!(disorder(&zigzag), (31, pairs));
    assert_eq!(disorder(&[7i32; ORDER_SAMPLE]), (0, 0));
    let mostly_ties: [i32; ORDER_SAMPLE] = std::array::from_fn(|i| (i % 16 == 0) as i32);
    assert_eq!(disorder(&mostly_ties), (3, 7));
}

/// Mostly ties (one key in eight non-zero, of both signs at random): few
/// informative pairs, left raw even when its rises or falls are few.
#[test]
fn mostly_ties_stay_raw() {
    let mut r = crate::testing::Rng(17);
    for _ in 0..200 {
        let v: Vec<i64> = (0..4096)
            .map(|_| {
                let x = if r.next().is_multiple_of(8) {
                    (r.next() % 2001) as f64 - 1000.0
                } else {
                    0.0
                };
                x.to_bits() as i64
            })
            .collect();
        assert!(!across(&v));
    }
}

/// Ordered in the floats' order across zero: sorted, sorted but the last
/// key, a few swaps, a pipe organ, long saw teeth, reversed: flipped.
#[test]
fn ordered_shapes_across_zero_are_flipped() {
    let n = 10_000;
    let sorted = ramp(n, -1.0, 1.0);
    assert!(across(&sorted));
    let mut front = sorted.clone();
    front[n - 1] = (-1.0f64).to_bits() as i64;
    assert!(across(&front));
    let mut swaps = sorted.clone();
    let mut r = crate::testing::Rng(3);
    for _ in 0..n / 100 {
        let (i, j) = ((r.next() % n as u64) as usize, (r.next() % n as u64) as usize);
        swaps.swap(i, j);
    }
    assert!(across(&swaps));
    let organ: Vec<i64> = (0..n)
        .map(|i| {
            let x = if i < n / 2 { i } else { n - 1 - i } as f64;
            (2.0 * x / n as f64 - 0.5).to_bits() as i64
        })
        .collect();
    assert!(across(&organ));
    let saw: Vec<i64> =
        (0..n).map(|i| ((i % 1000) as f64 / 500.0 - 1.0).to_bits() as i64).collect();
    assert!(across(&saw));
    let reversed: Vec<i64> = sorted.iter().rev().copied().collect();
    assert!(across(&reversed));
}

/// One sign only (sorted or not), all equal, random keys of both signs:
/// left raw.
#[test]
fn one_sign_equal_and_random_stay_raw() {
    let n = 10_000;
    assert!(!across(&ramp(n, 1.0, 2.0)));
    assert!(!across(&ramp(n, -2.0, -1.0)));
    assert!(!across(&vec![(-1.5f64).to_bits() as i64; n]));
    let mut r = crate::testing::Rng(11);
    for seed in 0..200 {
        let v: Vec<i64> = (0..n)
            .map(|_| ((r.next() % 2001) as f64 - 1000.0 + seed as f64 * 1e-3).to_bits() as i64)
            .collect();
        assert!(!across(&v), "seed {}", seed);
    }
}

/// The adversary of the sample: keys ordered at the sample's positions,
/// random elsewhere. Flipped (the guess is wrong) and still sorted: the
/// guess costs time only (`f64` / `f32` tests check the sort).
#[test]
fn ordered_sample_random_rest_is_flipped() {
    let n = 4096;
    let mut r = crate::testing::Rng(5);
    let mut v: Vec<i64> =
        (0..n).map(|_| ((r.next() % 2001) as f64 - 1000.0).to_bits() as i64).collect();
    for i in 0..ORDER_SAMPLE {
        v[sample_at(i, n)] = (i as f64 - 32.0).to_bits() as i64;
    }
    assert!(across(&v));
}

/// The chains' tail-first rule: from half the array, never the whole.
#[test]
fn tail_first_bounds() {
    for n in [2usize, 3, 64, 65, 1000, 1001] {
        assert!(!tail_first(n, n / 2 - 1), "n={}", n);
        assert!(tail_first(n, n / 2), "n={}", n);
        assert!(tail_first(n, n - 1), "n={}", n);
        assert!(!tail_first(n, n), "n={}", n);
    }
}

/// `Total` compares raw bits as `total_cmp` does (signed zeros, NaNs of
/// both signs, infinities, subnormals, random bits), both widths, every
/// comparison operator; `as_total32` / `as_total64` keep the bits.
#[test]
fn total_matches_total_cmp() {
    let s64 = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -f64::NAN,
        1e-310,
        -1e-310,
    ];
    let mut r = crate::testing::Rng(29);
    let mut v64: Vec<f64> = s64.to_vec();
    v64.extend((0..200).map(|_| f64::from_bits(r.next())));
    for &a in &v64 {
        for &b in &v64 {
            let (x, y) = (Total(a.to_bits() as i64), Total(b.to_bits() as i64));
            let want = a.total_cmp(&b);
            assert_eq!(x.partial_cmp(&y), Some(want));
            assert_eq!(
                (x < y, x <= y, x > y, x >= y),
                (want.is_lt(), want.is_le(), want.is_gt(), want.is_ge())
            );
            assert_eq!(x == y, a.to_bits() == b.to_bits());
        }
    }
    let mut v32: Vec<f32> = s64.iter().map(|&x| x as f32).collect();
    v32.push(-f32::NAN);
    v32.extend((0..200).map(|_| f32::from_bits(r.next() as u32)));
    for &a in &v32 {
        for &b in &v32 {
            let (x, y) = (Total(a.to_bits() as i32), Total(b.to_bits() as i32));
            let want = a.total_cmp(&b);
            assert_eq!(x.partial_cmp(&y), Some(want));
            assert_eq!(
                (x < y, x <= y, x > y, x >= y),
                (want.is_lt(), want.is_le(), want.is_gt(), want.is_ge())
            );
        }
    }
    let mut b64: Vec<u64> = v64.iter().map(|x| x.to_bits()).collect();
    let before = b64.clone();
    assert!(as_total64(&mut b64).iter().zip(&before).all(|(t, &b)| t.0 as u64 == b));
    let mut b32: Vec<u32> = v32.iter().map(|x| x.to_bits()).collect();
    let before = b32.clone();
    assert!(as_total32(&mut b32).iter().zip(&before).all(|(t, &b)| t.0 as u32 == b));
}

/// `merge_two` on `Total` keys merges in the floats' order: a sorted
/// prefix and a sorted tail of both signs (specials among them), every
/// split, bit for bit against `total_cmp`.
#[test]
fn merge_in_total_order() {
    let mut r = crate::testing::Rng(31);
    let specials =
        [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 1e-310, -1e-310];
    for n in [2usize, 3, 17, 64, 65, 300] {
        for m in [1, n / 3, n / 2, n - 1] {
            let mut v: Vec<f64> = (0..n)
                .map(|_| {
                    if r.next().is_multiple_of(4) {
                        specials[(r.next() % 8) as usize]
                    } else {
                        (r.next() % 201) as f64 - 100.0
                    }
                })
                .collect();
            v[..m].sort_by(|a, b| a.total_cmp(b));
            v[m..].sort_by(|a, b| a.total_cmp(b));
            let mut want = v.clone();
            want.sort_by(|a, b| a.total_cmp(b));
            let mut bits: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
            crate::engines::merge::merge_two(as_total64(&mut bits), m);
            let want: Vec<u64> = want.iter().map(|x| x.to_bits()).collect();
            assert_eq!(bits, want, "n={} m={}", n, m);
        }
    }
}

/// Zeros are of the positive keys' sign: with negatives alone beside them, both signs are there.
#[test]
fn zeros_are_not_negative() {
    let up: [i64; ORDER_SAMPLE] =
        std::array::from_fn(|i| if i < 40 { (i as f64 - 50.0).to_bits() as i64 } else { 0 });
    assert!(ordered_across(&up, &up.map(flip)));
}
