//! Unit tests of `v2/engines/merge/mod.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// A key and its first position: compared by the key only, so that the
/// stability shows.
#[derive(Clone, Copy, Debug)]
struct Rec {
    key: u32,
    pos: u32,
}

impl PartialEq for Rec {
    fn eq(&self, o: &Rec) -> bool { self.key == o.key }
}

impl PartialOrd for Rec {
    fn partial_cmp(&self, o: &Rec) -> Option<std::cmp::Ordering> { self.key.partial_cmp(&o.key) }
}

/// Cuts `0..n` into `runs` segments at random places (empty ones kept
/// out): the separators.
fn cuts(n: usize, runs: usize, r: &mut Rng) -> Vec<usize> {
    let mut s: Vec<usize> = (1..runs).map(|_| (r.next() % (n as u64 + 1)) as usize).collect();
    s.push(0);
    s.push(n);
    s.sort_unstable();
    s.dedup();
    s
}

/// Runs (sorted stably), merged: the stable sort of the whole, at every
/// size (in place and ping-pong) and number of runs (2 to 64).
#[test]
fn stable_merges() {
    let mut r = Rng(11);
    for &n in SIZES.iter().chain(LARGE.iter()) {
        for &runs in [2usize, 3, 4, 5, 8, 64].iter() {
            for &distinct in [4u64, 1 << 32].iter() {
                let mut a: Vec<Rec> = (0..n as u32)
                    .map(|pos| Rec { key: (r.next() % distinct) as u32, pos })
                    .collect();
                let mut separators = cuts(n, runs, &mut r);
                for w in separators.windows(2) {
                    a[w[0]..w[1]].sort_by_key(|x| x.key);
                }
                let mut expected = a.clone();
                expected.sort_by_key(|x| x.key);
                merge_runs(&mut a, &mut separators);
                let same = a.iter().zip(&expected).all(|(x, y)| x.key == y.key && x.pos == y.pos);
                assert!(same, "n={} runs={} distinct={}: not the stable order", n, runs, distinct);
            }
        }
    }
}

/// The SIMD merges of every key type they take: sorted runs merged into
/// the sorted array (floats in their total order, without NaN: the
/// float chains set them aside first, and the f64 keys take the scalar
/// merge, which compares with `<`).
macro_rules! simd_case {
    ($t:ty, $from:expr, $key:expr) => {{
        let mut r = Rng(13);
        for &n in SIZES.iter().chain(LARGE.iter()) {
            for &runs in [2usize, 3, 7, 64].iter() {
                let mut a: Vec<$t> = (0..n).map(|_| $from(r.next())).collect();
                let mut separators = cuts(n, runs, &mut r);
                for w in separators.windows(2) {
                    a[w[0]..w[1]].sort_unstable_by_key(|&x| $key(x));
                }
                let mut expected = a.clone();
                expected.sort_unstable_by_key(|&x| $key(x));
                merge_runs_simd(&mut a, &mut separators);
                let same = a.iter().zip(&expected).all(|(&x, &y)| $key(x) == $key(y));
                assert!(same, "{} n={} runs={}", stringify!($t), n, runs);
            }
        }
    }};
}

#[test]
fn simd_merges() {
    simd_case!(u32, |x| x as u32, |x: u32| x);
    simd_case!(i32, |x| x as i32, |x: i32| x);
    let f32_of = |x: u64| Some(f32::from_bits(x as u32)).filter(|v| !v.is_nan()).unwrap_or(1.5);
    let f64_of = |x: u64| Some(f64::from_bits(x)).filter(|v| !v.is_nan()).unwrap_or(1.5);
    simd_case!(f32, f32_of, |x: f32| float_key_32(x.to_bits()));
    simd_case!(u64, |x| x, |x: u64| x);
    simd_case!(i64, |x| x as i64, |x: i64| x);
    simd_case!(f64, f64_of, |x: f64| float_key_64(x.to_bits()));
}

