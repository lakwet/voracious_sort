//! Unit tests of `v2/detectors/shape.rs` (a child module: sees its private items).

use super::*;
use crate::testing::*;

/// Sorted or reversed keys, a sawtooth and jittered timestamps are
/// ordered (locally, globally, or both); random keys are not.
#[test]
fn orders() {
    let mut r = Rng(43);
    let n = 10_000u64;
    let asc: Vec<u64> = (0..n).collect();
    let desc: Vec<u64> = (0..n).rev().collect();
    let saw: Vec<u64> = (0..n).map(|i| i % 500).collect();
    let jitter: Vec<u64> = (0..n).map(|i| i * 100 + r.next() % 1000).collect();
    let random: Vec<u64> = (0..n).map(|_| r.next()).collect();
    for a in [&asc, &desc, &saw].iter() {
        assert!(locally_ordered(a));
    }
    for a in [&asc, &desc, &jitter].iter() {
        assert!(globally_ordered(a));
    }
    assert!(!locally_ordered(&random) && !globally_ordered(&random));
}

/// Uniform keys are not clustered; many tight groups far apart are (a
/// sample of 256 keys from 200 groups: most neighbours in different
/// groups, more than 5 % in the same one).
#[test]
fn clusters() {
    let mut r = Rng(47);
    let mut uniform: Vec<u64> = (0..256).map(|_| r.next()).collect();
    uniform.sort_unstable();
    assert!(!clustered(&uniform));
    let centres: Vec<u64> = (0..200).map(|_| r.next() & !0xFFFF).collect();
    let mut groups: Vec<u64> =
        (0..256).map(|_| centres[(r.next() % 200) as usize] | (r.next() & 0xFFFF)).collect();
    groups.sort_unstable();
    assert!(clustered(&groups));
}

/// Packets and fields of a few values are seen; random keys, narrow ones and a bell are not.
#[test]
fn packed_shapes() {
    let mut r = Rng(64);
    let mut sample = |key: &mut dyn FnMut(&mut Rng) -> u64| {
        let mut keys: Vec<u64> = (0..256).map(|_| key(&mut r)).collect();
        keys.sort_unstable();
        packed(&keys)
    };
    assert!(!sample(&mut |r| r.next()));
    assert!(!sample(&mut |r| 1 << 60 | r.next() >> 40));
    assert!(!sample(&mut |r| (0..8).map(|_| r.next() >> 4).sum()));
    assert!(sample(&mut |r| ((r.next() % 64) * 0x0400_0000_0000_0001) | (r.next() >> 32)));
    assert!(sample(&mut |r| ((r.next() % 16) << 60) | (r.next() >> 44)));
    // One packet of most of the keys, or of a fifth, whatever the others: no gain from it.
    let far = |r: &mut Rng, of: u64| match r.next() % 100 < of {
        true => 5 << 60 | r.next() >> 32,
        false => (r.next() % 64) << 58 | r.next() >> 40,
    };
    assert!(!sample(&mut |r| far(r, 90)));
    assert!(!sample(&mut |r| far(r, 25)));
    assert!(sample(&mut |r| far(r, 2)));
    assert!(!packed(&[1, 2, 3]), "too few keys to tell");
}
