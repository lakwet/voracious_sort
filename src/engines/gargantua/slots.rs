//! The slot space: the array's full slots (ids 0 to `full` - 1), then the
//! auxiliary slots of one allocation (ids from `full`); the free stack; the
//! array's loose keys, kept in the first auxiliary slots meanwhile: its tail
//! (fewer than K keys past the last full slot) and its head (fewer than K
//! keys before the first slot, so that every slot starts on a line boundary
//! wherever the array does: `to_line`).
//!
//! The output is cut into slices as the memory is: slice 0 is the head (if
//! any), then one slice per full slot, then the tail (if any). A position of
//! the output is counted from `first`, the head's place at the end of a slot
//! of its own, so that position p lies in slice p / K at p mod K, and a run
//! of keys keeps its alignment from its buffer to its home. The input lists
//! the loose keys last: gargantua sorts whole keys, whose first order cannot
//! be seen (a sort by key would need them in order: a head of 0).
//!
//! `Space` is the memory alone (two base pointers and sizes), shared by the
//! threads of a sort; `Slots` is a space plus a free stack: the owner (it
//! holds the auxiliary allocation) or one thread's view (`Slots::view`).

use std::marker::PhantomData;
use std::mem::MaybeUninit;

/// An output slot not touched yet.
pub(crate) const NONE: u32 = u32::MAX;

/// Bytes a streaming store fills before a line goes to RAM in one transfer
/// (the write-combining buffer: a 64-byte line on x86 and ARM64). A slot
/// starting off such a boundary has every flush end on two partial lines,
/// each written in several transfers.
const LINE: usize = 64;

/// Keys from `p` to the next line boundary (0 if on it, or if no key starts
/// there).
pub(crate) fn to_line<T>(p: *const T) -> usize {
    let bytes = (p as usize).wrapping_neg() % LINE;
    if bytes.is_multiple_of(size_of::<T>()) { bytes / size_of::<T>() } else { 0 }
}

/// The memory of the slots of one sort.
#[derive(Clone, Copy)]
pub(crate) struct Space<'a, T> {
    /// The array's first full slot (its head before it, its tail after the
    /// full slots).
    arr: *mut T,
    /// The auxiliary slots: the first key of each of their allocations (`Slots::parts`),
    /// the first one of `lead` slots, the next ones of `per` slots each.
    aux: *const *mut T,
    /// Auxiliary slots of the first allocation.
    lead: usize,
    /// Auxiliary slots of each later allocation (1 at least).
    per: usize,
    /// Every allocation of auxiliary slots starts on a 64-byte line.
    aux_lines: bool,
    /// Keys of the array's head.
    head: usize,
    /// Full slots of the array.
    full: usize,
    /// Keys of the array's tail.
    tail: usize,
    /// Auxiliary slots.
    aux_n: usize,
    /// log2 of the slot's keys.
    k_log: u32,
    /// Writes by streaming stores (`stream::copy`).
    stream: bool,
    /// Streaming stores of 32 bytes (`stream::copy_wide`, AVX2 detected).
    wide: bool,
    /// The gather requests the next slice while reading one (`prefetch`).
    ahead: bool,
    /// Plain writes of a whole buffer (64, 128 or 256 bytes) as one
    /// fixed-size copy (`copy_fixed`) instead of a call to `memcpy`.
    fixed: bool,
    /// The array and the auxiliary allocation stay borrowed meanwhile.
    _keys: PhantomData<&'a mut [T]>,
}

// SAFETY: a `Space` is two base pointers and sizes; it hands out nothing by
// itself. Its reads and writes are `unsafe fn`s whose contract keeps two
// threads off the same keys at the same time (each thread writes the slots
// its own view popped, or its own range of a slot shared at the last pass;
// a slot is read only while no thread writes it). `T: Send`: the keys move
// between threads.
unsafe impl<T: Send> Send for Space<'_, T> {}
// SAFETY: as for `Send`: shared references only reach the `unsafe fn`s.
unsafe impl<T: Send> Sync for Space<'_, T> {}

