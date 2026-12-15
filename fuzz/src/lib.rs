//! Fuzzing of the single-thread public API (cargo-fuzz, one target per key
//! type in `fuzz_targets/`). The fuzzer's bytes become an array of one key
//! type, small (the bytes themselves) or large (a shape grown from them:
//! few distinct values, narrow ranges at any offset, sorted or reversed with
//! a few swaps); it is sorted by `voracious_sort`, `voracious_sort_by_key`
//! and `voracious_sort_unstable_by_key`, and each result must be sorted and
//! a permutation of the input (floats in `total_cmp` order).

use std::cmp::Ordering;
use std::fmt::Debug;
use voracious_radix_sort::{RadixSort, SortKey, Sortable};

/// Largest array built from one input (large enough to leave the small
/// sorts and the in-cache paths).
const MAX_LEN: usize = 1 << 18;

/// A key type under test: built from raw bits, compared in the order of the
/// library (for these types, equal in that order means identical).
pub trait Key: Sortable + SortKey + Debug {
    /// The key whose bits are the low bits of `raw` (any bits allowed).
    fn from_raw(raw: u128) -> Self;
    /// The order of the sort (`total_cmp` for floats).
    fn order(&self, other: &Self) -> Ordering;
}

macro_rules! int_keys {
    ($($t:ty),*) => {$(
        impl Key for $t {
            fn from_raw(raw: u128) -> Self { raw as $t }
            fn order(&self, other: &Self) -> Ordering { self.cmp(other) }
        }
    )*};
}
int_keys!(u8, u16, i16, u32, i32, u64, i64, u128, i128);

impl Key for f32 {
    fn from_raw(raw: u128) -> Self { f32::from_bits(raw as u32) }
    fn order(&self, other: &Self) -> Ordering { self.total_cmp(other) }
}

impl Key for f64 {
    fn from_raw(raw: u128) -> Self { f64::from_bits(raw as u64) }
    fn order(&self, other: &Self) -> Ordering { self.total_cmp(other) }
}

impl Key for char {
    // Every valid char, the surrogates skipped.
    fn from_raw(raw: u128) -> Self {
        let c = (raw as u32) % (0x11_0000 - 0x800);
        char::from_u32(if c >= 0xD800 { c + 0x800 } else { c }).unwrap()
    }
    fn order(&self, other: &Self) -> Ordering { self.cmp(other) }
}

/// splitmix64.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The bytes read as little-endian keys of `width` bytes.
fn raw_keys(bytes: &[u8], width: usize) -> Vec<u128> {
    bytes.chunks_exact(width).map(|c| c.iter().rev().fold(0, |a, &b| a << 8 | b as u128)).collect()
}

