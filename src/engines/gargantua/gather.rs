//! The un-scramble merged with the partition mode's bucket sorts
//! (`Config::gather`). After the placement pass the output slices lie in any
//! slots; instead of moving every slice home, then reading each bucket again
//! to sort it, a thread gathers a bucket from its slots into a private
//! buffer, sorts it there and writes it home: one read and one write of the
//! RAM per key instead of two of each, plus the slices in the way.
//!
//! In the way: the home of a bucket being written may still hold slices of
//! buckets not gathered yet; each is moved to a vacant slot first. Buckets
//! gathered earlier left theirs vacant, where a slice moved may have to move again: nearly as
//! many moves as slots. In large arrays it goes to a slot that a later bucket than its own
//! claims, if there is one: half as many (`vacant.rs`).
//!
//! Who touches what: each slot has a lock. A slice is read, and moved, under
//! the lock of the slot it lies in; a home is claimed under its own lock,
//! its slice moved out first; once claimed (`HOME`) it is only written by
//! the ranges that own its positions, disjoint. A thread holding a lock only
//! ever tries another one, and waits for a lock or a vacant slot holding
//! neither (`claim`), so there is no deadlock.
//!
//! Vacant slots: one slot more than the slices not gathered and the homes claimed ever take,
//! so that one is always vacant, listed or in the stock of a thread that is at work
//! (`vacant.rs`): `mt::aux_gather` counts them, `detectors::multithread::runs::merge` for
//! the parts of its runs.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::Mutex;

use super::apart::Bucket;
use super::crew::Crew;
use super::digits::{from_first, Key, BUCKETS};
use super::groups::{self, Groups};
use super::known::{copy, room, Passes, Scratch, Way};
use super::prefetch;
use super::routes::{self, Route};
use super::slots::{Space, NONE};
use super::stream;
use super::top::{Digit, Span};
use super::tuned::{self, Tuned};
use super::vacant::{by_class, Stock, Vacant, CLASSES};

/// A slot claimed as a home: written by its owners' ranges only.
const HOME: u32 = NONE - 1;

/// The largest bucket gathered, in even shares (n / 256): the private buffers
/// then take at most 4 / 256 of the keys per thread, about what the bucket
/// sorts allocate anyway. Past it, the un-scramble in place.
const MAX_SHARES: usize = 4;

/// Bytes of keys in a group of a split bucket at most (on even keys,
/// `split_bits`): the group and its sort's buffer then fit in the L2 of
/// every CPU aimed at (256 KiB on the smallest), and that buffer stays under
/// the 128 KiB from which common allocators (glibc) map new pages at each
/// allocation, whose faults cost 10 to 15 % of a 16-thread sort (Ryzen
/// 3950X, buckets of 1.6 MB).
pub(crate) const SPLIT_BYTES: usize = 64 << 10;

/// The largest bucket not split, whatever the L2: with its sort's buffer it
/// then holds 2 MiB of the last cache, which the threads share. From 1.6 MB
/// on, not splitting costs 10 to 40 % on 12 to 16 threads (Ryzen 3950X, Core
/// Ultra 185H, Snapdragon X), though one thread alone gains up to 3 MB.
const WHOLE_MAX: usize = 1 << 20;

/// Bytes of the largest bucket sorted without a split: twice the L2 (a sort
/// out of it still costs less than one more pass), up to `WHOLE_MAX`. Below,
/// splitting costs 20 to 25 % of a one-thread sort (Ryzen 3950X, Snapdragon
/// X, 5M to 20M u32 keys); on the Haswell's 256 KiB 1 MiB loses 5 to 12 %.
pub(crate) fn whole_bytes() -> usize {
    tuned::get(Tuned::Whole, (2 * crate::cache::l2_bytes()).min(WHOLE_MAX))
}

/// The bits a bucket of `bytes` bytes is split on when `whole` is the largest
/// not split: the fewest that bring its groups to `SPLIT_BYTES` if the keys
/// are even, a digit's 8 at most.
pub(crate) fn split_bits(bytes: usize, whole: usize) -> u32 {
    if bytes <= whole {
        return 0;
    }
    bytes.div_ceil(SPLIT_BYTES).next_power_of_two().trailing_zeros().min(8)
}

/// Whether the buckets ending at `ends` are small enough to be gathered
/// (`MAX_SHARES`; at least a slot of `k` keys).
pub(crate) fn fits(ends: &[usize], k: usize) -> bool {
    let n = ends.last().copied().unwrap_or(0);
    let max = ranges(ends).last().map_or(0, |&(a, b)| b - a);
    max <= (tuned::get(Tuned::Shares, MAX_SHARES) * n.div_ceil(BUCKETS)).max(k)
}

/// Bytes of the largest bucket gathered when the buckets are capped (`Config::capped`):
/// the buffer that gathers a bucket, one per thread, is as large as the bucket, which
/// without a cap grows with the array: on even keys a 256th of it per thread (6 % of the
/// array on 16 threads, three quarters on 192), four times that on uneven ones; the
/// larger buckets are written home and sorted there. Measured on a Core Ultra 185H, 16
/// threads, 32 and 64-bit keys: with 16 MiB nothing changes up to 100 million keys;
/// with 1 MiB even keys are 15 to 25 % slower at 100 million; with 4 MiB the speed is
/// that of no cap up to 100 million keys and from 2 billion (keys of two fields 20 to
/// 30 % faster, 3 and 5 billion keys up to 8 % faster), even keys are 15 to 19 % slower
/// at 300 million and 6 to 13 % at a billion (their buckets, just over the cap, all go
/// home), and the memory beside a billion keys goes from 9 % of the array (78 % on keys
/// of two fields) to 2.3 %. So the cap is the caller's choice (`Config::mt`).
pub(crate) const GATHER_MAX: usize = 4 << 20;