impl<T: Copy> Space<'_, T> {
    /// Full slots of the array (the ids below it are array slots).
    pub(crate) fn full(&self) -> usize { self.full }

    /// Keys of the array.
    pub(crate) fn len(&self) -> usize { self.head + (self.full << self.k_log) + self.tail }

    /// Whether the array has a head: 1 or 0 slices before the full slots'.
    pub(crate) fn heads(&self) -> usize { (self.head > 0) as usize }

    /// The same memory written by plain stores (what is written stays in the cache).
    #[cfg(any(test, feature = "ab"))]
    pub(crate) fn plain(self) -> Self { Self { stream: false, ..self } }

    /// The address of the output's position `a`, counted as the gather's homes are (from
    /// `first`): inside the array for the positions of its keys.
    pub(crate) fn place(&self, a: usize) -> *mut T {
        self.arr.wrapping_sub(self.heads() << self.k_log).wrapping_add(a)
    }

    /// The output's first position: the head's place in slice 0 (0 without
    /// a head).
    pub(crate) fn first(&self) -> usize { (self.heads() << self.k_log) - self.head }

    /// The keys slice `j` holds, as places in its slot.
    pub(crate) fn slice(&self, j: usize) -> std::ops::Range<usize> {
        if j < self.heads() {
            self.first()..self.slot_keys()
        } else if j < self.heads() + self.full {
            0..self.slot_keys()
        } else {
            0..self.tail
        }
    }

    /// Auxiliary slots holding the head and the tail before the first pass.
    fn loose_slots(&self) -> usize { (self.head + self.tail).div_ceil(self.slot_keys()) }

    /// log2 of a slot's keys.
    pub(crate) fn k_log(&self) -> u32 { self.k_log }

    /// Keys of a slot.
    pub(crate) fn slot_keys(&self) -> usize { 1 << self.k_log }

    /// Slices of the sorted output: the head's, the full slots', the tail's.
    pub(crate) fn out_slots(&self) -> usize {
        self.heads() + self.full + (self.tail > 0) as usize
    }

    /// Slots in all.
    pub(crate) fn total(&self) -> usize { self.full + self.aux_n }

    /// The first key of slot `s`.
    #[inline]
    fn ptr(&self, s: u32) -> *mut T {
        let s = s as usize;
        assert!(s < self.total(), "gargantua: slot {} of {}", s, self.total());
        if s < self.full {
            self.arr.wrapping_add(s << self.k_log)
        } else {
            let (part, at) = self.aux_at(s - self.full);
            // SAFETY: `aux` holds one pointer per allocation of the auxiliary slots,
            // alive as long as the owner this space is borrowed from; `part` is one
            // of them, `s` being a slot of the space.
            unsafe { *self.aux.add(part) }.wrapping_add(at << self.k_log)
        }
    }

    /// The allocation holding auxiliary slot `a` and the slot's place in it.
    #[inline]
    fn aux_at(&self, a: usize) -> (usize, usize) {
        match a.checked_sub(self.lead) {
            None => (0, a),
            Some(past) => ((self.lead > 0) as usize + past / self.per, past % self.per),
        }
    }

    /// The address of slot `s`'s first key, for a prefetch hint (never
    /// dereferenced through this).
    pub(crate) fn addr(&self, s: u32) -> *const u8 { self.ptr(s).cast_const().cast() }

    /// Whether the gather requests the next slice (`set_ahead`).
    pub(crate) fn ahead(&self) -> bool { self.ahead }

    /// Key `at` of slot `s` (a destination of the lean mode's flushes).
    pub(crate) fn key_ptr(&self, s: u32, at: usize) -> *mut T {
        assert!(at < self.slot_keys());
        self.ptr(s).wrapping_add(at)
    }

    /// Writes `keys` from `dst`, as `write` does (streaming, fixed-size or
    /// plain copies).
    ///
    /// # Safety
    /// `dst` and the `keys.len()` keys after it lie in one slot that no other
    /// thread reads or writes meanwhile; `keys` is not within that range.
    #[inline]
    pub(crate) unsafe fn put(&self, dst: *mut T, keys: &[T]) {
        // SAFETY (all arms): the contract, in bytes or keys.
        unsafe {
            if self.wide {
                super::stream::copy_wide(keys.as_ptr().cast(), dst.cast(), size_of_val(keys))
            } else if self.stream {
                super::stream::copy(keys.as_ptr().cast(), dst.cast(), size_of_val(keys))
            } else if self.fixed {
                copy_fixed(keys.as_ptr().cast(), dst.cast(), size_of_val(keys))
            } else {
                std::ptr::copy_nonoverlapping(keys.as_ptr(), dst, keys.len())
            }
        }
    }

    /// The first `len` keys of slot `s`.
    ///
    /// # Safety
    /// Those keys were written (the input, or a pass's output), and nothing
    /// writes slot `s` while the slice lives (it is neither free nor in a
    /// bucket being written, by any thread).
    #[inline]
    pub(crate) unsafe fn input<'b>(&self, s: u32, len: usize) -> &'b [T] {
        // SAFETY: forwarded contract.
        unsafe { self.part(s, 0..len) }
    }

    /// The keys `r` of slot `s`.
    ///
    /// # Safety
    /// As `input`, for those keys.
    #[inline]
    pub(crate) unsafe fn part<'b>(&self, s: u32, r: std::ops::Range<usize>) -> &'b [T] {
        assert!(r.start <= r.end && r.end <= self.slot_keys());
        // SAFETY: the keys `r` of a slot in bounds of its allocation;
        // initialised and unaliased by the contract.
        unsafe { std::slice::from_raw_parts(self.ptr(s).wrapping_add(r.start), r.len()) }
    }

    /// Writes `keys` into slot `s` from its key `at`.
    ///
    /// # Safety
    /// No other thread reads or writes keys `at..at + keys.len()` of slot
    /// `s` meanwhile, and `keys` is not within that range.
    #[inline]
    pub(crate) unsafe fn write(&self, s: u32, at: usize, keys: &[T]) {
        assert!(at + keys.len() <= self.slot_keys());
        let dst = self.ptr(s).wrapping_add(at);
        if self.stream {
            // SAFETY: as below, in bytes.
            unsafe { super::stream::copy(keys.as_ptr().cast(), dst.cast(), size_of_val(keys)) }
        } else if self.fixed {
            // SAFETY: as below, in bytes.
            unsafe { copy_fixed(keys.as_ptr().cast(), dst.cast(), size_of_val(keys)) }
        } else {
            // SAFETY: the range is within slot `s` (asserted), unaliased by the
            // contract.
            unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), dst, keys.len()) }
        }
    }

    /// Copies the whole slot `from` into slot `to`. Plain copies: by
    /// streaming stores the un-scramble was no faster (Ryzen 3950X, Core
    /// Ultra 185H, 8 to 32 threads).
    ///
    /// # Safety
    /// `from` holds K written keys; no other thread writes `from` or reads
    /// or writes `to` meanwhile.
    pub(crate) unsafe fn copy_slot(&self, from: u32, to: u32) {
        assert_ne!(from, to);
        // SAFETY: two distinct slots, each of K keys within its allocation,
        // never overlap; unaliased by the contract.
        unsafe { std::ptr::copy_nonoverlapping(self.ptr(from), self.ptr(to), self.slot_keys()) }
    }

    /// Writes `keys` into the array's tail from its key `at`.
    ///
    /// # Safety
    /// No other thread reads or writes keys `at..at + keys.len()` of the tail
    /// meanwhile, and `keys` is not within that range.
    pub(crate) unsafe fn write_tail(&self, at: usize, keys: &[T]) {
        assert!(at + keys.len() <= self.tail);
        let dst = self.arr.wrapping_add((self.full << self.k_log) + at);
        // SAFETY: the tail lies past every array slot, within the array; the
        // range is within it (asserted), unaliased by the contract.
        unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), dst, keys.len()) }
    }

    /// Writes `keys` into the array's head from its slice's place `at`
    /// (`first()` or more).
    ///
    /// # Safety
    /// As `write_tail`, for the head.
    pub(crate) unsafe fn write_head(&self, at: usize, keys: &[T]) {
        assert!(self.first() <= at && at + keys.len() <= self.slot_keys());
        let dst = self.arr.wrapping_sub(self.slot_keys() - at);
        // SAFETY: the head's `head` keys end where the first array slot
        // starts; the range is within them (asserted: at most `head` keys
        // before that slot), unaliased by the contract.
        unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), dst, keys.len()) }
    }

    /// Copies the output's head and tail home from the slots of their slices
    /// (`src`: the slot of each slice); returns the full slots' part of `src`.
    ///
    /// # Safety
    /// Those slots hold these slices, written; no other thread touches them
    /// or the array's head and tail meanwhile.
    pub(crate) unsafe fn store_ends<'s>(&self, src: &'s [u32]) -> &'s [u32] {
        let (h, last) = (self.heads(), self.heads() + self.full);
        // SAFETY (both): the slices' written keys, by the contract; an
        // output slice lies in a slot, never in the head or the tail.
        unsafe {
            if h > 0 {
                self.write_head(self.first(), self.part(src[0], self.slice(0)));
            }
            if self.tail > 0 {
                self.write_tail(0, self.part(src[last], self.slice(last)));
            }
        }
        &src[h..last]
    }
}

