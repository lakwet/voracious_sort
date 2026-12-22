//! The un-scramble merged with the partition mode's bucket sorts
//! (`Config::gather`). After the placement pass the output slices lie in any
//! slots; instead of moving every slice home, then reading each bucket again
//! to sort it, a thread gathers a bucket from its slots into a private
//! buffer, sorts it there and writes it home: one read and one write of the
//! RAM per key instead of two of each, plus the slices in the way.
//!
//! In the way: the home of a bucket being written may still hold slices of
//! buckets not gathered yet; each is moved to a vacant slot first. Buckets
//! gathered earlier left theirs vacant, so about half of the slices move.
//!
//! Who touches what: each slot has a lock. A slice is read, and moved, under
//! the lock of the slot it lies in; a home is claimed under its own lock,
//! its slice moved out first; once claimed (`HOME`) it is only written by
//! the ranges that own its positions, disjoint. A thread holding a lock only
//! ever tries another one (never waits), so there is no deadlock.
//!
//! Vacant slots: the slices not gathered plus the homes claimed are at most
//! the array's slots, two for the head and the tail and one per slice shared by several
//! ranges (its home may be claimed while it is still read), so with more
//! auxiliary slots than ranges one slot is always vacant, listed or about to
//! be.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::Mutex;

use super::count::{count4, fold, Hists};
use super::digits::{offsets, Hist, Key, BUCKETS};
use super::prefetch;
use super::share::split_at;
use super::slots::{Space, NONE};
use super::stream;

/// A slot claimed as a home: written by its owners' ranges only.
const HOME: u32 = NONE - 1;

/// The largest bucket gathered, in even shares (n / 256): the private buffers
/// then take at most 4 / 256 of the keys per thread, about what the bucket
/// sorts allocate anyway. Past it, the un-scramble in place.
const MAX_SHARES: usize = 4;

/// Bytes of keys a sort of a gathered bucket's group is given at most (on
/// even keys, `split_bits`): the group and the sort's buffer then fit in the
/// L2 of every CPU aimed at (256 KiB on the smallest), and that buffer stays
/// under the 128 KiB from which common allocators (glibc) map new pages at
/// each allocation, whose faults cost 10 to 15 % of a 16-thread sort (Ryzen
/// 3950X, buckets of 1.6 MB).
pub(super) const SPLIT_BYTES: usize = 64 << 10;

/// The bits a bucket of `bytes` bytes is split on: the fewest that bring
/// its groups to `SPLIT_BYTES` if the keys are even, a digit's 8 at most.
pub(super) fn split_bits(bytes: usize) -> u32 {
    bytes.div_ceil(SPLIT_BYTES).max(1).next_power_of_two().trailing_zeros().min(8)
}

/// Whether the buckets ending at `ends` are small enough to be gathered
/// (`MAX_SHARES`; at least a slot of `k` keys).
pub(super) fn fits(ends: &[usize], k: usize) -> bool {
    let n = ends.last().copied().unwrap_or(0);
    let max = ranges(ends).last().map_or(0, |&(a, b)| b - a);
    max <= (MAX_SHARES * n.div_ceil(BUCKETS)).max(k)
}

/// The ranges ending at `ends` that hold keys, smallest first.
fn ranges(ends: &[usize]) -> Vec<(usize, usize)> {
    let starts = std::iter::once(0).chain(ends.iter().copied());
    let mut out: Vec<_> = starts.zip(ends.iter().copied()).filter(|(a, b)| a < b).collect();
    out.sort_by_key(|(a, b)| b - a);
    out
}

/// Writes each key of `input` at its group's head in `out` (its digit at
/// `shift`), the head advanced.
#[inline(never)]
fn scatter_to<T: Key>(input: &[T], shift: u32, heads: &mut Hist, out: &mut [T]) {
    for &k in input {
        let head = &mut heads[k.digit(shift)];
        out[*head] = k;
        *head += 1;
    }
}

/// What a range's keys share, how they are read.
#[derive(Clone, Copy)]
pub(super) struct Below {
    /// The bit from which they are equal.
    pub(super) bit: u32,
    /// Whether a large range is split on the bits under it while gathered.
    pub(super) split: bool,
    /// Whether to ask for large pages under the buffers (`huge`).
    pub(super) huge: bool,
}

/// A range of the output to sort and write home.
pub(super) struct Part {
    /// Its first position (from `Space::first`) and its keys.
    home: usize,
    len: usize,
    /// Its keys, in any order (the sort by whole keys that follows does not
    /// tell): slices and the places read in each.
    from: Vec<(u32, Range<usize>)>,
}

/// The passes' output: the slot of each slice (an output slice, or a slot of
/// a bucket's chain), the places it holds in it; the parts to sort, smallest
/// first.
pub(super) struct Source {
    slots: Vec<u32>,
    spans: Vec<Range<usize>>,
    parts: Vec<Part>,
}

