//! Unit tests of the f64 chain (a child module: sees its private items).

use super::{
    as_i64, flip_negatives, flip_pays, flip_step, flip_worth, float_order, is_top, raw_i64_chain,
    sort, FloatOrder, Scope,
};
use crate::v2::detectors::special::{spread, SAMPLE};
use crate::v2::pipelines::ravenous::f64_bits;
use crate::v2::testing::*;

/// The order `total_cmp` sees: ascending, descending (both when all equal),
/// or neither.
fn want(v: &[f64]) -> (bool, bool) {
    (
        v.windows(2).all(|p| p[0].total_cmp(&p[1]).is_le()),
        v.windows(2).all(|p| p[0].total_cmp(&p[1]).is_ge()),
    )
}

fn order_of(v: &[f64]) -> FloatOrder {
    let bits: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
    float_order(&bits)
}

/// `float_order` on arrays whose ends have different signs (its callers'
/// condition), against `total_cmp`: sorted, reversed, one key moved at the
/// start, the middle or the end; with repeats, signed zeros, NaNs of both
/// signs, infinities and subnormals; every length around the scan's blocks.
#[test]
fn float_order_matches_total_cmp() {
    let mut r = Rng(97);
    let specials = [
        0.0,
        -0.0,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
        -f64::NAN,
        f64::MIN_POSITIVE / 2.0,
        -f64::MIN_POSITIVE / 2.0,
        1.0,
        -1.0,
    ];
    for n in [2usize, 3, 4, 31, 32, 33, 34, 63, 64, 65, 100, 1000] {
        for mix in 0..3 {
            let mut v: Vec<f64> = (0..n)
                .map(|_| match mix {
                    0 => (r.next() % 1000) as f64 - 500.0,
                    1 => (r.next() % 7) as f64 - 3.0,
                    _ => specials[(r.next() % 10) as usize],
                })
                .collect();
            v[0] = -2.0;
            v[n - 1] = 2.0;
            v.sort_by(|a, b| a.total_cmp(b));
            let mut cases = vec![v.clone(), v.iter().rev().copied().collect()];
            for &(i, j) in [(0, 1), (n / 2, n - 1), (n - 2, n - 1)].iter() {
                for base in [&cases[0].clone(), &cases[1].clone()] {
                    let mut b = base.clone();
                    b.swap(i, j);
                    cases.push(b);
                }
            }
            for c in cases {
                if (c[0].to_bits() ^ c[n - 1].to_bits()) >> 63 == 0 {
                    continue;
                }
                let got = order_of(&c);
                let what = format!("n={} mix={} {:?}", n, mix, &c[..n.min(8)]);
                match want(&c) {
                    (true, _) => assert_eq!(got, FloatOrder::Ascending, "{}", what),
                    (false, true) => assert_eq!(got, FloatOrder::Descending, "{}", what),
                    _ => assert_eq!(got, FloatOrder::Unsorted, "{}", what),
                }
            }
        }
    }
}

/// One run descending as i64 with mixed ends: descending floats when only
/// the last key is negative, unsorted when two are (a positive run, then
/// negatives descending as i64 = ascending floats).
#[test]
fn float_order_single_run() {
    assert_eq!(order_of(&[3.0, 1.0, -0.5]), FloatOrder::Descending);
    assert_eq!(order_of(&[3.0, 1.0, -2.0, -1.0]), FloatOrder::Unsorted);
    assert_eq!(order_of(&[-1.0, 2.0]), FloatOrder::Ascending);
    assert_eq!(order_of(&[2.0, -1.0]), FloatOrder::Descending);
}

/// `raw_i64_chain` and the whole `sort` give the `total_cmp` order (bit for
/// bit: signed zeros and NaN payloads kept) on every size around the
/// network, the head, and the chains' limits, for random, few-valued,
/// ordered and special-valued keys.
#[test]
fn raw_chain_and_sort_total_order() {
    let mut r = Rng(5);
    let specials =
        [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 1e-310, -1e-310];
    for &n in SIZES.iter() {
        for shape in 0..5 {
            let a: Vec<f64> = (0..n)
                .map(|i| match shape {
                    0 => f64::from_bits(r.next()),
                    1 => (r.next() % 5) as f64 - 2.0,
                    2 => i as f64 - (n / 2) as f64,
                    3 => specials[(r.next() % 8) as usize],
                    _ => (r.next() % 100) as f64 * 0.25,
                })
                .collect();
            let mut want = a.clone();
            want.sort_by(|x, y| x.total_cmp(y));
            let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
            let mut got = a.clone();
            raw_i64_chain(f64_bits::bits(&mut got));
            assert_eq!(bits(&got), bits(&want), "raw n={} shape={}", n, shape);
            for start in [a.clone(), want.clone(), want.iter().rev().copied().collect()] {
                let mut got = start;
                sort(&mut got);
                assert_eq!(bits(&got), bits(&want), "sort n={} shape={}", n, shape);
            }
        }
    }
}