/// A slot space and a free stack: the owner of one sort, or a thread's view.
pub(crate) struct Slots<'a, T> {
    sp: Space<'a, T>,
    /// Slots holding nothing to read.
    free: Vec<u32>,
    /// Owns the auxiliary slots (empty in a view), one allocation or several
    /// (`in_parts`): never touched after `new` but through `sp` (moving a Vec keeps
    /// its heap block in place).
    aux_mem: Vec<Vec<MaybeUninit<T>>>,
    /// The first key of each allocation of `aux_mem`, read through `sp.aux`.
    _aux_at: Firsts<T>,
}

/// The first key of each allocation of auxiliary slots.
struct Firsts<T>(Vec<*mut T>);

// SAFETY: addresses kept for `Space::ptr` alone, never dereferenced through this
// type; the keys they point at are reached under `Space`'s own contract.
unsafe impl<T: Send> Send for Firsts<T> {}
// SAFETY: as for `Send`.
unsafe impl<T: Send> Sync for Firsts<T> {}

/// `slots` slots of 2^`k_log` keys, not written: the allocation and its first key, on a
/// line boundary.
fn fresh<T>(slots: usize, k_log: u32) -> (Vec<MaybeUninit<T>>, *mut T) {
    let mut mem = Vec::with_capacity((slots << k_log) + LINE / size_of::<T>());
    let skip = to_line(mem.as_ptr() as *const T);
    let first = (mem.as_mut_ptr() as *mut T).wrapping_add(skip);
    (mem, first)
}

