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

/// The bits shared by the neighbours that differ, in order.
fn shared_in_order(sample: &[u64]) -> Vec<u32> {
    let differ = sample.windows(2).filter(|p| p[0] != p[1]);
    let mut shared: Vec<u32> = differ.map(|p| (p[0] ^ p[1]).leading_zeros()).collect();
    shared.sort_unstable();
    shared
}

/// `clustered` and `packed` say what the same rules say on the sorted list of the shared bits, on
/// keys of every kind: spread, in packets, in clusters, repeated.
#[test]
fn shared_bits_counted_as_sorted() {
    let (mut yes, mut state) = ([0, 0], 7u64);
    let mut next = || {
        state =
            state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        state ^ (state >> 31)
    };
    for round in 0..4000 {
        let n = [1, 2, 8, 9, 10, 16, 64, 65, 200][round % 9];
        let (packets, low) = (1 + next() % 40, next() % 64);
        let mut sample: Vec<u64> = (0..n)
            .map(|_| match round % 4 {
                0 => next(),
                1 => (next() % packets).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (next() >> low),
                2 => next() % packets,
                _ if next() % 10 == 0 => next(),
                _ => ((next() % packets) << 40) | (next() % 1000),
            })
            .collect();
        sample.sort_unstable();
        let shared = shared_in_order(&sample);
        let (m, all) = (shared.len(), (sample[0] ^ sample[n - 1]).leading_zeros());
        let tight = m >= 8 && shared[m * 95 / 100] > shared[m / 2] + 22;
        let apart = m >= 8 && {
            let median = shared[m / 2];
            let mut packets = vec![1];
            for p in sample.windows(2) {
                match (p[0] ^ p[1]).leading_zeros() + 11 < median {
                    true => packets.push(1),
                    false => *packets.last_mut().unwrap() += 1,
                }
            }
            shared.iter().filter(|&&s| s + 11 < median).count() >= 8
                && median - all > m.ilog2() + 11
                && *packets.iter().max().unwrap() < (n / 8).max(8)
        };
        assert_eq!(clustered(&sample), tight, "clustered, round {}", round);
        assert_eq!(packed(&sample), apart, "packed, round {}", round);
        yes[0] += tight as usize;
        yes[1] += apart as usize;
    }
    assert!(yes[0] > 50 && yes[1] > 50, "both answers seen: {:?}", yes);
}