/// The merge probes on their three cases: runs one after the other
/// (predictable, not dense), runs strictly alternating (periodic:
/// predictable and dense), random runs (unpredictable).
#[test]
fn merge_probes() {
    use predictable::{dense_merge, predictable_merge, predictable_pair};
    let n = 1000u32;
    let apart: Vec<u32> = (0..n).collect();
    let alternate: Vec<u32> =
        (0..n / 2).map(|i| 2 * i).chain((0..n / 2).map(|i| 2 * i + 1)).collect();
    let mut r = Rng(17);
    let mut random: Vec<u32> = (0..n).map(|_| r.next() as u32).collect();
    let mid = (n / 2) as usize;
    random[..mid].sort_unstable();
    random[mid..].sort_unstable();
    assert!(predictable_merge(&apart, mid) && !dense_merge(&apart, mid));
    assert!(predictable_merge(&alternate, mid) && dense_merge(&alternate, mid));
    assert!(!predictable_merge(&random, mid));
    assert!(predictable_pair(&apart[..mid], &apart[mid..]));
    assert!(!predictable_pair(&random[..mid], &random[mid..]));
}

/// The gap merge called directly (the chains take it for a lone balanced
/// merge beyond the cache only, which a test machine with a large L2 never
/// reaches): two sorted runs, every split from skewed to balanced, few and
/// many distinct keys, both ends shorter than `gap::SMALL` and longer.
#[test]
fn gap_merges() {
    let mut r = Rng(17);
    for &n in [2usize, 63, 64, 65, 129, 1000, 4097, 40_000].iter() {
        for &m in [1, n / 8, n / 2 - 1, n / 2, n / 2 + 1, n - n / 8, n - 1].iter() {
            if m == 0 || m >= n {
                continue;
            }
            for &distinct in [4u64, 1 << 32].iter() {
                let mut a: Vec<Rec> = (0..n as u32)
                    .map(|pos| Rec { key: (r.next() % distinct) as u32, pos })
                    .collect();
                a[..m].sort_by_key(|x| x.key);
                a[m..].sort_by_key(|x| x.key);
                let mut expected = a.clone();
                expected.sort_by_key(|x| x.key);
                let mut buf = Vec::new();
                gap::merge_two_gap(&mut a, m, &mut buf);
                let same = a.iter().zip(&expected).all(|(x, y)| x.key == y.key && x.pos == y.pos);
                assert!(same, "n={} m={} distinct={}: not the stable order", n, m, distinct);
            }
        }
    }
}

/// The vector merge's key types, by `TypeId`: the six key types only, a
/// type of the same layout (a newtype of u32) or another width never.
#[test]
fn simd_flip_by_type() {
    #[derive(Clone, Copy)]
    #[allow(dead_code)]
    struct U32(u32);
    assert_eq!(simd_flip::<u32>(), Some((32, 0)));
    assert_eq!(simd_flip::<i32>(), Some((32, 1)));
    assert_eq!(simd_flip::<f32>(), Some((32, 2)));
    let w64 = simd::available64();
    assert_eq!(simd_flip::<u64>(), if w64 { Some((64, 0)) } else { None });
    assert_eq!(simd_flip::<i64>(), if w64 { Some((64, 1)) } else { None });
    assert_eq!(simd_flip::<f64>(), if w64 && SIMD_F64 { Some((64, 2)) } else { None });
    assert_eq!(simd_flip::<U32>(), None);
    assert_eq!(simd_flip::<u16>(), None);
    assert_eq!(simd_flip::<u128>(), None);
    assert_eq!(simd_flip::<(u32, u32)>(), None);
}

