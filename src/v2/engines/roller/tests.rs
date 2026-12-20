//! Unit tests of `v2/engines/roller.rs` (a child module: sees its private items).

use crate::v2::testing::*;

/// Every module: `roller` sorts raw bits in the codec's order, below
/// `LEAF_KEYS` (one leaf) and beyond (MSD passes, then the leaves).
macro_rules! check {
    ($m:ident, $u:ty, $key:expr) => {{
        use super::$m as r;
        let key: fn($u) -> $u = $key;
        for_each_case::<$u>(|shape, a| {
            let mut got = a.clone();
            r::roller(&mut got);
            let what = format!("{} {} n={}", stringify!($m), shape, a.len());
            assert!(sorted_by(&got, key), "{}: not sorted", what);
            assert!(same_values(&got, &a), "{}: values changed", what);
        });
    }};
}

#[test]
fn floats() {
    check!(r32, u32, float_key_32);
    check!(r64, u64, float_key_64);
}

#[test]
fn unsigned() {
    check!(ru32, u32, |b| b);
    check!(ru64, u64, |b| b);
    check!(ru128, u128, |b| b);
}

#[test]
fn signed() {
    check!(ri32, u32, |b| b ^ 1 << 31);
    check!(ri64, u64, |b| b ^ 1 << 63);
    check!(rf64, u64, |b| b ^ 1 << 63);
    check!(ri128, u128, |b| b ^ 1 << 127);
}

/// The spread pass by blocks (x86's rollercoaster beyond `SPREAD_CACHES`
/// times the largest cache), called directly with a small cache forced for
/// this thread so that a few hundred thousand keys reach it, on every
/// architecture: spread keys (taken: sorted, same values), concentrated,
/// heavy or ordered keys (declined: untouched); then the whole
/// rollercoaster at that cache, unsigned and signed (on x86 it takes the
/// pass there).
#[test]
fn spread_blocks() {
    let _cache = ForcedCache::new(16 << 10);
    let mut r = Rng(21);
    for &n in [4095usize, 4096, 4097, 100_000, 300_001].iter() {
        let spread: Vec<u64> = (0..n).map(|_| r.next()).collect();
        let few: Vec<u64> = (0..n).map(|_| (r.next() % 3) << 50).collect();
        let heavy: Vec<u64> = (0..n).map(|i| if i % 2 == 0 { 7 << 40 } else { r.next() }).collect();
        let asc: Vec<u64> = (0..n as u64).map(|i| i << 20).collect();
        let cases = [
            ("spread", spread, n >= 4096),
            ("few", few, false),
            ("heavy", heavy, false),
            ("asc", asc, false),
        ];
        for (name, a, taken) in cases {
            let (lo, hi) = (*a.iter().min().unwrap(), *a.iter().max().unwrap());
            let mut got = a.clone();
            let done = super::ru64::spread_pass(&mut got, lo, hi - lo, &mut Vec::new());
            let what = format!("spread_pass {} n={}", name, n);
            assert_eq!(done, taken, "{}: taken", what);
            if done {
                assert!(sorted_by(&got, |b| b), "{}: not sorted", what);
                assert!(same_values(&got, &a), "{}: values changed", what);
            } else {
                assert!(got == a, "{}: declined but changed", what);
            }
            let mut whole = a.clone();
            super::ru64::roller(&mut whole);
            assert!(
                sorted_by(&whole, |b| b) && same_values(&whole, &a),
                "roller u64 {} n={}",
                name,
                n
            );
            let mut signed = a.clone();
            super::ri64::roller(&mut signed);
            let key = |b: u64| b ^ 1 << 63;
            assert!(
                sorted_by(&signed, key) && same_values(&signed, &a),
                "roller i64 {} n={}",
                name,
                n
            );
        }
    }
}
