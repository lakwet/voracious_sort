//! Unit tests of the adversarial generators: each builds what it claims
//! (a wrong generator would let the tests pass on the inputs it misses).

use super::*;

#[test]
fn sizes_sorted_and_around_the_limits() {
    let s = sizes(1 << 20);
    assert!(s.windows(2).all(|w| w[0] < w[1]));
    for n in [0, 70, 95, 96, 97, 511, 512, 513, 8191, 8192, 8193] {
        assert!(s.contains(&n), "{}", n);
    }
    assert!(*s.last().unwrap() <= 1 << 20);
}

#[test]
fn spread_position_matches_the_detectors() {
    for n in [1usize, 100, 5000, 1 << 20] {
        for i in 0..64 {
            assert!(spread_position(i, n) < n);
        }
    }
}

/// Every far-key array: the other keys within an eighth of the domain of
/// each other, the far key at half the domain or more from them.
#[test]
fn far_keys_are_far() {
    for width in [8u32, 16, 32, 64, 128] {
        for n in [2usize, 97, 600, 5000] {
            for (name, a) in far_keys(n, width, 7) {
                assert_eq!(a.len(), n);
                let m = mask(width);
                assert!(a.iter().all(|&x| x <= m), "{} width {}", name, width);
                let mut s = a.clone();
                s.sort_unstable();
                // The gap between neighbours (with the wrap from the largest
                // key to the smallest): one of them is an eighth of the
                // domain or more.
                let gaps =
                    s.windows(2).map(|w| w[1] - w[0]).chain([s[0].wrapping_sub(s[n - 1]) & m]);
                assert!(gaps.max().unwrap() >= m / 8, "{} width {} n {}", name, width, n);
            }
        }
    }
}

#[test]
fn top_flags_use_the_top_bits() {
    for width in [8u32, 16, 32, 64, 128] {
        let cases = top_flags(1000, width, 11);
        assert!(cases.iter().all(|(_, a)| a.iter().all(|&x| x <= mask(width))));
        assert!(cases[3].1.iter().any(|&x| x >> (width - 3) == 7));
        assert!(cases[4].1.iter().any(|&x| x == 1 << (width - 1)));
    }
}

/// The planted arrays: at the top level the spread sample of the whole
/// array shows the last value planted `k` times (what a heavy or dominant
/// detector sees), and the array is as long as asked or close to it.
#[test]
fn planted_values_hold_the_sample() {
    for (k, window) in [(16usize, 64usize), (9, 16)] {
        let a = planted(600, 30_000, k, window, 32, 13);
        let n = a.len();
        assert!(n + k > 30_000 - 30_000 / 8 || n >= 600);
        let sample: Vec<u128> = (0..window).map(|i| a[spread_position(i, n)]).collect();
        let most = sample.iter().map(|v| sample.iter().filter(|&w| w == v).count()).max().unwrap();
        assert!(most >= k, "k {} window {}: {} copies in the sample", k, window, most);
        let copies = a
            .iter()
            .filter(|&&x| {
                x == sample
                    .iter()
                    .copied()
                    .max_by_key(|v| sample.iter().filter(|&w| w == v).count())
                    .unwrap()
            })
            .count();
        assert!(copies < n / 4, "k {}: the planted value holds too much", k);
    }
}

/// 8-bit keys hold too few distinct values for a new one per level: a
/// panic, not an endless draw (the end-to-end tests hung on u8 / i8).
#[test]
#[should_panic(expected = "16 bits")]
fn planted_refuses_8_bit_keys() { planted(600, 30_000, 16, 64, 8, 13); }

/// At 16 bits (the narrowest width it takes) the draw ends: every level
/// planted, the base values distinct.
#[test]
fn planted_ends_at_16_bits() {
    for (k, window, top) in [(16usize, 64usize, 30_000usize), (9, 16, 8_192)] {
        let a = planted(600, top, k, window, 16, 13);
        assert!(a.len() >= 600 && a.len() <= top, "k {}: {} keys", k, a.len());
        assert!(a.iter().all(|&x| x <= mask(16)));
    }
}

#[test]
fn one_breaks_break_once() {
    let cases = one_breaks(500, 32, 17);
    let sorted_but_last = &cases[0].1;
    assert!(sorted_but_last[..499].windows(2).all(|w| w[0] <= w[1]));
    assert!(sorted_but_last[498] > sorted_but_last[499] || sorted_but_last[499] == 0);
    let equal_but_last = &cases[2].1;
    assert!(equal_but_last[..499].iter().all(|&x| x == equal_but_last[0]));
    assert!(equal_but_last[499] != equal_but_last[0]);
}

#[test]
fn adversarialize_moves_one_key() {
    let base: Vec<u128> = (0..1000).map(|i| i as u128).collect();
    for (name, a) in adversarialize(&base, 32, 19) {
        assert_eq!(a.len(), base.len(), "{}", name);
        let changed = a.iter().zip(&base).filter(|(x, y)| x != y).count();
        assert!(changed <= 2, "{}: {} keys changed", name, changed);
    }
}

/// Every generator at every small size and width: no panic, keys within the
/// width, arrays of the size asked (a swap past the end at 2 keys was found
/// by the end-to-end tests).
#[test]
fn every_generator_at_every_small_size() {
    for width in [8u32, 16, 32, 64, 128] {
        for n in (0..=70).chain([127, 128, 129, 511, 512, 513, 1100]) {
            for (name, a) in cases(n, width, n as u64) {
                assert_eq!(a.len(), n, "{} width {} n {}", name, width, n);
                assert!(a.iter().all(|&x| x <= mask(width)), "{} width {}", name, width);
            }
            let base: Vec<u128> = (0..n as u128).collect();
            for (name, a) in adversarialize(&base, width, 5) {
                assert_eq!(a.len(), n, "{} width {} n {}", name, width, n);
            }
        }
    }
}

