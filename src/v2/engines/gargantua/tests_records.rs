//! Tests of the records sorted by a key: against the standard stable sort, records that own
//! memory, keys that lie, keys too wide.

use super::records::{sort_by_key_cfg, Packed};
use super::tests::Rng;
use super::Config;

fn cfg() -> Config { Config::parse("a24slmgbonewA").unwrap() }

/// `Packed`: the key over the index, both back; a key too wide loses its high bits only.
#[test]
fn gargantua_records_packed() {
    fn check<P: Packed + std::fmt::Debug + Into<u128>>() {
        for bits in [0, 1, 7, 20, 33] {
            let last = (1usize << bits) - 1;
            for (key, index) in [(0u128, 0), (1, last), (5, last / 2), (u128::MAX, last)] {
                let packed = P::pack(key, bits, index);
                assert_eq!(packed.index(bits), index, "{} bits", bits);
                let room = if P::BITS == 128 { u128::MAX } else { (1 << P::BITS) - 1 };
                assert_eq!(packed.into() >> bits, (key << bits & room) >> bits);
            }
            assert!(P::pack(3, bits, last) < P::pack(4, bits, 0));
            assert!(bits == 0 || P::pack(3, bits, 0) < P::pack(3, bits, 1));
        }
    }
    check::<u64>();
    check::<u128>();
}

/// Records of several sizes and key types, with and without repeated keys, in order, reversed,
/// one record out of place: as `sort_by_key`, equal keys in their first order.
#[test]
fn gargantua_records_stable() {
    fn check<T: Clone + PartialEq + Send + Sync + std::fmt::Debug>(
        name: &str, records: Vec<T>, enc: impl Fn(&T) -> u128 + Sync, done: bool,
    ) {
        let mut want = records.clone();
        want.sort_by_key(&enc);
        for t in [1, 4] {
            let mut got = records.clone();
            assert_eq!(sort_by_key_cfg(&mut got, &enc, t, cfg()), done, "{}", name);
            assert!(&got == if done { &want } else { &records }, "{} {} t {}", name, got.len(), t);
        }
    }
    let mut rng = Rng(11);
    for n in [0usize, 1, 2, 3, 100, 5000, 300_000] {
        let keys: Vec<u64> = (0..n).map(|_| rng.next()).collect();
        let few = |i: usize| keys[i] % 7;
        check("pairs", (0..n).map(|i| (keys[i] as u32, i as u32)).collect(), |r| r.0.into(), true);
        check("few", (0..n).map(|i| (few(i), i)).collect(), |r| r.0.into(), true);
        check("bytes", (0..n).map(|i| [keys[i] as u8; 3]).collect(), |r| r[0].into(), true);
        let wide = |i: usize| (keys[i], [i as u64; 5]);
        check("large", (0..n).map(wide).collect(), |r| r.0.into(), true);
        check("signed", (0..n).map(|i| (keys[i] as i64, i)).collect(),
              |r| (r.0 as u64 ^ 1 << 63).into(), true);
        check("128", (0..n).map(|i| ((keys[i] as u128) << 40, i)).collect(), |r| r.0, true);
        check("in order", (0..n).map(|i| (i / 3, keys[i])).collect(), |r| r.0 as u128, true);
        check("reversed", (0..n).map(|i| ((n - i) / 3, keys[i])).collect(), |r| r.0 as u128, true);
        let late = |i: usize| (if i == n - 1 { 0 } else { i + 1 }, keys[i]);
        check("one late", (0..n).map(late).collect(), |r| r.0 as u128, true);
        // Too wide with an index, unless the keys are in order already.
        // The largest key first, the smallest one after it: every bit between them.
        let far = |i: usize| (if i < 2 { [u128::MAX, 0][i] } else { (keys[i] as u128) << 64 }, i);
        check("too wide", (0..n).map(far).collect(), |r| r.0, n < 2);
        check("too wide, in order", (0..n).map(|i| ((i as u128) << 100, i)).collect(), |r| r.0, true);
    }
}

/// Records that own memory are moved, never copied nor dropped: the same strings after.
#[test]
fn gargantua_records_owned() {
    let mut rng = Rng(13);
    for n in [2usize, 1000, 200_000] {
        let records: Vec<(u32, String)> =
            (0..n).map(|i| ((rng.next() % 1000) as u32, format!("record {i}"))).collect();
        let mut want = records.clone();
        want.sort_by_key(|r| r.0);
        let mut got = records;
        assert!(sort_by_key_cfg(&mut got, &|r: &(u32, String)| r.0.into(), 3, cfg()));
        assert!(got == want, "{} records", n);
    }
    let mut none: Vec<()> = vec![(); 10];
    assert!(sort_by_key_cfg(&mut none, &|_| 0, 2, cfg()));
}

/// A key function that answers differently at each call, or panics: the records are all there
/// (any order), or as they were.
#[test]
fn gargantua_records_lying_key() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let n = 100_000u64;
    for spread in [1u64 << 20, u64::MAX] {
        let calls = AtomicU64::new(1);
        let lie = |_: &u64| {
            let c = calls.fetch_add(0x9E37_79B9_7F4A_7C15, Relaxed);
            u128::from((c ^ c >> 29) % spread)
        };
        let mut records: Vec<u64> = (0..n).collect();
        sort_by_key_cfg(&mut records, &lie, 4, cfg());
        records.sort_unstable();
        assert!(records.iter().copied().eq(0..n), "spread {}", spread);
    }
    let records: Vec<u64> = (0..n).rev().collect();
    let mut got = records.clone();
    let panics = |r: &u64| if *r == 77 { panic!("key") } else { u128::from(*r) };
    let run = std::panic::AssertUnwindSafe(|| sort_by_key_cfg(&mut got, &panics, 4, cfg()));
    assert!(std::panic::catch_unwind(run).is_err());
    assert!(got == records);
}

/// The casts and the moves of a few records, for Miri.
#[test]
fn miri_gargantua_records() {
    let mut records: Vec<(u16, String)> =
        (0..150u32).map(|i| ((i * 7919 % 31) as u16, i.to_string())).collect();
    let mut want = records.clone();
    want.sort_by_key(|r| r.0);
    assert!(sort_by_key_cfg(&mut records, &|r: &(u16, String)| r.0.into(), 2, cfg()));
    assert_eq!(records, want);
}
