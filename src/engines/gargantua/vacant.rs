//! The vacant slots of a gather (`gather.rs`): a list shared by the threads,
//! and a stock of each thread's own, exchanged with it by batches. With one
//! lock per slot taken and per slot left, slices of 1 KiB cost 5 us each on 8
//! threads (Snapdragon X), all of it spent waiting for that lock.
//!
//! An entry is only a candidate: its slot may have been claimed since. A
//! thread never waits with slots in its stock, and gives them back when it
//! stops, so a slot vacant is always found by whoever keeps asking.

use std::sync::atomic::{AtomicUsize, Ordering::*};
use std::sync::Mutex;

/// The most slots exchanged at once: the shared lock then costs a slot 1/16
/// of its price, and a batch of the smallest slots (4 KiB) is 64 KiB, still
/// in the L2 of the thread that left them.
const MOST: usize = 16;

/// The classes of the array's slots in large arrays (`by_class`), by when the part that claims
/// them is taken: a slice moved to a slot of a later class than the part that reads it moves
/// once. The slots left at random serve again before their slice is read: 0.92 moves per slot
/// measured, 0.5 with 8 classes, 0.6 with 4 (100 million even keys of 64 bits, 8 and 16
/// threads); 0.44 with 16 or more (simulated), but as many more lists to share.
pub(super) const CLASSES: usize = 8;

/// Whether the slots of an array of `bytes` bytes go by classes: over `LARGE` times the largest
/// cache.
pub(super) fn by_class(bytes: usize) -> bool { bytes / LARGE >= crate::cache::largest_bytes() }

/// A move costs memory traffic in a large array; in one that the caches hold in good part, the
/// slot left last, still in the cache of the thread that left it, is the best refuge, moved
/// twice or not. By classes, even keys: Apple M2 (16 MiB) 1.1 to 1.3 times as long on 4 to
/// 120 MB, 0.96 to 1 from 240 MB on; Ryzen 9 3950X (16 MiB) 0.92 to 0.95 from 400 MB to 8 GB of
/// 32 and 64-bit keys; Core Ultra 185H (24 MiB) 0.9 to 1.
const LARGE: usize = 16;

/// The kind of the auxiliary slots, which no part claims, once a slice has left them.
const AUX: usize = CLASSES;

/// The kind of the auxiliary slots vacant from the start: their pages may be new to the
/// system, mapped, zeroed, then taken back, more than the second move of a slice.
const NEW: usize = CLASSES + 1;

/// The slots by kind: the array's of each class, the auxiliary ones.
type Kinds<T> = [T; NEW + 1];

/// The list shared by the threads.
pub(super) struct Vacant {
    slots: Mutex<Kinds<Vec<u32>>>,
    /// How many of each kind, as a hint read without the lock.
    listed: Kinds<AtomicUsize>,
    /// The array's slots come first: `array` of them.
    array: usize,
    /// The class of each of them (none: no classes, all in the first kind).
    class: Vec<u8>,
    batch: usize,
}

impl Vacant {
    /// The slots `ids` for `threads` threads, those under `array` the array's, each of the class
    /// that `class` says (none if it is empty). The batch leaves half of the list to the
    /// others when all the stocks are at their fullest, or two slots of each kind.
    pub(super) fn new(
        ids: impl Iterator<Item = u32>,
        array: usize,
        class: Vec<u8>,
        threads: usize,
    ) -> Self {
        let mut slots: Kinds<Vec<u32>> = Default::default();
        ids.for_each(|s| slots[kind(array, &class, s, NEW)].push(s));
        // Taken from the end: the lowest first, which the passes took first too, so that the
        // slots there for the worst case only stay untouched.
        slots[NEW].sort_unstable_by(|a, b| b.cmp(a));
        let total = slots.iter().map(Vec::len).sum::<usize>();
        // The array's slots and the auxiliary ones, or as many kinds as there are.
        let kinds = if class.is_empty() { 2 } else { slots.len() };
        let batch = (total / (4 * kinds * threads.max(1))).clamp(1, MOST);
        let listed = std::array::from_fn(|kind| AtomicUsize::new(slots[kind].len()));
        Self { slots: Mutex::new(slots), listed, array, class, batch }
    }

    pub(super) fn stock(&self) -> Stock<'_> { Stock { all: self, own: Default::default() } }

    /// Runs `f` on the list of a kind, locked, then notes its length.
    fn with(&self, kind: usize, f: impl FnOnce(&mut Vec<u32>)) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut slots[kind]);
        self.listed[kind].store(slots[kind].len(), Relaxed);
    }
}

/// The kind of slot `s`, `aux` for an auxiliary one.
fn kind(array: usize, class: &[u8], s: u32, aux: usize) -> usize {
    match s as usize >= array {
        true => aux,
        false => class.get(s as usize).map_or(0, |&c| c as usize),
    }
}

/// One thread's stock.
pub(super) struct Stock<'a> {
    all: &'a Vacant,
    own: Kinds<Vec<u32>>,
}

impl Stock<'_> {
    /// Adds the slot `s`, just left vacant.
    pub(super) fn put(&mut self, s: u32) {
        let (kind, batch) = (kind(self.all.array, &self.all.class, s, AUX), self.all.batch);
        let own = &mut self.own[kind];
        own.push(s);
        if own.len() >= 2 * batch {
            // The oldest ones: the last ones left are in this thread's cache.
            self.all.with(kind, |list| list.extend(own.drain(..batch)));
        }
    }

    /// A slot that was vacant when it was put, for a slice that a part of the class `read`
    /// reads. By classes: of a later one, the next one first; else an auxiliary one in use;
    /// else any other of the array, the last class first; else a new one. Without classes: the
    /// array's first, the last one left. `None`: none listed, the stock is empty.
    pub(super) fn take(&mut self, read: usize) -> Option<u32> {
        if self.all.class.is_empty() {
            return [0, AUX, NEW].iter().find_map(|&kind| self.take_one(kind));
        }
        let kinds = (read + 1..=AUX).chain((0..=read).rev()).chain([NEW]);
        kinds.into_iter().find_map(|kind| self.take_one(kind))
    }

    fn take_one(&mut self, kind: usize) -> Option<u32> {
        let own = &mut self.own[kind];
        if own.is_empty() && self.all.listed[kind].load(Relaxed) > 0 {
            let batch = self.all.batch;
            self.all.with(kind, |list| own.extend(list.drain(list.len().saturating_sub(batch)..)));
        }
        own.pop()
    }
}

impl Drop for Stock<'_> {
    fn drop(&mut self) {
        for (kind, own) in self.own.iter_mut().enumerate().filter(|(_, own)| !own.is_empty()) {
            self.all.with(kind, |list| list.append(own));
        }
    }
}
