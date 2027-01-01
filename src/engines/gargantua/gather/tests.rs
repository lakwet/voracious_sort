//! Tests of the steps of a gather, called one by one: a vacant slot found, a slice moved out of
//! the way, a home claimed, a part split into groups.

use super::super::crew::with;
use super::super::slots::Slots;
use super::*;
use crate::testing::Rng;

const K_LOG: u32 = 4;
const K: usize = 1 << K_LOG;

/// `keys` as `count` slices, slice j in slot j, each whole but the last one, of `last` keys.
fn in_order(count: usize, last: usize) -> Source {
    let spans: Vec<_> = (0..count).map(|j| 0..if j + 1 == count { last } else { K }).collect();
    let from: Vec<_> = spans.iter().enumerate().map(|(j, r)| (j as u32, r.clone())).collect();
    let len = (count - 1) * K + last;
    let part = Part { home: 0, len, from, sort: true, bucket: None, bit: None };
    Source { slots: (0..count as u32).collect(), spans, parts: vec![part] }
}

/// The keys of slice `j`, wherever it lies.
fn slice(homes: &Homes<'_, u32>, j: usize) -> Vec<u32> {
    let mut keys = Vec::new();
    homes.read(None, &[(j as u32, homes.spans[j].clone())], &mut |piece| keys.extend(piece));
    keys
}

/// `lock_vacant`: slots without a slice, locked, each once; those claimed or locked since they
/// were listed left out.
#[test]
fn gargantua_lock_vacant() {
    let mut keys: Vec<u32> = (0..8 * K as u32).collect();
    let slots = Slots::new(&mut keys, 0, K_LOG, 6);
    let homes = Homes::new(slots.space(), &in_order(8, K), &[], 1);
    let mut stock = homes.vacant.stock();
    // Slots 8 to 13 are vacant: one becomes a home, another is being claimed.
    homes.held[9].store(HOME, Relaxed);
    homes.lock(12);
    let mut got: Vec<u32> = (0..4).map(|_| homes.lock_vacant(&mut stock, 0)).collect();
    assert!(got
        .iter()
        .all(|&s| !homes.try_lock(s) && homes.held[s as usize].load(Relaxed) == NONE));
    got.sort_unstable();
    assert_eq!(got, [8, 10, 11, 13]);
    assert!(stock.take(0).is_none());
    // The home that was dropped from the list is not left locked.
    assert!(homes.try_lock(9));
}

/// `evict`: the slice in its new slot, whole or not, found there; that slot unlocked, the one
/// it left still locked.
#[test]
fn gargantua_evict() {
    let mut keys: Vec<u32> = (0..2 * K as u32).map(|i| i * 7).collect();
    let want = keys.clone();
    let slots = Slots::new(&mut keys, 0, K_LOG, 3);
    for last in [1, K - 1, K] {
        let homes = Homes::new(slots.space(), &in_order(2, last), &[], 1);
        let mut stock = homes.vacant.stock();
        let to = homes.lock_vacant(&mut stock, 1);
        homes.lock(1);
        homes.evict(1, 1, to);
        assert!(!homes.try_lock(1) && homes.try_lock(to));
        homes.unlock(to);
        let state = (homes.at[1].load(Relaxed), homes.held[to as usize].load(Relaxed));
        assert_eq!((state, slice(&homes, 1)), ((to, 1), want[K..K + last].to_vec()));
    }
}

/// `settle`: a slot with no slice or a home already, a slice without a slot to go to (nothing
/// done), a slice moved.
#[test]
fn gargantua_settle() {
    let mut keys: Vec<u32> = (0..3 * K as u32).collect();
    let slots = Slots::new(&mut keys, 0, K_LOG, 2);
    let homes = Homes::new(slots.space(), &in_order(2, K), &[], 1);
    let held = |s: usize| homes.held[s].load(Relaxed);
    // Slot 2 holds no slice.
    assert!(homes.settle(2, &mut None) && held(2) == HOME);
    assert!(homes.settle(2, &mut None) && held(2) == HOME);
    assert!(!homes.settle(0, &mut None) && held(0) == 0);
    let mut stock = homes.vacant.stock();
    let mut to = Some(homes.lock_vacant(&mut stock, 0));
    assert!(homes.settle(0, &mut to) && held(0) == HOME && to.is_none());
    assert_eq!(slice(&homes, 0), (0..K as u32).collect::<Vec<_>>());
}