/// The keys of a case as a sorted list of distinct values.
fn distinct(a: &[u128]) -> Vec<u128> {
    let mut d = a.to_vec();
    d.sort_unstable();
    d.dedup();
    d
}

#[test]
fn sizes_reach_the_new_limits() {
    let s = sizes(1 << 20);
    for n in [79, 80, 81, 150, 24_575, 24_576, 50_000, 50_001, 327_680] {
        assert!(s.contains(&n), "{}", n);
    }
}

/// The wrapped range crosses the end of the domain, one key half of it
/// away.
#[test]
fn wrapped_narrow_wraps() {
    for width in [8u32, 16, 32, 64, 128] {
        let m = mask(width);
        let (_, a) = &wrapped_narrow(1000, width, 3)[0];
        let near_end = |x: u128| x > m - m / 8 || x < m / 8;
        assert!(a.iter().filter(|&&x| !near_end(x)).count() == 1, "width {}", width);
        assert!(a.iter().any(|&x| x > m - m / 8) && a.iter().any(|&x| x < m / 8));
    }
}

/// Both ends only, then one key in the middle.
#[test]
fn both_ends_hold_the_ends() {
    for width in [8u32, 16, 32, 64, 128] {
        let m = mask(width);
        let c = both_ends(1000, width, 3);
        let middle = |a: &Vec<u128>| a.iter().filter(|&&x| x > m / 4 && x < m - m / 4).count();
        assert_eq!(middle(&c[0].1), 0, "width {}", width);
        assert_eq!(middle(&c[1].1), 1, "width {}", width);
    }
}

/// One key in 100 or so at the bottom, the others under one top byte, and so again on the next one.
#[test]
fn low_outliers_share_their_top_bytes() {
    for width in [8u32, 16, 32, 64, 128] {
        let keys = low_outliers(100_000, width, 3);
        let low = keys.iter().filter(|&&k| k == 0).count();
        assert!((500..2000).contains(&low), "width {}: {}", width, low);
        assert!(keys.iter().all(|&k| k == 0 || k >> (width - 8) == 0x17), "width {}", width);
        if width >= 32 {
            let next = keys.iter().filter(|&&k| k == 0x17 << (width - 8)).count();
            assert!((500..2000).contains(&next), "width {}: {}", width, next);
        }
    }
}

/// Aligned keys share their low bits; one odd key in the second array.
#[test]
fn aligned_plus_odd_breaks_the_alignment_once() {
    for width in [8u32, 16, 32, 64, 128] {
        let c = aligned_plus_odd(1000, width, 3);
        assert!(c[0].1.iter().all(|&x| x & 3 == 0), "width {}", width);
        assert_eq!(c[1].1.iter().filter(|&&x| x & 1 == 1).count(), 1, "width {}", width);
    }
}

/// The far keys of the tail sit where the 256 regular sample points do not
/// read, 1 to 3 of them, one in the tail.
#[test]
fn unsampled_tail_far_avoids_the_sample() {
    for n in [50_000usize, 262_145] {
        let c = unsampled_tail_far(n, 32, 5);
        let step = n / 256;
        for (count, (_, a)) in c.iter().enumerate() {
            let m = *a.iter().min().unwrap();
            let far: Vec<usize> =
                (0..n).filter(|&i| a[i].wrapping_sub(m) & mask(32) > 1 << 28).collect();
            assert!(!far.is_empty() && far.len() <= count + 1, "n {} count {}", n, count);
            assert!(far.iter().all(|&i| i % step != 0 || i > 255 * step), "n {}: sampled", n);
            assert!(far.iter().any(|&i| i > 255 * step), "n {}: none in the tail", n);
        }
    }
}

/// 48 of the 64 spread positions within one window of 256 values.
#[test]
fn dense_plant_fills_the_sample() {
    for n in [4096usize, 50_000] {
        let a = &dense_plant(n, 32, 9)[0].1;
        let s: Vec<u128> = (0..48).map(|i| a[spread_position(i, n)]).collect();
        let (lo, hi) = (*s.iter().min().unwrap(), *s.iter().max().unwrap());
        assert!(hi - lo < 256, "n {}", n);
    }
}

/// At every level the most frequent value holds a quarter of what is left
/// and `k` of its spread positions; removing it leaves the next level.
#[test]
fn heavy_per_level_holds_a_quarter_at_every_level() {
    for (k, window) in [(16usize, 64usize), (9, 16)] {
        // Up to 2^20 keys: the product of the placement overflowed a 32-bit
        // usize there (found by the i686 run of the end-to-end tests).
        let mut a = heavy_per_level(600, 1 << 20, k, window, 32, 21);
        let mut levels = 0;
        while a.len() > 600 {
            let n = a.len();
            let mut counts = std::collections::BTreeMap::new();
            a.iter().for_each(|&x| *counts.entry(x).or_insert(0usize) += 1);
            let (&v, &c) = counts.iter().max_by_key(|e| *e.1).unwrap();
            assert!(4 * c >= n, "k {} level {}: {} of {}", k, levels, c, n);
            let seen = (0..window).filter(|&i| a[spread_position(i, n)] == v).count();
            assert!(seen >= k, "k {} level {}: {} in the sample", k, levels, seen);
            a.retain(|&x| x != v);
            levels += 1;
        }
        assert!(levels >= 10, "k {}: {} levels", k, levels);
    }
}

