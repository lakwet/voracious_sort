//! Tests of the vectorised quicksort of 64-bit keys: against the standard sort, both orders,
//! every length around its limits, the inputs that defeat a pivot.

use super::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn check(name: &str, keys: &[u64]) {
    for flip in [0, 1 << 63] {
        let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
        want.sort_unstable_by_key(|k| k ^ flip);
        sort(&mut got, flip);
        assert!(got == want, "{} {} keys, flip {:x}", name, keys.len(), flip);
    }
}

/// The table of the partition: each mask's set lanes first, in order, then the others,
/// every lane as its two halves.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_split_table() {
    for (mask, halves) in SPLIT.iter().enumerate() {
        let lanes: Vec<u32> = halves.chunks(2).map(|h| h[0] / 2).collect();
        assert!(halves.chunks(2).all(|h| h[0] % 2 == 0 && h[1] == h[0] + 1));
        let set = (mask as u32).count_ones() as usize;
        assert!(lanes[..set].iter().all(|&l| mask >> l & 1 == 1) && lanes[..set].is_sorted());
        assert!(lanes[set..].iter().all(|&l| mask >> l & 1 == 0) && lanes[set..].is_sorted());
        let mut all = lanes.clone();
        all.sort_unstable();
        assert_eq!(all, [0, 1, 2, 3]);
    }
}

/// `median` and `pivot` in both orders.
#[test]
fn vquick64_pivot() {
    assert_eq!((median(1, 2, 3, 0), median(3, 1, 2, 0), median(2, 3, 1, 0)), (2, 2, 2));
    let (minus, sign) = (u64::MAX, 1 << 63);
    assert_eq!((median(minus, 0, 5, 0), median(minus, 0, 5, sign)), (5, 0));
    let keys: Vec<u64> = (0..900).collect();
    let (p, same) = pivot(&keys, 0);
    assert!((300..600).contains(&p) && same == 1);
    assert_eq!(pivot(&[7; 9], 0), (7, 9));
    assert_eq!(pivot(&[5, 7, 9, 7, 7, 1, 7, 2, 3], 0), (7, 4));
}

/// Random keys, few values, one value, sorted, reversed, saws, an organ pipe; lengths
/// around the networks' limit, the registers and the partition's tail.
#[test]
fn vquick64_sorts() {
    let mut rng = Rng(3);
    let lengths = (0..40).chain([63, 64, 65, 127, 128, 129, 130, 131, 132, 133, 1000, 2047,
                                 2048, 2049, 4097, 50_000, 300_001]);
    for n in lengths {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        check("random", &random);
        check("few", &random.iter().map(|k| k % 5 * 0x4000_0000_0000_0001).collect::<Vec<_>>());
        check("two", &random.iter().map(|k| k % 2 * u64::MAX).collect::<Vec<_>>());
        check("one", &vec![0x8000_0000_0000_0000; n]);
        let ends = |k: &u64| [0, u64::MAX, 1 << 63, k >> 1][*k as usize % 4];
        check("ends", &random.iter().map(ends).collect::<Vec<_>>());
        let mut sorted = random.clone();
        sorted.sort_unstable();
        check("sorted", &sorted);
        sorted.reverse();
        check("reversed", &sorted);
        check("saw", &(0..n as u64).map(|i| i % 97).collect::<Vec<_>>());
        check("organ", &(0..n as u64).map(|i| i.min(n as u64 - i)).collect::<Vec<_>>());
        // All but one key equal, the other one where a pivot's sample misses it.
        let mut late = vec![9u64; n];
        if let Some(last) = late.last_mut() {
            *last = 3;
        }
        check("late", &late);
    }
}

/// Keys chosen against the sample's positions: the pivots are the smallest keys, the
/// partitions peel a few keys each; still sorted (the fallback takes over).
#[test]
fn vquick64_against_the_pivot() {
    let n = 200_000usize;
    let mut keys: Vec<u64> = (0..n as u64).map(|i| i + 1000).collect();
    let step = n / 9;
    for i in 0..9 {
        keys[i * step + step / 2] = i as u64;
    }
    check("sampled smallest", &keys);
}