/// The largest bucket one thread sorts alone (`Config::again`), when `t`
/// threads sort `n` keys: an even share of the array per thread, or the others
/// would wait for it, `whole_bytes` at most (a private buffer in cache);
/// `MAX_SHARES` where that is more (large arrays), `capped` bytes at most
/// (`Config::capped`; 0: no cap), and a slot of `k` keys. `buckets`: those of the split.
pub(crate) fn alone<T>(n: usize, k: usize, t: usize, capped: usize, buckets: usize) -> usize {
    let share = (n / t).min(whole_bytes() / size_of::<T>());
    let cap = if capped > 0 { capped / size_of::<T>() } else { usize::MAX };
    share.max(tuned::get(Tuned::Shares, MAX_SHARES) * n.div_ceil(buckets)).min(cap).max(k)
}

/// Even shares of the array (n / 256) over which a bucket is taken for one of uneven keys
/// (`Config::uneven`): twice what even keys give, beyond what chance does to a bucket
/// of thousands of keys. Such a bucket's keys are gathered on few values of the bits
/// under its digit more often than not: written home, it is looked at again as an array
/// (its span, its values) and sorted by all the threads, where the gather would sort it
/// on one thread as if its keys were even. Measured against no cap on a Core Ultra 185H,
/// 16 threads, arrays of 0.6 to 4 GiB of 32 and 64-bit keys, medians of 3 rounds: keys
/// of two fields 25 to 36 % faster (and 7 % of the array beside it, not 80 %), keys in a
/// bell or of every magnitude 4 to 15 % faster, even keys the same; slower: clustered
/// 32-bit keys at 200 and 300 million (10 to 21 %), Zipf 32-bit keys at 200 million and
/// a billion (7 to 12 %). One share and a half did the same in one round.
pub(crate) const UNEVEN_SHARES: usize = 2;

/// Bytes of the largest bucket gathered (0: no limit but `alone`'s) among `n` keys:
/// `capped` if the caller caps them (`Config::capped`); else, with `uneven`,
/// `UNEVEN_SHARES` even shares once that is `GATHER_MAX` or more (the arrays measured;
/// under it the limit would be lower than the one a caller gets by asking for a cap).
/// `buckets`: those of the split.
pub(crate) fn gathered_max<T>(capped: usize, uneven: bool, n: usize, buckets: usize) -> usize {
    let shares = tuned::get(Tuned::Uneven, UNEVEN_SHARES) * n.div_ceil(buckets) * size_of::<T>();
    match (capped, uneven && shares >= GATHER_MAX) {
        (0, true) => shares,
        _ => capped,
    }
}

/// The ranges ending at `ends` that hold keys, smallest first.
fn ranges(ends: &[usize]) -> Vec<(usize, usize)> {
    let starts = std::iter::once(0).chain(ends.iter().copied());
    let mut out: Vec<_> = starts.zip(ends.iter().copied()).filter(|(a, b)| a < b).collect();
    out.sort_by_key(|(a, b)| b - a);
    out
}

/// Trial (dev builds, variant letters `QP`): a part is written home by plain stores as it
/// comes, then sorted there, in the cache, with no private buffer as large as it is
/// (`Homes::sort_in_place`). Set by `gather_home` around `sort_home`.
#[cfg(any(test, feature = "ab"))]
pub(crate) static TRIAL_PLACE: AtomicBool = AtomicBool::new(false);

/// Trial (dev builds, variant letters `H`, `HH`): the largest part sorted whole by the
/// gather is `whole_bytes` shifted right by this (2: a quarter; 4: a sixteenth, a group of
/// a split part); the larger ones are split in groups first.
#[cfg(any(test, feature = "ab"))]
pub(crate) static TRIAL_WHOLE_SHR: AtomicU32 = AtomicU32::new(0);

/// What a range's keys share, how they are read.
#[derive(Clone, Copy)]
pub(crate) struct Below {
    /// The bit from which they are equal.
    pub(crate) bit: u32,
    /// Whether a large range is split on the bits under it while gathered.
    pub(crate) split: bool,
    /// Whether to ask for large pages under the buffers (`huge`).
    pub(crate) huge: bool,
    /// The keys sorted on their way from the slots, or from a split's
    /// chunks, by `known`'s two passes (`sort_pieces`).
    pub(crate) known: bool,
}

/// A range of the output to sort and write home.
pub(crate) struct Part {
    /// Its first position (from `Space::first`) and its keys.
    home: usize,
    len: usize,
    /// Its keys, in any order (the sort by whole keys that follows does not
    /// tell): slices and the places read in each.
    from: Vec<(u32, Range<usize>)>,
    /// Whether to sort them, or only write them home (`Source::chained`).
    sort: bool,
    /// The bucket it is, in the order of `sort_home`'s, if some of its keys
    /// were counted.
    bucket: Option<usize>,
    /// The bit from which its keys are equal, if not that of all (`Below::bit`).
    bit: Option<u32>,
    /// Whether it is too large to be sorted in a buffer: split again on its way home
    /// (`Homes::split_home`).
    again: bool,
}

/// Slices of a part looked at before it is sorted (`Homes::equal_from`): two keys of
/// each, 64 keys in all: even keys share the bit under their digit once in 2^63 samples,
/// and 32 slices that each lock a slot and miss the cache cost microseconds per part.
const LOOKS: usize = 32;

/// Bytes of the keys of a sub-bucket held back while a part is split again
/// (`Homes::split_home`), before they are written home at once: the buffers of a split
/// pass of the multithread sort (8 lines of 64 bytes), 256 of them in a thread's L2.
const AGAIN_BYTES: usize = 512;