#[test]
#[should_panic(expected = "16 bits")]
fn heavy_per_level_refuses_8_bit_keys() { heavy_per_level(600, 30_000, 16, 64, 8, 13); }

/// One ascending pair in a descending array.
#[test]
fn desc_broken_at_block_breaks_once() {
    for n in [4usize, 33, 2047, 2048, 2049] {
        for (_, a) in desc_broken_at_block(n, 64, 3) {
            assert_eq!(a.windows(2).filter(|w| w[0] < w[1]).count(), 1, "n {}", n);
        }
    }
}

/// Nearly sorted and not sorted.
#[test]
fn late_give_up_is_nearly_sorted() {
    let a = &late_give_up(4000, 32, 3)[0].1;
    let descents = a.windows(2).filter(|w| w[0] > w[1]).count();
    assert!(descents > 8 && descents <= 4000 / 40 * 2 + 16, "{}", descents);
}

/// The probes hold 2 or 4 values.
#[test]
fn probe_plants_fill_the_probes() {
    let n = 500;
    let c = probe_plants(n, 32, 3);
    for (j, (_, a)) in c.iter().enumerate() {
        let few = if j < 2 { 2 } else { 4 };
        let at: Vec<usize> = if j % 2 == 0 {
            (0..8).map(|i| i * (n - 1) / 7).collect()
        } else {
            (0..16).chain([n / 2, n - 1]).collect()
        };
        let probed: Vec<u128> = at.iter().map(|&i| a[i]).collect();
        assert!(distinct(&probed).len() <= few, "case {}", j);
    }
}

/// 257 values, the last one alone at n - 2.
#[test]
fn skewed_few_has_257_values() {
    let a = &skewed_few(10_000, 32, 3)[0].1;
    assert_eq!(distinct(a).len(), 257);
    assert_eq!(a.iter().filter(|&&x| x == a[10_000 - 2]).count(), 1);
}

/// `distinct_sample`: few values, the 64 sample positions all distinct in
/// the first array, one value repeated among them in the second; nothing
/// below 4096 keys or 8 bits.
#[test]
fn distinct_sample_plants_the_sample() {
    for (n, width) in [(4096usize, 8u32), (8192, 32), (100_000, 64)] {
        let cases = distinct_sample(n, width, 5);
        assert_eq!(cases.len(), 2);
        for (k, (_, a)) in cases.iter().enumerate() {
            assert_eq!(a.len(), n);
            assert!(distinct(a).len() <= DISTINCT_SAMPLE_VALUES);
            assert!(a.iter().all(|&x| x <= mask(width)));
            let sample: Vec<u128> = (0..64).map(|i| a[spread_position(i, n)]).collect();
            assert_eq!(distinct(&sample).len(), 64 - k, "n {} width {} case {}", n, width, k);
        }
    }
    assert!(distinct_sample(4095, 32, 5).is_empty());
    assert!(distinct_sample(8192, 4, 5).is_empty());
}

/// `singletons_alone`: 12 values, 4 of them once each in the whole array,
/// at positions of the spread sample.
#[test]
fn singletons_alone_plants_four_values() {
    for (n, width) in [(4096usize, 8u32), (30_000, 32), (100_000, 64)] {
        let a = &singletons_alone(n, width, 9)[0].1;
        assert_eq!(a.len(), n);
        assert_eq!(distinct(a).len(), 12);
        let once: Vec<u128> = distinct(a)
            .into_iter()
            .filter(|&v| a.iter().filter(|&&x| x == v).count() == 1)
            .collect();
        assert_eq!(once.len(), 4, "n {} width {}", n, width);
        let sample: Vec<u128> = (0..64).map(|i| a[spread_position(i, n)]).collect();
        assert!(once.iter().all(|v| sample.contains(v)));
    }
    assert!(singletons_alone(4095, 32, 9).is_empty());
}

/// Every value in the same slot of the table, all distinct, in the width.
#[test]
fn hash_collide_hits_one_slot() {
    for (width, bits) in [(32u32, 9u32), (64, 9), (64, 13), (32, 11)] {
        let v = hash_collide(256, width, bits, 7);
        assert_eq!(distinct(&v).len(), 256);
        assert!(v.iter().all(|&x| x <= mask(width)));
        let slot = |x: u128| (x as u64).wrapping_mul(HASH_G) >> (64 - bits);
        assert!(v.iter().all(|&x| slot(x) == slot(v[0])), "width {} bits {}", width, bits);
    }
}

/// Each level's last run counts for Verge at that level's length, and the
/// gap in front of it ends with the previous one.
#[test]
fn nested_tail_runs_nest() {
    let a = nested_tail_runs(1 << 16, 32, 3);
    assert_eq!(a.len(), 1 << 16);
    let mut end = a.len();
    let mut levels = 0;
    while end > 4096 {
        let mut s = end - 1;
        while s > 0 && a[s - 1] <= a[s] {
            s -= 1;
        }
        let long = (end as f64 / (end as f64).log2()) as usize;
        assert!(end - s >= long, "level {}: run {} of {}", levels, end - s, end);
        end = s;
        levels += 1;
    }
    assert!(levels >= 20, "{} levels", levels);
}

