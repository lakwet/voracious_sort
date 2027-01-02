use super::*;
use crate::testing::Rng;

/// Every size up to the limit and past it: random keys, three values, the largest and the smallest,
/// in order, backwards, nearly in order, a key that spoils the order at the end or in the middle.
#[test]
fn tiny_sorts() {
    let mut r = Rng(160);
    let limit = (micro::most32() << BLOCKS_LOG_32).max(150) + 3;
    for n in 0..=limit {
        for shape in 0..8 {
            let keys: Vec<u64> = (0..n as u64)
                .map(|i| match shape {
                    0 => r.next(),
                    1 => (r.next() % 3) << 61,
                    2 => [0, u64::MAX, 1 << 63][(r.next() % 3) as usize],
                    3 => i << 40,
                    4 => u64::MAX - (i << 40),
                    5 => (i << 40) + (r.next() >> 21),
                    6 if i + 1 == n as u64 => 5 << 40,
                    7 if i == n as u64 / 2 => 0,
                    _ => (i + 9) << 40,
                })
                .collect();
            let blocks = micro::most64() * BLOCKS_64;
            let few = n > micro::most64() << FEW_BLOCKS_LOG_64 && few_values(&keys);
            let done = n <= blocks && blocks > 0 && !few;
            check(&keys, |b| b, |b| b, done, sort64);
            check(&keys, |b| b ^ 1 << 63, |b| b ^ 1 << 63, done, sort64);
            let keys: Vec<u32> = keys.iter().map(|k| (k >> 32) as u32).collect();
            let float = |b: u32| b ^ (((b as i32 >> 31) as u32) >> 1 | 1 << 31);
            let back = |k: u32| k ^ ((!(k as i32 >> 31) as u32) >> 1 | 1 << 31);
            check(&keys, float, back, n <= micro::most32() && micro::most32() > 0, block32);
            for log in 0..=BLOCKS_LOG_32 {
                let done = n <= micro::most32() << log && micro::most32() > 0;
                check(&keys, |b| b, |b| b, done, |b, _, _| sort32(b, 0, log));
                check(&keys, |b| !b, |b| !b, done, |b, _, _| sort32(b, u32::MAX, log));
            }
        }
    }
}

/// The keys sorted by their code when `done`, else left as they were.
fn check<T: Bits + std::fmt::Debug, E: Fn(T) -> T + Copy, D: Fn(T) -> T + Copy>(
    keys: &[T],
    encode: E,
    decode: D,
    done: bool,
    sort: impl Fn(&mut [T], E, D) -> bool,
) {
    let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
    assert_eq!(sort(&mut got, encode, decode), done, "{} keys", keys.len());
    if done {
        want.sort_unstable_by_key(|&k| encode(k));
    }
    assert!(got == want, "{} keys: {:?}", keys.len(), keys);
}

/// 16 bits, unsigned and signed: every size up to the limit and past it, of each kind.
#[test]
fn tiny_sorts_16() { sorts_16(0..=(micro::most32().max(100) << BLOCKS_LOG_16) + 2) }

fn sorts_16(sizes: impl Iterator<Item = usize>) {
    let mut r = Rng(161);
    for n in sizes {
        for shape in 0..7 {
            let keys: Vec<u16> = (0..n as u16)
                .map(|i| match shape {
                    0 => r.next() as u16,
                    1 => (r.next() % 3) as u16 * 0x7FFF,
                    2 => i,
                    3 => u16::MAX - i,
                    4 if i as usize + 1 == n => 1,
                    5 if i as usize == n / 2 => 0,
                    6 => 7,
                    _ => i + 5,
                })
                .collect();
            for flip in [0, 1 << 15] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                let done = blocks16(&mut got, |key| key ^ flip, |key| key ^ flip);
                assert_eq!(done, n > 0 && n <= micro::most32() << BLOCKS_LOG_16, "{} keys", n);
                want.sort_unstable_by_key(|key| key ^ flip);
                assert!(got == if done { want } else { keys.clone() }, "{} keys, {}", n, shape);
            }
        }
    }
}