/// The slots of each allocation of `aux_n` auxiliary slots: `lead` first (if any), then
/// `per` at most each.
pub(crate) fn parts_of(aux_n: usize, lead: usize, per: usize) -> Vec<usize> {
    let lead = lead.min(aux_n);
    let rest = aux_n - lead;
    let whole = std::iter::repeat_n(per, rest / per);
    let all = std::iter::once(lead).chain(whole).chain(std::iter::once(rest % per));
    all.filter(|&slots| slots > 0).collect()
}

impl<'a, T: Copy> Slots<'a, T> {
    /// The slots of `keys` past its first `head` keys (2^`k_log` keys each)
    /// plus `aux_n` auxiliary ones; the tail then the head go into the first
    /// auxiliary slots, the other ones on the free stack (popped in ascending
    /// order).
    pub(crate) fn new(keys: &'a mut [T], head: usize, k_log: u32, aux_n: usize) -> Self {
        Self::in_parts(keys, head, k_log, aux_n, aux_n.max(1))
    }

    /// As `new`, the auxiliary slots in several allocations: the slots of the loose keys
    /// first (if any), then `per` slots each, so that the `per` free slots each thread
    /// of a pass starts with (popped in ascending order) are an allocation of their own:
    /// the pages a thread writes first are mapped, and later given back (`release`), by
    /// allocations of its own and no longer as one block by the calling thread.
    pub(crate) fn in_parts(keys: &'a mut [T], head: usize, k_log: u32, aux_n: usize,
                           per: usize) -> Self {
        let n = keys.len();
        assert!(head <= n && head >> k_log == 0, "gargantua: a head of {} keys", head);
        assert!(per > 0, "gargantua: allocations of no slot");
        let full = (n - head) >> k_log;
        let tail_at = head + (full << k_log);
        let tail = n - tail_at;
        let loose = (head + tail).div_ceil(1 << k_log);
        assert!(aux_n > loose, "gargantua: {} auxiliary slots", aux_n);
        let lead = if per < aux_n { loose } else { 0 };
        let parts = parts_of(aux_n, lead, per);
        let (mut aux_mem, aux_at): (Vec<_>, Vec<_>) =
            parts.iter().map(|&slots| fresh::<T>(slots, k_log)).unzip();
        // The loose keys, in the first slots (one allocation holds them all).
        let first = &mut aux_mem[0];
        first.resize(to_line(first.as_ptr() as *const T), MaybeUninit::uninit());
        let loose_keys = keys[tail_at..].iter().chain(&keys[..head]);
        first.extend(loose_keys.map(|&k| MaybeUninit::new(k)));
        let arr = keys.as_mut_ptr().wrapping_add(head);
        let aux_lines = aux_at.iter().all(|&p| (p as usize).is_multiple_of(LINE));
        let sp = Space { arr, aux: aux_at.as_ptr(), lead, per, aux_lines, head, full, tail,
                         aux_n, k_log,
                         stream: false, wide: false, ahead: false, fixed: false,
                         _keys: PhantomData };
        debug_assert_eq!(loose, sp.loose_slots());
        let free = (full + loose..full + aux_n).rev().map(|s| s as u32).collect();
        Self { sp, free, aux_mem, _aux_at: Firsts(aux_at) }
    }

