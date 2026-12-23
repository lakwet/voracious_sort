//! Keys of few possible values (a narrow span, or multiples of a power of two:
//! two keys or more per value from the smallest to the largest) sorted by
//! counting each value: some threads count the keys they take, each in a table
//! of its own, then all of them write the sorted array, each part of it from
//! the counts alone. Nothing is moved: a read and a write of the array.
//!
//! The values counted are those a sample spans. No bet: keys out of them are
//! put aside, sorted and written before and after the others; too many, or
//! one between two values, and the array is left as it was, one read lost.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::share::{each_range, each_range_on, share_with, split_at, PARTS_PER_THREAD};
use crate::v2::engines::counting::{lanes_for, repeats_near_by};

/// Values whose counts are summed together: the sum of the tables' blocks is
/// vectorised, and lies in the L1.
const BLOCK: usize = 1 << 10;

/// The keys put aside are one in `ASIDE` at most: sorted by one thread, they
/// cost about what the read of the others does.
const ASIDE: usize = 64;

/// The values counted: `last` + 1 of them from `lo` on, 2^`shift` apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) lo: u64,
    pub(super) shift: u32,
    pub(super) last: u64,
}

impl Window {
    /// Every value from `lo` to `hi`.
    pub(super) fn exact(lo: u64, hi: u64) -> Self { Self { lo, shift: 0, last: hi - lo } }

    /// The values `sample` spans, as far apart as its keys let them be, and a
    /// thirty-second more on both sides: of keys as likely all over their span, a
    /// sample of 256 has one so close to each end but once in 3000 arrays.
    pub(super) fn around<T: Key>(sample: &[T]) -> Option<Self> {
        let (lo, hi) = T::extremes(sample)?;
        let (lo, hi) = (lo.high(0), hi.high(0));
        let differ = sample.iter().fold(0, |bits, k| bits | (k.high(0) ^ lo));
        let shift = if differ == 0 { 0 } else { differ.trailing_zeros() };
        let margin = ((hi - lo) >> shift) / 32;
        let largest = u64::MAX >> (64 - 8 * T::BYTES);
        let under = margin.min(lo >> shift);
        let over = margin.min((largest - hi) >> shift);
        let last = ((hi - lo) >> shift) + under + over;
        Some(Self { lo: lo - (under << shift), shift, last })
    }

    /// The value `key` is, from 0; more than `last` when it is none.
    #[inline(always)]
    fn place<T: Key>(self, key: T) -> u64 {
        key.high(0).wrapping_sub(self.lo).rotate_right(self.shift)
    }

    fn value(self, i: usize) -> u64 { self.lo + ((i as u64) << self.shift) }
}

/// The threads that count `n` keys of `last` + 1 values, each in a table of its
/// own, of the `t` that sort them; 0 when they are not worth counting. No more tables
/// than hold half as many counters as there are keys, or making and summing
/// them costs more than a pass (20 bits, 10M keys, 8 tables: 1.3 of the sort's
/// time on the Snapdragon X and the M2); fewer threads then count, down to
/// one: still 0.2 to 0.7 of the split's time (saws and 16 bits, 200k to 5M
/// keys, three machines). Each table in its thread's L2, or most keys miss it
/// (4 MB: 2 to 4 times slower on the i5-4690K). The counts fit in 32 bits.
pub(super) fn tables(last: u64, n: usize, t: usize) -> usize {
    let counters = crate::v2::cache::l2_bytes() / size_of::<u32>();
    if last >= counters as u64 || n > u32::MAX as usize {
        return 0;
    }
    (n / 2 / (last as usize + 1)).min(t)
}

/// What a thread has counted.
#[derive(Default)]
struct Tally<T> {
    table: Vec<u32>,
    /// Its keys out of the window.
    aside: Vec<T>,
}