/// The vector merge of two runs of 600 keys (four streams from 1024 keys),
/// small enough for Miri: every stream writes through one pointer to the
/// destination (a reborrow between them was UB under Stacked Borrows).
#[test]
fn miri_merge_four_streams() {
    let mut r = Rng(103);
    for (l, rr) in [(600usize, 600usize), (520, 700), (1000, 30)] {
        let mut left: Vec<u32> = (0..l).map(|_| r.next() as u32).collect();
        let mut right: Vec<u32> = (0..rr).map(|_| r.next() as u32).collect();
        left.sort_unstable();
        right.sort_unstable();
        let mut a = left.clone();
        a.extend(&right);
        let mut want = a.clone();
        want.sort_unstable();
        let mut separators = vec![0, l, l + rr];
        merge_runs_simd(&mut a, &mut separators);
        assert!(a == want, "{} + {}", l, rr);
    }
}

/// `kway::skewed`: a short run under a quarter of the merge, without
/// wrapping on a 32-bit usize (4 x 2^30 = 2^32: a balanced merge of 2^31
/// one-byte keys looked skewed there, and panicked under overflow checks).
#[test]
fn skewed_does_not_wrap_on_32_bits() {
    use super::kway::kernel::skewed;
    assert!(skewed(1, 5));
    assert!(!skewed(1, 4));
    assert!(!skewed(1 << 30, (1 << 31) - 1));
}

/// The vector rule of 64-bit keys starts where the radix buffer comes as
/// fresh pages (`FRESH_BUFFER / 8` keys); 32-bit keys take it at every size
/// (where the vector merge exists).
#[test]
fn simd_rule_from_fresh_pages() {
    let min = crate::cache::FRESH_BUFFER / 8;
    if simd_applies::<u64>() {
        assert!(!simd_rule_applies::<u64>(min - 1) && simd_rule_applies::<u64>(min));
        assert!(!simd_rule_applies::<i64>(min - 1) && simd_rule_applies::<i64>(min));
    }
    if simd_applies::<u32>() {
        assert!(simd_rule_applies::<u32>(64) && simd_rule_applies::<i32>(min - 1));
    }
}

/// The run merges of 64-bit keys (the k-way merge) at the sizes the rule
/// sends them: sorted runs, few and many runs and distinct keys, around
/// `FRESH_BUFFER / 8` keys; one round leaves the separators [0, n].
#[test]
fn simd_merges_of_64_bit_runs() {
    let mut r = Rng(23);
    let min = crate::cache::FRESH_BUFFER / 8;
    for &n in [min - 1, min, min + 1, 3 * min].iter() {
        for &runs in [2usize, 8, 64].iter() {
            for &distinct in [4u64, u64::MAX].iter() {
                let mut a: Vec<u64> = (0..n).map(|_| r.next() % distinct).collect();
                let mut separators = cuts(n, runs, &mut r);
                for w in separators.windows(2) {
                    a[w[0]..w[1]].sort_unstable();
                }
                let mut expected = a.clone();
                expected.sort_unstable();
                let signed: Vec<i64> = a.iter().map(|&x| x as i64).collect();
                let mut s_sep = separators.clone();
                merge_runs_simd(&mut a, &mut separators);
                assert!(a == expected, "u64 n={} runs={} distinct={}", n, runs, distinct);
                assert_eq!(separators, vec![0, n]);
                // The same keys as i64: each run sorted in the signed order.
                let mut s = signed;
                for w in s_sep.windows(2) {
                    s[w[0]..w[1]].sort_unstable();
                }
                let mut s_expected = s.clone();
                s_expected.sort_unstable();
                merge_runs_simd(&mut s, &mut s_sep);
                assert!(s == s_expected, "i64 n={} runs={}", n, runs);
            }
        }
    }
}

