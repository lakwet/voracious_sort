//! Parts of the sorted array handed to the threads one at a time from a
//! shared list: a thread done early takes the next part, so an uneven part or
//! a slower core (efficiency cores, two threads on one core) does not leave
//! the others waiting for it.

use std::sync::Mutex;

/// Parts per thread of a finish cut from the array: the threads then wait at
/// the end for one part at most, an eighth of an even share, while a part
/// stays large next to the cost of taking it. Against one part per thread:
/// 0 to 10 % faster on a CPU with fast and slow cores (Core Ultra 185H),
/// equal on 16 equal cores (Ryzen 3950X), uniform keys.
pub(super) const PARTS_PER_THREAD: usize = 8;

/// `keys` split at `cuts` (increasing, inside the array), in order.
pub(super) fn split_at<'k, T>(keys: &'k mut [T], cuts: &[usize]) -> Vec<&'k mut [T]> {
    let mut parts = Vec::with_capacity(cuts.len() + 1);
    let (mut rest, mut at) = (keys, 0);
    for &c in cuts {
        let (part, tail) = rest.split_at_mut(c - at);
        parts.push(part);
        rest = tail;
        at = c;
    }
    parts.push(rest);
    parts
}

/// Runs `work` on each of `parts`, taken from the end of the list by `t`
/// threads (the calling thread among them).
pub(super) fn share<T: Send>(parts: Vec<&mut [T]>, t: usize, work: impl Fn(&mut [T]) + Sync) {
    let threads = t.min(parts.len()).max(1);
    let list = Mutex::new(parts);
    // The guard dropped before the work: a `while let` on the lock would keep
    // it for the whole body (its temporary lives to the end of the
    // iteration), so the threads would work one at a time.
    let run = || loop {
        let next = list.lock().expect("gargantua: lock").pop();
        match next {
            Some(p) => work(p),
            None => break,
        }
    };
    std::thread::scope(|s| {
        for _ in 1..threads {
            s.spawn(run);
        }
        run();
    });
}