/// Sorts `keys`, counted in `window` by `threads` of the threads, and says so;
/// `false`, the keys left as they were, when too many are out of it or one is
/// between two of its values.
pub(super) fn count_sort<T: Key>(keys: &mut [T], window: Window, threads: usize,
                                 crew: &Crew) -> bool {
    let (n, values) = (keys.len(), window.last as usize + 1);
    // Four counters per value when keys repeat nearby: each increment of one would
    // wait for the one before (0 and 1 alone: 1.5 to 0.5 ns per key).
    let near = repeats_near_by(n, |i| keys[i].high(0));
    let lanes = if near { lanes_for(values, n / threads) } else { 1 };
    let Some((tables, mut aside)) = tally(keys, window, threads, lanes, crew) else {
        return false;
    };
    T::leaf_sort(&mut aside);
    let under = aside.partition_point(|k| k.high(0) < window.lo);
    if aside.get(under).is_some_and(|k| k.high(0) <= window.value(values - 1)) {
        return false;
    }
    let counts = Counts::new(tables, values, crew);
    let (first, rest) = keys.split_at_mut(under);
    let (counted, end) = rest.split_at_mut(n - aside.len());
    first.copy_from_slice(&aside[..under]);
    end.copy_from_slice(&aside[under..]);
    let part = counted.len().div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let cuts: Vec<usize> = (part..counted.len()).step_by(part).collect();
    let starts = std::iter::once(0).chain(cuts.iter().copied()).collect();
    let threads = crew.light(size_of_val(counted));
    let write = |out: &mut [T], start: &usize| counts.write(window, *start, out);
    share_with(threads, split_at(counted, &cuts), starts, crew, write);
    true
}

/// The tables of the threads that counted `keys` in `window`, and the keys out of
/// it; `None` when these are too many.
#[allow(clippy::type_complexity)]
fn tally<T: Key>(keys: &[T], window: Window, threads: usize, lanes: usize, crew: &Crew)
-> Option<(Vec<Vec<u32>>, Vec<T>)> {
    let values = window.last as usize + 1;
    let (most, out) = (keys.len() / ASIDE, AtomicUsize::new(0));
    // Given up once over their share of the keys read and an eighth of all
    // they may be: a fifth of the array read for one key in 40, not 0.6.
    let (read, over) = (AtomicUsize::new(0), AtomicBool::new(false));
    let tallies: Vec<_> = (0..threads).map(|_| Mutex::new(Tally::default())).collect();
    each_range_on(threads, keys.len(), crew, |thread, range| {
        if over.load(Relaxed) {
            return;
        }
        let len = range.len();
        let mut tally = tallies[thread].lock().expect("gargantua: lock");
        let Tally { table, aside } = &mut *tally;
        table.resize(values * lanes, 0);
        let before = aside.len();
        match lanes {
            1 => count::<T, 1>(&keys[range], window, table, aside, most),
            _ => count::<T, 4>(&keys[range], window, table, aside, most),
        }
        let new = aside.len() - before;
        let out = out.fetch_add(new, Relaxed) + new;
        let read = read.fetch_add(len, Relaxed) + len;
        if out > most.min(read / ASIDE + most / 8) {
            over.store(true, Relaxed);
        }
    });
    if over.into_inner() {
        return None;
    }
    let (mut tables, mut all) = (Vec::new(), Vec::new());
    for tally in tallies {
        let Tally { table, aside } = tally.into_inner().expect("gargantua: lock");
        all.extend(aside);
        match (table.is_empty(), lanes) {
            (true, _) => {}
            (_, 1) => tables.push(table),
            _ => tables.push(table.as_chunks::<4>().0.iter().map(|c| c.iter().sum()).collect()),
        }
    }
    Some((tables, all))
}

