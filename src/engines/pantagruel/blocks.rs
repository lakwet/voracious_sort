//! The blocks: those of the array, and a few more beside it. A live block has a number, which
//! it keeps when its keys move to another place; the lists of the buckets go from number to
//! number.

use super::{Plan, Word};
use std::mem::MaybeUninit;

/// What a block holds, when it is not the number of a live one: nothing, sorted keys at their
/// places, keys of the input not read yet.
pub(super) const FREE: u32 = u32::MAX;
pub(super) const HOME: u32 = u32::MAX - 1;
const INPUT: u32 = u32::MAX - 2;
/// No block after this one.
const END: u32 = u32::MAX;

/// Blocks added at once beside the array, when no other is free: a quarter of its own, between
/// these, a power of two (4 MiB for arrays of 16 MiB and more).
const ADDED: [usize; 2] = [16, 256];

/// A bucket: its blocks, all full but the last.
#[derive(Clone, Copy)]
pub(super) struct List {
    pub(super) first: u32,
    pub(super) keys: usize,
}

/// The memory of a sort.
pub(super) struct Space<T> {
    pub(super) plan: Plan,
    arr: *mut T,
    len: usize,
    /// Keys before the array's first aligned block; its whole blocks.
    head: usize,
    full: usize,
    /// Keys of a block, a power of two.
    k: usize,
    /// Blocks added at once, as a power of two (`ADDED`).
    more: u32,
    /// The first of each of these blocks beside the array, and their memory.
    added: Vec<*mut T>,
    memory: Vec<Vec<MaybeUninit<T>>>,
    /// Of each block (the array's, then the added ones), its number or its state.
    state: Vec<u32>,
    /// Of each number, its block, the number that follows it.
    place: Vec<u32>,
    next: Vec<u32>,
    /// Numbers and blocks not in use.
    numbers: Vec<u32>,
    free: Vec<u32>,
    /// The counters of a bucket, and its buffer.
    pub(super) counts: Vec<u32>,
    pub(super) room: Vec<MaybeUninit<T>>,
    /// Another, for what is sorted while the first is read.
    pub(super) spare: Vec<MaybeUninit<T>>,
    /// Buckets cut again.
    #[cfg(test)]
    pub(super) cuts: usize,
}

impl<T: Word> Space<T> {
    pub(super) fn new(keys: &mut [T], plan: Plan) -> Self {
        let (k, len, arr) = (plan.block / size_of::<T>(), keys.len(), keys.as_mut_ptr());
        assert!(k.is_power_of_two(), "pantagruel: a block of {} bytes", plan.block);
        let head = arr.align_offset(plan.block).min(len);
        let full = (len - head) / k;
        assert!(full < INPUT as usize / 2, "pantagruel: too many blocks");
        Self {
            plan,
            arr,
            len,
            head,
            full,
            k,
            more: (full / 4).clamp(ADDED[0], ADDED[1]).next_power_of_two().trailing_zeros(),
            added: Vec::new(),
            memory: Vec::new(),
            state: vec![INPUT; full],
            place: vec![0; full],
            next: vec![END; full],
            numbers: (0..full as u32).rev().collect(),
            free: Vec::with_capacity(full),
            counts: Vec::new(),
            room: Vec::new(),
            spare: Vec::new(),
            #[cfg(test)]
            cuts: 0,
        }
    }

    /// Keys of a block.
    pub(super) fn block_keys(&self) -> usize { self.k }

    /// The array's keys before its first aligned block, its blocks, its keys after them.
    pub(super) fn ends(&self) -> (std::ops::Range<usize>, usize, std::ops::Range<usize>) {
        let tail = self.head + self.full * self.k;
        (0..self.head, self.full, tail..self.len)
    }

    /// The array's keys, as a pointer: what may be read or written there is told by the blocks'
    /// states.
    pub(super) fn array(&self) -> *mut T { self.arr }

    /// The first key of a block.
    fn at(&self, block: usize) -> *mut T {
        match block.checked_sub(self.full) {
            None => self.arr.wrapping_add(self.head + block * self.k),
            Some(added) => {
                let first = self.added[added >> self.more];
                first.wrapping_add((added & ((1 << self.more) - 1)) * self.k)
            },
        }
    }

    /// The first key of the block of this number.
    pub(super) fn block(&self, number: u32) -> *mut T {
        self.at(self.place[number as usize] as usize)
    }

    /// The keys of the input's block `block`, not read yet: nobody writes there before `read`.
    pub(super) fn unread<'k>(&self, block: usize) -> &'k [T] {
        assert!(self.state[block] == INPUT, "pantagruel: a block read twice");
        // SAFETY: a block of the array, not free, so that nothing is written there before
        // `read`, after which the caller uses these keys no more. The array outlives the sort.
        unsafe { std::slice::from_raw_parts(self.at(block), self.k) }
    }

    /// The input's block `block` was read: free from now on.
    pub(super) fn read(&mut self, block: usize) {
        self.state[block] = FREE;
        self.free.push(block as u32);
    }

    /// More blocks beside the array.
    #[cold]
    #[inline(never)]
    fn add_blocks(&mut self) {
        let added = 1 << self.more;
        let mut memory: Vec<MaybeUninit<T>> = Vec::with_capacity((added + 1) * self.k);
        let skip = memory.as_ptr().align_offset(self.plan.block);
        // Aligned for a block within the one block more than asked for.
        assert!(skip <= self.k, "pantagruel: blocks off their alignment");
        self.added.push(memory.as_mut_ptr().wrapping_add(skip).cast());
        self.memory.push(memory);
        let from = self.state.len() as u32;
        self.state.resize(self.state.len() + added, FREE);
        self.place.resize(self.state.len(), 0);
        self.next.resize(self.state.len(), END);
        // Taken from the end: the first one first.
        self.free.extend((from..from + added as u32).rev());
        self.numbers.extend((from..from + added as u32).rev());
    }

