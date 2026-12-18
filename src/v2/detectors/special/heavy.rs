//! Heavy hitters: a few values holding a large share of the keys.

use super::{DENSE_MIN, SAMPLE};

std::thread_local! {
    /// Set while the rest of an extraction whose values held less than a
    /// quarter of the keys is sorted: the heavy step stays off inside it,
    /// so the rest goes through the chain's engines (radix) without
    /// recursing on values planted at the sample (depth 1).
    static HEAVY_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Turns the heavy step off until dropped (restores the previous state,
/// also on a panic).
pub(crate) struct HeavyOff(bool);

impl HeavyOff {
    pub(crate) fn new() -> Self { HeavyOff(HEAVY_OFF.with(|c| c.replace(true))) }
}

impl Drop for HeavyOff {
    fn drop(&mut self) { HEAVY_OFF.with(|c| c.set(self.0)); }
}

/// Whether the heavy step is turned off on this thread (tests).
#[cfg(test)]
pub(crate) fn heavy_off() -> bool { HEAVY_OFF.with(|c| c.get()) }

#[cfg(test)]
std::thread_local! {
    /// Rests sorted with the step off (tests).
    pub(crate) static RESTS_OFF: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Shortest array tried for heavy hitters (keys of 8 to 64 bits; below
/// `DENSE_MIN` after the `may_be_heavy` filter). Lower than 4096 so that
/// sparse data of a few thousand keys is caught (four times faster than
/// the radix sort); four heavy values lose a little at this size.
pub(crate) const HEAVY_MIN: usize = 2048;

/// Heavy hitters: a few values holding a large share of the keys (sparse
/// data full of zeros, default values, a few popular items among many
/// others). From a sorted sample of `SAMPLE` keys, the values seen at
/// least `SAMPLE / 8` times (at most 4) are taken when together they
/// hold a quarter of the sample. One branch-free pass then moves the other
/// keys to the front (in place, in order) and counts each heavy value; only
/// those other keys are sorted (`sort`), and the runs of heavy values are
/// inserted back from the end (block moves and fills). Wrong guesses (the
/// sample over-represents them) still sort correctly, at the cost of the
/// pass. Same idea as the equality buckets of IPS4o (Axtmann et al., 2017).
/// `eq` and `lt`: the equality and order of the keys (floats: same bits and
/// `total_cmp`, so that -0.0 and +0.0 stay apart). From `min` keys (wider
/// keys: each comparison and move costs more, the extraction pays off on
/// shorter arrays). `sample`: the spread sample (`special::spread`), read
/// by the caller (shared with the other detectors). `slot`: a counter for
/// each key, the same for keys equal by `eq` (`heavy_possible`: the sample
/// is sorted only when a value can be heavy).
pub(crate) fn heavy_from_spread<T: Copy, E: Fn(T, T) -> bool + Copy, L: Fn(T, T) -> bool + Copy>(
    arr: &mut [T],
    mut sample: [T; SAMPLE],
    min: usize,
    sort: &dyn Fn(&mut [T]),
    eq: E,
    lt: L,
    slot: impl Fn(T) -> u8,
) -> bool {
    if arr.len() < min {
        return false;
    }
    let may = if arr.len() < DENSE_MIN {
        may_be_heavy(&sample, eq)
    } else {
        heavy_possible(&sample, slot)
    };
    if !may {
        return false;
    }
    sample.sort_unstable_by(|a, b| {
        if lt(*a, *b) {
            std::cmp::Ordering::Less
        } else if lt(*b, *a) {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    });
    heavy_sorted_by(arr, &sample, min, sort, eq, lt)
}

/// One value holds at least half of the sample and no other value an
/// eighth of it: one dominant value among spread ones (sparse data, signed
/// zeros), not a few repeated values (left to `few`). Below `DENSE_MIN`
/// such arrays go to `sort_unstable`, whose partition settles the keys
/// equal to the pivot in one pass (as v1 did). The candidate is the
/// majority vote of
/// the sample (Boyer-Moore), then counted; the other values are checked on
/// 8 spread picks.
pub(crate) fn dominant<T: Copy, E: Fn(T, T) -> bool + Copy>(sample: &[T; SAMPLE], eq: E) -> bool {
    let (mut v, mut votes) = (sample[0], 0usize);
    for &x in sample.iter() {
        if votes == 0 {
            v = x;
            votes = 1;
        } else if eq(x, v) {
            votes += 1;
        } else {
            votes -= 1;
        }
    }
    let count = |u: T| sample.iter().fold(0usize, |c, &x| c + eq(x, u) as usize);
    count(v) >= SAMPLE / 2
        && (0..8)
            .map(|k| sample[k * (SAMPLE / 8)])
            .filter(|&u| !eq(u, v))
            .all(|u| count(u) < SAMPLE / 8)
}

/// Cheap filter before sorting the sample on short arrays (where sorting it
/// costs about as much as the radix sort): one of 8 sample keys spread over
/// it occurs at least `SAMPLE / 8` times. A heavy value holds at least an
/// eighth of the sample and the heavy values a quarter: 8 picks miss them
/// all with odds below (3/4)^8 = 10 %.
pub(crate) fn may_be_heavy<T: Copy, E: Fn(T, T) -> bool + Copy>(
    sample: &[T; SAMPLE],
    eq: E,
) -> bool {
    (0..8).any(|k| {
        let v = sample[k * (SAMPLE / 8)];
        sample.iter().fold(0usize, |c, &x| c + eq(x, v) as usize) >= SAMPLE / 8
    })
}

/// Whether a chain sorts its spread sample: the heavy step or `dense` can
/// still take it. Below `DENSE_MIN` keys the heavy step alone, on 8 picks
/// (`may_be_heavy`); from `DENSE_MIN` the two exact refusals
/// (`dense_possible`, asked through the closure, and `heavy_possible`: 4
/// and 60 ns on a Snapdragon X against 385 for the sort, which random keys
/// paid for nothing).
#[inline(always)]
pub(crate) fn sample_in_order_pays<T: Copy + PartialEq>(
    n: usize,
    sample: &[T; SAMPLE],
    dense_possible: impl FnOnce() -> bool,
    slot: impl Fn(T) -> u8,
) -> bool {
    if n < DENSE_MIN {
        return n >= HEAVY_MIN && may_be_heavy(sample, |x, y| x == y);
    }
    dense_possible() || heavy_possible(sample, slot)
}

/// Whether the heavy step can still take a value of this sample, read
/// before sorting it (an exact refusal). The step needs a value seen
/// `SAMPLE / 8` times; equal keys share a counter (`slot`: any function of
/// the key's value), so no counter reaching `SAMPLE / 8` refutes it, and
/// the sample need not be sorted for this step.
pub(crate) fn heavy_possible<T: Copy>(sample: &[T; SAMPLE], slot: impl Fn(T) -> u8) -> bool {
    let mut counts = [0u8; 256];
    let mut most = 0;
    for &v in sample {
        let c = &mut counts[slot(v) as usize];
        *c += 1;
        most = most.max(*c);
    }
    most as usize >= SAMPLE / 8
}

/// `heavy_by` on a spread sample already sorted (by `lt`).
pub(crate) fn heavy_sorted_by<T: Copy, E: Fn(T, T) -> bool + Copy, L: Fn(T, T) -> bool + Copy>(
    arr: &mut [T],
    sample: &[T; SAMPLE],
    min: usize,
    sort: &dyn Fn(&mut [T]),
    eq: E,
    lt: L,
) -> bool {
    heavy_sorted_inline(arr, sample, min, sort, eq, lt)
}

/// `heavy_sorted_by` inlined in its caller: char's extraction specialised
/// there (Ryzen, Wide heavy 4 10k-1M: 0.71-0.75 of the out-of-line call).
#[inline(always)]
pub(crate) fn heavy_sorted_inline<
    T: Copy,
    E: Fn(T, T) -> bool + Copy,
    L: Fn(T, T) -> bool + Copy,
>(
    arr: &mut [T],
    sample: &[T; SAMPLE],
    min: usize,
    sort: &dyn Fn(&mut [T]),
    eq: E,
    lt: L,
) -> bool {
    let n = arr.len();
    if n < min || HEAVY_OFF.with(|c| c.get()) {
        return false;
    }
    let mut values = [arr[0]; 4];
    let (mut h, mut held, mut i) = (0, 0, 0);
    while i < SAMPLE {
        let mut j = i + 1;
        while j < SAMPLE && eq(sample[j], sample[i]) {
            j += 1;
        }
        if j - i >= SAMPLE / 8 && h < 4 {
            values[h] = sample[i];
            h += 1;
            held += j - i;
        }
        i = j;
    }
    if 4 * held < SAMPLE {
        return false;
    }
    let (rest, counts) = match h {
        1 => compact::<T, E, 1>(arr, values, eq),
        2 => compact::<T, E, 2>(arr, values, eq),
        3 => compact::<T, E, 3>(arr, values, eq),
        _ => compact::<T, E, 4>(arr, values, eq),
    };
    // Back into the chain: with this step on when the heavy values held a
    // quarter of the keys or more (the depth stays logarithmic), off
    // otherwise. Values heavy in the sample only (planted at the sampled
    // positions, level after level) recursed once per level (30 000 u32
    // overflowed a 1 MiB stack, in quadratic time); the standard sort that
    // replaced it in 2.1.11 took 3x the time of a random array (u32,
    // 10 000 to 4M keys, Snapdragon X Elite): the chain without this step
    // sorts the rest by radix, one level deep.
    if 4 * (n - rest) >= n {
        sort(&mut arr[..rest]);
    } else {
        let _off = HeavyOff::new();
        #[cfg(test)]
        RESTS_OFF.with(|c| c.set(c.get() + 1));
        sort(&mut arr[..rest]);
    }
    // Heavy values in ascending order (the sample was sorted), inserted from
    // the largest: the keys above it move to the end, then its run.
    let (mut end, mut dst) = (rest, n);
    for v in (0..h).rev() {
        let value = values[v];
        let p = arr[..end].partition_point(|x| lt(*x, value));
        arr.copy_within(p..end, dst - (end - p));
        dst -= end - p;
        arr[dst - counts[v]..dst].fill(value);
        dst -= counts[v];
        end = p;
    }
    debug_assert_eq!(dst, end);
    true
}

/// Moves the keys not among `values[..H]` to the front (in order, in place)
/// and counts each value: one pass without branches.
#[inline]
fn compact<T: Copy, E: Fn(T, T) -> bool, const H: usize>(
    arr: &mut [T],
    values: [T; 4],
    eq: E,
) -> (usize, [usize; 4]) {
    let mut counts = [0usize; 4];
    let mut j = 0;
    for i in 0..arr.len() {
        let k = arr[i];
        let mut hit = false;
        for v in 0..H {
            let e = eq(k, values[v]);
            counts[v] += e as usize;
            hit |= e;
        }
        arr[j] = k;
        j += (!hit) as usize;
    }
    (j, counts)
}
