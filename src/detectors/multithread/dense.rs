//! Keys of few possible values (a narrow span, or multiples of a power of two:
//! two keys or more per value from the smallest to the largest) sorted by
//! counting each value: some threads count the keys they take, each in a table
//! of its own, then all of them write the sorted array, each part of it from
//! the counts alone. Nothing is moved: a read and a write of the array.
//!
//! The values counted are those a sample spans. No bet: keys out of them are
//! put aside, sorted and written between the others; too many, or in too many places
//! between the values, and the array is left as it was, one read lost.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use super::crew::Crew;
use super::digits::Key;
use super::share::{each_range, each_range_on, share_with, PARTS_PER_THREAD};
use super::squeeze::Squeeze;
use super::top::Span;
use crate::engines::counting::{lanes_for, repeats_near_by};

/// Values whose counts are summed together: the sum of the tables' blocks is
/// vectorised, and lies in the L1.
const BLOCK: usize = 1 << 10;

/// The keys put aside are one in `ASIDE` at most: sorted by one thread, they
/// cost about what the read of the others does.
const ASIDE: usize = 64;

/// The places among the values that keys out of the window may take: under and over them,
/// and, of floats, on both sides of 0 (`Squeeze::cut`).
const GAPS: usize = 4;

/// The data an L1 holds on every core measured (32 KiB: Zen 2, Haswell; 48 to 128 others).
const L1: usize = 32 << 10;

/// The values counted: `last` + 1 of them from `lo` on, 2^`shift` apart, once squeezed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub(crate) lo: u64,
    pub(crate) shift: u32,
    pub(crate) last: u64,
    /// Taken out of the keys first.
    pub(crate) squeeze: Squeeze,
}

impl Window {
    /// Every value from `lo` to `hi`.
    pub(crate) fn exact(lo: u64, hi: u64) -> Self {
        Self { lo, shift: 0, last: hi - lo, squeeze: Squeeze::default() }
    }

    /// Every value of `span`; `None` if the keys may differ over 64 bits.
    pub(crate) fn all(span: Span) -> Option<Self> {
        (span.base == 0).then(|| Self::exact(span.lo, span.hi))
    }

    /// The span of keys of 64 bits or fewer: the multiples of the step of this window's
    /// squeeze, small ones too; without a step, every value.
    pub(crate) fn spanning<T: Key>(self, Span { lo, hi, .. }: Span) -> Self {
        let squeeze = Squeeze { cut: 0, ..self.squeeze };
        let [first, last] = [lo, hi].map(|bits| T::from_bits(bits).squeezed(squeeze));
        if squeeze.step == 0 || (first | last) % squeeze.step != 0 {
            return Self::exact(lo, hi);
        }
        let shift = squeeze.step.trailing_zeros();
        Self { lo: first, shift, last: (last - first) >> shift, squeeze }
    }

    /// The values `sample` spans, squeezed if that leaves half of them or fewer: a squeezed
    /// key takes longer to place (whole floats: x1.3 to x1.5 of the time to count them;
    /// Snapdragon X). `None` for keys of several words.
    pub(crate) fn around<T: Key>(sample: &[T]) -> Option<Self> {
        if T::BYTES > size_of::<u64>() {
            return None;
        }
        let plain = Self::squeezed(sample, Squeeze::default())?;
        let squeezed = Self::squeezed(sample, T::squeeze(sample))?;
        Some(if squeezed.last <= plain.last / 2 { squeezed } else { plain })
    }

    /// The values `sample` spans, as far apart as its keys let them be, and a
    /// thirty-second more on both sides: of keys as likely all over their span, a
    /// sample of 256 has one so close to each end but once in 3000 arrays.
    fn squeezed<T: Key>(sample: &[T], squeeze: Squeeze) -> Option<Self> {
        let (lo, hi) = T::extremes(sample)?;
        let (lo, hi) = (lo.squeezed(squeeze), hi.squeezed(squeeze));
        let differ = sample.iter().fold(0, |bits, k| bits | (k.squeezed(squeeze) ^ lo));
        let shift = if differ == 0 { 0 } else { differ.trailing_zeros() };
        let margin = ((hi - lo) >> shift) / 32;
        let bits = if squeeze.step > 0 { 64 } else { 8 * T::BYTES };
        let largest = u64::MAX >> (64 - bits);
        let under = margin.min(lo >> shift);
        let over = margin.min((largest - hi) >> shift);
        let last = ((hi - lo) >> shift) + under + over;
        Some(Self { lo: lo - (under << shift), shift, last, squeeze })
    }

    /// Whether a table of its values is over the smallest L1 of today's cores.
    pub(crate) fn wide(self) -> bool { self.last >= (L1 / size_of::<u32>()) as u64 }

