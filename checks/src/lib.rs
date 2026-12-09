//! Property tests of the single-thread public API (proptest, deep CI only;
//! the properties are in `tests/properties.rs`): for each key type, every
//! sort gives a sorted array holding the same multiset as its input (floats
//! in `total_cmp` order), and the stable sort by key keeps equal keys in
//! their order. Failing arrays are shrunk by proptest.
//!
//! `PROPTEST_CASES` sets the number of arrays per property (256 by default).

use proptest::collection::vec;
use proptest::prelude::*;
use proptest::test_runner::TestCaseError;
use std::cmp::Ordering;
use std::fmt::Debug;
use voracious_radix_sort::{RadixSort, SortKey, Sortable};

/// A key type under test: built from raw bits, compared in the order of the
/// library (for these types, equal in that order means identical).
pub trait Key: Sortable + SortKey + Debug + 'static {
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
int_keys!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize);

impl Key for bool {
    fn from_raw(raw: u128) -> Self { raw & 1 == 1 }
    fn order(&self, other: &Self) -> Ordering { self.cmp(other) }
}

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

/// `bits` low bits set.
fn mask(bits: u32) -> u128 {
    if bits >= 128 {
        u128::MAX
    } else {
        (1 << bits) - 1
    }
}

/// The arrays of the properties: small and mid sizes of any bits, few
/// distinct values, narrow ranges at any offset, sorted or reversed with a
/// few swaps, and large arrays (out of the caches) grown from a seed.
pub fn arrays<T: Key>() -> impl Strategy<Value = Vec<T>> {
    let width = 8 * std::mem::size_of::<T>() as u32;
    let key = || any::<u128>().prop_map(T::from_raw);
    prop_oneof![
        3 => vec(key(), 0..600),
        2 => vec(key(), 0..20_000),
        2 => (vec(any::<u128>(), 1..8), vec(any::<u8>(), 0..20_000)).prop_map(|(values, picks)| {
            picks.iter().map(|&p| T::from_raw(values[p as usize % values.len()])).collect()
        }),
        2 => (any::<u128>(), 0u32..=24, any::<u32>(), vec(any::<u32>(), 0..20_000)).prop_map(
            move |(offset, bits, shift, raws)| {
                let shift = shift % width;
                raws.iter()
                    .map(|&r| T::from_raw(offset.wrapping_add((r as u128 & mask(bits)) << shift)))
                    .collect()
            }
        ),
        2 => (vec(key(), 0..20_000), any::<bool>(), vec(any::<(usize, usize)>(), 0..8)).prop_map(
            |(mut keys, reverse, swaps)| {
                keys.sort_by(T::order);
                if reverse {
                    keys.reverse();
                }
                let n = keys.len();
                for (a, b) in swaps.into_iter().filter(|_| n > 0) {
                    keys.swap(a % n, b % n);
                }
                keys
            }
        ),
        1 => (any::<u64>(), 0usize..300_000, 0u32..=128).prop_map(|(seed, n, bits)| {
            let mut state = seed;
            let offset = (next(&mut state) as u128) << 64 | next(&mut state) as u128;
            (0..n)
                .map(|_| {
                    let r = (next(&mut state) as u128) << 64 | next(&mut state) as u128;
                    T::from_raw(offset.wrapping_add(r & mask(bits)))
                })
                .collect()
        }),
    ]
}

/// `got` is sorted and holds the keys of `expected` (the input sorted by
/// the standard library).
fn same<T: Key>(got: &[T], expected: &[T], what: &str) -> Result<(), TestCaseError> {
    prop_assert_eq!(got.len(), expected.len(), "{}: length changed", what);
    if let Some(i) = got.windows(2).position(|w| w[0].order(&w[1]) == Ordering::Greater) {
        return Err(TestCaseError::fail(format!(
            "{}: not sorted at {} of {}: {:?} > {:?}",
            what,
            i,
            got.len(),
            got[i],
            got[i + 1]
        )));
    }
    if let Some(i) = (0..got.len()).find(|&i| got[i].order(&expected[i]) != Ordering::Equal) {
        return Err(TestCaseError::fail(format!(
            "{}: not the input's keys (position {}: {:?}, expected {:?})",
            what, i, got[i], expected[i]
        )));
    }
    Ok(())
}

/// The input sorted by the standard library (stable).
fn reference<T: Key>(input: &[T]) -> Vec<T> {
    let mut expected = input.to_vec();
    expected.sort_by(T::order);
    expected
}

/// `voracious_sort`: sorted, same multiset.
pub fn check_sort<T: Key>(input: &[T]) -> Result<(), TestCaseError> {
    let mut keys = input.to_vec();
    keys.voracious_sort();
    same(&keys, &reference(input), "voracious_sort")
}

/// `voracious_sort_by_key` on (key, position) records: keys sorted, and the
/// positions of equal keys in order (exactly the standard stable sort).
pub fn check_by_key<T: Key>(input: &[T]) -> Result<(), TestCaseError> {
    let records: Vec<(T, usize)> = input.iter().copied().zip(0..).collect();
    let mut sorted = records.clone();
    sorted.voracious_sort_by_key(|r| r.0);
    let keys: Vec<T> = sorted.iter().map(|r| r.0).collect();
    same(&keys, &reference(input), "voracious_sort_by_key")?;
    let mut expected = records;
    expected.sort_by(|a, b| a.0.order(&b.0));
    let positions = |r: &[(T, usize)]| r.iter().map(|r| r.1).collect::<Vec<_>>();
    prop_assert!(
        positions(&sorted) == positions(&expected),
        "voracious_sort_by_key: equal keys out of their order"
    );
    Ok(())
}

/// `voracious_sort_unstable_by_key` on (key, position) records: keys
/// sorted, every record whole and present once.
pub fn check_unstable_by_key<T: Key>(input: &[T]) -> Result<(), TestCaseError> {
    let mut sorted: Vec<(T, usize)> = input.iter().copied().zip(0..).collect();
    sorted.voracious_sort_unstable_by_key(|r| r.0);
    let keys: Vec<T> = sorted.iter().map(|r| r.0).collect();
    same(&keys, &reference(input), "voracious_sort_unstable_by_key")?;
    let mut seen = vec![false; input.len()];
    for &(key, pos) in &sorted {
        prop_assert!(!seen[pos], "voracious_sort_unstable_by_key: record {} twice", pos);
        seen[pos] = true;
        prop_assert!(
            key.order(&input[pos]) == Ordering::Equal,
            "voracious_sort_unstable_by_key: record {} changed",
            pos
        );
    }
    Ok(())
}
