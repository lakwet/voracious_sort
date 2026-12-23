//! Parts of the sorted array handed to the threads one at a time from a
//! shared list: a thread done early takes the next part, so an uneven part or
//! a slower core (efficiency cores, two threads on one core) does not leave
//! the others waiting for it.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;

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

/// The ranges `at` of `keys` (disjoint, in order).
pub(super) fn ranges<'k, T>(keys: &'k mut [T], at: &[Range<usize>]) -> Vec<&'k mut [T]> {
    let cuts: Vec<usize> = at.iter().flat_map(|r| [r.start, r.end]).collect();
    // Before, inside, between, inside, ..., after.
    split_at(keys, &cuts).into_iter().skip(1).step_by(2).collect()
}

/// Runs `work` on each of `parts`, taken from the end of the list by the
/// threads of `crew`.
pub(super) fn share<T: Send>(parts: Vec<&mut [T]>, crew: &Crew, work: impl Fn(&mut [T]) + Sync) {
    let threads = crew.threads().min(parts.len());
    let list = Mutex::new(parts);
    crew.run(threads, &|_| loop {
        // The guard dropped before the work: a `while let` on the lock would
        // keep it for the whole body (its temporary lives to the end of the
        // iteration), so the threads would work one at a time.
        let next = list.lock().expect("gargantua: lock").pop();
        match next {
            Some(p) => work(p),
            None => break,
        }
    });
}

/// Runs `work` on each of `parts` and its companion in `with`, taken in order by
/// `threads` of the crew's threads at most.
pub(super) fn share_with<T: Send, C: Send>(threads: usize, parts: Vec<&mut [T]>, with: Vec<C>,
                                           crew: &Crew, work: impl Fn(&mut [T], &C) + Sync) {
    let list = Mutex::new(parts.into_iter().zip(with));
    let tasks = list.lock().expect("gargantua: lock").len();
    crew.run(threads.min(tasks), &|_| loop {
        let next = list.lock().expect("gargantua: lock").next();
        let Some((part, with)) = next else { break };
        work(part, &with);
    });
}

/// Runs `read` on ranges that cover the `n` positions, each thread of `crew`
/// taking the next one when it is done with one.
pub(super) fn each_range(n: usize, crew: &Crew, read: impl Fn(Range<usize>) + Sync) {
    each_range_on(crew.threads(), n, crew, |_, range| read(range));
}

/// `each_range` for a `read` that goes once over its range of `keys`, on the
/// threads that this is worth.
pub(super) fn each_part<T>(keys: &[T], crew: &Crew, read: impl Fn(Range<usize>) + Sync) {
    let threads = crew.light(size_of_val(keys));
    each_range_on(threads, keys.len(), crew, |_, range| read(range));
}

/// `each_range` on `threads` of the crew's threads only, `read` told the thread's
/// number, below `threads`. As many ranges as for all of them: a range is also what
/// one key in disorder costs (`runs`).
pub(super) fn each_range_on(threads: usize, n: usize, crew: &Crew,
                            read: impl Fn(usize, Range<usize>) + Sync) {
    let part = n.div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let (taken, parts) = (AtomicUsize::new(0), n.div_ceil(part));
    crew.run(threads.min(parts), &|thread| loop {
        let i = taken.fetch_add(1, Relaxed);
        if i >= parts {
            break;
        }
        read(thread, i * part..n.min((i + 1) * part));
    });
}