/// The rollercoaster of the raw chain (`chain64::cf64`, float digit width):
/// reached from 2^18 keys on x86 with a small cache forced, 327 680 on ARM;
/// spread raw bits (NaNs included), floats of both signs over a few
/// exponents (the top digit concentrated; both signs: the flipped path)
/// and positive ones on one exponent (the raw path), against `total_cmp`,
/// bit for bit.
#[test]
fn raw_chain_rollercoaster_total_order() {
    let _cache = ForcedCache::new(16 << 10);
    let mut r = Rng(9);
    let n = 330_000;
    for shape in 0..3 {
        let a: Vec<f64> = (0..n)
            .map(|_| {
                let m = (r.next() >> 11) as f64 / (1u64 << 53) as f64;
                match shape {
                    0 => f64::from_bits(r.next()),
                    1 => (m - 0.5) * 64.0,
                    _ => 1.0 + m,
                }
            })
            .collect();
        let mut want = a.clone();
        want.sort_by(|x, y| x.total_cmp(y));
        let mut got = a.clone();
        raw_i64_chain(f64_bits::bits(&mut got));
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
        assert!(bits(&got) == bits(&want), "n={} shape={}", n, shape);
    }
}

/// `flip_worth`: one sign in the sample (all non-negative, all negative,
/// -0.0 counted negative) refuses; both signs with half the sample distinct
/// accept, one distinct value fewer refuses (the sample's positions read
/// from `spread` on the indices, so the limit is set on the keys it reads).
#[test]
fn flip_worth_wants_both_signs_and_half_distinct() {
    let n = 10_000;
    let pos: Vec<i64> = (0..n as i64).collect();
    let neg: Vec<i64> = (0..n as i64).map(|i| i64::MIN + i).collect();
    let zeros = vec![(-0.0f64).to_bits() as i64; n];
    assert!(!flip_worth(&pos));
    assert!(!flip_worth(&neg));
    assert!(!flip_worth(&zeros));
    let at = spread(&(0..n).collect::<Vec<usize>>());
    for (distinct, want) in
        [(SAMPLE, true), (SAMPLE / 2, true), (SAMPLE / 2 - 1, false), (2, false)]
    {
        let mut s = vec![0i64; n];
        for (k, &i) in at.iter().enumerate() {
            let v = (k % distinct) as i64;
            s[i] = if v % 2 == 0 { v } else { -v };
        }
        assert_eq!(flip_worth(&s), want, "distinct={}", distinct);
    }
}

/// `flip_negatives` is its own inverse and puts the raw bits, read as i64,
/// in the `total_cmp` order (signed zeros, NaNs of both signs, infinities,
/// subnormals); the flip runs by default.
#[test]
fn flip_negatives_gives_the_total_order() {
    let mut r = Rng(11);
    let specials =
        [0.0, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 1e-310, -1e-310];
    let a: Vec<f64> = (0..5000)
        .map(|i| if i % 7 == 0 { specials[i % 8] } else { f64::from_bits(r.next()) })
        .collect();
    let raw: Vec<i64> = a.iter().map(|x| x.to_bits() as i64).collect();
    let mut s = raw.clone();
    flip_negatives(&mut s);
    let mut back = s.clone();
    flip_negatives(&mut back);
    assert_eq!(back, raw);
    let mut by_flip: Vec<usize> = (0..a.len()).collect();
    by_flip.sort_by_key(|&i| (s[i], i));
    let mut by_cmp: Vec<usize> = (0..a.len()).collect();
    by_cmp.sort_by(|&i, &j| a[i].total_cmp(&a[j]).then(i.cmp(&j)));
    assert_eq!(by_flip, by_cmp);
    let small_pages = !crate::v2::cache::large_pages();
    assert_eq!(flip_pays(), cfg!(target_arch = "aarch64") && small_pages);
}