/// 21 rungs of 17 copies or more.
#[test]
fn dlsd_ladder_has_its_rungs() {
    let a = dlsd_ladder(1000, 64, 3);
    assert_eq!(a.len(), 1000);
    for j in 0..21u32 {
        let rung = 1u128 << (63 - 3 * j);
        assert!(a.iter().filter(|&&x| x >> 3 == rung >> 3).count() >= 17, "rung {}", j);
    }
}

/// Valid code points; the far ones 0x8000 or more from the block; the
/// outliers off the sample, as many as asked.
#[test]
fn char_generators_give_code_points() {
    for n in [1usize, 97, 600, 1100] {
        for (_, a) in char_far(n, 3) {
            assert!(a.iter().all(|&c| char::from_u32(c).is_some()));
            let lo = *a.iter().min().unwrap();
            assert!(a.iter().any(|&c| c >= lo + 0x8000) || n == 1);
        }
    }
    let n = 10_000;
    let c = char_block_outliers(n, 3);
    for ((_, a), count) in c.iter().zip([9, n / 16, n / 16 + 1]) {
        assert!(a.iter().all(|&c| char::from_u32(c).is_some()));
        assert_eq!(a.iter().filter(|&&c| c >= 0x1_0000).count(), count);
        assert!((0..64).all(|i| a[spread_position(i, n)] < 0x1_0000));
    }
}

/// `dominant_sample`: 8 keys, one of them on two thirds of the first 256
/// sample positions and on less than a quarter of the records.
#[test]
fn dominant_sample_plants_two_thirds_of_the_sample() {
    for (n, width) in [(4096usize, 8u32), (30_000, 32), (100_000, 64)] {
        let a = &dominant_sample(n, width, 11)[0].1;
        assert_eq!(a.len(), n);
        assert_eq!(distinct(a).len(), 8);
        let top = distinct(a)[0];
        let sampled = (0..256).filter(|&i| a[spread_position(i, n)] == top).count();
        assert!(3 * sampled >= 2 * 256, "n {}: {} of 256", n, sampled);
        let copies = a.iter().filter(|&&x| x == top).count();
        assert!(4 * copies < n, "n {}: {} copies", n, copies);
    }
    assert!(dominant_sample(4095, 32, 11).is_empty());
}

/// `char_block_outliers` at a size whose placement product passes 2^32
/// (it overflowed a 32-bit usize): the outliers are all placed, off the
/// sample positions.
#[test]
fn char_block_outliers_past_the_32_bit_product() {
    let n = 9_000_000;
    let c = char_block_outliers(n, 3);
    let (_, a) = &c[1];
    assert_eq!(a.len(), n);
    assert_eq!(a.iter().filter(|&&c| c >= 0x1_0000).count(), n / 16);
    assert!((0..64).all(|i| a[spread_position(i, n)] < 0x1_0000));
}

/// `magnitude_late`: the 64 keys at `i * n / 64` spread over many bit
/// lengths, every other key with the bit length `width / 2`; within the
/// width.
#[test]
fn magnitude_late_spreads_only_the_read_keys() {
    for &width in &[16u32, 32, 64, 128] {
        let n = 6400;
        let a = magnitude_late(n, width, 5);
        assert_eq!(a.len(), n);
        assert!(a.iter().all(|&k| k <= mask(width)));
        let bits = |k: u128| 128 - k.leading_zeros();
        let read: std::collections::HashSet<u32> = (0..64).map(|i| bits(a[i * n / 64])).collect();
        assert!(read.len() >= width as usize / 4, "width {}: {} bit lengths", width, read.len());
        let others = (0..n).filter(|i| i % (n / 64) != 0).all(|i| bits(a[i]) == width / 2);
        assert!(others, "width {}: the other keys outside their class", width);
    }
    assert_eq!(magnitude_late(10, 64, 1).len(), 10);
}

/// `few4_late`: 4 values for every key but the last, a fifth value last.
#[test]
fn few4_late_has_a_fifth_value_last() {
    for &width in &[8u32, 16, 32, 64, 128] {
        let a = few4_late(1000, width, 3);
        let head = distinct(&a[..999]);
        assert!(head.len() <= 4, "width {}", width);
        assert!(!head.contains(&a[999]), "width {}", width);
        assert!(a.iter().all(|&x| x <= mask(width)));
    }
    assert!(few4_late(0, 64, 1).is_empty());
}

/// `gap_filled`: the run at bits 17-21 is empty for most keys and filled
/// by one key in 500 (at least one).
#[test]
fn gap_filled_fills_the_run_rarely() {
    for &n in &[10usize, 5000] {
        let a = gap_filled(n, 64, 7);
        let run = 31u128 << 17;
        let filled = a.iter().filter(|&&x| x & run != 0).count();
        assert!(filled >= 1 && filled <= (n / 500).max(1), "n={} filled={}", n, filled);
        assert!(a.iter().all(|&x| x < 1 << 64));
    }
}

/// `straddle_gap`: keys across 2^40 with the `run` bits below bit 22 empty
/// before the base is added (their raw bits vary from 22 to 40).
#[test]
fn straddle_gap_crosses_2_40() {
    for &run in &[5u32, 8] {
        let a = straddle_gap(5000, 64, run, 9);
        let base = (1u128 << 40) - (1 << 28);
        assert!(a.iter().any(|&x| x >= 1 << 40) && a.iter().any(|&x| x < 1 << 40));
        let low = (1u128 << 22) - 1;
        let free = (1u128 << (22 - run)) - 1;
        assert!(a.iter().all(|&x| (x - base) & low & !free == 0), "run {}", run);
    }
}