/// Adds to the counters of `table`, `LANES` (1 or 4) per value
/// (`counting::lanes_for`), the number of `keys` of each value of `window`, the
/// others added to `aside`; stops once it holds more than `most`. Four keys per
/// step, one branch for their four places.
#[inline(never)]
fn count<T: Key, const LANES: usize>(keys: &[T], window: Window, table: &mut [u32],
                                     aside: &mut Vec<T>, most: usize) {
    let table = table.as_chunks_mut::<LANES>().0;
    let values = table.len();
    let (blocks, rest) = keys.as_chunks::<4>();
    for block in blocks {
        let [a, b, c, d] = block.map(|k| window.place(k) as usize);
        if (a < values) & (b < values) & (c < values) & (d < values) {
            table[a][0] += 1;
            table[b][1 % LANES] += 1;
            table[c][2 % LANES] += 1;
            table[d][3 % LANES] += 1;
        } else if !count_some(block, window, table, aside, most) {
            return;
        }
    }
    count_some(rest, window, table, aside, most);
}

/// `count` key by key; `false` once too many are put aside.
#[cold]
#[inline(never)]
fn count_some<T: Key, const LANES: usize>(keys: &[T], window: Window,
                                          table: &mut [[u32; LANES]], aside: &mut Vec<T>,
                                          most: usize) -> bool {
    for &k in keys {
        match table.get_mut(window.place(k) as usize) {
            Some(counters) => counters[0] += 1,
            None => aside.push(k),
        }
    }
    aside.len() <= most
}

/// The number of keys of each value.
struct Counts {
    /// Their terms, a table per thread that counted.
    tables: Vec<Vec<u32>>,
    values: usize,
    /// The sorted position each block of values starts at.
    starts: Vec<usize>,
}

impl Counts {
    fn new(tables: Vec<Vec<u32>>, values: usize, crew: &Crew) -> Self {
        let mut counts = Self { tables, values, starts: Vec::new() };
        let sums: Vec<_> = (0..values.div_ceil(BLOCK)).map(|_| Mutex::new(0)).collect();
        each_range(sums.len(), crew, |blocks| for b in blocks {
            let sum = counts.block(b).iter().map(|&c| c as usize).sum();
            *sums[b].lock().expect("gargantua: lock") = sum;
        });
        let mut end = 0;
        counts.starts = sums.into_iter().map(|sum| {
            let start = end;
            end += sum.into_inner().expect("gargantua: lock");
            start
        }).collect();
        counts
    }

    /// The counts of the values of block `b` (0 past the last value).
    fn block(&self, b: usize) -> [u32; BLOCK] {
        let mut sums = [0; BLOCK];
        for table in &self.tables {
            let part = &table[b * BLOCK..self.values.min((b + 1) * BLOCK)];
            sums.iter_mut().zip(part).for_each(|(s, c)| *s += c);
        }
        sums
    }

    /// Writes the sorted keys of `window` from position `start` on into `out`.
    #[inline(never)]
    fn write<T: Key>(&self, window: Window, start: usize, out: &mut [T]) {
        // The last block that starts there or before.
        let mut b = self.starts.partition_point(|&s| s <= start) - 1;
        let mut skip = start - self.starts[b];
        let mut at = 0;
        while at < out.len() {
            for (i, count) in self.block(b).iter().enumerate() {
                let count = *count as usize;
                let passed = skip.min(count);
                skip -= passed;
                let count = (count - passed).min(out.len() - at);
                at = put(out, at, T::from_bits(window.value(b * BLOCK + i)), count);
            }
            b += 1;
        }
    }
}

/// Keys written at once by `put`, whatever their number: most values have
/// fewer when there are about as many values as keys, so no branch is missed.
const SPARE: usize = 4;

/// Writes `count` keys `key` from `out[at]` on: the position after them.
#[inline(always)]
fn put<T: Key>(out: &mut [T], at: usize, key: T, count: usize) -> usize {
    let end = at + count;
    if count <= SPARE && at + SPARE <= out.len() {
        // The next values' keys are written over those past `end`.
        out[at..at + SPARE].fill(key);
    } else {
        out[at..end].fill(key);
    }
    end
}