    /// Gives the auxiliary slots back to the system, each allocation by one of `tasks`
    /// calls of `run` (a crew's job: `run(tasks, work)` calls `work` that many times, on
    /// as many threads as it has), where they were one block freed by the calling
    /// thread. The slots are not to be used after it. The allocations given back by
    /// the calls (none if one call would do: the calling thread then frees them here).
    pub(crate) fn release(&mut self, tasks: usize, run: impl FnOnce(usize, &(dyn Fn(usize) + Sync)))
    -> usize
    where
        T: Send,
    {
        let parts = std::sync::Mutex::new(std::mem::take(&mut self.aux_mem));
        let all = parts.lock().expect("gargantua: lock").len();
        let tasks = tasks.min(all);
        if tasks < 2 {
            return 0;
        }
        run(tasks, &|_| loop {
            let part = parts.lock().expect("gargantua: lock").pop();
            match part {
                Some(part) => drop(part),
                None => break,
            }
        });
        let left = parts.lock().expect("gargantua: lock").len();
        all - left
    }

    /// A thread's view of `sp` with the free stack `free`.
    ///
    /// # Safety
    /// The views of one space are used by distinct threads, each popping
    /// only from its own stack; a view writes only the slots it popped, or
    /// its own range of an output slot shared across threads (`write`'s
    /// ranges then disjoint from every other thread's), and reads (`input`)
    /// only slots nobody writes meanwhile: a pass reads what an earlier pass
    /// wrote (a barrier between them), and a slot goes on a stack only once
    /// its reader is done with it. The space's owner is not used meanwhile.
    pub(crate) unsafe fn view(sp: Space<'a, T>, free: Vec<u32>) -> Self {
        Self { sp, free, aux_mem: Vec::new(), _aux_at: Firsts(Vec::new()) }
    }

