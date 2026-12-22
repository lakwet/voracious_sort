//! Keys of a narrow span (two keys or more per value from the smallest to the
//! largest) sorted by counting each value: some threads count the keys they
//! take, each in a table of its own, then all of them write the sorted array,
//! each part of it from the counts alone. Nothing is moved: a read and a write
//! of the array.

use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::share::{each_range, each_range_on, share_with, split_at, PARTS_PER_THREAD};

/// Values whose counts are summed together: the sum of the tables' blocks is
/// vectorised, and lies in the L1.
const BLOCK: usize = 1 << 10;

/// The threads that count `n` keys from `lo` to `hi`, each in a table of its own, of
/// the `t` that sort them; 0 when they are not worth counting. No more tables
/// than hold half as many counters as there are keys, or making and summing
/// them costs more than a pass (20 bits, 10M keys, 8 tables: 1.3 of the sort's
/// time on the Snapdragon X and the M2); fewer threads then count, down to
/// one: still 0.2 to 0.7 of the split's time (saws and 16 bits, 200k to 5M
/// keys, three machines). Each table in its thread's L2, or most keys miss it
/// (4 MB: 2 to 4 times slower on the i5-4690K). The counts fit in 32 bits.
pub(super) fn tables(lo: u64, hi: u64, n: usize, t: usize) -> usize {
    let counters = crate::v2::cache::l2_bytes() / size_of::<u32>();
    if hi - lo >= counters as u64 || n > u32::MAX as usize {
        return 0;
    }
    (n / 2 / ((hi - lo) as usize + 1)).min(t)
}

/// Sorts `keys`, all from `lo` to `hi`, counted by `threads` of the threads.
pub(super) fn count_sort<T: Key>(keys: &mut [T], lo: u64, hi: u64, threads: usize, crew: &Crew) {
    let values = (hi - lo) as usize + 1;
    let tables: Vec<_> = (0..threads).map(|_| Mutex::new(Vec::new())).collect();
    each_range_on(threads, keys.len(), crew, |thread, range| {
        let mut table = tables[thread].lock().expect("gargantua: lock");
        table.resize(values, 0);
        count(&keys[range], lo, &mut table);
    });
    let tables = tables.into_iter().map(|t| t.into_inner().expect("gargantua: lock"));
    let counts = Counts::new(tables.filter(|t| !t.is_empty()).collect(), values, crew);
    let part = keys.len().div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let cuts: Vec<usize> = (part..keys.len()).step_by(part).collect();
    let starts = std::iter::once(0).chain(cuts.iter().copied()).collect();
    share_with(split_at(keys, &cuts), starts, crew, |out, &start| counts.write(lo, start, out));
}

/// Adds to `table[i]` the number of `keys` of value `lo` + i.
#[inline(never)]
fn count<T: Key>(keys: &[T], lo: u64, table: &mut [u32]) {
    for k in keys {
        table[(k.high(0) - lo) as usize] += 1;
    }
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

    /// Writes the sorted keys from position `start` on into `out`, the
    /// smallest value being `lo`.
    #[inline(never)]
    fn write<T: Key>(&self, lo: u64, start: usize, out: &mut [T]) {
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
                at = put(out, at, T::from_bits(lo + (b * BLOCK + i) as u64), count);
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
