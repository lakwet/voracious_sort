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

/// The slots of a kind: the array's or the auxiliary ones.
type Kinds<T> = [T; 2];

/// The list shared by the threads.
pub(super) struct Vacant {
    slots: Mutex<Kinds<Vec<u32>>>,
    /// How many of each kind, as a hint read without the lock.
    listed: Kinds<AtomicUsize>,
    /// The array's slots come first: `array` of them.
    array: usize,
    batch: usize,
}

impl Vacant {
    /// The slots `ids` for `threads` threads, those under `array` the
    /// array's. The batch leaves most of the list to the others: all the
    /// stocks at their fullest hold a quarter of it, or two slots each.
    pub(super) fn new(ids: impl Iterator<Item = u32>, array: usize, threads: usize) -> Self {
        let (own, mut aux): (Vec<_>, Vec<_>) = ids.partition(|&s| (s as usize) < array);
        // Taken from the end: the lowest first, which the passes took first too, so that the
        // slots there for the worst case only stay untouched.
        aux.sort_unstable_by(|a, b| b.cmp(a));
        let listed = [own.len(), aux.len()];
        let batch = ((listed[0] + listed[1]) / (8 * threads.max(1))).clamp(1, MOST);
        let slots = Mutex::new([own, aux]);
        Self { slots, listed: listed.map(AtomicUsize::new), array, batch }
    }

    pub(super) fn stock(&self) -> Stock<'_> { Stock { all: self, own: [Vec::new(), Vec::new()] } }

    /// Runs `f` on the list of a kind, locked, then notes its length.
    fn with(&self, kind: usize, f: impl FnOnce(&mut Vec<u32>)) {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut slots[kind]);
        self.listed[kind].store(slots[kind].len(), Relaxed);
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
        let (kind, batch) = ((s as usize >= self.all.array) as usize, self.all.batch);
        let own = &mut self.own[kind];
        own.push(s);
        if own.len() >= 2 * batch {
            // The oldest ones: the last ones left are in this thread's cache.
            self.all.with(kind, |list| list.extend(own.drain(..batch)));
        }
    }

    /// A slot that was vacant when it was put; the array's first, whose pages
    /// are there already (an auxiliary one may be new to the system, mapped,
    /// zeroed, then taken back: more than the second move of a slice whose
    /// refuge becomes a home). `None`: none listed, the stock is empty.
    pub(super) fn take(&mut self) -> Option<u32> {
        (0..2).find_map(|kind| {
            let own = &mut self.own[kind];
            if own.is_empty() && self.all.listed[kind].load(Relaxed) > 0 {
                let batch = self.all.batch;
                self.all
                    .with(kind, |list| own.extend(list.drain(list.len().saturating_sub(batch)..)));
            }
            own.pop()
        })
    }
}

impl Drop for Stock<'_> {
    fn drop(&mut self) {
        for (kind, own) in self.own.iter_mut().enumerate().filter(|(_, own)| !own.is_empty()) {
            self.all.with(kind, |list| list.append(own));
        }
    }
}