    /// The address of slot `s`'s first key (a prefetch hint).
    pub(crate) fn addr(&self, s: u32) -> *const u8 { self.sp.addr(s) }

    /// Key `at` of slot `s` (`Space::key_ptr`).
    pub(crate) fn key_ptr(&self, s: u32, at: usize) -> *mut T { self.sp.key_ptr(s, at) }

    /// `Space::put` on this view's space.
    ///
    /// # Safety
    /// As `Space::put`.
    #[inline]
    pub(crate) unsafe fn put_run(&self, dst: *mut T, keys: &[T]) {
        // SAFETY: the contract.
        unsafe { self.sp.put(dst, keys) }
    }

    /// Writes by streaming stores (each pass then ends with `fence`); set on
    /// the owner before the threads' views are made.
    pub(crate) fn set_stream(&mut self, on: bool) { self.sp.stream = on }

    /// The streaming stores 32 bytes at a time where the CPU has AVX2
    /// (after `set_stream`).
    pub(crate) fn set_wide(&mut self, on: bool) {
        self.sp.wide = on && self.sp.stream && super::stream::has_wide()
    }

    /// Whether the streaming stores of 32 bytes are on and every slot starts
    /// on a 64-byte line and holds whole lines (not so for keys off their own
    /// size's alignment, which no line boundary fits).
    pub(crate) fn wide_lines(&self) -> bool {
        let on_line = |p: *mut T| (p as usize).is_multiple_of(LINE);
        self.sp.wide && on_line(self.sp.arr) && self.sp.aux_lines
            && size_of::<T>() << self.sp.k_log >= LINE
    }

    /// The gather requests the next slice while reading one.
    pub(crate) fn set_ahead(&mut self, on: bool) { self.sp.ahead = on }

    /// Plain whole-buffer writes as fixed-size copies; set on the owner before
    /// the threads' views are made.
    pub(crate) fn set_fixed(&mut self, on: bool) { self.sp.fixed = on }

    /// Orders this thread's streaming stores before its later stores (the end
    /// of a pass, before the barrier); nothing if the writes are plain.
    pub(crate) fn fence(&self) {
        if self.sp.stream {
            super::stream::fence()
        }
    }

    /// The memory, for the threads' views (borrowed from the owner).
    pub(crate) fn space(&self) -> Space<'_, T> { self.sp }

    /// Takes the free stack out (a multithread sort's global stack).
    pub(crate) fn take_free(&mut self) -> Vec<u32> { std::mem::take(&mut self.free) }

    /// The free stack (a thread's local one, for its balancing).
    pub(crate) fn free_mut(&mut self) -> &mut Vec<u32> { &mut self.free }

    /// Full slots of the array (the ids below it are array slots).
    pub(crate) fn full(&self) -> usize { self.sp.full() }

    /// Keys of the array.
    #[cfg(any(test, feature = "ab"))]
    pub(crate) fn len(&self) -> usize { self.sp.len() }

    /// Asks for large pages under the auxiliary slots (`huge`).
    pub(crate) fn ask_huge(&self) {
        for (mem, &at) in self.aux_mem.iter().zip(&self._aux_at.0) {
            super::huge::hint(at, mem.capacity() - LINE / size_of::<T>())
        }
    }

    /// The output's first position (`Space::first`).
    #[cfg(any(test, feature = "ab"))]
    pub(crate) fn first(&self) -> usize { self.sp.first() }

