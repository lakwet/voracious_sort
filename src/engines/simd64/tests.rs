//! Tests of the 64-bit networks: against the standard sort, both orders, every length.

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
    if !available() {
        return;
    }
    for flip in [0, 1 << 63] {
        let (mut got, mut want) = (keys.to_vec(), keys.to_vec());
        want.sort_unstable_by_key(|k| k ^ flip);
        sort(&mut got, flip);
        assert!(got == want, "{} {} keys, flip {:x}", name, keys.len(), flip);
    }
}

/// Every length up to `MAX`: random keys, few values, the ends of both orders (the padding
/// is the largest key), sorted, reversed, one value.
#[test]
fn simd64_sorts() {
    let mut rng = Rng(7);
    for n in 0..=MAX {
        for _ in 0..4 {
            let random: Vec<u64> = (0..n).map(|_| rng.next()).collect();
            check("random", &random);
            check(
                "few",
                &random
                    .iter()
                    .map(|k| (k % 5).wrapping_mul(0x4000_0000_0000_0001))
                    .collect::<Vec<_>>(),
            );
            let ends = |k: &u64| [0, u64::MAX, 1 << 63, i64::MAX as u64, k >> 1][*k as usize % 5];
            check("ends", &random.iter().map(ends).collect::<Vec<_>>());
            // Keys that differ in their low half only, or their high half only.
            check("low", &random.iter().map(|k| k & 0xFFFF_FFFF).collect::<Vec<_>>());
            check("high", &random.iter().map(|k| k << 32).collect::<Vec<_>>());
        }
        let sorted: Vec<u64> = (0..n as u64).map(|i| i * 0x0123_4567_89AB_CDEF).collect();
        check("sorted", &sorted);
        check("reversed", &sorted.iter().rev().copied().collect::<Vec<_>>());
        check("one", &vec![u64::MAX; n]);
    }
}

/// The 0-1 inputs of a few lengths: a network that sorts them all sorts every input; here
/// random ones, and each single key out of place.
#[test]
fn simd64_zero_one() {
    let mut rng = Rng(11);
    for n in [32usize, 64, 128, 31, 33, 65, 100, 127] {
        for _ in 0..200 {
            let bits = [rng.next(), rng.next()];
            check("0-1", &(0..n).map(|i| bits[i / 64] >> (i % 64) & 1).collect::<Vec<_>>());
        }
        for at in 0..n {
            check("one 1", &(0..n).map(|i| u64::from(i == at)).collect::<Vec<_>>());
            check("one 0", &(0..n).map(|i| u64::from(i != at)).collect::<Vec<_>>());
        }
    }
}

/// A few lengths for Miri (x86-64 with AVX2): the masked loads and the short stores.
#[test]
fn miri_simd64() {
    let mut rng = Rng(13);
    for n in [0usize, 1, 3, 4, 5, 31, 32, 33, 64, 97, 128] {
        check("miri", &(0..n).map(|_| rng.next() % 1000).collect::<Vec<_>>());
    }
}

/// Past `MAX` keys: refused.
#[test]
#[should_panic(expected = "simd64::sort")]
fn simd64_too_many() { sort(&mut [0; MAX + 1], 0) }
