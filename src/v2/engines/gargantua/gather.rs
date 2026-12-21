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
//! the array's slots, one for the tail and one per slice shared by several
//! ranges (its home may be claimed while it is still read), so with more
//! auxiliary slots than ranges one slot is always vacant, listed or about to
//! be.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::Mutex;

use super::count::{count4, fold, Hists};
use super::digits::{offsets, Hist, Key, BUCKETS};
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

/// Where every slice lies, and the state of every slot.
struct Homes<'a, T> {
    sp: Space<'a, T>,
    /// The slot of each output slice.
    at: Vec<AtomicU32>,
    /// Ranges still to read in each slice.
    unread: Vec<AtomicU32>,
    /// The slice in each slot, `NONE` (vacant) or `HOME`; under its lock.
    held: Vec<AtomicU32>,
    locks: Vec<AtomicBool>,
    /// Vacant slots: the array's, the auxiliary ones (taken first: no bucket
    /// comes home there). An entry may be out of date.
    vacant: Mutex<[Vec<u32>; 2]>,
}

/// Sorts the ranges of the output ending at `ends` with `work` and writes
/// them home, on `t` threads; slice j lies in slot `src[j]`. With `below`
/// (the bit from which the keys of a range are equal), a large range is
/// split on the bits under it while gathered, `work` then sorts each group.
pub(super) fn sort_home<T: Key>(sp: Space<'_, T>, src: &[u32], ends: &[usize], t: usize,
                                below: Option<u32>, work: impl Fn(&mut [T]) + Sync) {
    let ranges = ranges(ends);
    let Some(&(a, b)) = ranges.last() else { return };
    let (largest, threads) = (b - a, t.min(ranges.len()).max(1));
    let homes = Homes::new(sp, src, &ranges);
    let list = Mutex::new(ranges);
    let run = || {
        let mut buf = vec![T::default(); largest];
        loop {
            let next = list.lock().expect("gargantua: lock").pop();
            let Some((a, b)) = next else { break };
            let keys = &mut buf[..b - a];
            match below.map(|b| (b, split_bits(size_of_val(keys)))) {
                Some((b, bits @ 1..)) => {
                    let ends = homes.gather_split(a, keys, b - bits);
                    split_at(keys, &ends[..BUCKETS - 1]).into_iter()
                        .filter(|g| g.len() > 1).for_each(&work);
                }
                _ => {
                    homes.gather(a, keys);
                    work(keys);
                }
            }
            homes.store(a, keys);
        }
        stream::fence();
    };
    std::thread::scope(|s| {
        for _ in 1..threads {
            s.spawn(run);
        }
        run();
    });
}

impl<'a, T: Key> Homes<'a, T> {
    fn new(sp: Space<'a, T>, src: &[u32], ranges: &[(usize, usize)]) -> Self {
        let held: Vec<_> = (0..sp.total()).map(|_| AtomicU32::new(NONE)).collect();
        for (j, &s) in src.iter().enumerate() {
            held[s as usize].store(j as u32, Relaxed);
        }
        let vacant = |ids: std::ops::Range<usize>| -> Vec<u32> {
            ids.filter(|&s| held[s].load(Relaxed) == NONE).map(|s| s as u32).collect()
        };
        let vacant = [vacant(0..sp.full()), vacant(sp.full()..sp.total())];
        let unread: Vec<_> = src.iter().map(|_| AtomicU32::new(0)).collect();
        for &(a, b) in ranges {
            for u in &unread[a >> sp.k_log()..=(b - 1) >> sp.k_log()] {
                u.fetch_add(1, Relaxed);
            }
        }
        Self {
            sp,
            at: src.iter().map(|&s| AtomicU32::new(s)).collect(),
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

    /// Keys of slice `j` (the tail's is shorter).
    fn slice_len(&self, j: usize) -> usize {
        if j < self.sp.full() { self.sp.slot_keys() } else { self.sp.tail_len() }
    }

    /// Lists the slot `s`, just left vacant.
    fn release(&self, s: u32) {
        let aux = (s as usize >= self.sp.full()) as usize;
        self.vacant.lock().expect("gargantua: lock")[aux].push(s);
    }

    /// Calls `f` on each piece of the `len` positions from `a` inside one
    /// slice: the slice, the piece's start in it, its range in the `len`.
    fn pieces(&self, a: usize, len: usize, mut f: impl FnMut(usize, usize, std::ops::Range<usize>)) {
        let k = self.sp.slot_keys();
        let mut done = 0;
        while done < len {
            let (j, at) = ((a + done) / k, (a + done) % k);
            let end = len.min(done + k - at);
            f(j, at, done..end);
            done = end;
        }
    }

    /// Copies the output's positions from `a` into `keys` (one range, read
    /// once).
    fn gather(&self, a: usize, keys: &mut [T]) {
        self.read(a, keys.len(), true, |piece, r| keys[r].copy_from_slice(piece))
    }

    /// As `gather`, the keys grouped by their digit at `shift` (counted in a
    /// first read; the second one finds them in cache); returns the groups'
    /// ends. The range's keys being equal from bit `shift + b` on (b <= 8
    /// bits split), the digit's higher bits do not tell them apart.
    fn gather_split(&self, a: usize, keys: &mut [T], shift: u32) -> Hist {
        let mut lanes: Hists = [0; size_of::<Hists>() / size_of::<usize>()];
        self.read(a, keys.len(), false, |piece, _| count4(piece, shift, &mut lanes));
        let mut heads = offsets(&fold(&lanes));
        self.read(a, keys.len(), true, |piece, _| scatter_to(piece, shift, &mut heads, keys));
        heads
    }

    /// Calls `f` on the keys of the output's `len` positions from `a` (one
    /// range), piece by piece with their place in the range; with `last`, the
    /// range is done with them: the slots read for the last time left vacant.
    fn read(&self, a: usize, len: usize, last: bool,
            mut f: impl FnMut(&[T], std::ops::Range<usize>)) {
        self.pieces(a, len, |j, at, r| {
            let s = self.lock_slice(j);
            // SAFETY: slice j was written by the placement pass into the slot
            // it lies in, s; nothing writes s while its lock is held and it
            // holds j (a slot is written once vacant or claimed).
            let slice = unsafe { self.sp.input(s, self.slice_len(j)) };
            f(&slice[at..at + r.len()], r);
            let vacant = last && self.unread[j].fetch_sub(1, Relaxed) == 1;
            if vacant {
                self.held[s as usize].store(NONE, Relaxed);
            }
            self.unlock(s);
            if vacant {
                self.release(s);
            }
        })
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
        self.pieces(a, keys.len(), |j, at, r| {
            if j < self.sp.full() {
                self.claim(j as u32);
                // SAFETY: slot j is claimed: no slice left in it, and only
                // the owners of its positions write it, each its own;
                // `keys` is a private buffer.
                unsafe { self.sp.write(j as u32, at, &keys[r]) }
            } else {
                // SAFETY: the array's tail is no slot (its keys were moved out
                // before the first pass); only the owner of these positions
                // writes them.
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
        // SAFETY: slot h holds slice j, both slots are locked by this
        // thread, `to` is vacant and another slot (h holds a slice).
        unsafe { self.sp.write(to, 0, self.sp.input(h, self.slice_len(j as usize))) };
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