/// `claim`: every slot of the array claimed by several threads at once, each of them by all the
/// threads, one slot vacant more than they need: every slot is a home, every slice whole
/// elsewhere, none lost, no lock left.
#[test]
fn gargantua_claim() {
    let count = 40usize;
    let mut keys: Vec<u32> = (0..(count * K) as u32).map(|i| i ^ 0x55).collect();
    let want = keys.clone();
    for t in [1usize, 4] {
        // A slot for each slice, and one per thread that asks for one it will not use.
        let slots = Slots::new(&mut keys, 0, K_LOG, count + t);
        let homes = Homes::new(slots.space(), &in_order(count, K), &[], t);
        with(t, |crew| {
            crew.run(t, &|me| {
                let mut stock = homes.vacant.stock();
                (0..count).for_each(|h| homes.claim(&mut stock, ((h * 7 + me * 3) % count) as u32));
            })
        });
        let home = |h: usize| homes.held[h].load(Relaxed) == HOME && homes.try_lock(h as u32);
        assert!((0..count).all(home));
        let mut places: Vec<u32> = homes.at.iter().map(|s| s.load(Relaxed)).collect();
        assert!(places.iter().all(|&s| s as usize >= count));
        assert!((0..count).all(|j| slice(&homes, j) == want[j * K..][..K]));
        places.sort_unstable();
        assert!(places.windows(2).all(|w| w[0] < w[1]));
    }
}

/// `sort_split`: a part split on 1 to 8 bits, its groups sorted and written home, around the
/// gap of a value counted apart: at its start, inside a group, at its end, none; keys that fill
/// every group or a single one.
#[test]
fn gargantua_sort_split() {
    let (count, counted, mut rng) = (40usize, 3 * K + 5, Rng(77));
    for bits in [1u32, 3, 8] {
        for (one_group, value) in [(false, 0u32), (false, 0xFFFF), (false, 0x7F00), (true, 0x1234)]
        {
            let moved = count * K - counted;
            let spread = if one_group { 0xFF } else { 0xFFFF };
            let mut keys: Vec<u32> =
                (0..count * K).map(|_| 0xA_0000 | rng.next() as u32 & spread).collect();
            let value = 0xA_0000 | value;
            let mut want = keys[..moved].to_vec();
            want.extend(vec![value; counted]);
            want.sort_unstable();
            let bucket = [Bucket::new(0, moved, value, counted)];
            {
                let slots = Slots::new(&mut keys, 0, K_LOG, 4);
                let held = moved.div_ceil(K);
                let source = in_order(held, moved - (held - 1) * K);
                let homes = Homes::new(slots.space(), &source, &bucket, 1);
                let mut hand = Hand {
                    stock: homes.vacant.stock(),
                    groups: Groups::new(),
                    group: Vec::new(),
                    scratch: Scratch::new(),
                    bucket: Some(&bucket[0]),
                };
                let below = Below { bit: 16, split: true, known: false };
                let buf = &mut vec![0; groups::capacity::<u32>(moved, bits)][..];
                let work = |keys: &mut [u32]| keys.sort_unstable();
                homes.sort_split(&source.parts[0], buf, bits, &mut hand, below, &work);
            }
            with(2, |crew| super::super::apart::fill(&mut keys, &bucket, usize::MAX, crew));
            assert!(keys == want, "{} bits, value {:x}, one group {}", bits, value, one_group);
        }
    }
}