/// `dominant_probes`: 0 at the 8 probes `i * n / 8`, few zeros in all (at
/// most 24), every other key odd.
#[test]
fn dominant_probes_plants_the_probes() {
    for &n in &[1usize, 500, 3000] {
        let a = dominant_probes(n, 32, 5);
        assert_eq!(a.len(), n);
        for i in 0..8 {
            assert_eq!(a[i * n / 8], 0, "n={}", n);
        }
        assert!(a.iter().filter(|&&x| x == 0).count() <= 24);
        assert!(a.iter().all(|&x| x == 0 || x & 1 == 1));
    }
}

/// `span_probes`: the 16 probe keys may be anywhere, the others within n / 4
/// values of each other (with wrapping).
#[test]
fn span_probes_builds_a_narrow_range() {
    for width in [8u32, 32, 64, 128] {
        for n in [16usize, 600, 5000] {
            let (_, a) = &span_probes(n, width, 3)[0];
            assert_eq!(a.len(), n);
            let m = mask(width);
            let probes: Vec<usize> = (0..16).map(|i| i * (n - 1) / 15).collect();
            let rest: Vec<u128> = (0..n).filter(|i| !probes.contains(i)).map(|i| a[i]).collect();
            let span = (n as u128 / 4).max(1);
            if let Some(&r0) = rest.first() {
                for &x in &rest {
                    let d = (x.wrapping_sub(r0) & m).min(r0.wrapping_sub(x) & m);
                    assert!(d < span || width == 8, "width {} n {}", width, n);
                }
            }
        }
    }
}

/// `signs_at_spread`: top bit set at 32 of the spread positions only, the
/// other keys below 16.
#[test]
fn signs_at_spread_puts_the_sign_on_the_sample() {
    for width in [16u32, 32, 64, 128] {
        let n = 5000;
        let (_, a) = &signs_at_spread(n, width, 4)[0];
        let top = 1u128 << (width - 1);
        let at: Vec<usize> = (0..64).step_by(2).map(|i| spread_position(i, n)).collect();
        for (i, &x) in a.iter().enumerate() {
            if at.contains(&i) {
                assert!(x & top != 0);
            } else {
                assert!(x < 16);
            }
        }
    }
}

/// `balanced_probes`: sorted but 16 swapped probe pairs, the probe pairs
/// balanced (16 descending; the others ascending unless equal).
#[test]
fn balanced_probes_balances_the_probes() {
    for n in [66usize, 1000, 20_000] {
        let (_, a) = &balanced_probes(n, 64, 5)[0];
        let step = (n - 1) / 32;
        let (mut up, mut down) = (0, 0);
        for k in 0..32 {
            let i = k * step;
            up += (a[i] < a[i + 1]) as usize;
            down += (a[i] > a[i + 1]) as usize;
        }
        assert!(
            down >= 15 && up >= 15 && 3 * up.min(down) > up.max(down),
            "n {} {} {}",
            n,
            up,
            down
        );
        let disorder = a.windows(2).filter(|w| w[0] > w[1]).count();
        assert!(disorder <= 16, "n {} disorder {}", n, disorder);
    }
}

/// `engine_sample_repeats`: distinct keys but for 4 values planted over the
/// DLSD's prefix sample (repeated there), none beyond the width's domain.
#[test]
fn engine_sample_repeats_plants_the_dlsd_sample() {
    let cases = [(150usize, 16u32), (1000, 64), (1023, 64), (1024, 64), (3001, 32), (8192, 64)];
    for (n, width) in cases {
        let a = &engine_sample_repeats(n, width, 7)[0].1;
        assert_eq!(a.len(), n);
        assert!(a.iter().all(|&x| x <= mask(width)));
        let s = dlsd_sample_size(n);
        let pos: std::collections::BTreeSet<usize> =
            (0..s).map(|i| spread_position(i, n)).collect();
        let sample: Vec<u128> = (0..s).map(|i| a[spread_position(i, n)]).collect();
        assert_eq!(distinct(&sample).len(), 4, "n {}", n);
        assert!(s - 4 >= 4, "at least 4 repeats in the sample");
        // Off the sample, every key distinct and none of the planted values.
        let rest: Vec<u128> = (0..n).filter(|i| !pos.contains(i)).map(|i| a[i]).collect();
        assert_eq!(distinct(&rest).len(), rest.len());
        assert!(rest.iter().all(|x| !sample.contains(x)));
    }
    assert_eq!(dlsd_sample_size(1000), 16);
    assert_eq!(dlsd_sample_size(8192), 32);
    assert!(engine_sample_repeats(63, 64, 7).is_empty());
    assert!(engine_sample_repeats(70_000, 16, 7).is_empty());
    assert!(engine_sample_repeats(1000, 8, 7).is_empty());
}

/// The floats' order plant: ascending floats across zero at the order
/// test's 64 positions (f32 and f64 bits), random bits elsewhere; nothing
/// for other widths or under 64 keys.
#[test]
fn float_order_plant_holds_the_sample() {
    for n in [64usize, 65, 1000, 4097] {
        let a = &float_order_plant(n, 64, 7)[0].1;
        let s: Vec<f64> = (0..64).map(|i| f64::from_bits(a[i * (n / 64)] as u64)).collect();
        assert!(s.windows(2).all(|w| w[0] < w[1]) && s[0] < 0.0 && s[63] > 0.0, "n={}", n);
        let a = &float_order_plant(n, 32, 7)[0].1;
        let s: Vec<f32> = (0..64).map(|i| f32::from_bits(a[i * (n / 64)] as u32)).collect();
        assert!(s.windows(2).all(|w| w[0] < w[1]) && s[0] < 0.0 && s[63] > 0.0, "n={}", n);
        assert!(a.iter().all(|&x| x <= u32::MAX as u128));
    }
    assert!(float_order_plant(1000, 16, 7).is_empty());
    assert!(float_order_plant(63, 64, 7).is_empty());
}