/// Raw bits of `v`, and of `v` sorted by `total_cmp`.
fn bits_and_sorted(v: &[f64]) -> (Vec<u64>, Vec<u64>) {
    let mut want = v.to_vec();
    want.sort_by(|x, y| x.total_cmp(y));
    (v.iter().map(|x| x.to_bits()).collect(), want.iter().map(|x| x.to_bits()).collect())
}

/// Spread finite floats of both signs, never zero.
fn spread_floats(r: &mut Rng, n: usize) -> Vec<f64> {
    (0..n).map(|_| ((r.next() >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 1e6 + 0.25).collect()
}

/// `zeros_aside`: from 64 keys to `ZEROS_ASIDE_MAX - 1`, at least 8 zeros of
/// both signs at the 64 sample positions set them aside and sort the rest
/// (total order, bit for bit, a NaN and an extra zero elsewhere included);
/// 7 sample zeros, zeros of one sign, or a size out of the band refuse and
/// leave the keys untouched.
#[test]
fn zeros_aside_needs_both_signs_in_the_sample() {
    use super::hook::zeros_aside;
    let mut r = Rng(21);
    let case = |r: &mut Rng, n: usize, neg: usize, pos: usize| {
        let mut v = spread_floats(r, n);
        v[n / 3] = f64::NAN;
        v[n / 2 + 1] = -0.0;
        let step = n / 64;
        for i in 0..neg {
            v[i * step] = -0.0;
        }
        for i in neg..neg + pos {
            v[i * step] = 0.0;
        }
        v
    };
    for n in [64, 65, 1000, 4095] {
        let v = case(&mut r, n, 4, 4);
        let (mut got, want) = bits_and_sorted(&v);
        assert!(zeros_aside(&mut got), "n={}", n);
        assert_eq!(got, want, "n={}", n);
    }
    for (n, neg, pos) in [(1000, 3, 4), (1000, 0, 8), (1000, 8, 0), (63, 4, 4), (4096, 4, 4)] {
        let mut v = case(&mut r, n.max(64), neg, pos);
        v.truncate(n);
        let (mut got, _) = bits_and_sorted(&v);
        let before = got.clone();
        assert!(!zeros_aside(&mut got), "n={} neg={} pos={}", n, neg, pos);
        assert_eq!(got, before);
    }
}

/// Floats of both signs with 8-bit mantissas over 4 binades: each side spans
/// about 10 bits once the constant low bits are dropped.
fn narrow_both_signs(r: &mut Rng, n: usize) -> Vec<f64> {
    (0..n)
        .map(|_| {
            let x = r.next();
            let m = 1.0 + (x & 255) as f64 / 256.0;
            let v = m * (1u64 << ((x >> 8) & 3)) as f64;
            if x >> 63 == 1 {
                -v
            } else {
                v
            }
        })
        .collect()
}

/// The split by sign: from `MIN_KEYS` (65 536) keys, narrow sides of both
/// signs are split and sorted (total order); one key fewer, wide keys or one
/// sign refuse untouched; a sample that sees narrow sides on keys that are
/// wide elsewhere still sorts (the exact statistics refuse, the partitioned
/// keys are sorted whole).
#[test]
fn split_by_sign_takes_narrow_sides_only() {
    use super::split::{self, sign_stats};
    let mut r = Rng(22);
    let n = 1 << 16;
    let (mut got, want) = bits_and_sorted(&narrow_both_signs(&mut r, n));
    assert!(split::sort(&mut got));
    assert_eq!(got, want);
    let (mut short, _) = bits_and_sorted(&narrow_both_signs(&mut r, n - 1));
    let before = short.clone();
    assert!(!split::sort(&mut short));
    assert_eq!(short, before);
    let (mut wide, _) = bits_and_sorted(&spread_floats(&mut r, n));
    let before = wide.clone();
    assert!(!split::sort(&mut wide));
    assert_eq!(wide, before);
    let pos: Vec<f64> = narrow_both_signs(&mut r, n).iter().map(|x| x.abs()).collect();
    let (mut one, _) = bits_and_sorted(&pos);
    let before = one.clone();
    assert!(!split::sort(&mut one));
    assert_eq!(one, before);
    // Narrow at the sample positions, wide elsewhere.
    let mut v = spread_floats(&mut r, n);
    let narrow = narrow_both_signs(&mut r, 64);
    for i in 0..64 {
        v[i * (n / 64)] = narrow[i];
    }
    let (mut got, want) = bits_and_sorted(&v);
    assert!(split::sort(&mut got));
    assert_eq!(got, want);
    // The statistics: one sign, or both signs within 16 bits as a whole,
    // refuse.
    assert!(!sign_stats([1u64, 2, 3].iter().copied()).narrow_sides());
    assert!(!sign_stats([1u64 << 63, 0].iter().copied()).narrow_sides());
}

/// `flip_step`: below the chain's rollercoaster size it refuses untouched;
/// at 330 000 keys of both signs (small cache forced) it flips where the
/// flip pays (ARM, 4 KiB pages) and leaves the keys in the total order.
#[test]
fn flip_step_where_it_pays() {
    use crate::v2::pipelines::devour::chain64::cf64;
    let _cache = ForcedCache::new(16 << 10);
    let mut r = Rng(23);
    let short = spread_floats(&mut r, cf64::roller_from() - 1);
    let (mut b, _) = bits_and_sorted(&short);
    let before = b.clone();
    assert!(!flip_step(as_i64(&mut b)));
    assert_eq!(b, before);
    let (mut b, want) = bits_and_sorted(&spread_floats(&mut r, 330_000));
    let before = b.clone();
    let flipped = flip_step(as_i64(&mut b));
    assert_eq!(flipped, flip_pays());
    assert_eq!(b, if flipped { want } else { before });
}

/// `Scope`: the float steps see the slice handed to the chain only, a nested
/// scope (flipped keys: none) hides it, and leaving restores the caller's
/// state; `float_steps` refuses a part of the top slice.
#[test]
fn scope_marks_the_top_slice_only() {
    use super::hook::float_steps;
    let mut a = vec![1i64; 100];
    assert!(!is_top(&a));
    {
        let _outer = Scope::enter(Some(&a));
        assert!(is_top(&a));
        assert!(!is_top(&a[..50]));
        {
            let _inner = Scope::enter(None);
            assert!(!is_top(&a));
        }
        assert!(is_top(&a));
        assert!(!float_steps(&mut a[..50]));
    }
    assert!(!is_top(&a));
}

/// The float profile: the ARM rollercoaster threshold by page size; the
/// whole sort keeps the total order on a grid of both signs from the flip's
/// size (the grid is counted before any flip) and on signed zeros around
/// the zeros' band.
#[test]
fn profile_and_float_steps_end_to_end() {
    use super::profile::roller_from_arm;
    let large = crate::v2::cache::large_pages();
    assert_eq!(roller_from_arm(), if large { 5 << 16 } else { 1 << 17 });
    let _cache = ForcedCache::new(16 << 10);
    let mut r = Rng(24);
    let grid: Vec<f64> = (0..330_000).map(|_| ((r.next() % 256) as f64 - 128.0) * 0.25).collect();
    let zeros = |n: usize, r: &mut Rng| -> Vec<f64> {
        (0..n).map(|_| [0.0, -0.0, 1.5, -2.5][(r.next() % 4) as usize]).collect()
    };
    let cases =
        [grid, zeros(63, &mut r), zeros(64, &mut r), zeros(4095, &mut r), zeros(4096, &mut r)];
    for v in cases {
        let (_, want) = bits_and_sorted(&v);
        let mut got = v.clone();
        sort(&mut got);
        let got: Vec<u64> = got.iter().map(|x| x.to_bits()).collect();
        assert_eq!(got, want, "n={}", v.len());
    }
}

/// The f64 profile declines repeated keys in the separate small sort (the
/// integers' does not); every route it opens sorts in the total order, on
/// each side of the separate band's limits and of `REPEATED_STD_MAX`: few
/// values of both signs (the few count), one value on 9 keys of 10 (the
/// dominant value), a skewed draw with a tail (the detectors give up, then
/// the engine), and distinct keys whose DLSD sample alone repeats (declined
/// for nothing).
#[test]
fn repeats_declined_routes_sort() {
    use super::profile::repeats_declined;
    use crate::v2::pipelines::devour::profile64::int64;
    assert!(repeats_declined());
    assert!(!int64::repeats_declined());
    let mut r = Rng(31);
    for n in [151, 511, 512, 1023, 1024, 1025, 2047, 2048, 2049, 2999, 3000, 3001] {
        let values: Vec<f64> = spread_floats(&mut r, 16);
        let few: Vec<f64> = (0..n).map(|_| values[(r.next() % 16) as usize]).collect();
        let dominant: Vec<f64> =
            (0..n).map(|i| if i % 10 == 0 { values[i % 16] * i as f64 } else { -3.5 }).collect();
        let skewed: Vec<f64> = (0..n)
            .map(|i| if r.next().is_multiple_of(4) { values[0] } else { i as f64 * -1.25 + 0.5 })
            .collect();
        let planted: Vec<f64> = crate::adversarial::engine_sample_repeats(n, 64, 9)[0]
            .1
            .iter()
            .map(|&x| f64::from_bits(x as u64))
            .collect();
        let cases =
            [("few", few), ("dominant", dominant), ("skewed", skewed), ("planted", planted)];
        for (name, v) in cases {
            let (_, want) = bits_and_sorted(&v);
            let mut got = v.clone();
            sort(&mut got);
            let got: Vec<u64> = got.iter().map(|x| x.to_bits()).collect();
            assert_eq!(got, want, "{} n={}", name, n);
        }
    }
}

/// The hook's `integers` (private, reached through `float_steps` on the top
/// slice; below the split's 65 536 keys, without both signs of zero and off
/// ARM's flip sizes, the only float step that can fire): from `DETECT_MIN`
/// (128 refused, 129 and 130 taken) and around the validation blocks (64,
/// then 1024: 1087, 1088, 1089), integer-valued keys over 256 integers
/// (across zero) and power-of-two grids over 256 points are sorted in the
/// total order, bit for bit, as is a constant array (-0.0 or 3.5); one key
/// breaking the case (a 257th integer or grid point, a half, -0.0, a NaN)
/// at a sampled position, a block's first or last key or the last key
/// refuses, with the keys untouched.
#[test]
fn integers_through_float_steps() {
    use super::hook::float_steps;
    let mut r = Rng(43);
    let run = |v: &[f64]| -> (bool, Vec<u64>) {
        let mut s: Vec<i64> = v.iter().map(|x| x.to_bits() as i64).collect();
        let _scope = Scope::enter(Some(&s[..]));
        let ok = float_steps(&mut s);
        (ok, s.iter().map(|&x| x as u64).collect())
    };
    let check = |v: &[f64], take: bool, what: &str| {
        let (bits, want) = bits_and_sorted(v);
        let (ok, got) = run(v);
        assert_eq!(ok, take, "{} n={}", what, v.len());
        assert!(got == if ok { want } else { bits }, "{} n={}", what, v.len());
    };
    for n in [128usize, 129, 130, 1000, 1087, 1088, 1089, 5000, 65_535] {
        let detect = n >= 129;
        let span = |r: &mut Rng, lo: f64, step: f64| -> Vec<f64> {
            let mut v: Vec<f64> = (0..n).map(|_| lo + (r.next() % 256) as f64 * step).collect();
            v[n / 3] = lo;
            v[2 * n / 3] = lo + 255.0 * step;
            v
        };
        let ints = span(&mut r, -100.0, 1.0);
        let grid = span(&mut r, -3.0, 0.25);
        check(&ints, detect, "integers");
        check(&grid, detect, "grid");
        check(&vec![-0.0; n], detect, "constant -0.0");
        check(&vec![3.5; n], detect, "constant 3.5");
        let spots = [0, 15, 63, 64, 1087, 1088, n / 2, n - 1];
        let breakers = [
            (&ints, 156.0, "257th integer"),
            (&ints, 0.5, "a half"),
            (&ints, -0.0, "-0.0"),
            (&ints, f64::NAN, "NaN"),
            (&grid, 61.0, "257th point"),
        ];
        for &at in spots.iter().filter(|&&at| at < n) {
            for &(base, x, what) in breakers.iter() {
                let mut v = base.clone();
                v[at] = x;
                check(&v, false, &format!("{} at {}", what, at));
            }
        }
    }
}