/// The one balanced merge of two runs around `FRESH_BUFFER` bytes, in the
/// cache (where it leaves the two-ended merge for the gap merge): the
/// stable order, every split from a quarter to the middle.
#[test]
fn one_merge_around_fresh_pages() {
    let mut r = Rng(29);
    let at = crate::cache::FRESH_BUFFER / std::mem::size_of::<Rec>();
    for &n in [at - 1, at, at + 1].iter() {
        for &m in [n / 4, n / 3, n / 2].iter() {
            for &distinct in [4u64, 1 << 32].iter() {
                let mut a: Vec<Rec> = (0..n as u32)
                    .map(|pos| Rec { key: (r.next() % distinct) as u32, pos })
                    .collect();
                a[..m].sort_by_key(|x| x.key);
                a[m..].sort_by_key(|x| x.key);
                let mut expected = a.clone();
                expected.sort_by_key(|x| x.key);
                let mut copy = Vec::new();
                two_way::merge_in_place(&mut a, &mut copy, 0, m, n, true);
                let same = a.iter().zip(&expected).all(|(x, y)| x.key == y.key && x.pos == y.pos);
                assert!(same, "n={} m={} distinct={}: not the stable order", n, m, distinct);
            }
        }
    }
}

/// A run of `len` keys of one parity (`odd`) spread from `2 + odd` to
/// `2 * span + odd`, repeats kept, numbered from `first`: two such runs of
/// different parity overlap end to end, so no merge trims them.
fn spread_run(len: usize, span: u32, odd: bool, first: u32) -> Vec<Rec> {
    (0..len)
        .map(|i| {
            let step = (i as u64 * (span as u64 - 1) / (len as u64 - 1).max(1)) as u32;
            Rec { key: 2 + 2 * step + odd as u32, pos: first + i as u32 }
        })
        .collect()
}

/// The balanced / skewed switch of the merges (the shorter run at a quarter
/// of the merge or just under), both runs untrimmed, the shorter on either
/// side: `merge_out` and `two_way::merge_in_place` give the stable order on
/// both sides of the switch.
#[test]
fn merges_at_the_quarter() {
    for &k in [16usize, 64, 257].iter() {
        for &(short, long) in [(k, 3 * k), (k - 1, 3 * k + 1)].iter() {
            for &short_first in [true, false].iter() {
                let (l, r) = if short_first { (short, long) } else { (long, short) };
                // merge_out: `a` even keys, `b` odd keys.
                let a = spread_run(l, 1000, false, 0);
                let b = spread_run(r, 1000, true, l as u32);
                let mut expected: Vec<Rec> = a.iter().chain(b.iter()).copied().collect();
                expected.sort_by_key(|x| x.key);
                let mut dst = vec![Rec { key: 0, pos: 0 }; l + r];
                merge_out(&a, &b, &mut dst);
                let same = dst.iter().zip(&expected).all(|(x, y)| x.key == y.key && x.pos == y.pos);
                assert!(same, "merge_out {} + {}: not the stable order", l, r);
                // merge_in_place: the left run odd (from 3), the right even.
                let mut arr = spread_run(l, 1000, true, 0);
                arr.extend(spread_run(r, 1000, false, l as u32));
                let mut expected = arr.clone();
                expected.sort_by_key(|x| x.key);
                let mut copy = Vec::new();
                two_way::merge_in_place(&mut arr, &mut copy, 0, l, l + r, true);
                let same = arr.iter().zip(&expected).all(|(x, y)| x.key == y.key && x.pos == y.pos);
                assert!(same, "merge_in_place {} + {}: not the stable order", l, r);
            }
        }
    }
}

/// `merge_asc_desc`: an ascending run and a descending one at most as long
/// (half and half, a quarter, one key, none), repeated keys, i64 around
/// zero: the keys sorted, the same multiset.
#[test]
fn merge_asc_desc_sorts_without_reversing_first() {
    let mut r = Rng(37);
    for &(n, short) in
        &[(10usize, 5usize), (1000, 500), (1000, 250), (999, 1), (100, 0), (4097, 2048)]
    {
        for few in [false, true] {
            let draw = |r: &mut Rng| if few { (r.next() % 7) as i64 - 3 } else { r.next() as i64 };
            let mut left: Vec<i64> = (0..n - short).map(|_| draw(&mut r)).collect();
            let mut right: Vec<i64> = (0..short).map(|_| draw(&mut r)).collect();
            left.sort_unstable();
            right.sort_unstable_by(|a, b| b.cmp(a));
            let mut a = left.clone();
            a.extend(&right);
            let mut want = a.clone();
            want.sort_unstable();
            merge_asc_desc(&mut a, n - short);
            assert!(a == want, "n={} short={} few={}", n, short, few);
        }
    }
}

