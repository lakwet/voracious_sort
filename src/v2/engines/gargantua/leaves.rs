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