impl Source {
    /// After the placement pass: slice j of the output in slot `src[j]`,
    /// a part per range ending at `ends`.
    pub(super) fn placed<T: Copy>(sp: &Space<'_, T>, src: &[u32], ends: &[usize]) -> Self {
        let parts = ranges(ends).into_iter().map(|(a, b)| {
            let (home, len, mut from) = (a + sp.first(), b - a, Vec::new());
            pieces(home, len, sp.slot_keys(), |j, at, r| from.push((j as u32, at..at + r.len())));
            Part { home, len, from }
        });
        let spans = (0..src.len()).map(|j| sp.slice(j)).collect();
        Self { slots: src.to_vec(), spans, parts: parts.collect() }
    }

    /// After a split pass on the most significant digit: a part per bucket,
    /// the slots of its chain in every row (`rows[i]`: a row's chains and
    /// their keys).
    pub(super) fn chained<T: Copy>(sp: &Space<'_, T>, rows: &[(&[Vec<u32>], &[usize])]) -> Self {
        let mut out = Self { slots: Vec::new(), spans: Vec::new(), parts: Vec::new() };
        let mut home = sp.first();
        for d in 0..BUCKETS {
            let mut from = Vec::new();
            for (chain, count) in rows.iter().map(|(c, n)| (&c[d], n[d])) {
                for (i, &s) in chain.iter().enumerate() {
                    let keys = 0..(count - i * sp.slot_keys()).min(sp.slot_keys());
                    from.push((out.slots.len() as u32, keys.clone()));
                    out.slots.push(s);
                    out.spans.push(keys);
                }
            }
            let len = rows.iter().map(|(_, n)| n[d]).sum();
            if len > 0 {
                out.parts.push(Part { home, len, from });
            }
            home += len;
        }
        out.parts.sort_by_key(|p| p.len);
        out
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
    /// Vacant slots: the array's, the auxiliary ones (taken first: no bucket
    /// comes home there). An entry may be out of date.
    vacant: Mutex<[Vec<u32>; 2]>,
}

/// Sorts the parts of `source` with `work` and writes them home, on `t`
/// threads. `work` gets a part or, if `below.split`, each group of a large one, the bit from which
/// its keys are equal, and a buffer its thread keeps from call to call.
pub(super) fn sort_home<T: Key>(sp: Space<'_, T>, source: Source, t: usize,
                                below: Below, work: impl Fn(&mut [T], u32, &mut Vec<T>) + Sync) {
    let Some(largest) = source.parts.last().map(|p| p.len) else { return };
    let threads = t.min(source.parts.len()).max(1);
    let homes = Homes::new(sp, &source);
    let list = Mutex::new(source.parts);
    // One allocation for the threads' buffers: a large page each needs them
    // together.
    let mut bufs = vec![T::default(); largest * threads];
    if below.huge {
        super::huge::hint(bufs.as_ptr(), bufs.len());
    }
    let run = |buf: &mut [T]| {
        let mut scratch = Vec::new();
        loop {
            let next = list.lock().expect("gargantua: lock").pop();
            let Some(part) = next else { break };
            let keys = &mut buf[..part.len];
            let bits = if below.split { split_bits(size_of_val(keys)) } else { 0 };
            if bits > 0 {
                let ends = homes.gather_split(&part.from, keys, below.bit - bits);
                for g in split_at(keys, &ends[..BUCKETS - 1]).into_iter().filter(|g| g.len() > 1) {
                    work(g, below.bit - bits, &mut scratch);
                }
            } else {
                homes.gather(&part.from, keys);
                work(keys, below.bit, &mut scratch);
            }
            homes.store(part.home, keys);
        }
        stream::fence();
    };
    std::thread::scope(|s| {
        let mut bufs = bufs.chunks_mut(largest);
        let mine = bufs.next().expect("gargantua: one thread at least");
        for buf in bufs {
            let run = &run;
            s.spawn(move || run(buf));
        }
        run(mine);
    });
}

impl<'a, T: Key> Homes<'a, T> {
    fn new(sp: Space<'a, T>, source: &Source) -> Self {
        let src = &source.slots;
        let held: Vec<_> = (0..sp.total()).map(|_| AtomicU32::new(NONE)).collect();
        for (j, &s) in src.iter().enumerate() {
            held[s as usize].store(j as u32, Relaxed);
        }
        let vacant = |ids: std::ops::Range<usize>| -> Vec<u32> {
            ids.filter(|&s| held[s].load(Relaxed) == NONE).map(|s| s as u32).collect()
        };
        let vacant = [vacant(0..sp.full()), vacant(sp.full()..sp.total())];
        let unread: Vec<_> = src.iter().map(|_| AtomicU32::new(0)).collect();
        for (j, _) in source.parts.iter().flat_map(|p| &p.from) {
            unread[*j as usize].fetch_add(1, Relaxed);
        }
        Self {
            sp,
            at: src.iter().map(|&s| AtomicU32::new(s)).collect(),
            spans: source.spans.clone(),
            unread,
            locks: held.iter().map(|_| AtomicBool::new(false)).collect(),
            held,
            vacant: Mutex::new(vacant),
        }
    }