/// `merge_asc_desc` refuses a descending run longer than the ascending one.
#[test]
#[should_panic(expected = "the descending run is the longer")]
fn merge_asc_desc_needs_the_shorter_descending() {
    let mut a = vec![1u64, 9, 8, 7];
    merge_asc_desc(&mut a, 1);
}

/// `merge_two`: two sorted runs merged as `merge_runs` with the separators
/// `[0, m, n]` does (stable), a run of one key on either side, an empty run,
/// and beyond the cache (a forced small cache: the k-way merge).
#[test]
fn merge_two_as_merge_runs() {
    let mut r = Rng(61);
    for &(n, m) in
        &[(500usize, 499usize), (500, 1), (1000, 500), (1000, 0), (1000, 1000), (6000, 4000)]
    {
        let mut left: Vec<Rec> =
            (0..m).map(|i| Rec { key: (r.next() % 50) as u32, pos: i as u32 }).collect();
        let mut right: Vec<Rec> =
            (m..n).map(|i| Rec { key: (r.next() % 50) as u32, pos: i as u32 }).collect();
        left.sort_by_key(|x| x.key);
        right.sort_by_key(|x| x.key);
        let mut a = left.clone();
        a.extend(&right);
        let mut want = a.clone();
        merge_runs(&mut want, &mut vec![0, m, n]);
        let mut got = a.clone();
        merge_two(&mut got, m);
        assert!(
            got.iter().zip(&want).all(|(x, y)| x.key == y.key && x.pos == y.pos),
            "n={} m={}",
            n,
            m
        );
        let _cache = crate::testing::ForcedCache::new(16 << 10);
        let mut got = a.clone();
        merge_two(&mut got, m);
        assert!(got.windows(2).all(|w| w[0].key <= w[1].key), "small cache n={} m={}", n, m);
    }
}

/// `short_tail`: from one key up to `INSERT_MAX` keys after the prefix,
/// never an empty tail nor a longer one.
#[test]
fn short_tail_bounds() {
    for n in [1usize, 16, 17, 100, 1 << 20] {
        assert!(!short_tail(n, n), "n={}", n);
        assert!(short_tail(n, n - 1), "n={}", n);
        if n >= INSERT_MAX {
            assert!(short_tail(n, n - INSERT_MAX), "n={}", n);
        }
        if n > INSERT_MAX {
            assert!(!short_tail(n, n - INSERT_MAX - 1), "n={}", n);
        }
    }
}

/// `insert_tail` and `merge_tail`: a sorted prefix and a tail (sorted or
/// not for `insert_tail`; sorted for `merge_tail`) of 1 to `INSERT_MAX`
/// keys, and longer tails for `merge_tail`, ties and keys below and above
/// the whole prefix; the std order, nothing lost.
#[test]
fn insert_and_merge_tail() {
    let mut r = Rng(79);
    for n in [17usize, 64, 1000, 70_000] {
        let mut a: Vec<u32> = (0..n).map(|_| (r.next() % 1000) as u32).collect();
        for t in [1, 2, INSERT_MAX - 1, INSERT_MAX, INSERT_MAX + 1, n / 3] {
            if t >= n {
                continue;
            }
            let p = n - t;
            a[..p].sort_unstable();
            for x in a[p..].iter_mut() {
                *x = (r.next() % 1200) as u32;
            }
            a[n - 1] = if t % 2 == 0 { 0 } else { 2000 };
            let mut want = a.clone();
            want.sort_unstable();
            if short_tail(n, p) {
                let mut got = a.clone();
                insert_tail(&mut got, p);
                assert_eq!(got, want, "insert n={} t={}", n, t);
            }
            let mut got = a.clone();
            got[p..].sort_unstable();
            merge_tail(&mut got, p);
            assert_eq!(got, want, "merge n={} t={}", n, t);
        }
    }
}

