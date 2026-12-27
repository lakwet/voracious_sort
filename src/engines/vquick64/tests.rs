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
    let lengths = (0..40).chain([
        63, 64, 65, 127, 128, 129, 130, 131, 132, 133, 1000, 2047, 2048, 2049, 4097, 50_000,
        300_001,
    ]);
    for n in lengths {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        check("random", &random);
        check(
            "few",
            &random.iter().map(|k| (k % 5).wrapping_mul(0x4000_0000_0000_0001)).collect::<Vec<_>>(),
        );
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
            random.iter().map(|k| (k % 5).wrapping_mul(0x4000_0000_0000_0001)).collect(),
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

/// The cut, called directly: both orders, with and without the pivot's equals,
/// pieces around the buffer's size, pivots that are a key, the smallest and the largest
/// values (no value after the largest: every key goes first).
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_cut() {
    if !available() {
        return;
    }
    let mut rng = Rng(77);
    let mut room = vec![0u64; TOP];
    for n in [129, 600, TOP - 1, TOP, TOP + 1, 3 * TOP + 5] {
        for span in [u64::MAX, 16, 3] {
            let keys: Vec<u64> = (0..n)
                .map(|_| {
                    let k = rng.next() % span;
                    // Narrow spans next to the ends of both orders.
                    if span < u64::MAX {
                        k.wrapping_sub(span / 2) ^ (1 << 63)
                    } else {
                        k
                    }
                })
                .collect();
            for flip in [0u64, 1 << 63] {
                for pivot in [keys[0], keys[n / 2], flip, !flip, 1 << 63, (1 << 63) - 1] {
                    for equal in [false, true] {
                        let mut got = keys.clone();
                        // SAFETY: AVX2 and POPCNT detected; `room` holds `TOP` keys.
                        let first =
                            unsafe { avx2::cut(&mut got, pivot, flip, equal, room.as_mut_ptr()) };
                        let goes = |k: u64| (k ^ flip) < (pivot ^ flip) || equal && k == pivot;
                        let tag = format!("{n} keys, flip {flip:x}, pivot {pivot:x}, {equal}");
                        assert_eq!(first, keys.iter().filter(|&&k| goes(k)).count(), "{}", tag);
                        assert!(got[..first].iter().all(|&k| goes(k)), "{}", tag);
                        assert!(!got[first..].iter().any(|&k| goes(k)), "{}", tag);
                        let (mut a, mut b) = (got, keys.clone());
                        a.sort_unstable();
                        b.sort_unstable();
                        assert!(a == b, "{}", tag);
                    }
                }
            }
        }
    }
}

/// The whole sort on values at the ends of both orders (the equal cut of the largest
/// value), few values and random keys.
#[test]
fn vquick64_values_at_the_ends() {
    let mut rng = Rng(78);
    for n in [300, 5000, 70_000] {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        check("plain random", &random);
        for values in [5u64, 16, 100] {
            let few: Vec<u64> = (0..n).map(|_| rng.next() % values).collect();
            check("plain few", &few);
            let high: Vec<u64> = few.iter().map(|k| u64::MAX - k).collect();
            check("plain few high", &high);
            let middle: Vec<u64> = few.iter().map(|k| (1u64 << 63) - 3 + k).collect();
            check("plain few middle", &middle);
        }
    }
}

/// `distinct`: the values in their order when they fit, none past the limit.
#[test]
fn vquick64_distinct() {
    assert_eq!(distinct::<5, 3>(&[4, 2, 4, 9, 2], 0), Some(([2, 4, 9], 3)));
    assert_eq!(distinct::<5, 2>(&[4, 2, 4, 9, 2], 0), None);
    assert_eq!(distinct::<3, 4>(&[1, 1 << 63, 1], 1 << 63), Some(([1 << 63, 1, 0, 0], 2)));
}

/// `many_of`: the values of a piece with `MANY` values or fewer; none with one more.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_many_of() {
    let mut rng = Rng(82);
    let keys: Vec<u64> = (0..100 * WIDE_SAMPLE).map(|_| 3 * (rng.next() % MANY as u64)).collect();
    let (values, count) = many_of(&keys, 0).unwrap();
    // Every sampled value once, in order; most of the 16 are met by 64 keys.
    assert!(count > MANY / 2 && values[..count].windows(2).all(|w| w[0] < w[1]));
    assert!(values.iter().all(|v| v % 3 == 0));
    let more: Vec<u64> = (0..WIDE_SAMPLE as u64).map(|i| i % (MANY as u64 + 1)).collect();
    assert_eq!(many_of(&more, 0), None);
}

