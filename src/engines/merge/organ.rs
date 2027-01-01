//! Keys that rise then fall: one merge from both ends to the peak.

use crate::detectors::verge::explore_forward_desc;
use std::mem::MaybeUninit;

/// The most keys merged here. Past them the merges of a presorted array, which the processor
/// foresees on long runs, cost less: 2000 `u32`, 0.67 ns a key against 0.88 here (Apple M2, Core
/// Ultra 185H); 1000 keys, 0.79 and 0.89 (M2), 0.86 and 0.60 (Snapdragon X), 1.22 and 1.05 (Core
/// Ultra), 1.06 and 0.89 (Ryzen 3950X).
pub(crate) const ORGAN_MOST: usize = 1024;

/// Merges done at once, each on its share of the keys: one alone would wait for each comparison to
/// know the next keys.
const WAYS: usize = 4;

/// Whether `keys`, whose first `peak` rise, fall after them: sorted then.
///
/// Each merge takes the smaller of the key on its left and the key on its right: they meet when no
/// key is left, so that no bound is tested.
pub(crate) fn organ<T: Copy + PartialOrd>(keys: &mut [T], peak: usize) -> bool {
    let n = keys.len();
    if n > ORGAN_MOST || peak == 0 || explore_forward_desc(&keys[peak - 1..], 0) <= n - peak {
        return false;
    }
    let mut room = [MaybeUninit::<T>::uninit(); ORGAN_MOST];
    let share = n / WAYS;
    let (mut left, mut right) = ([0; WAYS], [n; WAYS]);
    for way in 1..WAYS {
        let taken = lowest(keys, peak, way * share);
        (left[way], right[way]) = (taken, n - (way * share - taken));
    }
    for i in 0..share {
        for way in 0..WAYS {
            // SAFETY: under `share` keys were taken by this way, out of those between its ends,
            // `share` at least: `left < right`.
            let (a, b) =
                unsafe { (*keys.get_unchecked(left[way]), *keys.get_unchecked(right[way] - 1)) };
            let second = a > b;
            room[way * share + i] = MaybeUninit::new(if second { b } else { a });
            left[way] += usize::from(!second);
            right[way] -= usize::from(second);
        }
    }
    for place in &mut room[WAYS * share..n] {
        let (a, b) = (keys[left[WAYS - 1]], keys[right[WAYS - 1] - 1]);
        let second = a > b;
        *place = MaybeUninit::new(if second { b } else { a });
        left[WAYS - 1] += usize::from(!second);
        right[WAYS - 1] -= usize::from(second);
    }
    // SAFETY: the first `n` were written.
    let sorted = unsafe { &*(&raw const room[..n] as *const [T]) };
    keys.copy_from_slice(sorted);
    true
}

/// `organ`, where a quarter of the keys at least rises before the `peak`, and as many come after
/// it: a shorter tail is inserted at less cost.
#[inline]
pub(crate) fn quarters<T: Copy + PartialOrd>(keys: &mut [T], peak: usize) -> bool {
    let quarter = keys.len() / 4;
    (quarter..=keys.len() - quarter).contains(&peak) && organ(keys, peak)
}

/// How many of the `count` lowest keys are on the left of the peak: the left one first when equal,
/// as the merges do.
fn lowest<T: Copy + PartialOrd>(keys: &[T], peak: usize, count: usize) -> usize {
    let n = keys.len();
    let (mut low, mut high) = (count.saturating_sub(n - peak), count.min(peak));
    while low < high {
        let left = (low + high) / 2;
        // With `left` keys from the left, `count - left` from the right: too few from the left when
        // its next one is not after the last one taken on the right.
        if keys[left] > keys[n - (count - left)] {
            high = left;
        } else {
            low = left + 1;
        }
    }
    low
}

#[cfg(test)] mod tests;