/// A few registers and the tail, for Miri (x86-64 with AVX2).
#[test]
fn miri_vquick64() {
    let mut rng = Rng(5);
    for n in [0usize, 17, 600, 700] {
        let keys: Vec<u64> = (0..n).map(|_| rng.next() % 1000).collect();
        check("miri", &keys);
    }
}

/// Frequent values: one value in most places, a few values in blocks and mixed, a constant
/// piece with other keys where the sample misses them; every key set once.
#[test]
fn vquick64_frequent_values() {
    let mut rng = Rng(17);
    for n in [129usize, 500, 2048, 2049, 20_000, 300_000] {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        let mostly = |k: &u64| if k % 10 < 7 { 42 } else { *k };
        check("mostly one", &random.iter().map(mostly).collect::<Vec<_>>());
        let sixteen = |k: &u64| k % 16 * 0x1111_1111_1111_1111;
        check("sixteen", &random.iter().map(sixteen).collect::<Vec<_>>());
        check("blocks", &(0..n).map(|i| (i * 16 / n) as u64 ^ 5).collect::<Vec<_>>());
        let mut hidden = vec![9u64; n];
        hidden[1] = 3;
        hidden[n - 2] = u64::MAX;
        check("hidden", &hidden);
    }
}

/// One value everywhere but at one place, which the sample does not read: every place of a
/// block of the check and around its limits, a key under and a key over the value.
#[test]
fn vquick64_one_value_but_one() {
    for n in [129usize, 191, 192, 193, 1000, 2049] {
        for at in (0..n).filter(|at| *at < 70 || at % 32 < 2 || at % 32 > 29 || n - at < 70) {
            for other in [0, u64::MAX] {
                let mut keys = vec![7u64; n];
                keys[at] = other;
                check("one value but one", &keys);
            }
        }
    }
}

/// A piece given with a key that none of its keys is under: its smallest key (present or
/// not in the pivots' samples), a smaller key that the piece does not hold, none; pieces
/// cut through the buffer and in place, few values and distinct ones; lengths around the
/// networks' limits of both forms (AVX2, and AVX-512 where the CPU has it).
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_low_key() {
    if !available() {
        return;
    }
    let mut rng = Rng(23);
    for n in [129usize, 257, 1000, 2048, 2049, 60_000] {
        for values in [1u64, 2, 3, 16, u64::MAX] {
            for flip in [0, 1 << 63] {
                let key = |_| (rng.next() % values).wrapping_mul(0x1000_0000_0000_0001);
                let keys: Vec<u64> = (0..n).map(key).collect();
                let mut want = keys.clone();
                want.sort_unstable_by_key(|k| k ^ flip);
                // Under every key of the piece in its order, without being one of them.
                let below = want[0].wrapping_sub(u64::from(want[0] ^ flip != 0));
                for low in [None, Some(want[0]), Some(below)] {
                    let mut got = keys.clone();
                    let mut room = vec![0u64; ROOM];
                    // SAFETY: AVX2 and POPCNT detected; `room` holds `ROOM` keys.
                    unsafe { avx2::quick(&mut got, flip, DEPTH, room.as_mut_ptr(), low) };
                    let case = (n, values, flip, low);
                    assert!(got == want, "keys, values, flip, low: {:?}", case);
                }
            }
        }
    }
}

/// The AVX2 form on a CPU that also has the AVX-512 one (where `sort` no longer takes it):
/// the shapes of `vquick_sorts`, lengths around the rounds of its partition in place.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_narrow_form_sorts() {
    if !available() {
        return;
    }
    let mut rng = Rng(31);
    for n in [2049usize, 2080, 2081, 2176, 2177, 9000, 70_001] {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        let shapes = [
            random.clone(),
            random.iter().map(|k| k % 5 * 0x4000_0000_0000_0001).collect(),
            (0..n as u64).rev().collect(),
            (0..n as u64).map(|i| i % 97).collect(),
        ];
        for keys in &shapes {
            for flip in [0, 1 << 63] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable_by_key(|k| k ^ flip);
                let mut room = vec![0u64; ROOM];
                // SAFETY: AVX2 and POPCNT detected; `room` holds `ROOM` keys.
                unsafe { avx2::quick(&mut got, flip, DEPTH, room.as_mut_ptr(), None) };
                assert!(got == want, "{} keys, flip {:x}", n, flip);
            }
        }
    }
}