/// Copies of the keys of an array out of its slots of `k` keys, before the
/// first and after the last (`Slots::new`).
pub(crate) struct Ends<T> {
    head: Vec<T>,
    tail: Vec<T>,
}

impl<T: Copy> Ends<T> {
    pub(crate) fn of(keys: &[T], k: usize) -> Self {
        let head = super::line_head(keys, k);
        let tail = head + (keys.len() - head) / k * k;
        Self { head: keys[..head].to_vec(), tail: keys[tail..].to_vec() }
    }
}

/// The passes' output: the slot of each slice (an output slice, or a slot of
/// a bucket's chain), the places it holds in it; the parts to sort, smallest
/// first.
pub(crate) struct Source {
    slots: Vec<u32>,
    spans: Vec<Range<usize>>,
    parts: Vec<Part>,
}

impl Source {
    /// After the placement pass: slice j of the output in slot `src[j]`,
    /// a part per range ending at `ends`.
    pub(crate) fn placed<T: Copy>(sp: &Space<'_, T>, src: &[u32], ends: &[usize]) -> Self {
        let parts = ranges(ends).into_iter().map(|(a, b)| {
            let (home, len, mut from) = (a + sp.first(), b - a, Vec::new());
            pieces(home, len, sp.slot_keys(), |j, at, r| from.push((j as u32, at..at + r.len())));
            Part { home, len, from, sort: true, bucket: None, bit: None, again: false }
        });
        let spans = (0..src.len()).map(|j| sp.slice(j)).collect();
        Self { slots: src.to_vec(), spans, parts: parts.collect() }
    }

    /// After a split pass on the most significant digit: a part for each of
    /// `buckets`, the slots of its chain in every row (`rows[i]`: a row's
    /// chains and their keys). A bucket of more than `most` keys is not to be
    /// sorted, but written home by several threads: in parts of an even share of
    /// the array, so at most as many more parts as there are buckets.
    /// The first of `buckets` is that of the value `first` of the `digit`, the next
    /// ones follow modulo their number. `bits`: the bit from which the keys of each bucket are equal,
    /// when the buckets are not those of a digit (`top::even`).
    #[cfg(test)]
    pub(crate) fn chained<T: Key>(
        sp: &Space<'_, T>,
        rows: &[(&[Vec<u32>], &[usize])],
        buckets: &[Bucket<T>],
        digit: Digit,
        most: usize,
        bits: Option<&[u32]>,
    ) -> Self {
        Self::chained_again(sp, rows, buckets, digit, most, bits, &|_| false)
    }

    /// `chained`, the buckets of more than `most` keys whose number of keys `again`
    /// accepts being sorted all the same, by one thread each: split again on their way
    /// home (`Homes::split_home`).
    pub(crate) fn chained_again<T: Key>(
        sp: &Space<'_, T>,
        rows: &[(&[Vec<u32>], &[usize])],
        buckets: &[Bucket<T>],
        digit: Digit,
        most: usize,
        bits: Option<&[u32]>,
        again: &dyn Fn(usize) -> bool,
    ) -> Self {
        let share = sp.len().div_ceil(buckets.len());
        let mut out = Self { slots: Vec::new(), spans: Vec::new(), parts: Vec::new() };
        for (i, (d, bucket)) in from_first(digit.first, buckets.len()).zip(buckets).enumerate() {
            let mut from = Vec::new();
            for (chain, count) in rows.iter().map(|(c, n)| (&c[d], n[d])) {
                for (i, &s) in chain.iter().enumerate() {
                    let keys = 0..(count - i * sp.slot_keys()).min(sp.slot_keys());
                    from.push((out.slots.len() as u32, keys.clone()));
                    out.slots.push(s);
                    out.spans.push(keys);
                }
            }
            let (home, len) = (sp.first() + bucket.home, bucket.moved);
            let bit = T::MAGNITUDE.then(|| T::equal_from(d, digit.shift, buckets.len()));
            let bit = bit.or(bits.map(|bits| bits[i]));
            if len > most && again(len) {
                // Its counted keys, if any, get their gap once it is sorted (`apart::fill`).
                out.parts.push(Part {
                    home,
                    len,
                    from,
                    sort: true,
                    bucket: None,
                    bit,
                    again: true,
                });
            } else if len > most {
                out.push_unsorted(home, from, share);
            } else if len > 0 {
                let bucket = (bucket.counted > 0).then_some(i);
                out.parts.push(Part { home, len, from, sort: true, bucket, bit, again: false });
            }
        }
        // Taken from the end: first the parts only written home, one after the other in the
        // array, so that what is home stays in few stretches (`mt::aux_gather` counts on it);
        // then those to sort, largest first.
        out.parts.sort_by_key(|p| if p.sort { (false, p.len) } else { (true, p.home) });
        out
    }

    /// The array as it is, before any pass: each of `parts` is made of the ranges
    /// of the array listed with its first position in the output. The parts are
    /// taken in this order.
    pub(crate) fn laid<T: Copy>(
        sp: &Space<'_, T>,
        ends: &Ends<T>,
        parts: impl Iterator<Item = (usize, Vec<Range<usize>>)>,
    ) -> Self {
        let (heads, full, k) = (sp.heads(), sp.full(), sp.slot_keys());
        let slots: Vec<u32> = (0..sp.out_slots())
            .map(|j| match j.checked_sub(heads) {
                None => full as u32,
                Some(s) if s < full => s as u32,
                Some(_) => full as u32 + 1,
            })
            .collect();
        let spans: Vec<_> = (0..slots.len()).map(|j| sp.slice(j)).collect();
        // SAFETY (both): auxiliary slots (their number checked), which nobody
        // else touches yet: the space was just made, its loose keys, that
        // these slots may hold, are read from their copies.
        assert!(sp.total() >= full + 2, "gargantua: no slots for the ends");
        unsafe {
            sp.write(full as u32, k - ends.head.len(), &ends.head);
            sp.write(full as u32 + 1, 0, &ends.tail);
        }
        let mut parts: Vec<Part> = parts
            .map(|(home, ranges)| {
                let mut from = Vec::new();
                for r in &ranges {
                    pieces(r.start + sp.first(), r.len(), k, |j, at, r| {
                        from.push((j as u32, at..at + r.len()));
                    });
                }
                let len = ranges.iter().map(|r| r.len()).sum();
                Part {
                    home: home + sp.first(),
                    len,
                    from,
                    sort: true,
                    bucket: None,
                    bit: None,
                    again: false,
                }
            })
            .filter(|p| p.len > 0)
            .collect();
        // Taken from the end.
        parts.reverse();
        Self { slots, spans, parts }
    }