/// The half prefix: ascending in the floats' order across zero over
/// `n / 2 - 1` keys exactly (the next key below the last of them), f32 and
/// f64 bits; nothing for other widths or under 4 keys.
#[test]
fn float_half_prefix_stops_short_of_half() {
    for n in [4usize, 5, 64, 65, 1000, 4097] {
        let p = n / 2 - 1;
        let a = &float_half_prefix(n, 64, 7)[0].1;
        let f: Vec<f64> = a.iter().map(|&x| f64::from_bits(x as u64)).collect();
        let run = (1..n).find(|&i| f[i - 1].total_cmp(&f[i]).is_gt()).unwrap_or(n);
        assert_eq!(run, p.max(1), "f64 n={}", n);
        assert!(f[0].is_sign_negative(), "n={}", n);
        let a = &float_half_prefix(n, 32, 7)[0].1;
        let f: Vec<f32> = a.iter().map(|&x| f32::from_bits(x as u32)).collect();
        let run = (1..n).find(|&i| f[i - 1].total_cmp(&f[i]).is_gt()).unwrap_or(n);
        assert_eq!(run, p.max(1), "f32 n={}", n);
        assert!(a.iter().all(|&x| x <= u32::MAX as u128));
    }
    assert!(float_half_prefix(1000, 16, 7).is_empty());
    assert!(float_half_prefix(3, 64, 7).is_empty());
}

/// `halves_apart`: each half has one value in one key of two, and the keys with
/// their own values in the other half are nearly all different.
#[test]
fn halves_apart_counts() {
    for (n, width, half) in [(2, 24, 12), (1000, 24, 10), (5000, 64, 40)] {
        let a = halves_apart(n, width, half, 3);
        assert!(a.len() == n && a.iter().all(|&k| k <= mask(width)), "{} keys", n);
        let high = a.iter().skip(1).step_by(2).all(|&k| k >> half == a[1] >> half);
        let under = |k: u128| k & mask(half);
        assert!(high && a.iter().step_by(2).all(|&k| under(k) == under(a[0])), "{} keys", n);
        let mut b = a.clone();
        b.sort_unstable();
        b.dedup();
        assert!(b.len() >= n / 2, "{} keys, {} values", n, b.len());
    }
}

/// `tight_sampled`: the keys at the sample's positions and the others are of
/// opposite kinds: in groups sharing their bits from `low` up, or far apart.
#[test]
fn tight_sampled_deceives_the_sample() {
    let (n, low, step) = (6400, 10, 100);
    for &crowd in &[false, true] {
        let a = tight_sampled(n, 64, low, step, crowd, 5);
        assert!(a.len() == n && a.iter().all(|&k| k <= mask(64)));
        let prefixes = |sampled: bool| {
            let of = (0..n).filter(|i| (i % step == step / 2) == sampled);
            let of: Vec<u128> = of.map(|i| a[i] >> low).collect();
            (of.len(), distinct(&of).len())
        };
        let ((read, read_groups), (rest, rest_groups)) = (prefixes(true), prefixes(false));
        assert_eq!((read, rest), (n / step, n - n / step));
        if crowd {
            assert_eq!((read_groups, rest_groups), (1, rest));
        } else {
            assert!(read_groups == read && rest_groups <= n / 200);
        }
    }
}

/// `plateau_probes`: plateaus of 100 keys until the last tenth, of 2 there;
/// or 16 plateaus of 16 keys at most, among random keys.
#[test]
fn plateau_probes_hold_what_they_say() {
    let n = 100_000;
    let changes = |a: &[u128]| a.windows(2).filter(|w| w[0] != w[1]).count();
    for (name, a) in plateau_probes(n, 64, 9) {
        assert_eq!(a.len(), n);
        assert!(a.iter().all(|&k| k <= mask(64)));
        let (head, tail) = (changes(&a[..n - n / 10]), changes(&a[n - n / 10..]));
        if name == "plateaus short at the end" {
            assert!(head <= n / 100 && tail >= n / 20 - 100, "{} {}", head, tail);
        } else {
            let same = n - 1 - head - tail;
            assert!((200..=241).contains(&same), "{} equal neighbours", same);
        }
    }
}

#[test]
fn deceptive_parts_hold_what_they_say() {
    for (n, parts) in [(20_000usize, 8usize), (300_001, 32)] {
        let part = n.div_ceil(parts);
        let cases = deceptive_parts(n, parts, 32, 9);
        let breaks = |keys: &[u128]| keys.windows(2).filter(|w| w[0] > w[1]).count();
        for start in (0..n).step_by(part) {
            let end = n.min(start + part);
            let (len, run) = (end - start, (part / 8).min(1000));
            let of = |i: usize| &cases[i].1[start..end];
            assert!(of(0)[..run].is_sorted() && breaks(of(0)) > (len - run) / 3);
            assert!(of(1)[..run].is_sorted() && (5..=41).contains(&breaks(of(1))));
            assert!(of(1)[(run + 40).min(len)..].is_sorted());
            let (flat, quarter) = (of(2), len / 4);
            assert!(flat[quarter] > flat[len - 1 - quarter]);
            assert!(flat.iter().filter(|&&k| k == u128::from(u32::MAX / 2)).count() > len * 9 / 10);
        }
    }
    assert!(deceptive_parts(0, 8, 32, 9).iter().all(|(_, keys)| keys.is_empty()));
}