/// The smallest key met by the pivots again and again: a constant start, then larger keys;
/// the keys equal to it are set once, whatever the side they come from.
#[test]
fn vquick64_smallest_frequent() {
    let mut rng = Rng(29);
    for n in [300usize, 5000, 100_000] {
        for share in [2, 10, 100] {
            let keys: Vec<u64> = (0..n)
                .map(|_| if rng.next().is_multiple_of(share) { rng.next() | 1 } else { 0 })
                .collect();
            check("smallest frequent", &keys);
            check("largest frequent", &keys.iter().map(|k| !k).collect::<Vec<_>>());
        }
    }
}

/// The distinct keys of a sample: in order for both signs, none past `FEW`.
#[test]
fn vquick64_few_of() {
    assert_eq!(few_of(&[7; 9], 0), Some(([7, 0, 0, 0], 1)));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 1, 9, 5, 3], 0), Some(([1, 3, 5, 9], 4)));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 1, 9, 5, 2], 0).map(|f| f.1), Some(4));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 4, 9, 5, 3], 0), None);
    let minus = u64::MAX;
    assert_eq!(few_of(&[minus, 0, 0, 2, minus, 2, 0, 0, 0], 1 << 63), Some(([minus, 0, 2, 0], 3)));
    assert_eq!(pivot_of(&sample(&[7; 90]), 0), (7, 9));
}

/// `counted`: pieces of one to four values sorted, every length around the blocks; a key
/// with another value at each place of a block and at both ends refuses the piece, which
/// is left as it was.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_counted() {
    if !available() {
        return;
    }
    let mut rng = Rng(37);
    let values = [1u64 << 63, 3, u64::MAX, 0x7FFF_FFFF_0000_0000];
    for n in [1usize, 15, 16, 17, 31, 32, 33, 257, 1000] {
        for count in 1..=FEW {
            let keys: Vec<u64> = (0..n).map(|_| values[rng.next() as usize % count]).collect();
            let mut given = values[..count].to_vec();
            given.sort_unstable();
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            // SAFETY: AVX2 and POPCNT detected.
            assert!(unsafe { avx2::counted(&mut got, &given) }, "{} keys, {} values", n, count);
            assert!(got == want, "{} keys, {} values", n, count);
            for at in (0..n).filter(|at| *at < 40 || n - at < 40) {
                let mut other = keys.clone();
                other[at] = 12345;
                let before = other.clone();
                // SAFETY: AVX2 and POPCNT detected.
                assert!(!unsafe { avx2::counted(&mut other, &given) }, "{} keys, at {}", n, at);
                assert!(other == before, "{} keys, at {}: written", n, at);
            }
        }
    }
}

/// Few values with keys of other values where the samples miss them: at the end, at the
/// start, one in a thousand; signed and unsigned.
#[test]
fn vquick64_few_values_but_some() {
    let mut rng = Rng(41);
    for n in [300usize, 4097, 20_000, 200_000] {
        for count in [2u64, 3, 4, 5, 8] {
            let few: Vec<u64> = (0..n).map(|_| (rng.next() % count) << 61).collect();
            check("few", &few);
            let mut late = few.clone();
            late[n - 1] = 77;
            check("late", &late);
            let mut early = few.clone();
            early[0] = u64::MAX - 5;
            check("early", &early);
            let rare = |(i, k): (usize, &u64)| if i % 1000 == 999 { i as u64 } else { *k };
            check("rare", &few.iter().enumerate().map(rare).collect::<Vec<_>>());
        }
    }
}