    /// The parts in `CLASSES` classes of as many, in the order they are taken (from the end): the
    /// class of the last part that reads each slice, and that of the first part to claim each of
    /// the array's full slots; the last class for those that no part claims.
    pub(super) fn classes<T: Copy>(
        &self,
        sp: &Space<'_, T>,
        buckets: &[Bucket<T>],
    ) -> (Vec<u8>, Vec<u8>) {
        let (k, full) = (sp.slot_keys(), sp.full());
        let mut read = vec![0u8; self.slots.len()];
        let mut claimed = vec![CLASSES as u8 - 1; full];
        // The array's head and its end are in no full slot.
        let slot = |i: usize| i.saturating_sub(sp.heads()).min(full);
        for (i, part) in self.parts.iter().rev().enumerate() {
            let class = (i * CLASSES / self.parts.len()) as u8;
            part.from.iter().for_each(|(j, _)| read[*j as usize] = class);
            // The gap of the keys counted apart is in the part's home.
            let gap = part.bucket.map_or(0, |b| buckets[b].counted);
            let end = part.home + part.len + gap;
            let home = &mut claimed[slot(part.home / k)..slot(end.div_ceil(k))];
            home.iter_mut().for_each(|c| *c = class.min(*c));
        }
        (read, claimed)
    }

    /// The parts in the order they are taken: the home and the keys of each one's slices, and
    /// whether it is sorted, so read whole before it is written.
    #[cfg(test)]
    pub(super) fn taken(&self) -> Vec<(usize, Vec<usize>, bool)> {
        let keys = |p: &Part| p.from.iter().map(|(_, keys)| keys.len()).collect();
        self.parts.iter().rev().map(|p| (p.home, keys(p), p.sort)).collect()
    }

    /// The slices `from`, whose home starts at `home`, in parts of `share`
    /// keys or a little more (whole slices), not to be sorted.
    fn push_unsorted(&mut self, mut home: usize, from: Vec<(u32, Range<usize>)>, share: usize) {
        let (mut len, mut part) = (0, Vec::new());
        let left = from.len();
        for (i, slice) in from.into_iter().enumerate() {
            len += slice.1.len();
            part.push(slice);
            if len >= share || i + 1 == left {
                self.parts.push(Part {
                    home,
                    len,
                    from: std::mem::take(&mut part),
                    sort: false,
                    bucket: None,
                    bit: None,
                    again: false,
                });
                home += std::mem::take(&mut len);
            }
        }
    }
}

/// Calls `f` on each piece of the `len` positions from `a` inside one slot of
/// `k` keys: the slot, the piece's start in it, its range in the `len`.
fn pieces(a: usize, len: usize, k: usize, mut f: impl FnMut(usize, usize, Range<usize>)) {
    let mut done = 0;
    while done < len {
        let (j, at) = ((a + done) / k, (a + done) % k);
        let end = len.min(done + k - at);
        f(j, at, done..end);
        done = end;
    }
}

/// Where every slice lies, and the state of every slot.
struct Homes<'a, T> {
    sp: Space<'a, T>,
    /// The slot of each slice, the places it holds.
    at: Vec<AtomicU32>,
    spans: Vec<Range<usize>>,
    /// Parts still to read in each slice.
    unread: Vec<AtomicU32>,
    /// The slice in each slot, `NONE` (vacant) or `HOME`; under its lock.
    held: Vec<AtomicU32>,
    locks: Vec<AtomicBool>,
    vacant: Vacant,
    /// The class of the last part that reads each slice (`Source::classes`), or none.
    read: Vec<u8>,
}

/// Sorts the parts of `source` with `work` and writes them home, on the
/// threads of `crew`. `work` gets a part or, if `below.split`, each group of
/// a large one; with `below.known`, only those `known`'s two passes do not
/// take. In the `buckets` some keys of which were counted, a gap is left for
/// them (`apart::fill`).
pub(crate) fn sort_home<T: Key>(
    sp: Space<'_, T>,
    source: Source,
    buckets: &[Bucket<T>],
    crew: &Crew,
    below: Below,
    work: impl Fn(&mut [T]) + Sync,
) {
    // No part split again (`Source::chained_again` alone makes some): never called.
    let alone = |keys: &mut [T], _| work(keys);
    sort_home_again(sp, source, buckets, crew, below, &work, &alone)
}

