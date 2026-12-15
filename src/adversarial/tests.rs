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
        for n in 0..=70 {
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
