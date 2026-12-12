//! Unit tests of `v2/engines/bytes.rs` (a child module: sees its private items).

use super::*;
use crate::v2::testing::*;

#[test]
fn counting_and_order() {
    for_each_case::<u8>(|shape, raw| {
        if raw.is_empty() {
            return;
        }
        let mut expected = raw.to_vec();
        expected.sort_unstable();
        let mut got = raw.to_vec();
        count::<0>(&mut got);
        assert!(got == expected, "u8 {} n={}", shape, raw.len());
        // i8 through its bits.
        let signed: Vec<i8> = raw.iter().map(|&x| x as i8).collect();
        let mut bits: Vec<u8> = signed.iter().map(|&x| x as u8).collect();
        count::<0x80>(&mut bits);
        let got: Vec<i8> = bits.iter().map(|&x| x as i8).collect();
        let mut expected = signed.clone();
        expected.sort_unstable();
        assert!(got == expected, "i8 {} n={}", shape, raw.len());
        // The order check: true exactly on sorted, reversed, constant.
        let mut a = raw.to_vec();
        let sorted = a.windows(2).all(|p| p[0] <= p[1]);
        let reversed = a.windows(2).all(|p| p[0] >= p[1]);
        assert_eq!(sorted_or_reversed(&mut a), sorted || reversed, "{}", shape);
        if sorted || reversed {
            assert!(a.windows(2).all(|p| p[0] <= p[1]), "{}", shape);
        } else {
            assert_eq!(a, raw.to_vec(), "{}", shape);
        }
    });
}

/// The size limits of the byte sort: the equal test's first block and its
/// large blocks, the order scan by blocks (`ORDER_MIN`), the fill's tiers
/// (`FIXED_MIN`) and the counters' width (u16 up to 65535 keys); at each,
/// sorted, reversed, equal, one key out of place at the very end, few values
/// and every value.
#[test]
fn size_limits() {
    let limits = [
        EQ_HEAD - 1,
        EQ_HEAD,
        EQ_HEAD + 1,
        EQ_HEAD + EQ_BLOCK - 1,
        EQ_HEAD + EQ_BLOCK,
        EQ_HEAD + EQ_BLOCK + 1,
        ORDER_MIN - 1,
        ORDER_MIN,
        ORDER_MIN + 1,
        ORDER_MIN + ORDER_BLOCK + 1,
        FIXED_MIN - 1,
        FIXED_MIN,
        FIXED_MIN + 1,
        u16::MAX as usize,
        u16::MAX as usize + 1,
    ];
    for &n in &limits {
        let mut x = n as u64 | 1;
        let mut rnd = move || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        let asc: Vec<u8> = (0..n).map(|i| (i * 256 / n) as u8).collect();
        let mut last_out = asc.clone();
        *last_out.last_mut().unwrap() = 0;
        let mut equal_but_last = vec![7u8; n];
        *equal_but_last.last_mut().unwrap() = 8;
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("asc", asc.clone()),
            ("desc", asc.iter().rev().copied().collect()),
            ("equal", vec![9; n]),
            ("equal but last", equal_but_last),
            ("asc, last out", last_out),
            ("few", (0..n).map(|_| [3u8, 200, 77][(rnd() % 3) as usize]).collect()),
            ("all", (0..n).map(|_| rnd() as u8).collect()),
        ];
        for (shape, raw) in cases {
            let sorted = raw.windows(2).all(|p| p[0] <= p[1]);
            let reversed = raw.windows(2).all(|p| p[0] >= p[1]);
            let mut a = raw.clone();
            assert_eq!(sorted_or_reversed(&mut a), sorted || reversed, "{} n={}", shape, n);
            if !(sorted || reversed) {
                assert!(a == raw, "untouched {} n={}", shape, n);
            }
            let mut want = raw.clone();
            want.sort_unstable();
            let mut got = raw.clone();
            count::<0>(&mut got);
            assert!(got == want, "count u8 {} n={}", shape, n);
            let mut want: Vec<i8> = raw.iter().map(|&x| x as i8).collect();
            want.sort_unstable();
            let mut got = raw.clone();
            count::<0x80>(&mut got);
            let got: Vec<i8> = got.iter().map(|&x| x as i8).collect();
            assert!(got == want, "count i8 {} n={}", shape, n);
        }
    }
}