    /// The value `key` is, from 0; more than `last` when it is none.
    #[inline(always)]
    fn place<T: Key>(self, key: T) -> u64 {
        key.squeezed(self.squeeze).wrapping_sub(self.lo).rotate_right(self.shift)
    }

    /// How many of its values are under `key`, none of them. Told from the places alone: a
    /// place that no key has (a surrogate for `char`, past the infinities for a float) has no
    /// value to compare with.
    pub(crate) fn under<T: Key>(self, key: T) -> usize {
        let place = key.squeezed(self.squeeze);
        match place > self.lo {
            true => (((place - self.lo - 1) >> self.shift) + 1).min(self.last + 1) as usize,
            false => 0,
        }
    }

    /// The sorted keys `aside`, none of its values, by the place they take among these: how many
    /// values are under them. `None` if they take more than `GAPS` places.
    #[allow(clippy::type_complexity)]
    fn gaps<T: Key>(self, aside: &[T]) -> Option<Vec<(usize, &[T])>> {
        let (mut gaps, mut rest) = (Vec::new(), aside);
        while let Some(&first) = rest.first() {
            let under = self.under(first);
            let end = rest.partition_point(|&k| self.under(k) == under);
            if gaps.len() == GAPS || end == 0 {
                return None;
            }
            let (group, after) = rest.split_at(end);
            gaps.push((under, group));
            rest = after;
        }
        Some(gaps)
    }

    /// Its value `i`, the other words of a key, if any, those of `like`. Past the last
    /// value (the end of a block of counts, all 0 there) the sum may wrap: a key never
    /// written.
    #[inline(always)]
    fn key<T: Key>(self, i: usize, like: T) -> T {
        T::unsqueezed(self.lo.wrapping_add((i as u64) << self.shift), self.squeeze, like)
    }
}

/// The threads that count `n` keys of `last` + 1 values, each in a table of its
/// own, of the `t` that sort them; 0 when they are not worth counting. No more tables
/// than hold half as many counters as there are keys, or making and summing
/// them costs more than a pass (20 bits, 10M keys, 8 tables: 1.3 of the sort's
/// time on the Snapdragon X and the M2); fewer threads then count, down to
/// one: still 0.2 to 0.7 of the split's time (saws and 16 bits, 200k to 5M
/// keys, three machines). Each table in its thread's L2, or most keys miss it
/// (4 MB: 2 to 4 times slower on the i5-4690K), and no more tables than the L2s hold
/// (`fitting`). The counts fit in 32 bits. `beside`: other threads sort other keys
/// meanwhile (`Crew::beside`: `t` is 1): the table then fits in this thread's share of
/// an L2 that several cores have (a part of 2.5 million keys of a bell, counted by one
/// of 12 threads in a table of 4 to 8 MiB on a Snapdragon X: 10.9 ns per key).
///
/// `least`: the fewest tables worth counting in when a table takes over half of a
/// thread's share of the L2 (`least`), none if fewer count.
pub(crate) fn tables(last: u64, n: usize, t: usize, least: usize, beside: bool) -> usize {
    let (l2, shared) = (crate::cache::l2_bytes(), crate::cache::l2_cores());
    let own = if beside { l2 / shared } else { l2 };
    if last >= (own / size_of::<u32>()) as u64 || n > u32::MAX as usize {
        return 0;
    }
    let values = last as usize + 1;
    let fit = match beside {
        true => 1,
        false => fitting(values * size_of::<u32>(), l2, shared, crate::cache::core_threads()),
    };
    let tables = (n / 2 / values).min(t).min(fit);
    let near = 2 * values * size_of::<u32>() <= l2 / shared;
    if near || tables >= least {
        tables
    } else {
        0
    }
}

/// The fewest tables that count keys of `bytes` bytes faster than the `threads` threads
/// of their crew sort them, when a table takes over half of a thread's share of the L2
/// (the keys read pass there too). Such a table misses that cache at most keys: counting
/// a key then costs about what a pass of the sort costs it, and the sort makes a pass
/// per byte of key at most, all the threads at work: fewer tables than threads / bytes
/// lose to it (3 million 32-bit keys of 2^20 values on the 8 threads of an M2: one
/// table, 1.47 ns per key, against 0.74 for their sort; 30 million, two tables: 0.62
/// against 0.70). A smaller table stays worth one thread: 2^16 values of a million keys
/// counted in 0.56 ns per key on a Snapdragon X, sorted in 1.8.
pub(crate) fn least(threads: usize, bytes: usize) -> usize { threads.div_ceil(bytes.max(1)) }