/// `sort_home`, with the sort of what a part split again leaves out of the caches
/// (`Homes::split_home`): `alone`, given such keys and the bit from which they are equal; a
/// `dyn` one: this is then compiled once per type of key, not for each width of the first split.
pub(crate) fn sort_home_again<T: Key>(
    sp: Space<'_, T>,
    source: Source,
    buckets: &[Bucket<T>],
    crew: &Crew,
    below: Below,
    work: &(impl Fn(&mut [T]) + Sync),
    alone: &(dyn Fn(&mut [T], u32) + Sync),
) {
    if source.parts.is_empty() {
        return;
    }
    let threads = crew.threads().min(source.parts.len());
    let most = |sort| source.parts.iter().filter(|p| p.sort == sort).map(|p| p.len).max();
    // A part split again is read slot by slot, as one moved.
    let again = source.parts.iter().any(|p| p.again);
    let moved = most(false).unwrap_or(0).max(if again { sp.slot_keys() } else { 0 });
    let homes = Homes::new(sp, &source, buckets, threads);
    #[cfg(any(test, feature = "ab"))]
    let whole_bytes = || whole_bytes() >> TRIAL_WHOLE_SHR.load(Relaxed);
    let whole = if below.split { whole_bytes() } else { usize::MAX };
    // No more bits than those left to sort.
    let bit = |p: &Part| p.bit.unwrap_or(below.bit);
    let bits = |p: &Part| split_bits(p.len * size_of::<T>(), whole).min(bit(p));
    // One allocation for the threads' buffers: a large page each needs them
    // together.
    let room = source
        .parts
        .iter()
        .filter(|p| p.sort && !p.again)
        .map(|p| match bits(p) {
            0 => p.len,
            bits => groups::capacity::<T>(p.len, bits),
        })
        .max();
    let room = room.unwrap_or(0).max(moved.min(sp.slot_keys()));
    let list = Mutex::new(source.parts);
    // Each thread makes its own buffer: made here for all of them, the buffers of keys
    // that are not plain integers (floats, pairs, wide keys) were filled one after the
    // other by this thread before any other started (30 million f32 on 16 threads of a
    // Core Ultra: 4 ms of 49). Large pages only (`below.huge`) need them in one
    // allocation, made here.
    let mut together = if below.huge { vec![T::default(); room * threads] } else { Vec::new() };
    if below.huge {
        super::huge::hint(together.as_ptr(), together.len());
    }
    let together: Vec<_> = together.chunks_mut(room.max(1)).map(Mutex::new).collect();
    #[cfg(any(test, feature = "ab"))]
    let place = TRIAL_PLACE.load(Relaxed);
    crew.run(threads, &|i| {
        let (mut own, mut lent);
        let buf: &mut [T] = match together.get(i) {
            Some(part) => {
                lent = part.lock().expect("gargantua: lock");
                &mut lent
            },
            None => {
                own = vec![T::default(); room];
                &mut own
            },
        };
        let mut hand = Hand {
            stock: homes.vacant.stock(),
            groups: Groups::new(),
            group: Vec::new(),
            scratch: Scratch::new(),
            bucket: None,
            stage: Vec::new(),
        };
        loop {
            let next = list.lock().expect("gargantua: lock").pop();
            let Some(part) = next else { break };
            hand.bucket = part.bucket.map(|b| &buckets[b]);
            // The bit from which this part's own keys are equal, if they share some under
            // the digit that made it (`Homes::equal_from`): no bit of a split is then
            // spent on bits that tell none of them apart.
            let own = match part.sort && !part.again && !T::MAGNITUDE {
                true => homes.equal_from(&part, bit(&part)),
                false => bit(&part),
            };
            let below = Below { bit: own, ..below };
            let bits = |p: &Part| split_bits(p.len * size_of::<T>(), whole).min(own);
            let route = match bits(&part) {
                _ if !part.sort => Route::Moved,
                _ if part.again => Route::Again,
                0 => Route::Whole,
                _ => Route::Split,
            };
            routes::on(route, part.len, || match bits(&part) {
                _ if !part.sort => homes.move_part(&part, buf, &mut hand.stock),
                _ if part.again => homes.split_home(&part, buf, &mut hand, below, work, alone),
                #[cfg(any(test, feature = "ab"))]
                _ if place && hand.bucket.is_none() => {
                    homes.sort_in_place(&part, buf, &mut hand.stock, work)
                },
                0 => homes.sort_part(&part, &mut buf[..part.len], &mut hand, below, work),
                bits => homes.sort_split(&part, buf, bits, &mut hand, below, work),
            });
        }
        stream::fence();
    });
}

/// What a thread keeps from one part to the next.
struct Hand<'h, T> {
    stock: Stock<'h>,
    groups: Groups,
    /// A group sorted, on its way home.
    group: Vec<T>,
    scratch: Scratch<T>,
    /// The bucket its part is, if a gap is to be left in it.
    bucket: Option<&'h Bucket<T>>,
    /// The keys held back per sub-bucket while a part is split again (`split_home`).
    stage: Vec<T>,
}

/// Sorts into `out` the keys, equal from bit `bit` up, that `read` hands out
/// piece by piece, in the same order each time (its argument: whether this
/// is the last time): by `known`'s two passes, the first one straight from the pieces, if asked
/// and if they take these keys; else copied and given to `work`.
pub(super) fn sort_pieces<T: Key>(
    mut read: impl FnMut(bool, &mut dyn FnMut(&[T])),
    out: &mut [T],
    below: Below,
    scratch: &mut Scratch<T>,
    work: &impl Fn(&mut [T]),
) {
    let Below { bit, known, .. } = below;
    let Scratch { buf, counted } = scratch;
    let passes = known.then(|| Passes::new(out.len(), bit, counted)).flatten();
    if let Some(mut passes) = passes {
        read(false, &mut |piece| passes.count(piece));
        let mut way = passes.way();
        let look = way == Way::Look;
        let moved = look && {
            let varying = passes.varying(|f| read(false, f));
            passes.place(varying)
        };
        if moved {
            read(false, &mut |piece| passes.recount(piece));
        } else if look {
            way = passes.unplaced();
        }
        if passes.third() {
            passes.count_under(|f| read(false, f));
        }
        if moved {
            way = passes.placed();
        }
        if way == Way::Sort {
            return passes.sort(|f| read(true, f), room(buf, out.len()), out);
        }
    }
    copy(|f| read(true, f), out);
    if bit > 0 {
        work(out);
    }
}