/// `merge_runs` on 3000 random arrays of sorted runs (tiny runs, runs of 200 keys, few and
/// many values, a sorted array with one moved key): the result of a stable sort, equal
/// keys in their order (kept from the tests that compared it with the 1.x k-way merge).
#[test]
fn merge_runs_as_a_stable_sort() {
    #[derive(Clone, Copy, Debug)]
    struct S {
        k: u32,
        id: u32,
    }
    impl PartialEq for S {
        fn eq(&self, o: &Self) -> bool { self.k == o.k }
    }
    impl PartialOrd for S {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { self.k.partial_cmp(&o.k) }
    }

    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    for case in 0..3000 {
        let n = 2 + (next() % 400) as usize;
        let range = [2u64, 10, 1000, 1 << 30][case % 4];
        // Random run boundaries, including tiny runs (insert path).
        let mut seps = vec![0usize];
        while *seps.last().unwrap() < n {
            let len = match next() % 4 {
                0 => 1 + (next() % 3) as usize,
                1 => 1 + (next() % 20) as usize,
                _ => 1 + (next() % 200) as usize,
            };
            seps.push((seps.last().unwrap() + len).min(n));
        }
        let mut arr: Vec<S> =
            (0..n).map(|i| S { k: (next() % range) as u32, id: i as u32 }).collect();
        for w in seps.windows(2) {
            arr[w[0]..w[1]].sort_by_key(|a| a.k);
        }
        // Special shapes: sorted + moved element (Front / Middle).
        if case % 10 == 0 {
            arr = (0..n).map(|i| S { k: i as u32, id: i as u32 }).collect();
            arr[n - 1].k = [0u32, (n / 2) as u32][case % 20 / 10];
            seps = vec![0, n - 1, n];
        }
        let mut a = arr.clone();
        let mut b = arr.clone();
        a.sort_by_key(|s| s.k);
        merge_runs(&mut b, &mut seps.clone());
        let ka: Vec<(u32, u32)> = a.iter().map(|s| (s.k, s.id)).collect();
        let kb: Vec<(u32, u32)> = b.iter().map(|s| (s.k, s.id)).collect();
        assert!(ka == kb, "case {} n {} seps {:?}", case, n, seps);
    }
}

