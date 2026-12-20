//! Unit tests of the v2 peeka sort (a child module: sees its private items).

use super::*;
use crate::v2::testing::Rng;

/// The digit's mask and shift from the left: each level of 8 bits of a u32 after an offset of
/// 8, the last digit narrower when the bits left are fewer than the radix.
#[test]
fn mask_shift_from_the_left() {
    use super::local::mask_shift;
    let p = Params::new(0, 8, 8, 3);
    assert_eq!(mask_shift::<u32>(&p), (0x00FF_0000, 16));
    assert_eq!(mask_shift::<u32>(&p.new_level(2)), (0x0000_00FF, 0));
    let q = Params::new(1, 7, 4, 4);
    // 4 + 7 * 2 = 18 bits from the left of 32: shift 14.
    assert_eq!(mask_shift::<u32>(&q), (0x7F << 14, 14));
    let last = Params::new(3, 7, 4, 4);
    // 4 + 7 * 4 = 32: the last digit, shift 0.
    assert_eq!(mask_shift::<u32>(&last), (0x7F, 0));
}

/// The offset and the digits of the keys below their largest: whole digits of zeros skipped.
#[test]
fn offset_and_levels_skip_whole_digits() {
    assert_eq!(offset_and_levels(0xFFu32, 8), (24, 1));
    assert_eq!(offset_and_levels(0x1FFu32, 8), (16, 2));
    assert_eq!(offset_and_levels(u64::MAX, 8), (0, 8));
    assert_eq!(offset_and_levels(0u64, 8), (64, 0));
    assert_eq!(offset_and_levels(0x7Fu32, 7), (25, 1));
}

/// `ska_swap` puts each key in its bucket: the digit is non-decreasing along the slice.
#[test]
fn ska_swap_buckets_the_keys() {
    use super::local::{histogram, mask_shift, prefix_sums, ska_swap};
    let mut r = Rng(5);
    for n in [0usize, 1, 3, 4, 5, 1000, 4099] {
        let mut a: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let p = Params::new(0, 8, 0, 8);
        let (mask, shift) = mask_shift::<u64>(&p);
        let h = histogram(&a, 256, mask, shift);
        let (_, mut heads, tails) = prefix_sums(&h);
        let mut want = a.clone();
        ska_swap(&mut a, &mut heads, &tails, mask, shift);
        assert!(
            a.windows(2).all(|w| w[0].digit(mask, shift) <= w[1].digit(mask, shift)),
            "n={}",
            n
        );
        want.sort_unstable();
        let mut got = a.clone();
        got.sort_unstable();
        assert_eq!(got, want);
    }
}

/// peeka on unsigned keys, with small blocks so that several blocks, the regions graph's swaps
/// and the tasks all run: random keys, few values, narrow keys, sorted runs (Verge), u32 / u64.
#[test]
fn peeka_sorts_with_many_blocks() {
    let mut r = Rng(17);
    for n in [FALLBACK + 1, 300_000] {
        for shape in 0..4 {
            let a: Vec<u64> = (0..n)
                .map(|i| match shape {
                    0 => r.next(),
                    1 => r.next() % 16,
                    2 => r.next() >> 40,
                    _ => {
                        if i < n / 2 {
                            i as u64
                        } else {
                            r.next()
                        }
                    },
                })
                .collect();
            for (blocks, threads) in [(20_000usize, 4usize), (650_000, 0)] {
                let mut got = a.clone();
                peeka(&mut got, 8, blocks, threads);
                let mut want = a.clone();
                want.sort_unstable();
                assert_eq!(got, want, "u64 n={} shape={} blocks={}", n, shape, blocks);
                let mut got32: Vec<u32> = a.iter().map(|&x| x as u32).collect();
                peeka(&mut got32, 7, blocks, threads);
                let mut want32: Vec<u32> = a.iter().map(|&x| x as u32).collect();
                want32.sort_unstable();
                assert_eq!(got32, want32, "u32 n={} shape={}", n, shape);
            }
        }
    }
}

/// Every type's wrapper against the standard sort (total order for floats), on each side of
/// its threshold (single-thread / standard parallel sort / peeka).
#[test]
fn every_type_wrapper() {
    let mut r = Rng(23);
    for n in [1000usize, FALLBACK + 1, 800_001, 1_000_001] {
        let raw: Vec<u64> = (0..n).map(|_| r.next()).collect();
        macro_rules! int {
            ($t:ty, $f:ident) => {{
                let a: Vec<$t> = raw.iter().map(|&x| x as $t).collect();
                let mut got = a.clone();
                $f(&mut got, 4);
                let mut want = a;
                want.sort_unstable();
                assert!(got == want, "{} n={}", stringify!($t), n);
            }};
        }
        int!(u8, sort_unsigned);
        int!(u16, sort_unsigned);
        int!(u32, sort_unsigned);
        int!(u64, sort_unsigned);
        int!(u128, sort_unsigned);
        int!(usize, sort_usize);
        int!(i8, sort_i8);
        int!(i16, sort_i16);
        int!(i32, sort_i32);
        int!(i64, sort_i64);
        int!(i128, sort_i128);
        int!(isize, sort_isize);
        let f: Vec<f64> = raw.iter().map(|&x| f64::from_bits(x)).collect();
        let mut got = f.clone();
        sort_f64(&mut got, 4);
        let mut want = f;
        want.sort_unstable_by(|x, y| x.total_cmp(y));
        assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f64 n={}", n);
        let f: Vec<f32> = raw.iter().map(|&x| f32::from_bits(x as u32)).collect();
        let mut got = f.clone();
        sort_f32(&mut got, 4);
        let mut want = f;
        want.sort_unstable_by(|x, y| x.total_cmp(y));
        assert!(got.iter().zip(&want).all(|(x, y)| x.to_bits() == y.to_bits()), "f32 n={}", n);
        let c: Vec<char> =
            raw.iter().map(|&x| char::from_u32((x % 0x10FFFF) as u32).unwrap_or('a')).collect();
        let mut got = c.clone();
        sort_char(&mut got, 4);
        let mut want = c;
        want.sort_unstable();
        assert!(got == want, "char n={}", n);
        let b: Vec<bool> = raw.iter().map(|&x| x & 1 == 1).collect();
        let mut got = b.clone();
        sort_bool(&mut got, 4);
        let mut want = b;
        want.sort_unstable();
        assert!(got == want, "bool n={}", n);
    }
}