#[test]
fn out_of_window_holds_what_it_says() {
    for n in [5000, 100_000] {
        let cases = out_of_window(n, 32, 3);
        for (name, a) in &cases {
            assert!((0..256).all(|i| a[spread_position(i, n)] < 1000), "{} n {}", name, n);
            let far = a.iter().filter(|&&k| k >= 1000).count();
            assert!((n / 120..n / 30).contains(&far), "{} n {}: {}", name, n, far);
        }
        assert!(cases[1].1[..n / 2].iter().all(|&k| k < 1000));
    }
    assert!(out_of_window(1023, 32, 3).is_empty());
}

#[test]
fn magnitude_sampled_holds_what_it_says() {
    let n = 100_000;
    let cases = magnitude_sampled(n, 64, 3);
    let top = |a: &[u128]| a.iter().filter(|&&k| k >> 63 == 1).count();
    let sample = |a: &[u128]| (0..256).map(|i| a[spread_position(i, n)]).collect::<Vec<_>>();
    let [(_, sampled), (_, out)] = &cases[..] else { panic!("two cases") };
    assert!(top(sampled) >= n - 256 && top(&sample(sampled)) < 16);
    assert!(top(out) < n / 16 && top(&sample(out)) == 256);
    assert!(magnitude_sampled(1023, 64, 3).is_empty());
}

/// `narrow_sampled`: the sampled keys all under 600, four keys in ten over it.
#[test]
fn narrow_sampled_misses_the_top() {
    for n in [2000usize, 100_000] {
        let a = narrow_sampled(n, 32, 7);
        assert_eq!(a.len(), n);
        assert!((0..256).all(|i| a[spread_position(i, n)] < 600));
        let over = a.iter().filter(|&&k| k >= 600).count();
        assert!(3 * over > n - 256 && a.iter().all(|&k| k < 1000), "n {} over {}", n, over);
    }
    assert!(narrow_sampled(0, 64, 7).is_empty());
}

/// `float_grid`: the sampled keys all multiples of the step, 0 or large; the others as named.
#[test]
fn float_grid_hides_others() {
    for (width, step) in [(32, 1u128 << 12), (64, 1 << 40)] {
        for (n, sampled) in [(100_000usize, 256), (0, 0)] {
            let made = float_grid(n, width, 7);
            let rare = [0, n / 200, n / 20, n / 200, n / 20];
            assert_eq!(made.len(), rare.len());
            for ((name, a), rare) in made.iter().zip(rare) {
                let far = |k: u128| k & ((1 << (width - 1)) - 1);
                let on = |k: u128| far(k) == 0 || far(k) % step == 0 && far(k) >= 200_000 * step;
                assert!((0..sampled).all(|i| on(a[spread_position(i, n)])), "{}", name);
                let others = a.iter().filter(|&&k| !on(k)).count();
                assert!(others <= 2 * rare && others >= rare / 2, "{} {}", name, others);
                assert!(a.len() == n && a.iter().all(|&k| k >> width == 0));
            }
        }
    }
}

/// `float_exponents_nested`: finite keys but the sampled ones of the last case, half of them
/// 16 exponents under the top or lower and some at the bottom, many exponents; the signs, the
/// values per exponent and the sampled keys as each case says.
#[test]
fn float_exponents_nest() {
    for (width, exponents, mantissa) in [(32u32, 8u32, 23u32), (64, 11, 52)] {
        let n = 100_000;
        let made = float_exponents_nested(n, width, 7);
        assert_eq!(made.len(), 5);
        let exponent = |k: u128| (k >> mantissa) & ((1 << exponents) - 1);
        let top = (1u128 << exponents) - 2;
        let sample = |a: &[u128]| (0..256).map(|i| a[spread_position(i, n)]).collect::<Vec<_>>();
        for (i, (name, a)) in made.iter().enumerate() {
            assert!(a.len() == n && a.iter().all(|&k| k >> width == 0), "{}", name);
            let lower = a.iter().filter(|&&k| exponent(k) <= top - 16).count();
            let bottom = a.iter().filter(|&&k| exponent(k) <= 16).count();
            assert!(lower > n / 2 && bottom > 0, "{} {} {}", name, lower, bottom);
            let mut seen: Vec<u128> = a.iter().map(|&k| exponent(k)).collect();
            seen.sort_unstable();
            seen.dedup();
            assert!(seen.len() > 100 && seen[0] >= 1, "{} {} exponents", name, seen.len());
            let negative = a.iter().filter(|&&k| k >> (width - 1) == 1).count();
            assert_eq!(negative > n / 3, i == 1 || i == 2, "{}", name);
            let low = a.iter().all(|&k| k & ((1 << mantissa) - 1) < 256);
            assert_eq!(low, i == 2, "{}", name);
            let sampled = sample(a);
            let least = a.iter().map(|&k| exponent(k)).min().unwrap();
            match i {
                3 => assert!(sampled.iter().all(|&k| exponent(k) == 1) && least == 1),
                4 => assert!(sampled.iter().all(|&k| exponent(k) >= top), "{}", name),
                _ => assert!(a.iter().all(|&k| exponent(k) <= top), "{}", name),
            }
        }
        assert!(float_exponents_nested(0, width, 7).iter().all(|(_, a)| a.is_empty()));
    }
}