impl<'a, T: Key> Homes<'a, T> {
    fn new(sp: Space<'a, T>, source: &Source, buckets: &[Bucket<T>], threads: usize) -> Self {
        let src = &source.slots;
        let unread: Vec<_> = src.iter().map(|_| AtomicU32::new(0)).collect();
        for (j, _) in source.parts.iter().flat_map(|p| &p.from) {
            unread[*j as usize].fetch_add(1, Relaxed);
        }
        let held: Vec<_> = (0..sp.total()).map(|_| AtomicU32::new(NONE)).collect();
        // A slice of no part holds nothing: its slot is vacant.
        let read = src.iter().enumerate().filter(|(j, _)| unread[*j].load(Relaxed) > 0);
        read.for_each(|(j, &s)| held[s as usize].store(j as u32, Relaxed));
        let vacant = (0..sp.total() as u32).filter(|&s| held[s as usize].load(Relaxed) == NONE);
        let (read, claimed) = match by_class(sp.len() * size_of::<T>()) {
            true => source.classes(&sp, buckets),
            false => (Vec::new(), Vec::new()),
        };
        let vacant = Vacant::new(vacant, sp.full(), claimed, threads);
        Self {
            sp,
            at: src.iter().map(|&s| AtomicU32::new(s)).collect(),
            spans: source.spans.clone(),
            unread,
            locks: held.iter().map(|_| AtomicBool::new(false)).collect(),
            held,
            vacant,
            read,
        }
    }

    fn try_lock(&self, s: u32) -> bool { !self.locks[s as usize].swap(true, Acquire) }

    fn lock(&self, s: u32) {
        while !self.try_lock(s) {
            std::hint::spin_loop();
        }
    }

    fn unlock(&self, s: u32) { self.locks[s as usize].store(false, Release) }

    /// The bit from which the keys of `part` are equal, `bit` at most (that of the digit
    /// that made the part). A sample first: the first and the last key of `LOOKS` of its
    /// slices, spread over them (those of one slice came together in the array: of
    /// timestamps, one slice alone spans a 128th of its bucket's range and shares 7 bits).
    /// If the sample's keys differ on the bit under `bit`, the part is taken to spread over
    /// its digit's range and nothing more is read (uniform keys: always); if they share
    /// it, every key of the part is read, and the answer is exact. So a sample that
    /// misleads costs a read of the part, never a wrong bit: keys of two fields, of a
    /// tenant, in a narrow cluster share 8 to 32 bits under their digit, and a split on
    /// those leaves the part whole (measured on a Snapdragon X: 11 to 58 ns of thread time
    /// per key, against 4 to 13 on even keys).
    fn equal_from(&self, part: &Part, bit: u32) -> u32 {
        let mut like: Option<T> = None;
        // The bit from which the keys of `from` (their ends only, or all of them) and
        // the first key read are equal.
        let mut apart = |from: &[(u32, Range<usize>)], ends: bool, ahead: bool| {
            let mut apart = 0;
            self.read(None, from, ahead, &mut |piece| {
                let like = *like.get_or_insert(piece[0]);
                let far = |most: u32, k: &T| most.max(k.apart(like));
                apart = match ends {
                    true => far(far(apart, &piece[0]), &piece[piece.len() - 1]),
                    false => piece.iter().fold(apart, far),
                };
            });
            apart
        };
        let step = part.from.len().div_ceil(LOOKS).max(1);
        let mut sample = 0;
        for slice in part.from.iter().step_by(step) {
            sample = sample.max(apart(std::slice::from_ref(slice), true, false));
        }
        if sample >= bit {
            return bit;
        }
        // A bit per pass of the sort in the caches at least (`known::layout`), unless
        // the keys are all equal: nothing to sort then.
        match apart(&part.from, false, true) {
            0 => 0,
            own => own.max(super::known::PASSES).min(bit),
        }
    }

    /// Sorts a part into `keys`, then writes it home.
    fn sort_part(
        &self,
        part: &Part,
        keys: &mut [T],
        hand: &mut Hand<'_, T>,
        below: Below,
        work: &impl Fn(&mut [T]),
    ) {
        let Hand { stock, scratch, bucket, .. } = hand;
        let mut first = true;
        let read = |last: bool, f: &mut dyn FnMut(&[T])| {
            self.read(last.then_some(&mut *stock), &part.from, first, f);
            first = false;
        };
        sort_pieces(read, keys, below, scratch, work);
        self.store_sorted(stock, part.home, keys, *bucket);
    }

    /// Writes a part home as it comes, slice by slice through `buf` (a slot).
    fn move_part(&self, part: &Part, buf: &mut [T], stock: &mut Stock<'_>) {
        let mut home = part.home;
        for slice in &part.from {
            let keys = &mut buf[..slice.1.len()];
            let mut at = 0;
            self.read(Some(stock), std::slice::from_ref(slice), true, &mut |piece| {
                keys[at..at + piece.len()].copy_from_slice(piece);
                at += piece.len();
            });
            self.store(stock, home, keys);
            home += keys.len();
        }
    }