/// `block64`: sorts up to one block where the CPU has the networks, leaves more keys as they were.
#[test]
fn tiny_one_block_64() {
    let (mut r, most) = (Rng(162), micro::most64());
    for n in 0..=most.max(60) + 2 {
        let keys: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let (mut got, mut want) = (keys.clone(), keys.clone());
        want.sort_unstable_by_key(|key| !key);
        let done = block64(&mut got, |key| !key, |code| !code);
        assert_eq!(done, most > 0 && n <= most, "{} keys", n);
        assert!(got == if done { want } else { keys }, "{} keys", n);
    }
}

#[test]
fn miri_tiny_16() { sorts_16(vec![1, 33, 50, 112, 200].into_iter()) }

/// Counted when the keys hold in fewer values than there are, whatever the key that is far.
#[test]
fn tiny_counted() {
    let mut r = Rng(12);
    for n in [113usize, 129, 200, 448, 1000] {
        for (width, far) in
            [(1, None), (n - 1, None), (n + 40, None), (50, Some(3)), (50, Some(n - 1))]
        {
            let mut keys: Vec<u64> =
                (0..n).map(|_| (1 << 63) - 20 + r.next() % width as u64).collect();
            keys[1] = (1 << 63) - 20;
            keys[2] = (1 << 63) - 21 + width as u64;
            if let Some(at) = far {
                keys[at] = 9;
            }
            let mut got = keys.clone();
            let flip = |k: u64| k ^ 1 << 63;
            let mut want = keys.clone();
            let narrow = far.is_none() && width <= n;
            // Compared by `flip`, these keys go from the largest ones to the smallest: not narrow.
            assert!(!counted(&mut got, &flip, &flip, 1) || width <= 20, "{} keys, {}", n, width);
            got.clone_from(&keys);
            assert_eq!(
                counted(&mut got, &|k| k, &|k| k, 1),
                narrow,
                "{} keys, {}, {:?}",
                n,
                width,
                far
            );
            if narrow {
                want.sort_unstable();
            }
            assert!(got == want, "{} keys, {}", n, width);
        }
    }
}

/// Every size that `merged64` takes, random keys and far values with their neighbours; a few values
/// and longer arrays are left as they were.
#[test]
fn tiny_merged() {
    let mut r = Rng(7);
    for n in (2..=MERGED_MOST)
        .step_by(if cfg!(miri) { 101 } else { 1 })
        .chain(MERGED_MOST - 4..MERGED_MOST + 6)
    {
        let far: Vec<u64> = (0..64).map(|_| r.next() >> 32 << 32).collect();
        for shape in 0..3 {
            let keys: Vec<u64> = (0..n)
                .map(|_| match shape {
                    0 => r.next(),
                    1 => far[(r.next() % 64) as usize] | r.next() >> 32,
                    _ => far[(r.next() % 3) as usize],
                })
                .collect();
            let done = available() && n <= MERGED_MOST && !few_values(&keys);
            let (mut got, mut want) = (keys.clone(), keys);
            assert_eq!(merged64(&mut got, |b| b ^ 1 << 63, |b| b ^ 1 << 63), done);
            if done {
                want.sort_unstable_by_key(|k| k ^ 1 << 63);
            }
            assert!(got == want, "{} keys, shape {}", n, shape);
        }
    }
}

/// The order is seen when it is there, whatever the place of the key that breaks it.
#[test]
fn tiny_in_order() {
    let sorted = |a: &[u32]| a.windows(2).all(|p| p[0] <= p[1]);
    for n in 0..70u32 {
        let up: Vec<u32> = (0..n).map(|i| i / 2 * 10).collect();
        let down: Vec<u32> = up.iter().rev().copied().collect();
        for keys in [&up, &down] {
            let mut got = keys.clone();
            assert!(in_order(&mut got, &|k| k) && got == up, "{} keys", n);
            for at in 0..n as usize {
                for value in [5, u32::MAX] {
                    let mut got = keys.clone();
                    got[at] = value;
                    let (before, back) =
                        (got.clone(), got.iter().rev().copied().collect::<Vec<_>>());
                    let ordered = sorted(&got) || sorted(&back);
                    assert_eq!(in_order(&mut got, &|k| k), ordered, "{} keys, {}", n, at);
                    assert!(if ordered { sorted(&got) } else { got == before });
                }
            }
        }
    }
}