/// Verifies `kway::hybrid`, `gap::merge_two_gap`, `gap::merge_asc_desc`, and
/// public `voracious_sort` across the AVX2 merge dispatch thresholds (`n` from
/// 512 through out-of-cache sizes) on `u64`, `i64`, `u32`, `i32`, and `f64`,
/// including duplicates, extremes, and multi-run inputs.
#[test]
fn avx2_kway_and_gap_merge_parity() {
    use crate::Voracious;
    let mut r = Rng(2027);

    // kway::hybrid and gap::merge_two_gap on u64, i64, u32, i32 (random & duplicates).
    for &n in &[512usize, 1025, 4097, 20_000] {
        for &distinct in &[5u64, u64::MAX] {
            let mut u64_a: Vec<u64> = (0..n).map(|_| r.next() % distinct).collect();
            let mut sep = cuts(n, 8, &mut r);
            for w in sep.windows(2) {
                u64_a[w[0]..w[1]].sort_unstable();
            }
            let mut want = u64_a.clone();
            want.sort_unstable();
            let mut got = u64_a.clone();
            kway::hybrid(&mut got, &sep, &mut Vec::new());
            assert_eq!(got, want, "kway u64 n={} distinct={}", n, distinct);

            let mut got_pub = u64_a;
            got_pub.voracious().sort();
            assert_eq!(got_pub, want, "voracious_sort u64 runs n={}", n);

            let mut i64_a: Vec<i64> = (0..n)
                .map(|_| if distinct == 5 { (r.next() % 5) as i64 - 2 } else { r.next() as i64 })
                .collect();
            for w in sep.windows(2) {
                i64_a[w[0]..w[1]].sort_unstable();
            }
            let mut want_i = i64_a.clone();
            want_i.sort_unstable();
            let mut got_i = i64_a.clone();
            kway::hybrid(&mut got_i, &sep, &mut Vec::new());
            assert_eq!(got_i, want_i, "kway i64 n={}", n);
            i64_a.voracious().sort();
            assert_eq!(i64_a, want_i, "voracious_sort i64 runs n={}", n);

            let mut u32_a: Vec<u32> = (0..n).map(|_| (r.next() % distinct) as u32).collect();
            let mid = n / 2;
            u32_a[..mid].sort_unstable();
            u32_a[mid..].sort_unstable();
            let mut want32 = u32_a.clone();
            want32.sort_unstable();
            let mut got32 = u32_a.clone();
            gap::merge_two_gap(&mut got32, mid, &mut Vec::new());
            assert_eq!(got32, want32, "gap u32 n={}", n);
            let mut got32_k = u32_a.clone();
            kway::hybrid(&mut got32_k, &[0, mid, n], &mut Vec::new());
            assert_eq!(got32_k, want32, "kway u32 n={}", n);
            u32_a.voracious().sort();
            assert_eq!(u32_a, want32, "voracious_sort u32 runs n={}", n);

            let mut i32_a: Vec<i32> = (0..n).map(|_| r.next() as i32).collect();
            i32_a[..mid].sort_unstable();
            i32_a[mid..].sort_unstable();
            let mut want_i32 = i32_a.clone();
            want_i32.sort_unstable();
            let mut got_i32 = i32_a.clone();
            gap::merge_two_gap(&mut got_i32, mid, &mut Vec::new());
            assert_eq!(got_i32, want_i32, "gap i32 n={}", n);
            i32_a.voracious().sort();
            assert_eq!(i32_a, want_i32, "voracious_sort i32 runs n={}", n);

            // Random pipe organ through merge_asc_desc and voracious_sort.
            let mut organ: Vec<u64> = (0..n).map(|_| r.next() % distinct).collect();
            let m = n - n / 2; // m >= n - m as required by merge_asc_desc
            organ[..m].sort_unstable();
            organ[m..].sort_unstable_by(|a, b| b.cmp(a));
            let mut want_o = organ.clone();
            want_o.sort_unstable();
            let mut got_o = organ.clone();
            merge_asc_desc(&mut got_o, m);
            assert_eq!(got_o, want_o, "merge_asc_desc u64 n={}", n);
            organ.voracious().sort();
            assert_eq!(organ, want_o, "voracious_sort organ u64 n={}", n);
            let _ = &mut sep;
        }
    }

    // Out-of-cache public sort on 8 sorted runs of u64, i64, u32, f64.
    let n = 70_000usize;
    let mut u64_runs: Vec<u64> = (0..n).map(|_| r.next()).collect();
    for k in 0..8 {
        let (s, e) = (k * n / 8, (k + 1) * n / 8);
        u64_runs[s..e].sort_unstable();
    }
    let mut want_u64 = u64_runs.clone();
    want_u64.sort_unstable();
    u64_runs.voracious().sort();
    assert_eq!(u64_runs, want_u64, "voracious_sort u64 8 runs 70k");

    let mut f64_runs: Vec<f64> = (0..n)
        .map(|_| {
            let v = f64::from_bits(r.next());
            if v.is_nan() {
                0.0
            } else {
                v
            }
        })
        .collect();
    for k in 0..8 {
        let (s, e) = (k * n / 8, (k + 1) * n / 8);
        f64_runs[s..e].sort_unstable_by(|a, b| a.total_cmp(b));
    }
    let mut want_f64 = f64_runs.clone();
    want_f64.sort_unstable_by(|a, b| a.total_cmp(b));
    f64_runs.voracious().sort();
    assert!(
        f64_runs.iter().zip(&want_f64).all(|(a, b)| a.to_bits() == b.to_bits()),
        "voracious_sort f64 8 runs 70k"
    );
}
