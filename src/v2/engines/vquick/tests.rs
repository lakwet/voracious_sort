//! Tests of the vectorised quicksort: against the standard sort, both orders, every length
//! around its limits, the inputs that defeat a pivot.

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

fn check(name: &str, keys: &[u32]) {
    for flip in [0, 1 << 31] {
        let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
        want.sort_unstable_by_key(|k| k ^ flip);
        sort(&mut got, flip);
        assert!(got == want, "{} {} keys, flip {:x}", name, keys.len(), flip);
    }
}

/// The table of the partition: each mask's set lanes first, in order, then the others.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_split_table() {
    for (mask, lanes) in SPLIT.iter().enumerate() {
        let set = (mask as u32).count_ones() as usize;
        assert!(lanes[..set].iter().all(|&l| mask >> l & 1 == 1) && lanes[..set].is_sorted());
        assert!(lanes[set..].iter().all(|&l| mask >> l & 1 == 0) && lanes[set..].is_sorted());
        let mut all = *lanes;
        all.sort_unstable();
        assert_eq!(all, [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}

/// `median` and `pivot` in both orders.
#[test]
fn vquick_pivot() {
    assert_eq!((median(1, 2, 3, 0), median(3, 1, 2, 0), median(2, 3, 1, 0)), (2, 2, 2));
    let (minus, sign) = (u32::MAX, 1 << 31);
    assert_eq!((median(minus, 0, 5, 0), median(minus, 0, 5, sign)), (5, 0));
    let keys: Vec<u32> = (0..900).collect();
    let (p, same) = pivot(&keys, 0);
    assert!((300..600).contains(&p) && same == 1);
    assert_eq!(pivot(&[7; 9], 0), (7, 9));
    assert_eq!(pivot(&[5, 7, 9, 7, 7, 1, 7, 2, 3], 0), (7, 4));
}

/// Random keys, few values, one value, sorted, reversed, saws, an organ pipe; lengths
/// around the networks' limit, the registers and the partition's tail.
#[test]
fn vquick_sorts() {
    let mut rng = Rng(3);
    let lengths = (0..40).chain([63, 64, 65, 511, 512, 513, 520, 527, 528, 529, 1000, 1023,
                                 1024, 1025, 4097, 50_000, 300_001]);
    for n in lengths {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        check("random", &random);
        check("few", &random.iter().map(|k| k % 5 * 0x4000_0001).collect::<Vec<_>>());
        check("two", &random.iter().map(|k| k % 2 * u32::MAX).collect::<Vec<_>>());
        check("one", &vec![0x8000_0000; n]);
        let ends = |k: &u32| [0, u32::MAX, 1 << 31, k >> 1][*k as usize % 4];
        check("ends", &random.iter().map(ends).collect::<Vec<_>>());
        let mut sorted = random.clone();
        sorted.sort_unstable();
        check("sorted", &sorted);
        sorted.reverse();
        check("reversed", &sorted);
        check("saw", &(0..n as u32).map(|i| i % 97).collect::<Vec<_>>());
        check("organ", &(0..n as u32).map(|i| i.min(n as u32 - i)).collect::<Vec<_>>());
        // All but one key equal, the other one where a pivot's sample misses it.
        let mut late = vec![9u32; n];
        if let Some(last) = late.last_mut() {
            *last = 3;
        }
        check("late", &late);
    }
}

/// Keys chosen against the sample's positions: the pivots are the smallest keys, the
/// partitions peel a few keys each; still sorted (the fallback takes over).
#[test]
fn vquick_against_the_pivot() {
    let n = 200_000usize;
    let mut keys: Vec<u32> = (0..n as u32).map(|i| i + 1000).collect();
    let step = n / 9;
    for i in 0..9 {
        keys[i * step + step / 2] = i as u32;
    }
    check("sampled smallest", &keys);
}

/// A few registers and the tail, for Miri (x86-64 with AVX2).
#[test]
fn miri_vquick() {
    let mut rng = Rng(5);
    for n in [0usize, 17, 600, 700] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 % 1000).collect();
        check("miri", &keys);
    }
}