    /// Writes a part home as it comes (`move_part`, by plain stores: its keys stay in the
    /// cache), then sorts it there with `work` (trial `TRIAL_PLACE`).
    #[cfg(any(test, feature = "ab"))]
    fn sort_in_place(
        &self,
        part: &Part,
        buf: &mut [T],
        stock: &mut Stock<'_>,
        work: &impl Fn(&mut [T]),
    ) {
        let (sp, mut home) = (self.sp.plain(), part.home);
        for slice in &part.from {
            let keys = &mut buf[..slice.1.len()];
            let mut at = 0;
            self.read(Some(stock), std::slice::from_ref(slice), true, &mut |piece| {
                keys[at..at + piece.len()].copy_from_slice(piece);
                at += piece.len();
            });
            self.store_by(sp, stock, home, keys);
            home += keys.len();
        }
        // SAFETY: the part's positions lie in the array (`Space::place`), each of them
        // was just written by this thread, whose stores claimed their slots; no other
        // thread reads or writes a position of this part (each part has its own).
        let keys = unsafe { std::slice::from_raw_parts_mut(self.sp.place(part.home), part.len) };
        work(keys);
    }

    /// Sorts a part too large for a buffer (`Part::again`), as the first pass did the
    /// array: its keys' span read, they are counted on the lowest digit that covers it,
    /// then written home in that digit's order (through `buf`, a slot, and `AGAIN_BYTES`
    /// held back per value), and each of the 256 sub-buckets is sorted where it lies: in
    /// the caches as a part is, or by `alone` if it is still over them. No buffer grows
    /// with the part; its keys are read three times from the slots and written once.
    fn split_home(
        &self,
        part: &Part,
        buf: &mut [T],
        hand: &mut Hand<'_, T>,
        below: Below,
        work: &impl Fn(&mut [T]),
        alone: &dyn Fn(&mut [T], u32),
    ) {
        let Hand { stock, group, scratch, stage, .. } = hand;
        let mut ends: Option<(T, T)> = None;
        self.read(None, &part.from, true, &mut |piece| {
            let (lo, hi) = T::extremes(piece).expect("gargantua: an empty piece");
            ends = Some(ends.map_or((lo, hi), |(a, b)| (a.min(lo), b.max(hi))));
        });
        let digit = ends.and_then(|(lo, hi)| Digit::of_span(Span::of(lo, hi)));
        // Keys all equal: as they come.
        let Some(Digit { shift, first }) = digit else { return self.move_part(part, buf, stock) };
        let mut counts = [0usize; BUCKETS];
        self.read(None, &part.from, false, &mut |piece| {
            piece.iter().for_each(|k| counts[k.digit(shift)] += 1);
        });
        let mut next = [0usize; BUCKETS];
        let mut home = part.home;
        for d in from_first(first, BUCKETS) {
            (next[d], home) = (home, home + counts[d]);
        }
        let held = (tuned::get(Tuned::Again, AGAIN_BYTES) / size_of::<T>()).max(1);
        let stage = room(stage, held * BUCKETS);
        let mut fill = [0usize; BUCKETS];
        for slice in &part.from {
            let keys = &mut buf[..slice.1.len()];
            let mut at = 0;
            self.read(Some(stock), std::slice::from_ref(slice), false, &mut |piece| {
                keys[at..at + piece.len()].copy_from_slice(piece);
                at += piece.len();
            });
            for &key in keys.iter() {
                let d = key.digit(shift);
                stage[d * held + fill[d]] = key;
                fill[d] += 1;
                if fill[d] == held {
                    self.store(stock, next[d], &stage[d * held..(d + 1) * held]);
                    (next[d], fill[d]) = (next[d] + held, 0);
                }
            }
        }
        for d in (0..BUCKETS).filter(|&d| fill[d] > 0) {
            self.store(stock, next[d], &stage[d * held..d * held + fill[d]]);
        }
        // Read back by this thread: what it streamed is written first.
        stream::fence();
        let mut home = part.home;
        for len in from_first(first, BUCKETS).map(|d| counts[d]).filter(|&len| len > 0) {
            // SAFETY: the part's positions lie in the array (`Space::place`), each of them
            // was just written by this thread, whose stores claimed their slots; no other
            // thread reads or writes a position of this part (each part has its own), and
            // the sub-buckets, one after the other from its first position, do not overlap.
            let keys = unsafe { std::slice::from_raw_parts_mut(self.sp.place(home), len) };
            home += len;
            if size_of_val(keys) > whole_bytes() {
                alone(keys, shift);
                continue;
            }
            let (sorted, from) = (room(group, len), &*keys);
            let read = |_, f: &mut dyn FnMut(&[T])| f(from);
            sort_pieces(read, sorted, Below { bit: shift, ..below }, scratch, work);
            keys.copy_from_slice(sorted);
        }
    }

    /// Splits a part on the `bits` bits under those its keys share, into
    /// `buf`; then each group sorted and written home, from cache to RAM at
    /// once.
    fn sort_split(
        &self,
        part: &Part,
        buf: &mut [T],
        bits: u32,
        hand: &mut Hand<'_, T>,
        below: Below,
        work: &impl Fn(&mut [T]),
    ) {
        let Hand { stock, groups, group, scratch, bucket, .. } = hand;
        let bit = below.bit - bits;
        groups.start::<T>(bit, bits);
        self.read(Some(stock), &part.from, true, &mut |piece| groups.add(piece, buf));
        let mut home = part.home;
        for g in 0..groups.count() {
            let out = room(group, groups.len::<T>(g));
            if !out.is_empty() {
                let read = |_, f: &mut dyn FnMut(&[T])| groups.read(g, buf, f);
                sort_pieces(read, out, Below { bit, ..below }, scratch, work);
                self.store_sorted(stock, home, out, *bucket);
                home += out.len();
            }
        }
    }

