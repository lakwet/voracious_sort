//! The partition mode (`Config::partition`, the rollercoaster's shape in
//! multithread): one pass on the most significant digit puts every key in
//! its bucket (gargantua's last pass, at the final positions), then each
//! bucket, small enough for the caches, is sorted by the single-thread sort
//! of the crate, buckets handed to the threads one at a time (the largest
//! first, so that no thread is left with a big one at the end). Two passes
//! over memory instead of one per digit.

use std::sync::Mutex;

use super::digits::{Key, BUCKETS};

/// The buckets of `keys` on the digit at `shift` (the keys sorted on it):
/// their ends, found by binary search (the digit does not decrease).
pub(super) fn bucket_ends<T: Key>(keys: &[T], shift: u32) -> Vec<usize> {
    (0..BUCKETS).map(|d| keys.partition_point(|k| k.digit(shift) <= d)).collect()
}

/// Sorts each bucket of `keys` (sorted on the digit at `shift`) on `t`
/// threads, the buckets taken from a shared list, largest first.
pub(super) fn sort_buckets<T: Key>(keys: &mut [T], shift: u32, t: usize) {
    let ends = bucket_ends(keys, shift);
    let mut parts: Vec<&mut [T]> = Vec::with_capacity(BUCKETS);
    let mut rest = keys;
    let mut at = 0;
    for &e in &ends {
        let (part, tail) = rest.split_at_mut(e - at);
        rest = tail;
        at = e;
        if part.len() > 1 {
            parts.push(part);
        }
    }
    parts.sort_by_key(|p| p.len());
    let queue = Mutex::new(parts);
    // The guard dropped before the sort: a `while let` on the lock would keep
    // it for the whole body (its temporary lives to the end of the
    // iteration), so the threads would sort one bucket at a time.
    let work = || loop {
        let next = queue.lock().expect("gargantua: lock").pop();
        match next {
            Some(p) => T::leaf_sort(p),
            None => break,
        }
    };
    std::thread::scope(|s| {
        for _ in 1..t.max(1) {
            s.spawn(work);
        }
        work();
    });
}

/// The partition depth for `n` keys (the rollercoaster's rule): the fewest
/// top digits that leave groups of at most `LEAF_SLACK x LEAF_KEYS` keys on
/// uniform keys (n / 256^p), at least one; `None` when that takes every one
/// of the `digits` (the plain LSD then).
pub(super) fn depth(n: usize, digits: usize) -> Option<usize> {
    use crate::v2::engines::roller::{LEAF_KEYS, LEAF_SLACK};
    let leaf = LEAF_SLACK * LEAF_KEYS;
    let mut p = 1;
    let mut groups = BUCKETS;
    while n.div_ceil(groups) > leaf && p < digits {
        p += 1;
        groups = groups.saturating_mul(BUCKETS);
    }
    (p < digits).then_some(p)
}

/// Sorts each group of keys equal on their bits from `shift` up (the keys
/// sorted on them) on `t` threads: the array cut at group changes into
/// about t parts (`finish::cuts`), each part's groups sorted one by one by
/// the crate's single-thread sort.
pub(super) fn sort_groups<T: Key>(keys: &mut [T], shift: u32, t: usize) {
    let cuts = super::finish::cuts(keys, shift, t);
    std::thread::scope(|s| {
        let mut rest = keys;
        let mut at = 0;
        for &c in &cuts {
            let (part, tail) = rest.split_at_mut(c - at);
            rest = tail;
            at = c;
            s.spawn(move || sort_groups_one(part, shift));
        }
        sort_groups_one(rest, shift);
    });
}

/// The groups of `keys` (equal on their bits from `shift` up), each sorted
/// by the crate's single-thread sort.
fn sort_groups_one<T: Key>(keys: &mut [T], shift: u32) {
    let mut i = 0;
    while i < keys.len() {
        let g = keys[i].high(shift);
        let j = i + keys[i..].partition_point(|k| k.high(shift) == g);
        if j - i > 1 {
            T::leaf_sort(&mut keys[i..j]);
        }
        i = j;
    }
}