/// Frequent values: one value in most places, a few values in blocks and mixed, a constant
/// piece with other keys where the sample misses them; every key set once.
#[test]
fn vquick_frequent_values() {
    let mut rng = Rng(17);
    for n in [129usize, 500, 4096, 4097, 20_000, 300_000] {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let mostly = |k: &u32| if k % 10 < 7 { 42 } else { *k };
        check("mostly one", &random.iter().map(mostly).collect::<Vec<_>>());
        check("sixteen", &random.iter().map(|k| k % 16 * 0x1111_1111).collect::<Vec<_>>());
        check("blocks", &(0..n).map(|i| (i * 16 / n) as u32 ^ 5).collect::<Vec<_>>());
        let mut hidden = vec![9u32; n];
        hidden[1] = 3;
        hidden[n - 2] = u32::MAX;
        check("hidden", &hidden);
    }
}

/// One value everywhere but at one place, which the sample does not read: every place of a
/// block of the check and around its limits, a key under and a key over the value.
#[test]
fn vquick_one_value_but_one() {
    for n in [129usize, 191, 192, 193, 1000, 4097] {
        for at in (0..n).filter(|at| *at < 70 || at % 64 < 2 || at % 64 > 61 || n - at < 70) {
            for other in [0, u32::MAX] {
                let mut keys = vec![7u32; n];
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
fn vquick_low_key() {
    if !available() {
        return;
    }
    let mut rng = Rng(23);
    for n in [129usize, 257, 512, 513, 1000, 4096, 4097, 60_000] {
        for values in [1u32, 2, 3, 16, u32::MAX] {
            for flip in [0, 1 << 31] {
                let key = |_| (rng.next() as u32 % values).wrapping_mul(0x1000_0001);
                let keys: Vec<u32> = (0..n).map(key).collect();
                let mut want = keys.clone();
                want.sort_unstable_by_key(|k| k ^ flip);
                // Under every key of the piece in its order, without being one of them.
                let below = want[0].wrapping_sub(u32::from(want[0] ^ flip != 0));
                for low in [None, Some(want[0]), Some(below)] {
                    for form in 0..1 + usize::from(wide()) {
                        let mut got = keys.clone();
                        let mut room = vec![0u32; ROOM];
                        let room = room.as_mut_ptr();
                        // SAFETY: the form's instruction sets detected; `ROOM` keys of room.
                        unsafe {
                            if form == 0 {
                                avx2::quick::<true>(&mut got, flip, DEPTH, room, low)
                            } else {
                                avx512::quick(&mut got, flip, DEPTH, room, low)
                            }
                        }
                        let case = (n, values, flip, low, form);
                        assert!(got == want, "keys, values, flip, low, form: {:?}", case);
                    }
                }
            }
        }
    }
}

/// The AVX2 form on a CPU that also has the AVX-512 one (where `sort` no longer takes it):
/// the shapes of `vquick_sorts`, lengths around the rounds of its partition in place.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_narrow_form_sorts() {
    if !available() {
        return;
    }
    let mut rng = Rng(31);
    for n in [4097usize, 4160, 4161, 4352, 4353, 9000, 70_001] {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let shapes = [
            random.clone(),
            random.iter().map(|k| k % 5 * 0x4000_0001).collect(),
            (0..n as u32).rev().collect(),
            (0..n as u32).map(|i| i % 97).collect(),
        ];
        for keys in &shapes {
            for flip in [0, 1 << 31] {
                let (mut got, mut want) = (keys.clone(), keys.clone());
                want.sort_unstable_by_key(|k| k ^ flip);
                let mut room = vec![0u32; ROOM];
                // SAFETY: AVX2 and POPCNT detected; `room` holds `ROOM` keys.
                unsafe { avx2::quick::<true>(&mut got, flip, DEPTH, room.as_mut_ptr(), None) };
                assert!(got == want, "{} keys, flip {:x}", n, flip);
            }
        }
    }
}

/// The smallest key met by the pivots again and again: a constant start, then larger keys;
/// the keys equal to it are set once, whatever the side they come from.
#[test]
fn vquick_smallest_frequent() {
    let mut rng = Rng(29);
    for n in [300usize, 5000, 100_000] {
        for share in [2, 10, 100] {
            let keys: Vec<u32> = (0..n)
                .map(|_| if rng.next().is_multiple_of(share) { rng.next() as u32 | 1 } else { 0 })
                .collect();
            check("smallest frequent", &keys);
            check("largest frequent", &keys.iter().map(|k| !k).collect::<Vec<_>>());
        }
    }
}

/// The distinct keys of a sample: in order for both signs, none past `FEW`.
#[test]
fn vquick_few_of() {
    assert_eq!(few_of(&[7; 9], 0), Some(([7, 0, 0, 0], 1)));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 1, 9, 5, 3], 0), Some(([1, 3, 5, 9], 4)));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 1, 9, 5, 2], 0).map(|f| f.1), Some(4));
    assert_eq!(few_of(&[5, 1, 5, 9, 1, 4, 9, 5, 3], 0), None);
    let minus = u32::MAX;
    assert_eq!(few_of(&[minus, 0, 0, 2, minus, 2, 0, 0, 0], 1 << 31), Some(([minus, 0, 2, 0], 3)));
    assert_eq!(pivot_of(&sample(&[7; 90]), 0), (7, 9));
}