/// 16 values are few, keys at random are not. (Keys at a regular distance may be taken for few: the
/// chain sorts them then.)
#[test]
fn tiny_few_values() {
    let mut r = Rng(8);
    for n in 32..900 {
        let few: Vec<u64> = (0..16).map(|_| r.next()).collect();
        let keys: Vec<u64> = (0..n).map(|_| few[(r.next() % 16) as usize]).collect();
        assert!(few_values(&keys), "{} keys", n);
        let keys: Vec<u64> = (0..n).map(|_| r.next()).collect();
        assert!(!few_values(&keys), "{} keys", n);
    }
}

/// Small arrays of each kind for Miri: one block, two, four, counted, in order, floats, merged.
#[test]
fn miri_tiny() {
    let mut r = Rng(5);
    for n in [1usize, 2, 7, 20, 33, 57, 100, 130, 230] {
        for narrow in [false, true] {
            let keys: Vec<u64> =
                (0..n).map(|_| if narrow { r.next() % 50 } else { r.next() }).collect();
            let mut want = keys.clone();
            want.sort_unstable();
            for merged in [false, true] {
                let mut got = keys.clone();
                let done = if merged {
                    merged64(&mut got, |k| k, |k| k)
                } else {
                    sort64(&mut got, |k| k, |k| k)
                };
                assert!(got == if done { &want[..] } else { &keys[..] }, "u64, {} keys", n);
            }
            let keys: Vec<u32> =
                keys.iter().map(|&k| if narrow { k as u32 } else { (k >> 32) as u32 }).collect();
            let mut want = keys.clone();
            want.sort_unstable_by_key(|k| k ^ 1 << 31);
            let mut got = keys.clone();
            let done = sort32(&mut got, 1 << 31, BLOCKS_LOG_32);
            assert!(got == if done { &want[..] } else { &keys[..] }, "i32, {} keys", n);
        }
    }
}

/// 64-bit keys of few values near one another: counted, by an encoding that turns bits over and by
/// one that does not; far from one another: refused and left as they were, over two blocks of keys.
#[test]
fn few_values_counted_or_refused() {
    let mut r = Rng(41);
    for n in [1usize, 60, 65, 100, 128, 129, 150, 200, 256] {
        for values in [1u64, 2, 12, 16] {
            for apart in [1, 3, 1 << 40] {
                let keys: Vec<u64> =
                    (0..n).map(|_| (1 << 50) + r.next() % values * apart).collect();
                for flip in [0, 1 << 63, u64::MAX] {
                    check(&keys, |key| key ^ flip, |code| code ^ flip);
                }
                // The order of the floats: their bits all turned over under a sign.
                let code = |bits: u64| bits ^ ((bits as i64 >> 63) as u64 | 1 << 63);
                let bits = |code: u64| code ^ ((!code as i64 >> 63) as u64 | 1 << 63);
                let signed: Vec<u64> = keys.iter().map(|&k| k ^ (k & 1) << 63).collect();
                check(&signed, code, bits);
            }
        }
    }
    fn check(keys: &[u64], encode: impl Fn(u64) -> u64 + Copy, decode: impl Fn(u64) -> u64) {
        let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
        if sort64(&mut got, encode, decode) {
            want.sort_unstable_by_key(|&key| encode(key));
        }
        assert!(got == want, "{} keys, {:x}..", keys.len(), keys[0]);
    }
}

/// `counted64`, whose answer depends on the spread of the keys alone: from `least` values to one
/// less than the keys, the first and the last key (looked at both) at the ends of the range.
#[test]
fn counted_from_least_values() {
    let mut r = Rng(43);
    for n in [151usize, 300, 2048] {
        for values in [1u64, 2, 4, 5, 6, 100, n as u64, n as u64 + 1, 1 << 40] {
            for least in [1usize, 5] {
                let mut keys: Vec<u64> = (0..n).map(|_| (1 << 50) + r.next() % values).collect();
                keys[0] = 1 << 50;
                keys[n - 1] = (1 << 50) + values - 1;
                for flip in [0, 1 << 63, u64::MAX] {
                    let (mut got, mut want) = (keys.clone(), keys.clone());
                    let done = counted64(&mut got, |key| key ^ flip, |code| code ^ flip, least);
                    assert_eq!(done, (least..=n).contains(&(values as usize)), "{} {}", n, values);
                    if done {
                        want.sort_unstable_by_key(|&key| key ^ flip);
                    }
                    assert!(got == want, "{} keys, {} values", n, values);
                }
            }
        }
    }
}