    /// log2 of a slot's keys.
    pub(crate) fn k_log(&self) -> u32 { self.sp.k_log() }

    /// Keys of a slot.
    pub(crate) fn slot_keys(&self) -> usize { self.sp.slot_keys() }

    /// Slices of the sorted output (`Space::out_slots`).
    pub(crate) fn out_slots(&self) -> usize { self.sp.out_slots() }

    /// Slots in all.
    pub(crate) fn total(&self) -> usize { self.sp.total() }

    /// Free slots.
    #[cfg(test)]
    pub(crate) fn free_len(&self) -> usize { self.free.len() }

    /// The input's slots: the array's in order, then the loose keys'.
    pub(crate) fn first_chain(&self) -> Vec<u32> {
        (0..(self.full() + self.sp.loose_slots()) as u32).collect()
    }

    /// A free slot. Never empty while the pool holds `aux_slots` slots (the
    /// bound of `AUX_MAX`, or `mt::aux_mt` per thread): a panic here is a
    /// bug of that bound.
    #[inline]
    pub(crate) fn pop(&mut self) -> u32 {
        self.free.pop().expect("gargantua: no free slot (auxiliary bound)")
    }

    /// Slot `s` holds nothing to read any more.
    #[inline]
    pub(crate) fn push(&mut self, s: u32) { self.free.push(s) }

    /// The first `len` keys of slot `s`.
    ///
    /// # Safety
    /// As `Space::input`.
    #[inline]
    pub(crate) unsafe fn input<'b>(&self, s: u32, len: usize) -> &'b [T] {
        // SAFETY: forwarded contract.
        unsafe { self.sp.input(s, len) }
    }

    /// Writes `keys` into slot `s` from its key `at`.
    #[inline]
    pub(crate) fn write(&mut self, s: u32, at: usize, keys: &[T]) {
        // SAFETY: the owner is the only user of its space; a view writes
        // only its own slots or ranges (`view`'s contract). `keys` lives in
        // another allocation (a write-combining buffer) or in another slot
        // (`input`'s contract: no write to a slot being read).
        unsafe { self.sp.write(s, at, keys) }
    }

    /// Copies the whole slot `from` into slot `to`.
    pub(crate) fn copy_slot(&mut self, from: u32, to: u32) {
        // SAFETY: `&mut self` on the owner: no other user; `from` holds a
        // full output slice (the un-scramble's callers).
        unsafe { self.sp.copy_slot(from, to) }
    }

    /// The output's head and tail home (`Space::store_ends`); returns the
    /// full slots' part of `src`.
    pub(crate) fn store_ends<'s>(&mut self, src: &'s [u32]) -> &'s [u32] {
        // SAFETY: `&mut self` on the owner: no other user; `src` gives the
        // slot of each output slice (the un-scramble's callers).
        unsafe { self.sp.store_ends(src) }
    }
}

/// Copies `bytes` bytes from `src` to `dst`; a whole buffer of 64, 128 or 256
/// bytes as one fixed-size copy the compiler expands into vector moves (a
/// flush is almost always one whole buffer), any other length by `memcpy`.
///
/// # Safety
/// Both ranges are valid for `bytes` bytes and do not overlap.
#[inline(always)]
pub(crate) unsafe fn copy_fixed(src: *const u8, dst: *mut u8, bytes: usize) {
    // SAFETY (all arms): `bytes` bytes at both pointers, disjoint (contract);
    // unaligned reads and writes need no alignment.
    unsafe {
        match bytes {
            256 => dst.cast::<[u8; 256]>().write_unaligned(src.cast::<[u8; 256]>().read_unaligned()),
            128 => dst.cast::<[u8; 128]>().write_unaligned(src.cast::<[u8; 128]>().read_unaligned()),
            64 => dst.cast::<[u8; 64]>().write_unaligned(src.cast::<[u8; 64]>().read_unaligned()),
            _ => std::ptr::copy_nonoverlapping(src, dst, bytes),
        }
    }
}
