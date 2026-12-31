//! Tests of the sort of arrays of a fixed length, on one thread.

use super::*;
use crate::testing::Rng;

/// The elements' bits in their order, by hand: the sign turned over, and every bit of a negative
/// float.
fn signed(k: i64, bits: u32) -> u64 { (k as u64 ^ 1 << (bits - 1)) << (64 - bits) >> (64 - bits) }
fn float(k: f64) -> u64 { k.to_bits() ^ ((k.to_bits() as i64 >> 63) as u64 | 1 << 63) }
fn single(k: f32) -> u64 { u64::from(k.to_bits() ^ ((k.to_bits() as i32 >> 31) as u32 | 1 << 31)) }

/// Both sorts of `arr` against the standard sort of the elements' `bits`, and the same from an
/// address that no larger integer may have.
fn check<E: InWords, const N: usize>(arr: &[[E; N]], bits: fn(E) -> u64) {
    let of = |arr: &[[E; N]]| arr.iter().map(|a| a.map(bits)).collect::<Vec<_>>();
    let name = (std::any::type_name::<[E; N]>(), arr.len());
    let mut want = of(arr);
    want.sort_unstable();
    for sort in [sort_arrays::<E, N>, sort_arrays_in_place::<E, N>] {
        let mut got = arr.to_vec();
        sort(&mut got);
        assert!(of(&got) == want, "{:?}", name);
        if !arr.is_empty() {
            // One element further, off the boundary of a larger integer.
            let mut moved: Vec<E> = vec![arr[0][0]];
            moved.extend(arr.as_flattened());
            sort(moved[1..].as_chunks_mut::<N>().0);
            assert!(of(moved[1..].as_chunks::<N>().0) == want, "{:?} off", name);
            assert_eq!(bits(moved[0]), bits(arr[0][0]), "{:?} off, before", name);
        }
    }
}

/// Every element type and every way of `sort_arrays`: as an integer of 32, 64 and 128 bits, by
/// one as a key, by comparing; from no array to more than the small ones' limit; the
/// first elements often equal.
#[test]
fn miri_arrays_sorted() {
    let mut rng = Rng(57);
    // On both sides of each limit (`least`, `LOOKED`).
    let every = [0usize, 1, 2, 23, 24, 25, 63, 64, 65, 256, 257, 300];
    for &n in every.iter().filter(|&&n| !cfg!(miri) || [0, 1, 24, 64, 257].contains(&n)) {
        let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        macro_rules! each {
            ($($t:ty, $n:literal, $bits:expr, $of:expr);*) => {$(
                let arr: Vec<[$t; $n]> = keys.iter().map(|&k| {
                    let of: fn(u64) -> $t = $of;
                    let word = |i| if i == 0 { k % 3 } else { k.rotate_left(i as u32 * 7) };
                    std::array::from_fn(|i| of(word(i)))
                }).collect();
                check(&arr, $bits);
                // In order, then in the reverse one: left as they are, or turned over.
                let mut arr = arr;
                sort_arrays(&mut arr);
                check(&arr, $bits);
                arr.reverse();
                check(&arr, $bits);
            )*};
        }
        each!(u8, 1, u64::from, |k| k as u8; u8, 3, u64::from, |k| k as u8;
              u8, 4, u64::from, |k| k as u8; u8, 16, u64::from, |k| k as u8;
              u8, 17, u64::from, |k| k as u8; u16, 2, u64::from, |k| k as u16;
              u16, 5, u64::from, |k| k as u16; u32, 2, u64::from, |k| k as u32;
              u32, 3, u64::from, |k| k as u32; u64, 1, |k| k, |k| k; u64, 2, |k| k, |k| k;
              u64, 3, |k| k, |k| k; usize, 2, |k| k as u64, |k| k as usize;
              i32, 2, |k| signed(i64::from(k), 32), |k| k as i32 - 1;
              i32, 4, |k| signed(i64::from(k), 32), |k| k as i32 - 1;
              i64, 2, |k| signed(k, 64), |k| k as i64 - 1;
              isize, 1, |k| signed(k as i64, 64), |k| k as isize - 1;
              f32, 2, single, |k| f32::from_bits(k as u32); f32, 4, single, |k| k as f32 - 1.0;
              f64, 1, float, f64::from_bits; f64, 2, float, f64::from_bits;
              f64, 3, float, |k| [0.0, -0.0, f64::NAN][k as usize % 3]);
    }
    // Over 128 bits: the first ones all equal, or for most arrays; the last words decide.
    let ties = |most: bool| -> Vec<[u64; 3]> {
        (0..300).map(|i| [7, if most && i % 9 == 0 { rng.next() } else { 1 }, rng.next()]).collect()
    };
    [false, true].map(ties).iter().for_each(|arr| check(arr, |k| k));
    // No element: nothing to sort.
    sort_arrays(&mut [[0u64; 0]; 100]);
}