/// The array of one input. Byte 0 chooses the shape: `% 4 == 0` the keys
/// of the following bytes; otherwise bytes 1-2 give the length (up to
/// `MAX_LEN`), byte 3 a parameter, and the other bytes the seed keys.
pub fn build<T: Key>(data: &[u8]) -> Vec<T> {
    let width = std::mem::size_of::<T>();
    let (mode, rest) = match data.split_first() {
        Some((&m, rest)) => (m, rest),
        None => return Vec::new(),
    };
    if mode % 4 == 0 || rest.len() < 3 {
        return raw_keys(rest, width).into_iter().map(T::from_raw).collect();
    }
    // Every length below 1024 (the thresholds of the short arrays), then by
    // steps of 4.
    let raw_len = u16::from_le_bytes([rest[0], rest[1]]) as usize;
    let len = if raw_len < 1024 { raw_len } else { (1024 + (raw_len - 1024) * 4).min(MAX_LEN) };
    let param = rest[2];
    let seeds = raw_keys(&rest[3..], width);
    let mut state = seeds.iter().fold(param as u64, |h, &k| {
        let mut s = h ^ k as u64 ^ (k >> 64) as u64;
        next(&mut s)
    });
    let mut random = || (next(&mut state) as u128) << 64 | next(&mut state) as u128;
    let keys: Vec<T> = if mode % 4 == 1 {
        // Few distinct values: the seed keys repeated in a random order.
        let values = if seeds.is_empty() { vec![0] } else { seeds.clone() };
        (0..len).map(|_| T::from_raw(values[random() as usize % values.len()])).collect()
    } else {
        // A narrow range: `bits` random bits, shifted, plus an offset.
        let bits = param as u32 % (8 * width as u32 + 1);
        let shift = (mode as u32 >> 2) * 2 % (8 * width as u32);
        let mask = if bits == 128 { u128::MAX } else { (1u128 << bits) - 1 };
        let offset = seeds.first().copied().unwrap_or(0);
        (0..len)
            .map(|_| T::from_raw(offset.wrapping_add((random() & mask).wrapping_shl(shift))))
            .collect()
    };
    // Far keys in a narrow range (bit 1 of the parameter): a key at half the
    // domain or more from the others, at the start, the end or inside. Such
    // a key wraps the distances that bound the keys (the short arrays' bug
    // of 2.1.9 and 2.1.10), and random keys almost never make one.
    let mut keys = keys;
    if mode % 4 == 2 && param & 2 != 0 && !keys.is_empty() {
        let top = 1u128 << (8 * width as u32 - 1);
        let offset = seeds.first().copied().unwrap_or(0);
        let far = [u128::MAX, top, offset ^ top, offset.wrapping_add(top), 0];
        let n = keys.len();
        for t in 0..1 + (param >> 2) % 3 {
            let at = match random() % 4 {
                0 => 0,
                1 => n - 1,
                2 => n / 2,
                _ => random() as usize % n,
            };
            keys[at] = T::from_raw(far[(random() as usize).wrapping_add(t as usize) % far.len()]);
        }
    }
    if mode % 4 != 3 || keys.is_empty() {
        return keys;
    }
    // Sorted or reversed, then a few swaps.
    keys.sort_by(T::order);
    if param & 1 == 1 {
        keys.reverse();
    }
    let n = keys.len();
    for _ in 0..(mode >> 2) % 16 {
        let (a, b) = (random() as usize % n, random() as usize % n);
        keys.swap(a, b);
    }
    keys
}

/// Panics with the first position where `got` differs from `expected`.
fn same<T: Key>(got: &[T], expected: &[T], what: &str) {
    assert_eq!(got.len(), expected.len(), "{}: length changed", what);
    if let Some(i) = got.windows(2).position(|w| w[0].order(&w[1]) == Ordering::Greater) {
        panic!("{}: not sorted at {} of {}: {:?} > {:?}", what, i, got.len(), got[i], got[i + 1]);
    }
    if let Some(i) = (0..got.len()).find(|&i| got[i].order(&expected[i]) != Ordering::Equal) {
        panic!(
            "{}: not a permutation of the input (position {}: {:?}, expected {:?})",
            what, i, got[i], expected[i]
        );
    }
}

/// Sorts the array of one input by the three entry points and checks them.
pub fn check<T: Key>(data: &[u8]) {
    let input = build::<T>(data);
    // The reference: the standard library's stable sort.
    let mut expected = input.clone();
    expected.sort_by(T::order);

    let mut keys = input.clone();
    keys.voracious_sort();
    same(&keys, &expected, "voracious_sort");

    // Records (key, position): the stable sort keeps the positions of equal
    // keys in order, so it must give exactly the reference's records.
    let records: Vec<(T, u32)> = input.iter().copied().zip(0u32..).collect();
    let mut reference = records.clone();
    reference.sort_by(|a, b| a.0.order(&b.0));

    let mut stable = records.clone();
    stable.voracious_sort_by_key(|r| r.0);
    let keys: Vec<T> = stable.iter().map(|r| r.0).collect();
    same(&keys, &expected, "voracious_sort_by_key");
    assert!(
        stable.iter().zip(&reference).all(|(a, b)| a.1 == b.1),
        "voracious_sort_by_key: equal keys out of their order"
    );

    // The unstable sort: keys sorted, every record still whole and present once.
    let mut unstable = records.clone();
    unstable.voracious_sort_unstable_by_key(|r| r.0);
    let keys: Vec<T> = unstable.iter().map(|r| r.0).collect();
    same(&keys, &expected, "voracious_sort_unstable_by_key");
    let mut seen = vec![false; input.len()];
    for r in &unstable {
        let pos = r.1 as usize;
        assert!(!seen[pos], "voracious_sort_unstable_by_key: record {} twice", pos);
        seen[pos] = true;
        assert!(
            r.0.order(&input[pos]) == Ordering::Equal,
            "voracious_sort_unstable_by_key: record {} changed",
            pos
        );
    }
}