    fn try_lock(&self, s: u32) -> bool { !self.locks[s as usize].swap(true, Acquire) }

    fn lock(&self, s: u32) {
        while !self.try_lock(s) {
            std::hint::spin_loop();
        }
    }

    fn unlock(&self, s: u32) { self.locks[s as usize].store(false, Release) }

    /// Lists the slot `s`, just left vacant.
    fn release(&self, s: u32) {
        let aux = (s as usize >= self.sp.full()) as usize;
        self.vacant.lock().expect("gargantua: lock")[aux].push(s);
    }

    /// Copies a part's keys `from` into `keys`.
    fn gather(&self, from: &[(u32, Range<usize>)], keys: &mut [T]) {
        self.read(from, true, true, |piece, r| keys[r].copy_from_slice(piece))
    }

    /// As `gather`, the keys grouped by their digit at `shift` (counted in a
    /// first read; the second one finds them in cache); returns the groups'
    /// ends. The part's keys being equal from bit `shift + b` on (b <= 8
    /// bits split), the digit's higher bits do not tell them apart.
    fn gather_split(&self, from: &[(u32, Range<usize>)], keys: &mut [T], shift: u32) -> Hist {
        let mut lanes: Hists = [0; size_of::<Hists>() / size_of::<usize>()];
        self.read(from, true, false, |piece, _| count4(piece, shift, &mut lanes));
        let mut heads = offsets(&fold(&lanes));
        self.read(from, false, true, |piece, _| scatter_to(piece, shift, &mut heads, keys));
        heads
    }

    /// Calls `f` on a part's keys `from`, piece by piece with their place in
    /// the part. With `first`, they come from RAM: the next slice is
    /// requested while one is read (if the space's `ahead` is set). With
    /// `last`, the part is done with them: the slots read for the last time
    /// are left vacant.
    fn read(&self, from: &[(u32, Range<usize>)], first: bool, last: bool,
            mut f: impl FnMut(&[T], Range<usize>)) {
        let mut done = 0;
        for (i, (j, keys)) in from.iter().enumerate() {
            let j = *j as usize;
            let r = done..done + keys.len();
            done = r.end;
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
                for (i, part) in piece.chunks(step).enumerate() {
                    prefetch::lines(next, size_of_val(part));
                    next = next.wrapping_add(prefetch::STEP_BYTES);
                    let from = r.start + i * step;
                    f(part, from..from + part.len());
                }
            } else {
                f(piece, r);
            }
            let vacant = last && self.unread[j].fetch_sub(1, Relaxed) == 1;
            if vacant {
                self.held[s as usize].store(NONE, Relaxed);
            }
            self.unlock(s);
            if vacant {
                self.release(s);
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

    /// Writes `keys` home, to the output's positions from `a`.
    fn store(&self, a: usize, keys: &[T]) {
        pieces(a, keys.len(), self.sp.slot_keys(), |j, at, r| {
            let (heads, full) = (self.sp.heads(), self.sp.full());
            if j < heads {
                // SAFETY: the array's head is no slot (its keys were moved out
                // before the first pass); only the owner of these positions
                // writes them.
                unsafe { self.sp.write_head(at, &keys[r]) }
            } else if j - heads < full {
                let h = (j - heads) as u32;
                self.claim(h);
                // SAFETY: slot h is claimed: no slice left in it, and only
                // the owners of its positions write it, each its own;
                // `keys` is a private buffer.
                unsafe { self.sp.write(h, at, &keys[r]) }
            } else {
                // SAFETY: as the head.
                unsafe { self.sp.write_tail(at, &keys[r]) }
            }
        })
    }

    /// Makes slot `h` a home, the slice it holds moved to a vacant slot.
    fn claim(&self, h: u32) {
        self.lock(h);
        let j = self.held[h as usize].load(Relaxed);
        if j != HOME {
            if j != NONE {
                self.evict(h, j);
            }
            self.held[h as usize].store(HOME, Relaxed);
        }
        self.unlock(h);
    }

    /// Moves slice `j` out of slot `h` (locked by the caller).
    fn evict(&self, h: u32, j: u32) {
        let to = self.lock_vacant();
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

    /// A vacant slot, locked. An entry found locked is dropped: that slot is
    /// being claimed or filled, or is being left vacant and will be listed
    /// again.
    fn lock_vacant(&self) -> u32 {
        loop {
            let next = {
                let mut v = self.vacant.lock().expect("gargantua: lock");
                v[1].pop().or_else(|| v[0].pop())
            };
            // None listed: another thread is about to list the one it left.
            let Some(s) = next else {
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