    /// A free block. Those that became a part of the sorted array stay in the pile meanwhile.
    fn take(&mut self) -> u32 {
        loop {
            match self.free.pop() {
                Some(block) if self.state[block as usize] == FREE => return block,
                Some(_) => {},
                None => self.add_blocks(),
            }
        }
    }

    /// A new live block: its number.
    pub(super) fn open(&mut self) -> u32 {
        let block = self.take();
        // As many numbers as blocks, and one per live block: one is left.
        let number = self.numbers.pop().expect("pantagruel: no number left");
        self.state[block as usize] = number;
        self.place[number as usize] = block;
        self.next[number as usize] = END;
        number
    }

    /// `number` follows `last` in its list.
    pub(super) fn follow(&mut self, last: u32, number: u32) { self.next[last as usize] = number; }

    /// The block of this number is free again, its number too.
    pub(super) fn release(&mut self, number: u32) {
        let block = self.place[number as usize];
        self.state[block as usize] = FREE;
        self.free.push(block);
        self.numbers.push(number);
    }

    /// Calls `f` on the keys of each block of the list, in order: the blocks stay
    /// live.
    #[inline(always)]
    pub(super) fn blocks(&self, list: List, mut f: impl FnMut(&[T])) {
        let (mut number, mut left) = (list.first, list.keys);
        while left > 0 {
            let len = left.min(self.k);
            if left > self.k {
                let next = self.block(self.next[number as usize]).cast::<u8>();
                (0..AHEAD).for_each(|line| prefetch(next.wrapping_add(line * 64)));
            }
            // SAFETY: the `len` keys of a live block, which nothing writes meanwhile.
            f(unsafe { std::slice::from_raw_parts(self.block(number), len) });
            (number, left) = (self.next[number as usize], left - len);
        }
    }

    /// Calls `f` on this space and on the keys of each block of the list, in order, each block
    /// free after its turn. `f` opens blocks at will: this one is not among them.
    #[inline(always)]
    pub(super) fn drain(&mut self, list: List, mut f: impl FnMut(&mut Self, &[T])) {
        let (mut number, mut left) = (list.first, list.keys);
        while left > 0 {
            let len = left.min(self.k);
            // SAFETY: the `len` keys of a live block: not free, so that `f` does not write there.
            let keys = unsafe { std::slice::from_raw_parts(self.block(number), len) };
            f(self, keys);
            let next = self.next[number as usize];
            self.release(number);
            (number, left) = (next, left - len);
        }
    }

    /// Makes the places `at..at + keys` of the array ready for the sorted keys: the live blocks
    /// there move elsewhere, the free ones are free no more.
    pub(super) fn claim(&mut self, at: usize, keys: usize) {
        let from = at.saturating_sub(self.head) / self.k;
        let to = (at + keys).saturating_sub(self.head).div_ceil(self.k).min(self.full);
        for state in &mut self.state[from..to] {
            if *state == FREE {
                *state = HOME;
            }
        }
        for block in from..to {
            let number = self.state[block];
            if number != HOME {
                self.evict(block, number);
            }
        }
    }

    /// Moves the live block of this number out of `block`, which becomes a home.
    fn evict(&mut self, block: usize, number: u32) {
        assert!(number < INPUT, "pantagruel: keys not read yet");
        let to = self.take() as usize;
        // SAFETY: two distinct blocks of `k` keys, not all of them written perhaps.
        unsafe {
            let from = self.at(block).cast::<MaybeUninit<T>>();
            std::ptr::copy_nonoverlapping(from, self.at(to).cast(), self.k)
        };
        self.state[to] = number;
        self.place[number as usize] = to as u32;
        self.state[block] = HOME;
    }

    /// The keys of a list, all equal, copied to the places from `at` on, block by block: a long
    /// list would need as many free blocks at once.
    pub(super) fn copy_home(&mut self, list: List, mut at: usize) {
        let (mut number, mut left) = (list.first, list.keys);
        while left > 0 {
            let len = left.min(self.k);
            self.claim(at, len);
            // SAFETY: the keys of a live block, looked up after the claim, which may have moved
            // it out of the places; these are claimed.
            unsafe {
                std::ptr::copy_nonoverlapping(self.block(number), self.arr.wrapping_add(at), len)
            };
            let next = self.next[number as usize];
            self.release(number);
            (number, left, at) = (next, left - len, at + len);
        }
    }

    /// Frees the blocks of a list.
    pub(super) fn drop_list(&mut self, list: List) { self.drain(list, |_, _| ()) }

    /// How many blocks were added beside the array.
    #[cfg(test)]
    pub(super) fn added_blocks(&self) -> usize { self.added.len() << self.more }
}

/// Lines of the next block asked for while one is read: the processor, which guesses what is read
/// next inside a page only, goes on by itself from there. 4 are too few, 256 too many.
const AHEAD: usize = 16;

/// Asks for the line of `at` before it is read.
#[inline(always)]
fn prefetch(at: *const u8) {
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    // SAFETY: a hint: no address makes it fault.
    unsafe {
        std::arch::asm!(
            "prfm pldl1keep, [{}]",
            in(reg) at,
            options(nostack, preserves_flags, readonly)
        )
    };
    #[cfg(target_arch = "x86_64")]
    // SAFETY: as above.
    unsafe {
        use std::arch::x86_64::{_mm_prefetch, _MM_HINT_T0};
        _mm_prefetch::<_MM_HINT_T0>(at.cast())
    };
    let _ = at;
}