/// `counted_many`, both widths: every count of values, lengths around the registers and
/// the checked chunks; sorted when the keys hold only the values, and with one other key
/// anywhere (first, last, around a chunk's end) false and nothing written.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_counted_many() {
    if !available() {
        return;
    }
    let mut rng = Rng(80);
    for n in [1, 7, 8, 9, 100, 511, 512, 513, 1030, 20_001] {
        for count in 1..=MANY {
            let given: Vec<u64> = (0..count as u64).map(|i| i * 1000 + (1 << 63) - 4000).collect();
            let keys: Vec<u64> =
                (0..n).map(|_| given[(rng.next() % count as u64) as usize]).collect();
            let run = |keys: &mut [u64]| {
                // SAFETY: AVX2 detected.
                unsafe {
                    if count <= MANY / 2 && rng_bit(n + count) {
                        avx2::counted_many::<{ MANY / 2 }>(keys, &given)
                    } else {
                        avx2::counted_many::<MANY>(keys, &given)
                    }
                }
            };
            let (mut got, mut want) = (keys.clone(), keys.clone());
            want.sort_unstable();
            assert!(run(&mut got), "{} keys, {} values", n, count);
            assert!(got == want, "{} keys, {} values", n, count);
            for at in [0, n / 2, n - 1, 511.min(n - 1), 512.min(n - 1)] {
                let mut other = keys.clone();
                other[at] = 77;
                let before = other.clone();
                assert!(!run(&mut other), "{} keys, at {}", n, at);
                assert!(other == before, "{} keys, at {}", n, at);
            }
        }
    }
}

/// A choice that follows its argument (both widths of `counted_many` get every count).
#[cfg(target_arch = "x86_64")]
fn rng_bit(x: usize) -> bool { x.is_multiple_of(2) }

/// `counted_many` under Miri: both widths, a tail after the registers.
#[cfg(target_arch = "x86_64")]
#[test]
fn miri_vquick64_counted_many() {
    if !available() {
        return;
    }
    let keys: Vec<u64> = (0..107u64).map(|i| (i * 7) % 12).collect();
    let (mut got, mut want) = (keys.clone(), keys.clone());
    want.sort_unstable();
    let values: Vec<u64> = (0..12).collect();
    // SAFETY: AVX2 detected.
    assert!(unsafe { avx2::counted_many::<MANY>(&mut got, &values) });
    assert!(got == want);
    let mut few: Vec<u64> = keys.iter().map(|k| k % 3).collect();
    // SAFETY: AVX2 detected.
    assert!(unsafe { avx2::counted_many::<{ MANY / 2 }>(&mut few, &values[..3]) });
    assert!(few.is_sorted());
    // SAFETY: AVX2 detected.
    assert!(!unsafe { avx2::counted_many::<{ MANY / 2 }>(&mut got, &values[..3]) });
}

/// The whole sort with pieces larger than the L2 (a small one forced): few values counted
/// in one read and written by streaming stores, with a rare other value, and random keys.
#[test]
fn vquick64_large_pieces_of_few_values() {
    let mut rng = Rng(81);
    let _cache = crate::testing::ForcedCache::new(64 << 10);
    for n in [5000, 70_000, 400_000] {
        let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        check("many random", &random);
        for values in [3u64, 5, 12, 16, 17, 40] {
            let few: Vec<u64> = (0..n).map(|_| (rng.next() % values) * 9).collect();
            check("many few", &few);
            let mut rare = few.clone();
            rare[n - 1] = 1;
            rare[n / 3] = u64::MAX;
            check("many few and rare", &rare);
        }
    }
}

