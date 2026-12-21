//! The slot space: the array's full slots (ids 0 to `full` - 1), then the
//! auxiliary slots of one allocation (ids from `full`); the free stack; the
//! array's tail (n mod K keys), kept in the first auxiliary slot meanwhile.
//!
//! `Space` is the memory alone (two base pointers and sizes), shared by the
//! threads of a sort; `Slots` is a space plus a free stack: the owner (it
//! holds the auxiliary allocation) or one thread's view (`Slots::view`).

use std::marker::PhantomData;
use std::mem::MaybeUninit;

/// An output slot not touched yet.
pub(super) const NONE: u32 = u32::MAX;

/// The memory of the slots of one sort.
#[derive(Clone, Copy)]
pub(super) struct Space<'a, T> {
    /// The array (its full slots and its tail).
    arr: *mut T,
    /// The auxiliary slots.
    aux: *mut T,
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
    pub(super) fn full(&self) -> usize { self.full }

    /// Keys of the array.
    pub(super) fn len(&self) -> usize { (self.full << self.k_log) + self.tail }

    /// Keys of the array's tail.
    pub(super) fn tail_len(&self) -> usize { self.tail }

    /// log2 of a slot's keys.
    pub(super) fn k_log(&self) -> u32 { self.k_log }

    /// Keys of a slot.
    pub(super) fn slot_keys(&self) -> usize { 1 << self.k_log }

    /// Slots of the sorted output: the full ones, plus the tail's.
    pub(super) fn out_slots(&self) -> usize { self.full + (self.tail > 0) as usize }

    /// Slots in all.
    pub(super) fn total(&self) -> usize { self.full + self.aux_n }

    /// The first key of slot `s`.
    #[inline]
    fn ptr(&self, s: u32) -> *mut T {
        let s = s as usize;
        assert!(s < self.total(), "gargantua: slot {} of {}", s, self.total());
        if s < self.full {
            self.arr.wrapping_add(s << self.k_log)
        } else {
            self.aux.wrapping_add((s - self.full) << self.k_log)
        }
    }

    /// The address of slot `s`'s first key, for a prefetch hint (never
    /// dereferenced through this).
    pub(super) fn addr(&self, s: u32) -> *const u8 { self.ptr(s).cast_const().cast() }

    /// Key `at` of slot `s` (a destination of the lean mode's flushes).
    pub(super) fn key_ptr(&self, s: u32, at: usize) -> *mut T {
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
    pub(super) unsafe fn put(&self, dst: *mut T, keys: &[T]) {
        // SAFETY (all arms): the contract, in bytes or keys.
        unsafe {
            if self.stream {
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
    pub(super) unsafe fn input<'b>(&self, s: u32, len: usize) -> &'b [T] {
        assert!(len <= self.slot_keys());
        // SAFETY: `ptr` is the start of a slot in bounds of its allocation,
        // `len` keys fit in it; initialised and unaliased by the contract.
        unsafe { std::slice::from_raw_parts(self.ptr(s), len) }
    }

    /// Writes `keys` into slot `s` from its key `at`.
    ///
    /// # Safety
    /// No other thread reads or writes keys `at..at + keys.len()` of slot
    /// `s` meanwhile, and `keys` is not within that range.
    #[inline]
    pub(super) unsafe fn write(&self, s: u32, at: usize, keys: &[T]) {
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
    pub(super) unsafe fn copy_slot(&self, from: u32, to: u32) {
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
    pub(super) unsafe fn write_tail(&self, at: usize, keys: &[T]) {
        assert!(at + keys.len() <= self.tail);
        let dst = self.arr.wrapping_add((self.full << self.k_log) + at);
        // SAFETY: the tail lies past every array slot, within the array; the
        // range is within it (asserted), unaliased by the contract.
        unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), dst, keys.len()) }
    }

    /// Copies the tail's keys from slot `s` back to the array's tail.
    ///
    /// # Safety
    /// Slot `s` holds the tail's written keys; no other thread touches it or
    /// the array's tail meanwhile.
    pub(super) unsafe fn store_tail(&self, s: u32) {
        let at = self.full << self.k_log;
        // SAFETY: the tail lies past every array slot, within the array; slot
        // `s` holds the tail's `tail` written keys and is another range.
        unsafe { std::ptr::copy_nonoverlapping(self.ptr(s), self.arr.add(at), self.tail) }
    }
}

/// A slot space and a free stack: the owner of one sort, or a thread's view.
pub(super) struct Slots<'a, T> {
    sp: Space<'a, T>,
    /// Slots holding nothing to read.
    free: Vec<u32>,
    /// Owns the auxiliary slots (empty in a view): never touched after `new`
    /// but through `sp` (moving the Vec keeps its heap block in place).
    _aux_mem: Vec<MaybeUninit<T>>,
}

impl<'a, T: Copy> Slots<'a, T> {
    /// The slots of `keys` (2^`k_log` keys each) plus `aux_n` auxiliary ones;
    /// the tail goes into the first auxiliary slot, the other auxiliary
    /// slots on the free stack (popped in ascending order).
    pub(super) fn new(keys: &'a mut [T], k_log: u32, aux_n: usize) -> Self {
        let n = keys.len();
        let full = n >> k_log;
        let tail = n - (full << k_log);
        assert!(aux_n > (tail > 0) as usize, "gargantua: {} auxiliary slots", aux_n);
        let mut aux_mem = Vec::with_capacity(aux_n << k_log);
        aux_mem.extend(keys[full << k_log..].iter().map(|&k| MaybeUninit::new(k)));
        let first_free = full + (tail > 0) as usize;
        let free = (first_free..full + aux_n).rev().map(|s| s as u32).collect();
        let aux = aux_mem.as_mut_ptr() as *mut T;
        let arr = keys.as_mut_ptr();
        let sp = Space { arr, aux, full, tail, aux_n, k_log, stream: false, fixed: false,
                         _keys: PhantomData };
        Self { sp, free, _aux_mem: aux_mem }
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
    pub(super) unsafe fn view(sp: Space<'a, T>, free: Vec<u32>) -> Self {
        Self { sp, free, _aux_mem: Vec::new() }
    }

    /// The address of slot `s`'s first key (a prefetch hint).
    pub(super) fn addr(&self, s: u32) -> *const u8 { self.sp.addr(s) }

    /// Key `at` of slot `s` (`Space::key_ptr`).
    pub(super) fn key_ptr(&self, s: u32, at: usize) -> *mut T { self.sp.key_ptr(s, at) }

    /// `Space::put` on this view's space.
    ///
    /// # Safety
    /// As `Space::put`.
    #[inline]
    pub(super) unsafe fn put_run(&self, dst: *mut T, keys: &[T]) {
        // SAFETY: the contract.
        unsafe { self.sp.put(dst, keys) }
    }

    /// Writes by streaming stores (each pass then ends with `fence`); set on
    /// the owner before the threads' views are made.
    pub(super) fn set_stream(&mut self, on: bool) { self.sp.stream = on }

    /// Plain whole-buffer writes as fixed-size copies; set on the owner before
    /// the threads' views are made.
    pub(super) fn set_fixed(&mut self, on: bool) { self.sp.fixed = on }

    /// Orders this thread's streaming stores before its later stores (the end
    /// of a pass, before the barrier); nothing if the writes are plain.
    pub(super) fn fence(&self) {
        if self.sp.stream {
            super::stream::fence()
        }
    }

    /// The memory, for the threads' views (borrowed from the owner).
    pub(super) fn space(&self) -> Space<'_, T> { self.sp }

    /// Takes the free stack out (a multithread sort's global stack).
    pub(super) fn take_free(&mut self) -> Vec<u32> { std::mem::take(&mut self.free) }

    /// The free stack (a thread's local one, for its balancing).
    pub(super) fn free_mut(&mut self) -> &mut Vec<u32> { &mut self.free }

    /// Full slots of the array (the ids below it are array slots).
    pub(super) fn full(&self) -> usize { self.sp.full() }

    /// Keys of the array.
    pub(super) fn len(&self) -> usize { self.sp.len() }

    /// Keys of the array's tail.
    pub(super) fn tail_len(&self) -> usize { self.sp.tail_len() }

    /// log2 of a slot's keys.
    pub(super) fn k_log(&self) -> u32 { self.sp.k_log() }

    /// Keys of a slot.
    pub(super) fn slot_keys(&self) -> usize { self.sp.slot_keys() }

    /// Slots of the sorted output: the full ones, plus the tail's.
    pub(super) fn out_slots(&self) -> usize { self.sp.out_slots() }

    /// Slots in all.
    pub(super) fn total(&self) -> usize { self.sp.total() }

    /// Free slots.
    pub(super) fn free_len(&self) -> usize { self.free.len() }

    /// The input's slots in order: the array's, then the tail's.
    pub(super) fn first_chain(&self) -> Vec<u32> { (0..self.out_slots() as u32).collect() }

    /// A free slot. Never empty while the pool holds `aux_slots` slots (the
    /// bound of `AUX_MAX`, or `mt::aux_mt` per thread): a panic here is a
    /// bug of that bound.
    #[inline]
    pub(super) fn pop(&mut self) -> u32 {
        self.free.pop().expect("gargantua: no free slot (auxiliary bound)")
    }

    /// Slot `s` holds nothing to read any more.
    #[inline]
    pub(super) fn push(&mut self, s: u32) { self.free.push(s) }

    /// The first `len` keys of slot `s`.
    ///
    /// # Safety
    /// As `Space::input`.
    #[inline]
    pub(super) unsafe fn input<'b>(&self, s: u32, len: usize) -> &'b [T] {
        // SAFETY: forwarded contract.
        unsafe { self.sp.input(s, len) }
    }

    /// Writes `keys` into slot `s` from its key `at`.
    #[inline]
    pub(super) fn write(&mut self, s: u32, at: usize, keys: &[T]) {
        // SAFETY: the owner is the only user of its space; a view writes
        // only its own slots or ranges (`view`'s contract). `keys` lives in
        // another allocation (a write-combining buffer) or in another slot
        // (`input`'s contract: no write to a slot being read).
        unsafe { self.sp.write(s, at, keys) }
    }

    /// Copies the whole slot `from` into slot `to`.
    pub(super) fn copy_slot(&mut self, from: u32, to: u32) {
        // SAFETY: `&mut self` on the owner: no other user; `from` holds a
        // full output slice (the un-scramble's callers).
        unsafe { self.sp.copy_slot(from, to) }
    }

    /// Copies the tail's keys from slot `s` back to the array's tail.
    pub(super) fn store_tail(&mut self, s: u32) {
        // SAFETY: `&mut self` on the owner: no other user; slot `s` holds
        // the tail's slice (the un-scramble's callers).
        unsafe { self.sp.store_tail(s) }
    }
}

/// Copies `bytes` bytes from `src` to `dst`; a whole buffer of 64, 128 or 256
/// bytes as one fixed-size copy the compiler expands into vector moves (a
/// flush is almost always one whole buffer), any other length by `memcpy`.
///
/// # Safety
/// Both ranges are valid for `bytes` bytes and do not overlap.
#[inline(always)]
pub(super) unsafe fn copy_fixed(src: *const u8, dst: *mut u8, bytes: usize) {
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