    /// Calls `f` on a part's keys `from`, piece by piece. With `first`, they
    /// come from RAM: the next slice is requested while one is read (if the
    /// space's `ahead` is set). With a `stock`, the part is done with them: the
    /// slots read for the last time are left vacant, in it.
    fn read(
        &self,
        mut stock: Option<&mut Stock<'_>>,
        from: &[(u32, Range<usize>)],
        first: bool,
        f: &mut dyn FnMut(&[T]),
    ) {
        for (i, (j, keys)) in from.iter().enumerate() {
            let j = *j as usize;
            let s = self.lock_slice(j);
            // SAFETY: the passes wrote slice j, these places included, into
            // the slot it lies in, s; nothing writes s while its lock is held
            // and it holds j (a slot is written once vacant or claimed).
            let piece = unsafe { self.sp.part(s, keys.clone()) };
            let next = from.get(i + 1).filter(|_| first && self.sp.ahead());
            if let Some((next, _)) = next {
                // A hint: that slice may move meanwhile.
                let mut next = self.sp.addr(self.at[*next as usize].load(Relaxed));
                let step = prefetch::STEP_BYTES / size_of::<T>();
                for part in piece.chunks(step) {
                    prefetch::lines(next, size_of_val(part));
                    next = next.wrapping_add(prefetch::STEP_BYTES);
                    f(part);
                }
            } else {
                f(piece);
            }
            let left = stock.as_mut().filter(|_| self.unread[j].fetch_sub(1, Relaxed) == 1);
            if left.is_some() {
                self.held[s as usize].store(NONE, Relaxed);
            }
            self.unlock(s);
            if let Some(stock) = left {
                stock.put(s);
            }
        }
    }

    /// The slot slice `j` lies in, locked.
    fn lock_slice(&self, j: usize) -> u32 {
        loop {
            let s = self.at[j].load(Relaxed);
            self.lock(s);
            if self.at[j].load(Relaxed) == s {
                return s;
            }
            // Moved in between.
            self.unlock(s);
        }
    }

    /// Writes sorted `keys` home, from position `a`, the gap of their `bucket` left
    /// between those under its value and the others.
    fn store_sorted(&self, stock: &mut Stock, a: usize, keys: &[T], bucket: Option<&Bucket<T>>) {
        let (under, gap) = bucket.map_or((keys.len(), 0), |b| (b.cut(keys), b.counted));
        self.store(stock, a, &keys[..under]);
        self.store(stock, a + under + gap, &keys[under..]);
    }

    /// Writes `keys` home, to the output's positions from `a`.
    fn store(&self, stock: &mut Stock, a: usize, keys: &[T]) {
        self.store_by(self.sp, stock, a, keys)
    }

    /// `store` through `sp`, this space or the same with other kinds of stores.
    fn store_by(&self, sp: Space<'_, T>, stock: &mut Stock, a: usize, keys: &[T]) {
        pieces(a, keys.len(), sp.slot_keys(), |j, at, r| {
            let (heads, full) = (sp.heads(), sp.full());
            if j < heads {
                // SAFETY: the array's head is no slot (its keys were moved out
                // before the first pass); only the owner of these positions
                // writes them.
                unsafe { sp.write_head(at, &keys[r]) }
            } else if j - heads < full {
                let h = (j - heads) as u32;
                self.claim(stock, h);
                // SAFETY: slot h is claimed: no slice left in it, and only
                // the owners of its positions write it, each its own;
                // `keys` is a private buffer.
                unsafe { sp.write(h, at, &keys[r]) }
            } else {
                // SAFETY: as the head.
                unsafe { sp.write_tail(at, &keys[r]) }
            }
        })
    }

    /// Makes slot `h` a home, the slice it holds moved to a vacant slot.
    fn claim(&self, stock: &mut Stock, h: u32) {
        loop {
            let j = self.held[h as usize].load(Relaxed);
            let busy = !matches!(j, NONE | HOME);
            // Before the lock of h: waiting for a slot must hold up nobody.
            let mut to = busy.then(|| self.lock_vacant(stock, j));
            let done = self.try_lock(h) && {
                let done = self.settle(h, &mut to);
                self.unlock(h);
                done
            };
            if let Some(to) = to {
                self.unlock(to);
                stock.put(to);
            }
            if done {
                return;
            }
            while self.locks[h as usize].load(Relaxed) {
                std::hint::spin_loop();
            }
        }
    }

    /// `claim`, the slot `h` locked: its slice, if any, moved to the slot
    /// `to` (vacant and locked), taken; `false` when it needs one and has
    /// none.
    fn settle(&self, h: u32, to: &mut Option<u32>) -> bool {
        let j = self.held[h as usize].load(Relaxed);
        if !matches!(j, NONE | HOME) {
            let Some(to) = to.take() else { return false };
            self.evict(h, j, to);
        }
        self.held[h as usize].store(HOME, Relaxed);
        true
    }

    /// Moves slice `j` out of slot `h` to the vacant slot `to`, both locked
    /// by the caller; `to` is unlocked.
    fn evict(&self, h: u32, j: u32, to: u32) {
        let r = self.spans[j as usize].clone();
        // SAFETY: slot h holds slice j, both slots are locked by this
        // thread, `to` is vacant and another slot (h holds a slice).
        unsafe { self.sp.write(to, r.start, self.sp.part(h, r)) };
        // The keys before the lock's release, if streamed.
        stream::fence();
        self.held[to as usize].store(j, Relaxed);
        self.at[j as usize].store(to, Relaxed);
        self.unlock(to);
    }

    /// A vacant slot for slice `j`, locked. An entry found locked or taken is dropped: that
    /// slot is being claimed, or was. Called with no lock held.
    fn lock_vacant(&self, stock: &mut Stock, j: u32) -> u32 {
        let read = self.read.get(j as usize).map_or(0, |&class| class as usize);
        loop {
            let Some(s) = stock.take(read) else {
                // Those left are in the other threads' stocks.
                std::thread::yield_now();
                continue;
            };
            if self.try_lock(s) {
                if self.held[s as usize].load(Relaxed) == NONE {
                    return s;
                }
                self.unlock(s);
            }
        }
    }
}