/// `counted`: pieces of one to four values sorted, every length around the blocks; a key
/// with another value at each place of a block and at both ends refuses the piece, which
/// is left as it was.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_counted() {
    if !available() {
        return;
    }
    let mut rng = Rng(37);
    let values = [0x8000_0000u32, 3, u32::MAX, 0x7FFF_FFFF];
    for n in [1usize, 15, 16, 17, 31, 32, 33, 257, 1000] {
        for count in 1..=FEW {
            let keys: Vec<u32> = (0..n).map(|_| values[rng.next() as usize % count]).collect();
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
fn vquick_few_values_but_some() {
    let mut rng = Rng(41);
    for n in [300usize, 4097, 20_000, 200_000] {
        for count in [2u32, 3, 4, 5, 8] {
            let few: Vec<u32> = (0..n).map(|_| (rng.next() as u32 % count) << 29).collect();
            check("few", &few);
            let mut late = few.clone();
            late[n - 1] = 77;
            check("late", &late);
            let mut early = few.clone();
            early[0] = u32::MAX - 5;
            check("early", &early);
            let rare = |(i, k): (usize, &u32)| if i % 1000 == 999 { i as u32 } else { *k };
            check("rare", &few.iter().enumerate().map(rare).collect::<Vec<_>>());
        }
    }
}

/// The cut, called directly: both orders, with and without the pivot's equals,
/// pieces around the buffer's size, pivots that are a key, the smallest and the largest
/// values (no value after the largest: every key goes first).
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_cut() {
    if !available() {
        return;
    }
    let mut rng = Rng(77);
    let mut room = vec![0u32; TOP];
    for n in [257, 600, TOP - 1, TOP, TOP + 1, 3 * TOP + 5] {
        for span in [u64::MAX, 16, 3] {
            let keys: Vec<u32> = (0..n)
                .map(|_| {
                    let k = (rng.next() % span.min(1 << 32)) as u32;
                    // Narrow spans next to the ends of both orders.
                    if span < 1 << 32 { k.wrapping_sub(span as u32 / 2) ^ (1 << 31) } else { k }
                })
                .collect();
            for flip in [0u32, 1 << 31] {
                for pivot in [keys[0], keys[n / 2], flip, !flip, 1 << 31, (1 << 31) - 1] {
                    for equal in [false, true] {
                        let mut got = keys.clone();
                        // SAFETY: AVX2 and POPCNT detected; `room` holds `TOP` keys.
                        let first = unsafe {
                            avx2::cut(&mut got, pivot, flip, equal, room.as_mut_ptr())
                        };
                        let goes = |k: u32| {
                            (k ^ flip) < (pivot ^ flip) || equal && k == pivot
                        };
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
fn vquick_values_at_the_ends() {
    let mut rng = Rng(78);
    for n in [300, 5000, 70_000] {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        check("plain random", &random);
        for values in [5u64, 16, 100] {
            let few: Vec<u32> = (0..n).map(|_| (rng.next() % values) as u32).collect();
            check("plain few", &few);
            let high: Vec<u32> = few.iter().map(|k| u32::MAX - k).collect();
            check("plain few high", &high);
            let middle: Vec<u32> = few.iter().map(|k| (1u32 << 31) - 3 + k).collect();
            check("plain few middle", &middle);
        }
    }
}

/// The cut under Miri: through the buffer and in place, both orders.
#[cfg(target_arch = "x86_64")]
#[test]
fn miri_vquick_cut() {
    if !available() {
        return;
    }
    let mut rng = Rng(79);
    let mut room = vec![0u32; TOP];
    for n in [300, TOP + 9] {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32 >> 20 << 20).collect();
        for (flip, equal) in [(0u32, false), (1 << 31, true)] {
            let (mut got, pivot) = (keys.clone(), keys[n / 2]);
            // SAFETY: AVX2 and POPCNT detected; `room` holds `TOP` keys.
            let first =
                unsafe { avx2::cut(&mut got, pivot, flip, equal, room.as_mut_ptr()) };
            let goes = |k: u32| (k ^ flip) < (pivot ^ flip) || equal && k == pivot;
            assert_eq!(first, keys.iter().filter(|&&k| goes(k)).count());
            assert!(got[..first].iter().all(|&k| goes(k)));
            assert!(!got[first..].iter().any(|&k| goes(k)));
        }
    }
}

/// `distinct`: the values in their order when they fit, none past the limit.
#[test]
fn vquick_distinct() {
    assert_eq!(distinct::<5, 3>(&[4, 2, 4, 9, 2], 0), Some(([2, 4, 9], 3)));
    assert_eq!(distinct::<5, 2>(&[4, 2, 4, 9, 2], 0), None);
    assert_eq!(distinct::<3, 4>(&[1, 1 << 31, 1], 1 << 31), Some(([1 << 31, 1, 0, 0], 2)));
}

/// `many_of`: the values of a piece with `MANY` values or fewer; none with one more.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_many_of() {
    let mut rng = Rng(82);
    let keys: Vec<u32> =
        (0..100 * WIDE_SAMPLE).map(|_| 3 * (rng.next() % MANY as u64) as u32).collect();
    let (values, count) = many_of(&keys, 0).unwrap();
    // Every sampled value once, in order; most of the 16 are met by 64 keys.
    assert!(count > MANY / 2 && values[..count].windows(2).all(|w| w[0] < w[1]));
    assert!(values.iter().all(|v| v % 3 == 0));
    let more: Vec<u32> = (0..WIDE_SAMPLE as u32).map(|i| i % (MANY as u32 + 1)).collect();
    assert_eq!(many_of(&more, 0), None);
}

/// `counted_many`, both widths: every count of values, lengths around the registers and
/// the checked chunks; sorted when the keys hold only the values, and with one other key
/// anywhere (first, last, around a chunk's end) false and nothing written.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_counted_many() {
    if !available() {
        return;
    }
    let mut rng = Rng(80);
    for n in [1, 7, 8, 9, 100, 511, 512, 513, 1030, 20_001] {
        for count in 1..=MANY {
            let given: Vec<u32> = (0..count as u32).map(|i| i * 1000 + (1 << 31) - 4000).collect();
            let keys: Vec<u32> =
                (0..n).map(|_| given[(rng.next() % count as u64) as usize]).collect();
            let run = |keys: &mut [u32]| {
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

/// The whole sort with pieces larger than the L2 (a small one forced): few values counted
/// in one read and written by streaming stores, with a rare other value, and random keys.
#[test]
fn vquick_large_pieces_of_few_values() {
    let mut rng = Rng(81);
    let _cache = crate::v2::testing::ForcedCache::new(64 << 10);
    for n in [5000, 70_000, 400_000] {
        let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        check("many random", &random);
        for values in [3u64, 5, 12, 16, 17, 40] {
            let few: Vec<u32> = (0..n).map(|_| (rng.next() % values) as u32 * 9).collect();
            check("many few", &few);
            let mut rare = few.clone();
            rare[n - 1] = 1;
            rare[n / 3] = u32::MAX;
            check("many few and rare", &rare);
        }
    }
}

/// `many`: only pieces larger than the L2 whose sample holds a value twice.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_many() {
    let _cache = crate::v2::testing::ForcedCache::new(64 << 10);
    let (twice, once) = ([1, 2, 3, 4, 5, 6, 7, 8, 1], [1, 2, 3, 4, 5, 6, 7, 8, 9]);
    assert!(many((16 << 10) + 1, &twice) && !many(16 << 10, &twice));
    assert!(!many(1 << 20, &once));
}

/// `counted_many` under Miri: both widths, a tail after the registers.
#[cfg(target_arch = "x86_64")]
#[test]
fn miri_vquick_counted_many() {
    if !available() {
        return;
    }
    let keys: Vec<u32> = (0..107u32).map(|i| (i * 7) % 12).collect();
    let (mut got, mut want) = (keys.clone(), keys.clone());
    want.sort_unstable();
    let values: Vec<u32> = (0..12).collect();
    // SAFETY: AVX2 detected.
    assert!(unsafe { avx2::counted_many::<MANY>(&mut got, &values) });
    assert!(got == want);
    let mut few: Vec<u32> = keys.iter().map(|k| k % 3).collect();
    // SAFETY: AVX2 detected.
    assert!(unsafe { avx2::counted_many::<{ MANY / 2 }>(&mut few, &values[..3]) });
    assert!(few.is_sorted());
    // SAFETY: AVX2 detected.
    assert!(!unsafe { avx2::counted_many::<{ MANY / 2 }>(&mut got, &values[..3]) });
}


/// `stream_values`: runs of every length around a register and its alignment, from every
/// offset of the first key.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_stream_values() {
    if !available() {
        return;
    }
    for offset in 0..9 {
        for counts in [[0usize, 1, 7], [8, 9, 0], [3, 40, 17], [64, 0, 5]] {
            let n: usize = counts.iter().sum();
            let mut keys = vec![99u32; offset + n + 1];
            // SAFETY: AVX2 detected.
            unsafe { avx2::stream_values(&mut keys[offset..offset + n], &[4, 5, 6], &counts) };
            let want: Vec<u32> =
                (0..3).flat_map(|i| std::iter::repeat_n(4 + i as u32, counts[i])).collect();
            assert!(keys[offset..offset + n] == want[..], "offset {}, {:?}", offset, counts);
            assert!(keys[..offset].iter().all(|&k| k == 99) && keys[offset + n] == 99);
        }
    }
}

/// `tally` then `weave`, both widths: every count of values, lengths around the registers
/// and the chunks, other keys from none to all of them (under, between and over the
/// values, both orders); the counts, the other keys in their order, then the sorted keys.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_tally_weave() {
    if !available() {
        return;
    }
    let mut rng = Rng(84);
    for n in [1, 7, 8, 9, 100, 511, 512, 513, 1030, 9001] {
        for count in [1, 3, 8, 9, MANY] {
            for share in [0u64, 1, 50, 100] {
                for flip in [0u32, 1 << 31] {
                    let mut given: Vec<u32> =
                        (0..count as u32).map(|i| i * 1000 + (1 << 31) - 4000).collect();
                    given.sort_unstable_by_key(|k| k ^ flip);
                    let keys: Vec<u32> = (0..n)
                        .map(|_| {
                            if rng.next() % 100 < share {
                                // Never one of the values (they are multiples of 1000 off).
                                (rng.next() as u32 % 40_000 / 1000 * 1000 + 7)
                                    .wrapping_add((1 << 31) - 20_000)
                            } else {
                                given[(rng.next() % count as u64) as usize]
                            }
                        })
                        .collect();
                    let mut got = keys.clone();
                    // SAFETY: AVX2 and POPCNT detected.
                    let (counts, others) = unsafe {
                        if count <= MANY / 2 {
                            let (c, o) = avx2::tally::<{ MANY / 2 }>(&mut got, &given);
                            (c.to_vec(), o)
                        } else {
                            let (c, o) = avx2::tally::<MANY>(&mut got, &given);
                            (c.to_vec(), o)
                        }
                    };
                    let tag = format!("{n} keys, {count} values, {share} %, flip {flip:x}");
                    for (value, counted) in given.iter().zip(&counts) {
                        let met = keys.iter().filter(|k| *k == value).count();
                        assert_eq!(met, *counted, "{}", tag);
                    }
                    let want: Vec<u32> =
                        keys.iter().copied().filter(|k| !given.contains(k)).collect();
                    assert!(got[..others] == want[..], "{}", tag);
                    got[..others].sort_unstable_by_key(|k| k ^ flip);
                    // SAFETY: AVX2 detected; the counts and the others add up to the keys.
                    unsafe { avx2::weave(&mut got, others, &given, &counts[..count], flip) };
                    let mut sorted = keys.clone();
                    sorted.sort_unstable_by_key(|k| k ^ flip);
                    assert!(got == sorted, "{}", tag);
                }
            }
        }
    }
}

/// `tally` and `weave` under Miri: a few other keys, a tail after the registers.
#[cfg(target_arch = "x86_64")]
#[test]
fn miri_vquick_tally_weave() {
    if !available() {
        return;
    }
    let keys: Vec<u32> =
        (0..107u32).map(|i| if i % 10 == 3 { 100 + i } else { i * 7 % 5 }).collect();
    let mut got = keys.clone();
    let values: Vec<u32> = (0..5).collect();
    // SAFETY: AVX2 and POPCNT detected.
    let (counts, others) = unsafe { avx2::tally::<{ MANY / 2 }>(&mut got, &values) };
    assert_eq!(others, 11);
    got[..others].sort_unstable();
    // SAFETY: AVX2 detected; the counts and the others add up to the keys.
    unsafe { avx2::weave(&mut got, others, &values, &counts[..5], 0) };
    let mut want = keys;
    want.sort_unstable();
    assert!(got == want);
}

/// The whole sort with pieces larger than the L2 (a small one forced): frequent values
/// with few or many other keys (set apart), a value the sample misses, signs that follow
/// a period, few values only, random keys.
#[test]
fn vquick_other_keys_apart() {
    let mut rng = Rng(85);
    let _cache = crate::v2::testing::ForcedCache::new(64 << 10);
    {
        for n in [5000, 70_000, 400_000] {
            let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            check("apart random", &random);
            // A value missed by the sample is learnt; rare other keys are set apart.
            let missed: Vec<u32> = (0..n)
                .map(|i| if i % 5000 == 77 { 3 } else { (rng.next() % 15) as u32 * 64 })
                .collect();
            check("apart missed value", &missed);
            // Signs that alternate (a period of two): a regular step sees one sign only.
            let period: Vec<u32> = (0..n as u32)
                .map(|i| ((rng.next() % 16) as u32).wrapping_mul(if i % 2 == 0 { 1 } else { !0 }))
                .collect();
            check("apart period", &period);
            for (values, share) in [(5u64, 0u64), (12, 1), (16, 10), (16, 60), (40, 30)] {
                let keys: Vec<u32> = (0..n)
                    .map(|_| {
                        if rng.next() % 100 < share { rng.next() as u32 } else {
                            (rng.next() % values) as u32 * 0x0FFF_FFFF
                        }
                    })
                    .collect();
                check("apart frequent", &keys);
            }
        }
    }
}

/// `counted_or_where`: where the count was given up is the start of the keys checked
/// together that hold the other key.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_counted_or_where() {
    if !available() {
        return;
    }
    for at in [0, 511, 512, 1500, 2999] {
        let mut keys: Vec<u32> = (0..3000u32).map(|i| i % 5).collect();
        keys[at] = 9;
        // SAFETY: AVX2 detected.
        let tried = unsafe { avx2::counted_or_where::<{ MANY / 2 }>(&mut keys, &[0, 1, 2, 3, 4]) };
        assert_eq!(tried, Err(at / 512 * 512), "other key at {}", at);
    }
    let mut keys: Vec<u32> = (0..3000u32).map(|i| i % 5).collect();
    // SAFETY: AVX2 detected.
    assert_eq!(unsafe { avx2::counted_or_where::<MANY>(&mut keys, &[0, 1, 2, 3, 4]) }, Ok(()));
    assert!(keys.is_sorted());
}

/// `sort_floats` against `total_cmp`: random bits (NaN of both signs, infinities,
/// subnormals among them), both zeros, one sign only, few values; lengths around the
/// networks' and the buffer's limits.
#[test]
fn vquick_sort_floats() {
    let mut rng = Rng(86);
    let special = [0.0f32, -0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN, -f32::NAN, 1e-45];
    for n in [0, 1, 2, 255, 256, 257, 1000, TOP, TOP + 1, 50_000] {
        let random: Vec<f32> = (0..n).map(|_| f32::from_bits(rng.next() as u32)).collect();
        let mixed: Vec<f32> = (0..n)
            .map(|i| {
                if i % 7 == 0 { special[i / 7 % 7] } else { (rng.next() % 2000) as f32 - 1000.0 }
            })
            .collect();
        let negative: Vec<f32> = random.iter().map(|k| -k.abs()).collect();
        let positive: Vec<f32> = random.iter().map(|k| k.abs()).collect();
        let few: Vec<f32> = (0..n).map(|_| special[(rng.next() % 7) as usize]).collect();
        let cases = [
            ("random", random),
            ("mixed", mixed),
            ("negative", negative),
            ("positive", positive),
            ("few", few),
        ];
        for (name, keys) in cases {
            let (mut got, mut want): (Vec<u32>, Vec<f32>) =
                (keys.iter().map(|k| k.to_bits()).collect(), keys);
            want.sort_unstable_by(f32::total_cmp);
            sort_floats(&mut got);
            let want: Vec<u32> = want.iter().map(|k| k.to_bits()).collect();
            assert!(got == want, "{} {} keys", name, n);
        }
    }
}

/// `spot`: a place inside each stretch, and not the same residue of two for all of them.
#[cfg(target_arch = "x86_64")]
#[test]
fn vquick_spot() {
    for step in [1usize, 2, 7, 1000, 1 << 20] {
        let places: Vec<usize> = (0..128).map(|i| spot(i, step)).collect();
        assert!(places.iter().enumerate().all(|(i, &p)| (i * step..(i + 1) * step).contains(&p)));
        if step >= 7 {
            assert!(places.iter().any(|p| p % 2 == 0) && places.iter().any(|p| p % 2 == 1));
        }
    }
}

/// The AVX-512 trial's cut, every variant (rounds of 4 or 8, joined register or not),
/// called directly: both orders, with and without the pivot's equals, pieces around the
/// buffer's size and around four rounds, pivots at the ends of both orders.
#[cfg(all(target_arch = "x86_64", feature = "ab"))]
#[test]
fn vquick_cut2_wide() {
    if !(available() && wide()) {
        return;
    }
    let mut rng = Rng(87);
    let mut room = vec![0u32; TOP];
    for n in [513, 600, TOP - 1, TOP, TOP + 1, TOP + 77, 3 * TOP + 5] {
        for span in [u64::MAX, 16, 3] {
            let keys: Vec<u32> = (0..n)
                .map(|_| {
                    let k = (rng.next() % span.min(1 << 32)) as u32;
                    if span < 1 << 32 { k.wrapping_sub(span as u32 / 2) ^ (1 << 31) } else { k }
                })
                .collect();
            for flip in [0u32, 1 << 31] {
                for pivot in [keys[0], keys[n / 2], flip, !flip] {
                    for (equal, long, joined) in [
                        (false, false, false),
                        (true, false, true),
                        (false, true, false),
                        (true, true, true),
                        (false, true, true),
                    ] {
                        let mut got = keys.clone();
                        // SAFETY: AVX-512F, AVX2 and POPCNT detected; `room` holds `TOP` keys.
                        let first = unsafe {
                            let top = if n % 2 == 0 { TOP } else { TOP / 4 };
                            avx512::cut2(
                                &mut got, pivot, flip, equal, room.as_mut_ptr(), long, joined, top,
                            )
                        };
                        let goes = |k: u32| (k ^ flip) < (pivot ^ flip) || equal && k == pivot;
                        let tag = format!(
                            "{n} keys, flip {flip:x}, pivot {pivot:x}, {equal} {long} {joined}"
                        );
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

/// The whole sort under the AVX-512 trial's variants (on a CPU without AVX-512: the AVX2
/// form, unchanged by these bits).
#[cfg(all(target_arch = "x86_64", feature = "ab"))]
#[test]
fn vquick_wide_trial_sorts() {
    use std::sync::atomic::Ordering::Relaxed;
    let mut rng = Rng(88);
    for level in [8, 24, 40, 56, 72, 88, 120, 128, 216] {
        TRIAL.store(level, Relaxed);
        for n in [600, 5000, 70_000] {
            let random: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
            check("wide random", &random);
            for values in [5u64, 16, 100] {
                let few: Vec<u32> = (0..n).map(|_| (rng.next() % values) as u32).collect();
                check("wide few", &few);
                let high: Vec<u32> = few.iter().map(|k| u32::MAX - k).collect();
                check("wide few high", &high);
                let middle: Vec<u32> = few.iter().map(|k| (1u32 << 31) - 3 + k).collect();
                check("wide few middle", &middle);
            }
        }
    }
    TRIAL.store(0, Relaxed);
}

/// Dev measure (not a test of correctness): the cost per key of each step of the AVX-512
/// form on random keys in the cache: one cut through the buffer, one cut in place, the
/// networks at their sizes; each with the copy of its input, whose own cost is printed.
#[cfg(all(target_arch = "x86_64", feature = "ab"))]
#[test]
#[ignore]
fn vquick_steps_wide() {
    if !(available() && wide()) {
        return;
    }
    let mut rng = Rng(89);
    let mut time = |name: &str, n: usize, reps: usize, step: &mut dyn FnMut(&mut [u32])| {
        let keys: Vec<u32> = (0..n).map(|_| rng.next() as u32).collect();
        let mut work = keys.clone();
        let mut best = f64::MAX;
        for _ in 0..7 {
            let start = std::time::Instant::now();
            for _ in 0..reps {
                work.copy_from_slice(&keys);
                step(&mut work);
            }
            best = best.min(start.elapsed().as_secs_f64() * 1e9 / (reps * n) as f64);
        }
        println!("{name:<28} {n:>7} keys {best:6.3} ns/key");
    };
    let mut room = vec![0u32; TOP];
    let room = room.as_mut_ptr();
    for n in [1024, 4096] {
        time("copy", n, 4000, &mut |_| {});
        for (name, long, joined, top) in [
            ("cut through (plain)", false, false, TOP),
            ("cut in place r4 (plain)", false, false, 512),
            ("cut in place r8 (plain)", true, false, 512),
            ("cut through (joined)", false, true, TOP),
        ] {
            time(name, n, 4000, &mut |k| {
                // SAFETY: AVX-512F, AVX2 and POPCNT detected; `room` holds `TOP` keys.
                unsafe { avx512::cut2(k, 1 << 31, 0, false, room, long, joined, top) };
            });
        }
    }
    for n in [65_536, 1 << 20] {
        time("copy", n, 30, &mut |_| {});
        time("cut in place r4 (plain)", n, 30, &mut |k| {
            // SAFETY: as above.
            unsafe { avx512::cut2(k, 1 << 31, 0, false, room, false, false, TOP) };
        });
        time("cut in place r8 (plain)", n, 30, &mut |k| {
            // SAFETY: as above.
            unsafe { avx512::cut2(k, 1 << 31, 0, false, room, true, false, TOP) };
        });
    }
    for n in [64, 128, 256, 512] {
        time("copy", n, 20_000, &mut |_| {});
        time("network (wide columns)", n, 20_000, &mut |k| {
            simd32::sort_columns_wide(k, 0);
        });
        if n <= 256 {
            time("network (AVX2 columns)", n, 20_000, &mut |k| simd32::sort(k, 0));
        }
    }
    for n in [1000, 10_000, 100_000] {
        time("whole sort", n, 2_000_000 / n, &mut |k| sort(k, 0));
    }
}
