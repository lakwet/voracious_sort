//! Tests of the records sorted by a key: against the standard stable sort, records that own
//! memory, keys that lie, keys too wide.

use super::records::{sort_by_key_cfg, Move, Packed};

/// The ways to move the records.
const MOVES: [Move; 3] = [Move::Room, Move::Along, Move::Dealt];
use super::tests::Rng;
use super::Config;

fn cfg() -> Config { Config::parse("a24slmgbonewA").unwrap() }

/// `Packed`: the key over the index, both back; a key too wide loses its high bits only.
#[test]
fn gargantua_records_packed() {
    fn check<P: Packed + std::fmt::Debug + Into<u128>>() {
        for bits in [0u32, 1, 7, 20, 33].iter().copied().filter(|&bits| bits < usize::BITS) {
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
        name: &str,
        records: Vec<T>,
        enc: impl Fn(&T) -> u128 + Sync,
        done: bool,
    ) {
        let mut want = records.clone();
        want.sort_by_key(&enc);
        for (t, how) in vec![1, 4].into_iter().flat_map(|t| MOVES.map(|how| (t, how))) {
            let mut got = records.clone();
            assert_eq!(sort_by_key_cfg(&mut got, &enc, t, cfg(), how), done, "{}", name);
            let same = &got == if done { &want } else { &records };
            assert!(same, "{} {} t {} {:?}", name, got.len(), t, how);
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
        check(
            "signed",
            (0..n).map(|i| (keys[i] as i64, i)).collect(),
            |r| (r.0 as u64 ^ 1 << 63).into(),
            true,
        );
        check("128", (0..n).map(|i| ((keys[i] as u128) << 40, i)).collect(), |r| r.0, true);
        check("in order", (0..n).map(|i| (i / 3, keys[i])).collect(), |r| r.0 as u128, true);
        check("reversed", (0..n).map(|i| ((n - i) / 3, keys[i])).collect(), |r| r.0 as u128, true);
        let late = |i: usize| (if i == n - 1 { 0 } else { i + 1 }, keys[i]);
        check("one late", (0..n).map(late).collect(), |r| r.0 as u128, true);
        // Too wide with an index, unless the keys are in order already.
        // The largest key first, the smallest one after it: every bit between them.
        let far = |i: usize| (if i < 2 { [u128::MAX, 0][i] } else { (keys[i] as u128) << 64 }, i);
        check("too wide", (0..n).map(far).collect(), |r| r.0, n < 2);
        check(
            "too wide, in order",
            (0..n).map(|i| ((i as u128) << 100, i)).collect(),
            |r| r.0,
            true,
        );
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
        for how in MOVES {
            let mut got = records.clone();
            let key = |r: &(u32, String)| r.0.into();
            assert!(sort_by_key_cfg(&mut got, &key, 3, cfg(), how));
            assert!(got == want, "{} records, {:?}", n, how);
        }
    }
    let mut none: Vec<()> = vec![(); 10];
    for how in MOVES {
        assert!(sort_by_key_cfg(&mut none, &|_| 0, 2, cfg(), how));
    }
}

/// A key function that answers differently at each call, or panics: the records are all there
/// (any order), or as they were.
#[test]
fn gargantua_records_lying_key() {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    let n = 100_000u64;
    let spreads = [
        (1u64 << 20, Move::Room),
        (u64::MAX, Move::Room),
        (1 << 20, Move::Along),
        (1 << 20, Move::Dealt),
        (u64::MAX, Move::Dealt),
    ];
    for (spread, how) in spreads {
        let calls = AtomicU64::new(1);
        let lie = |_: &u64| {
            let c = calls.fetch_add(0x9E37_79B9_7F4A_7C15, Relaxed);
            u128::from((c ^ c >> 29) % spread)
        };
        let mut records: Vec<u64> = (0..n).collect();
        sort_by_key_cfg(&mut records, &lie, 4, cfg(), how);
        records.sort_unstable();
        assert!(records.iter().copied().eq(0..n), "spread {}", spread);
    }
    let records: Vec<u64> = (0..n).rev().collect();
    let mut got = records.clone();
    let panics = |r: &u64| if *r == 77 { panic!("key") } else { u128::from(*r) };
    let run = || sort_by_key_cfg(&mut got, &panics, 4, cfg(), Move::Dealt);
    let run = std::panic::AssertUnwindSafe(run);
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
    for how in MOVES {
        let mut got = records.clone();
        assert!(sort_by_key_cfg(&mut got, &|r: &(u16, String)| r.0.into(), 2, cfg(), how));
        assert_eq!(got, want, "{:?}", how);
    }
    records.clear();
}

/// A random order of the places 0 to n.
fn places(n: usize, seed: u64) -> Vec<usize> {
    let mut rng = Rng(seed);
    let mut dest: Vec<usize> = (0..n).collect();
    for i in (1..n).rev() {
        dest.swap(i, rng.next() as usize % (i + 1));
    }
    dest
}

/// `permute`: the places read back from the sorted indexes; a pass that deals every record
/// into the part of its place; a part settled; all of it on records of several sizes, with
/// parts settled at once, after one pass and after two (a small cache), places from a base.
#[test]
fn gargantua_records_dealt() {
    use super::crew::with;
    use super::permute::{deal, destinations, place_dealt, settle};
    for n in [0usize, 1, 2, 255, 257, 5000] {
        let order = places(n, n as u64 + 3);
        let packed: Vec<u64> = order.iter().map(|&i| u64::pack(7, 13, i)).collect();
        let dest = with(3, |crew| destinations(&packed, 13, crew));
        assert!((0..n).all(|j| dest[order[j]] == j), "{} places", n);
        // Record `i` holds its place: settled, the records count from the base.
        let base = 1000;
        let mut records: Vec<usize> = order.iter().map(|&i| dest[i] + base).collect();
        let mut dest: Vec<usize> = records.clone();
        settle(&mut records, &mut dest, base);
        assert!(records.iter().copied().eq(base..base + n) && records == dest);
    }
    for (n, shift) in [(257usize, 1), (4096, 4), (5000, 5), (70_000, 9)] {
        let mut dest: Vec<usize> = places(n, 5).iter().map(|d| d + 64).collect();
        let mut records: Vec<String> = dest.iter().map(|d| d.to_string()).collect();
        deal(&mut records, &mut dest, 64, shift);
        assert!(dest.iter().enumerate().all(|(i, d)| (d - 64) >> shift == i >> shift), "{}", n);
        assert!(records.iter().zip(&dest).all(|(r, d)| r == &d.to_string()));
    }
    let check = |n: usize, t: usize| {
        let mut dest = places(n, 9);
        let mut small: Vec<u32> = dest.iter().map(|&d| d as u32).collect();
        let mut large: Vec<[usize; 9]> = dest.iter().map(|&d| [d; 9]).collect();
        let mut again = dest.clone();
        with(t, |crew| place_dealt(&mut small, &mut dest, crew));
        with(t, |crew| place_dealt(&mut large, &mut again, crew));
        assert!(small.iter().enumerate().all(|(i, &r)| r as usize == i), "{} t {}", n, t);
        assert!(large.iter().enumerate().all(|(i, r)| *r == [i; 9]), "{} t {}", n, t);
        assert!(dest.iter().copied().eq(0..n) && again == dest);
    };
    vec![0, 1, 300, 100_000].into_iter().for_each(|n| check(n, 3));
    // 64 KiB: u32 records settled by 5461, so two passes from 1.4M records on.
    let _l2 = crate::testing::ForcedCache::new(64 << 10);
    let sizes = vec![(5461, 1), (5462, 2), (200_000, 4), (1_500_000, 4)];
    sizes.into_iter().for_each(|(n, t)| check(n, t));
}

/// `place_along`: every permutation of a few records (all their cycles: fixed points, one
/// long cycle, several), the indexes used up.
#[test]
fn gargantua_records_along() {
    use super::records::place_along;
    let bits = 3;
    let mut order: Vec<usize> = (0..6).collect();
    // Heap's algorithm: the 720 orders of 6 records.
    fn each(k: usize, order: &mut Vec<usize>, check: &mut dyn FnMut(&[usize])) {
        if k == 1 {
            return check(order);
        }
        for i in 0..k {
            each(k - 1, order, check);
            order.swap(if k.is_multiple_of(2) { i } else { 0 }, k - 1);
        }
    }
    let mut seen = 0;
    each(6, &mut order, &mut |order| {
        let mut records: Vec<String> = (0..6).map(|i| format!("r{i}")).collect();
        let mut packed: Vec<u64> = order.iter().map(|&i| u64::pack(9, bits, i)).collect();
        place_along(&mut records, &mut packed, bits);
        assert!(records.iter().zip(order).all(|(r, i)| r == &format!("r{i}")), "{:?}", order);
        assert!(packed.iter().enumerate().all(|(j, p)| p.index(bits) == j), "{:?}", order);
        seen += 1;
    });
    assert_eq!(seen, 720);
    place_along::<u64, u8>(&mut [], &mut [], 0);
}
