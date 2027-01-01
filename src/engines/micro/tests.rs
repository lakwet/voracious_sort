use super::*;
use crate::testing::Rng;

/// Every size: keys that differ in many of their low bits or in few, equal ones, the largest and
/// the smallest; the shared bits come back, the keys before are not touched, `OVER` at most are
/// after.
macro_rules! sorts {
    ($name:ident, $t:ty, $most:ident, $sort_to:ident, $flip:expr, $lows:expr) => {
        #[test]
        fn $name() {
            let mut r = Rng(52);
            for turn in 0..60 {
                let low = <$t>::MAX >> $lows[turn % 6];
                for n in 1..=$most() {
                    let high = r.next() as $t & !low;
                    let mut from: Vec<$t> = (0..n)
                        .map(|_| match r.next() % 8 {
                            0 if turn % 2 == 0 => high | low,
                            1 if turn % 3 == 0 => high,
                            _ => high | (r.next() as $t & low),
                        })
                        .collect();
                    from.extend((0..OVER).map(|_| r.next() as $t));
                    let mut to = vec![7 as $t; n + OVER + 9];
                    // SAFETY: `OVER` keys more on both sides.
                    unsafe { $sort_to(from.as_ptr(), to.as_mut_ptr().add(4), n, low) };
                    from.truncate(n);
                    from.sort_unstable_by_key(|k| k ^ $flip(low));
                    assert!(to[4..4 + n] == from[..], "{} keys, low {:x}", n, low);
                    assert!(to[..4] == [7; 4] && to[4 + n + OVER..].iter().all(|&k| k == 7));
                }
            }
        }
    };
}
// The bits of `low` are flipped in 32 bits, those that vary in 64.
sorts!(micro_sorts_32, u32, most32, sort_to32, |low| low, [0, 0, 5, 12, 25, 31]);
sorts!(micro_sorts_64, u64, most64, sort_to64, |_| 0, [0, 12, 12, 20, 40, 63]);

/// The merges put in order every pair of sorted halves of zeros and ones: so, being fixed lists of
/// exchanges, every pair of sorted halves. Up to the most keys merged in the library.
macro_rules! merges {
    ($name:ident, $t:ty, $most:ident, $by_blocks:ident, $largest:expr, $low:expr) => {
        #[test]
        fn $name() {
            if $most() == 0 {
                return;
            }
            let largest: usize = if cfg!(miri) { 128 } else { $largest };
            let (mut from, mut to) =
                (vec![0 as $t; largest + 64 + OVER], vec![0 as $t; largest + 64 + OVER]);
            for n in (4..).map(|log| 1usize << log).take_while(|&n| n <= largest) {
                let blocks = n.div_ceil($most()).next_power_of_two();
                let levels = blocks.trailing_zeros().max(1);
                let step = [1, 1, 1, 3, 11][n.ilog2().saturating_sub(7).min(4) as usize];
                for first in (0..=n / 2).step_by(step) {
                    for second in (0..=n / 2).step_by(step).chain(Some(n / 2)) {
                        for i in 0..n / 2 {
                            from[i] = (i >= first) as $t;
                            from[n / 2 + i] = (i >= second) as $t;
                        }
                        // SAFETY: room for every block, `OVER` keys more.
                        let back = unsafe {
                            $by_blocks(from.as_mut_ptr(), to.as_mut_ptr(), n, levels, $low)
                        };
                        let got = if back { &from } else { &to };
                        let zeros = first + second;
                        let right =
                            got[..n].iter().enumerate().all(|(i, &k)| k == (i >= zeros) as $t);
                        assert!(right, "{} keys, {} and {} zeros", n, first, second);
                    }
                }
            }
        }
    };
}
merges!(micro_merges_32, u32, most32, by_blocks32, 1024, 0);
merges!(micro_merges_64, u64, most64, by_blocks64, 2048, u64::MAX);

/// By blocks, every size up to 8 of them: random keys, few values, the largest one.
macro_rules! blocks {
    ($name:ident, $t:ty, $most:ident, $by_blocks:ident, $flip:expr) => {
        #[test]
        fn $name() {
            let mut r = Rng(9);
            let most = $most();
            for levels in 0..4 {
                for n in (most << levels) / 2 + 1..=most << levels {
                    for shape in 0..4 {
                        let make = |x: u64| match shape {
                            0 => x as $t,
                            3 => (x >> 40) as $t,
                            1 => (x % 3) as $t,
                            _ => <$t>::MAX - (x % 2) as $t,
                        };
                        let keys: Vec<$t> = (0..n).map(|_| make(r.next())).collect();
                        let mut want = keys.clone();
                        // Every bit may vary, or no more than do.
                        let varying = keys.iter().fold(0, |v, k| v | k ^ keys[0]);
                        let few =
                            if varying == 0 { 0 } else { <$t>::MAX >> varying.leading_zeros() };
                        for &low in &[<$t>::MAX, few] {
                            want.sort_unstable_by_key(|k| k ^ $flip(low));
                            let mut from = keys.clone();
                            from.resize((most << levels) + OVER, 7);
                            let mut to = vec![9 as $t; (most << levels) + OVER];
                            // SAFETY: room for every block, `OVER` keys more.
                            let back = unsafe {
                                $by_blocks(from.as_mut_ptr(), to.as_mut_ptr(), n, levels, low)
                            };
                            let got = if back { &from } else { &to };
                            assert!(
                                got[..n] == want[..],
                                "{} keys, {} levels, {} {:b}",
                                n,
                                levels,
                                shape,
                                low
                            );
                        }
                    }
                }
            }
        }
    };
}
blocks!(micro_blocks_32, u32, most32, by_blocks32, |low| low);
blocks!(micro_blocks_64, u64, most64, by_blocks64, |_| 0);

#[test]
fn micro_most() {
    assert!(most64() <= 64 && most32() <= 128);
}

/// 64-bit keys that share 3 bits and more, up to those whose every other bit is set: as floats, as
/// the standard sort, whatever the bits they share.
#[test]
fn micro_floats_to_the_limit() {
    let most = most64();
    let mut r = Rng(41);
    for low_bits in [1, 11, 51, 52, 53, 60, LOW] {
        let low = (1u64 << low_bits) - 1;
        for shared in [0, u64::MAX, 1 << 63, 1 << 62, 5 << 61, 0x7FF << 52] {
            for n in (1..=most).step_by(7) {
                let mut from: Vec<u64> = (0..n)
                    .map(|i| match i % 5 {
                        0 => low,
                        1 => low - r.next() % 2,
                        2 => (r.next() % 3) & low,
                        _ => r.next() & low >> (r.next() % u64::from(low_bits)),
                    })
                    .map(|key| key & low | shared & !low)
                    .collect();
                let mut want = from.clone();
                want.sort_unstable();
                from.resize(n + OVER, 0);
                let mut to = vec![0; n + OVER];
                // SAFETY: `n` keys, at most `most`, `OVER` more on both sides.
                unsafe { sort_to64(from.as_ptr(), to.as_mut_ptr(), n, low) };
                assert!(to[..n] == want[..], "{} bits, {:x}, {} keys", low_bits, shared, n);
            }
        }
    }
}