/// `turn`: in the integers' order what `total_cmp` says of the floats, on their edges; back after
/// two; nothing done to integers.
#[test]
fn miri_arrays_turned() {
    let edges = [0.0, -0.0, 1.5, -1.5, f64::MIN_POSITIVE, f64::INFINITY, f64::NEG_INFINITY];
    let mut floats: Vec<[f64; 1]> = edges.map(|k| [k]).to_vec();
    floats.extend([[f64::NAN], [-f64::NAN], [f64::from_bits(1)], [f64::from_bits(1 << 63 | 1)]]);
    let bits = |arr: &[[f64; 1]]| arr.iter().map(|k| k[0].to_bits()).collect::<Vec<_>>();
    let mut turned = floats.clone();
    turn(&mut turned);
    let keys = ints(&mut turned).to_vec();
    for (a, x) in floats.iter().zip(&keys) {
        for (b, y) in floats.iter().zip(&keys) {
            assert_eq!(a[0].total_cmp(&b[0]), x.cmp(y), "{:?} {:?}", a, b);
        }
    }
    turn(&mut turned);
    assert_eq!(bits(&turned), bits(&floats));
    let mut same = [[-5i32, 7], [i32::MIN, 0]];
    turn(&mut same);
    assert_eq!(same, [[-5, 7], [i32::MIN, 0]]);
}

/// `Packed`: the first element on top, and back.
#[test]
fn arrays_packed() {
    assert_eq!(u32::pack([1u8, 2, 3, 4]), 0x0102_0304);
    assert_eq!(0x0102_0304u32.unpack::<u8, 4>(), [1, 2, 3, 4]);
    assert_eq!(u64::pack([-1i32, 0]), 0x7fff_ffff_8000_0000);
    assert_eq!(0x7fff_ffff_8000_0000u64.unpack::<i32, 2>(), [-1, 0]);
    assert_eq!(u128::pack([5u64, 7]), 5 << 64 | 7);
    assert_eq!((5u128 << 64 | 7).unpack::<u64, 2>(), [5, 7]);
    assert_eq!((u64::pack([9u64]), 9u64.unpack::<u64, 1>()), (9, [9]));
}

/// `sort_bucket` against the standard sort: from 257 on `[u64; 2]` as integers, `[u32; 3]` by
/// one as a key; fewer, and arrays over 128 bits, by comparing; from no array to buckets of 128
/// KiB and more.
#[cfg(feature = "voracious_multithread")]
#[test]
fn arrays_buckets() {
    fn check<W: Word, const N: usize>(arr: &[[W; N]]) {
        let (mut got, mut want) = (arr.to_vec(), arr.to_vec());
        sort_bucket(&mut got);
        want.sort_unstable();
        assert!(got == want, "{} arrays of {} bytes", arr.len(), size_of::<[W; N]>());
    }
    let mut rng = Rng(576);
    for n in [0, 63, 64, 256, 257, 4095, 4096, 8191, 8192] {
        let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        check(&keys.iter().map(|&k| [k % 9, k]).collect::<Vec<_>>());
        check(
            &keys.iter().map(|&k| [k as u32 % 9, k as u32, (k >> 32) as u32]).collect::<Vec<_>>(),
        );
        check(&keys.iter().map(|&k| [k % 9, k, 1]).collect::<Vec<_>>());
    }
}

/// The arrays sorted as integers: from how many on by their size, none over 128 bits.
#[test]
fn arrays_that_pack() {
    assert_eq!([(2, 4), (4, 4), (2, 8), (8, 8)].map(|(of, bytes)| least(of, bytes)), [24; 4]);
    assert_eq!([(1, 1), (2, 2), (3, 3), (5, 5), (3, 6)].map(|(n, bytes)| least(n, bytes)), [64; 5]);
    assert_eq!([(9, 9), (3, 12), (2, 16), (1, 16)].map(|(n, bytes)| least(n, bytes)), [257; 4]);
    assert!(!packs(&[[0u64]; 63]) && packs(&[[0u64]; 64]), "compared as one integer");
    assert!(!packs(&[[0u32; 2]; 23]) && packs(&[[0u32; 2]; 24]));
    assert!(!packs(&[[0u16; 3]; 63]) && packs(&[[0u16; 3]; 64]));
    assert!(!packs(&[[0u64; 2]; 256]) && packs(&[[0u64; 2]; 257]));
    assert!(!packs(&[[0u8; 17]; 5000]));
}