/// `far_words`: the spans of the last word, the key elsewhere out of the sample, the groups.
#[test]
fn far_words_hide_in_the_last_ones() {
    for n in [1000usize, 50_000] {
        let cases = far_words(n, 5);
        let of = |name: &str| &cases.iter().find(|c| c.0 == name).expect("a case").1;
        assert!(cases.len() == 8 && cases.iter().all(|(_, a)| a.len() == n));
        let away = |a: &[[u64; 4]]| a.iter().filter(|k| k[..3] != [9, 9, 9]).count();
        for (name, others) in
            [("last word", 0), ("last word, one under", 1), ("last word, one over", 1)]
        {
            let a = of(name);
            assert_eq!(away(a), others, "{}", name);
            assert!((0..256).all(|i| a[spread_position(i, n)][..3] == [9, 9, 9]));
        }
        let mut firsts: Vec<_> = of("groups").iter().map(|k| [k[0], k[1], k[2]]).collect();
        firsts.sort_unstable();
        firsts.dedup();
        assert_eq!(firsts.len(), 5);
        assert!(of("groups, one bit").iter().all(|k| k[3] == 0 || k[3] == 1 << 40));
        let carry = of("carry");
        assert!(carry.iter().any(|k| k[2] == 6) && carry.iter().any(|k| k[2] == 7));
    }
    assert!(far_words(0, 5).iter().all(|(_, a)| a.is_empty()));
}

/// `pivots_smallest`: nine keys under all the others, in the middle of the ninths; no array too
/// short for them.
#[test]
fn pivots_are_the_smallest() {
    for n in [0usize, 8, 9, 10, 1000, 20_000] {
        let keys = pivots_smallest(n, 32);
        let low: Vec<usize> = (0..n).filter(|&i| keys[i] < 9).collect();
        let step = n / 9;
        let want: Vec<usize> = (0..9 * step.min(1)).map(|i| i * step + step / 2).collect();
        assert_eq!((keys.len(), low), (n, want));
    }
    assert!(pivots_smallest(5000, 8).iter().all(|&k| k < 256));
}

/// `misled_words`: the sampled places and the others hold what each case says.
#[test]
fn misled_words_mislead() {
    let (n, sampled) = (30_000, 256);
    let cases = misled_words(n, sampled, 3);
    let seen: Vec<usize> = (0..sampled).map(|i| spread_position(i, n)).collect();
    let first = |case: usize| {
        let arrays = &cases[case].1;
        let there = seen.iter().filter(|&&i| arrays[i][0] == 7).count();
        let all = arrays.iter().filter(|a| a[0] == 7).count();
        (there == sampled, there == 0, all > n / 2)
    };
    assert!(cases.iter().all(|(_, arrays)| arrays.len() == n));
    let (alike, apart) = ((true, false, false), (false, true, true));
    assert_eq!([0, 1, 2, 3, 4].map(first), [alike, apart, alike, alike, apart]);
    assert!(seen.iter().all(|&i| cases[2].1[i][2] >> 32 == 0 && cases[3].1[i] == [7; 3]));
    assert!(misled_words(0, 9, 1).iter().all(|(_, arrays)| arrays.is_empty()));
}

/// `sixteen_liars`: at each turn, nine of the sixteen places hold a value that no other key has; the
/// keys of its second array are in packets, half of them in one.
#[test]
fn sixteen_liars_lie() {
    let arrays = sixteen_liars(5000, 64, 4);
    let mut left = arrays[0].1.clone();
    while left.len() > 256 {
        let n = left.len();
        let value = left[0];
        assert!((0..9).all(|i| left[i * n / 16] == value));
        left.retain(|&key| key != value);
        assert_eq!(left.len(), n - 9);
    }
    let mut packets: Vec<u128> = arrays[1].1.iter().map(|key| key >> 32).collect();
    packets.sort_unstable();
    let largest = packets.chunk_by(|a, b| a == b).map(|packet| packet.len()).max().unwrap();
    assert!((2000..3000).contains(&largest));
    assert!(sixteen_liars(1000, 64, 4).is_empty() && sixteen_liars(5000, 16, 4).is_empty());
}

/// The traps of the counts: within `n` values, but for the far key, that no sample reads; the
/// values where the sample looks all different; as many copies of each value as said.
#[test]
fn counted_traps_are_what_they_say() {
    for n in [1024usize, 5000, 70_000] {
        for width in [32, 64] {
            let traps = counted_traps(n, width, 9);
            let sampled =
                |a: &[u128]| (0..64).map(|i| a[spread_position(i, n)]).collect::<Vec<_>>();
            let span = |a: &[u128]| a.iter().max().unwrap() - a.iter().min().unwrap();
            let [far, one, nine, again] = &traps[..] else { panic!("{} traps", traps.len()) };
            assert!(span(&far.1) > 8 * n as u128 && span(&sampled(&far.1)) < n as u128);
            assert_eq!(distinct(&sampled(&far.1)).len(), 64);
            assert!(span(&one.1) < n as u128 && distinct(&sampled(&one.1)).len() >= 60);
            assert!(distinct(&one.1).len() <= 65);
            for (trap, each) in [(nine, 9), (again, 256)] {
                assert!(span(&trap.1) < n as u128);
                assert_eq!(distinct(&trap.1).len(), n.div_ceil(each), "{}, {} keys", trap.0, n);
            }
        }
    }
    assert!(counted_traps(1000, 32, 9).is_empty() && counted_traps(5000, 8, 9).is_empty());
}