/// `many`: only pieces larger than the L2 whose sample holds a value twice.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_many() {
    let _cache = crate::testing::ForcedCache::new(64 << 10);
    let (twice, once) = ([1, 2, 3, 4, 5, 6, 7, 8, 1], [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert!(many((8 << 10) + 1, &twice) && !many(8 << 10, &twice));
    assert!(!many(1 << 20, &once));
}

/// `stream_values`: runs of every length around a register and its alignment, from every
/// offset of the first key.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick64_stream_values() {
    if !available() {
        return;
    }
    for offset in 0..9 {
        for counts in [[0usize, 1, 7], [8, 9, 0], [3, 40, 17], [64, 0, 5]] {
            let n: usize = counts.iter().sum();
            let mut keys = vec![99u64; offset + n + 1];
            // SAFETY: AVX2 detected.
            unsafe { avx2::stream_values(&mut keys[offset..offset + n], &[4, 5, 6], &counts) };
            let want: Vec<u64> =
                (0..3).flat_map(|i| std::iter::repeat_n(4 + i as u64, counts[i])).collect();
            assert!(keys[offset..offset + n] == want[..], "offset {}, {:?}", offset, counts);
            assert!(keys[..offset].iter().all(|&k| k == 99) && keys[offset + n] == 99);
        }
    }
}

/// The cut under Miri: through the buffer and in place, both orders.
#[cfg(target_arch = "x86_64")]
#[test]
fn miri_vquick64_cut() {
    if !available() {
        return;
    }
    let mut rng = Rng(79);
    let mut room = vec![0u64; TOP];
    for n in [300, TOP + 9] {
        let keys: Vec<u64> = (0..n).map(|_| rng.next() >> 40 << 40).collect();
        for (flip, equal) in [(0u64, false), (1 << 63, true)] {
            let (mut got, pivot) = (keys.clone(), keys[n / 2]);
            // SAFETY: AVX2 and POPCNT detected; `room` holds `TOP` keys.
            let first = unsafe { avx2::cut(&mut got, pivot, flip, equal, room.as_mut_ptr()) };
            let goes = |k: u64| (k ^ flip) < (pivot ^ flip) || equal && k == pivot;
            assert_eq!(first, keys.iter().filter(|&&k| goes(k)).count());
            assert!(got[..first].iter().all(|&k| goes(k)));
            assert!(!got[first..].iter().any(|&k| goes(k)));
        }
    }
}

/// `sort_floats` against `total_cmp`: random bits (NaN of both signs, infinities,
/// subnormals among them), both zeros, one sign only, few values; lengths around the
/// networks' and the buffer's limits.
#[test]
fn vquick64_sort_floats() {
    let mut rng = Rng(86);
    let special = [0.0f64, -0.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, 5e-324];
    for n in [0, 1, 2, 127, 128, 129, 1000, TOP, TOP + 1, 50_000] {
        let random: Vec<f64> = (0..n).map(|_| f64::from_bits(rng.next())).collect();
        let mixed: Vec<f64> =
            (0..n)
                .map(|i| {
                    if i % 7 == 0 {
                        special[i / 7 % 7]
                    } else {
                        (rng.next() % 2000) as f64 - 1000.0
                    }
                })
                .collect();
        let negative: Vec<f64> = random.iter().map(|k| -k.abs()).collect();
        let positive: Vec<f64> = random.iter().map(|k| k.abs()).collect();
        let few: Vec<f64> = (0..n).map(|_| special[(rng.next() % 7) as usize]).collect();
        let cases = [
            ("random", random),
            ("mixed", mixed),
            ("negative", negative),
            ("positive", positive),
            ("few", few),
        ];
        for (name, keys) in cases {
            let (mut got, mut want): (Vec<u64>, Vec<f64>) =
                (keys.iter().map(|k| k.to_bits()).collect(), keys);
            want.sort_unstable_by(f64::total_cmp);
            sort_floats(&mut got);
            let want: Vec<u64> = want.iter().map(|k| k.to_bits()).collect();
            assert!(got == want, "{} {} keys", name, n);
        }
    }
}