/// The tables of `bytes` bytes (an L2 of `l2` at most) that the L2s of `cores` cores
/// hold, when `shared` of them share one: one per L2, or as many as take half of it
/// (the keys read and written pass there too), one per core at most. On a Snapdragon X
/// (12 MiB for 4 cores) 12 tables of 4 MiB counted 50 million keys of 2^20 values in
/// 0.96 ns per key, more than their sort (0.55).
pub(crate) fn fitting(bytes: usize, l2: usize, shared: usize, cores: usize) -> usize {
    let shared = shared.max(1);
    cores.div_ceil(shared) * (l2 / (2 * bytes.max(1))).clamp(1, shared)
}

/// What a thread has counted.
#[derive(Default)]
struct Tally<T> {
    table: Vec<u32>,
    /// Its keys out of the window.
    aside: Vec<T>,
}

/// Sorts `keys`, counted in `window` by `threads` of the threads, and says so;
/// `false`, the keys left as they were, when too many are out of it or they take too many places
/// between its values.
pub(crate) fn count_sort<T: Key>(
    keys: &mut [T],
    window: Window,
    threads: usize,
    crew: &Crew,
) -> bool {
    let (n, values) = (keys.len(), window.last as usize + 1);
    let Some(&like) = keys.first() else { return true };
    // Four counters per value when keys repeat nearby: each increment of one would
    // wait for the one before (0 and 1 alone: 1.5 to 0.5 ns per key).
    let near = repeats_near_by(n, |i| keys[i].high(0));
    let lanes = match near {
        // Of 16-bit keys near each other, sorted ones: they read one place of the tables
        // after the other, however wide these are.
        true if T::BYTES <= 2 => 4,
        true => lanes_for(values, n / threads),
        false => 1,
    };
    let Some((tables, mut aside)) = tally(keys, window, threads, lanes, crew) else {
        return false;
    };
    super::crew::mark("counted");
    T::leaf_sort(&mut aside);
    super::crew::mark("outside sorted");
    let Some(gaps) = window.gaps(&aside) else { return false };
    let counts = Counts::new(tables, values, crew);
    let part = n.div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    // The parts of the counted keys, each with how many of them come before it.
    let (mut parts, mut starts) = (Vec::new(), Vec::new());
    let (mut rest, mut done) = (keys, 0);
    for (under, group) in gaps {
        let before = counts.before(under).unwrap_or(n - aside.len());
        let (counted, tail) = rest.split_at_mut(before - done);
        let (gap, tail) = tail.split_at_mut(group.len());
        starts.extend((done..before).step_by(part));
        parts.extend(counted.chunks_mut(part));
        gap.copy_from_slice(group);
        (rest, done) = (tail, before);
    }
    starts.extend((done..done + rest.len()).step_by(part));
    parts.extend(rest.chunks_mut(part));
    let threads = crew.light(n * size_of::<T>());
    let write = |out: &mut [T], start: &usize| counts.write(window, like, *start, out);
    share_with(threads, parts, starts, crew, write);
    true
}

/// The tables of the threads that counted `keys` in `window`, and the keys out of
/// it; `None` when these are too many.
#[allow(clippy::type_complexity)]
fn tally<T: Key>(
    keys: &[T],
    window: Window,
    threads: usize,
    lanes: usize,
    crew: &Crew,
) -> Option<(Vec<Vec<u32>>, Vec<T>)> {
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
        let keys = &keys[range];
        match lanes {
            _ if values == 2 => count_two(keys, window, lanes, table, aside, most),
            _ if T::BYTES == 1 && values == BYTES => count_bytes(keys, lanes, table),
            1 => count::<T, 1>(keys, window, table, aside, most),
            _ => count::<T, 4>(keys, window, table, aside, most),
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
            (true, _) => {},
            (_, 1) => tables.push(table),
            _ => tables.push(table.as_chunks::<4>().0.iter().map(|c| c.iter().sum()).collect()),
        }
    }
    Some((tables, all))
}

/// Adds to the counters of `table`, `LANES` (1 or 4) per value
/// (`counting::lanes_for`), the number of `keys` of each value of `window`, the
/// others added to `aside`; stops once it holds more than `most`. Four keys per
/// step, one branch for their four places. A loop for the squeezed keys, one for the others.
fn count<T: Key, const LANES: usize>(
    keys: &[T],
    window: Window,
    table: &mut [u32],
    aside: &mut Vec<T>,
    most: usize,
) {
    if window.squeeze.step > 0 {
        return count_by::<T, LANES>(keys, window, |k| window.place(k), table, aside, most);
    }
    let plain = Window { squeeze: Squeeze::default(), ..window };
    count_by::<T, LANES>(keys, window, |k| plain.place(k), table, aside, most)
}

/// `count` with the keys' places in `window` by `place`.
#[inline(never)]
fn count_by<T: Key, const LANES: usize>(
    keys: &[T],
    window: Window,
    place: impl Fn(T) -> u64,
    table: &mut [u32],
    aside: &mut Vec<T>,
    most: usize,
) {
    let table = table.as_chunks_mut::<LANES>().0;
    // Compared as 64-bit places: narrowed to a 32-bit `usize` first, a far key would
    // fall on a value of the window.
    let values = table.len() as u64;
    let (blocks, rest) = keys.as_chunks::<4>();
    for block in blocks {
        let [a, b, c, d] = block.map(&place);
        if (a < values) & (b < values) & (c < values) & (d < values) {
            table[a as usize][0] += 1;
            table[b as usize][1 % LANES] += 1;
            table[c as usize][2 % LANES] += 1;
            table[d as usize][3 % LANES] += 1;
        } else if !count_some(block, window, table, aside, most) {
            return;
        }
    }
    count_some(rest, window, table, aside, most);
}

/// Values of a byte.
const BYTES: usize = 1 << u8::BITS;

/// `count` for one-byte keys in the window of all their values: 8 keys per load, in 4
/// tables on the stack.
#[inline(never)]
fn count_bytes<T: Key>(keys: &[T], lanes: usize, table: &mut [u32]) {
    assert!(size_of::<T>() == 1 && table.len() == BYTES * lanes, "gargantua: bytes");
    // SAFETY: a key is one initialized byte (the types of `narrow`); same borrow.
    let bytes = unsafe { &*(keys as *const [T] as *const [u8]) };
    let mut counts = [[0u32; BYTES]; 4];
    let (blocks, rest) = bytes.as_chunks::<8>();
    for block in blocks {
        let eight = u64::from_le_bytes(*block);
        for i in 0..8 {
            counts[i % 4][(eight >> (8 * i)) as usize % BYTES] += 1;
        }
    }
    rest.iter().for_each(|&b| counts[0][b as usize] += 1);
    // What the order of the keys flips in their byte.
    let flip = T::default().high(0) as usize;
    for (value, counters) in table.chunks_mut(lanes).enumerate() {
        counters[0] += counts.iter().map(|c| c[value ^ flip]).sum::<u32>();
    }
}

/// `count` for a window of two values: compared with each, in a loop of vectors, by
/// blocks counted again as others if a key is neither.
fn count_two<T: Key>(
    keys: &[T],
    window: Window,
    lanes: usize,
    table: &mut [u32],
    aside: &mut Vec<T>,
    most: usize,
) {
    let two = [0, 1].map(|i| window.key(i, keys[0]));
    for block in keys.chunks(1 << 12) {
        let found = two.map(|value| equal(block, value));
        if (found[0] + found[1]) as usize == block.len() {
            table[0] += found[0];
            table[lanes] += found[1];
        } else if lanes == 1 {
            count::<T, 1>(block, window, table, aside, most);
        } else {
            count::<T, 4>(block, window, table, aside, most);
        }
    }
}

/// How many of `keys` are `value`.
#[inline(never)]
fn equal<T: Key>(keys: &[T], value: T) -> u32 { keys.iter().map(|&k| u32::from(k == value)).sum() }

/// `count` key by key; `false` once too many are put aside.
#[cold]
#[inline(never)]
fn count_some<T: Key, const LANES: usize>(
    keys: &[T],
    window: Window,
    table: &mut [[u32; LANES]],
    aside: &mut Vec<T>,
    most: usize,
) -> bool {
    for &k in keys {
        // As a 64-bit place: see `count_by`.
        let place = window.place(k);
        if place < table.len() as u64 {
            table[place as usize][0] += 1;
        } else {
            aside.push(k);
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
        each_range(sums.len(), crew, |blocks| {
            for b in blocks {
                let sum = counts.block(b).iter().map(|&c| c as usize).sum();
                *sums[b].lock().expect("gargantua: lock") = sum;
            }
        });
        let mut end = 0;
        counts.starts = sums
            .into_iter()
            .map(|sum| {
                let start = end;
                end += sum.into_inner().expect("gargantua: lock");
                start
            })
            .collect();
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

    /// How many keys have one of the first `values` values; `None`: all of them.
    fn before(&self, values: usize) -> Option<usize> {
        let start = self.starts.get(values / BLOCK)?;
        let counts = &self.block(values / BLOCK)[..values % BLOCK];
        Some(start + counts.iter().map(|&c| c as usize).sum::<usize>())
    }

    /// Writes the sorted keys of `window` from position `start` on into `out`.
    #[inline(never)]
    fn write<T: Key>(&self, window: Window, like: T, start: usize, out: &mut [T]) {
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
                at = put(out, at, window.key(b * BLOCK + i, like), count);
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
