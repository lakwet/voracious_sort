//! The scatter shared by every pass: keys go to their bucket's
//! write-combining buffer, a full buffer goes to the pass's target (the
//! buckets' chains, or the output slots of the last pass).
//!
//! A bucket's buffer holds the keys of one run of W positions aligned on W
//! (positions within the bucket for a split pass, in the sorted output for
//! the last pass): a flush writes positions [start, end) with start the
//! run's start or the bucket's first position, so with W dividing K a flush
//! never crosses a slot. Position p of bucket d sits at index
//! (p + stag[d]) mod W of its buffer: a rotation, so a flush may come out of
//! the buffer in two pieces but lands in RAM unchanged.

use super::count::{count4, fold, two_lanes, Hists};
use super::digits::{boxed, Hist, Key, BUCKETS};
use super::prefetch;
use super::slots::Slots;
use crate::cache::{line_bytes, page_bytes};

/// Where a pass writes its flushes.
pub(crate) trait Target<T> {
    /// Writes `keys`, the positions from `start` of bucket `d`.
    fn write(&mut self, slots: &mut Slots<'_, T>, d: usize, start: usize, keys: &[T]);

    /// Where position `start` of bucket `d` lives (a slot popped if `write`
    /// would pop one there), for the lean mode's direct flushes; `None`: no
    /// memory behind this target (the lean mode then calls `write`).
    fn dest(&mut self, _slots: &mut Slots<'_, T>, _d: usize, _start: usize) -> Option<*mut T> {
        None
    }
}

/// The write-combining buffers.
pub(crate) struct Wc<T, const B: usize = BUCKETS> {
    /// W keys per bucket.
    pub(crate) buf: Vec<T>,
    /// Each bucket's first position.
    off: Box<Hist<B>>,
    /// Each bucket's rotation in its buffer, in keys (below W).
    pub(crate) stag: Box<Hist<B>>,
    /// log2 of W.
    w_log: u32,
    /// Bytes of `buf` before the first buffer (0, or those that put the buffers' ends on
    /// multiples of `block` in the lean mode).
    skew: usize,
    /// Bytes from a buffer to the next one: W keys, up to a power of two in the lean mode.
    block: usize,
}

/// The buffers, the buckets' write positions and the per-key loop to use, for a digit of `B`
/// values. The tables of one word per bucket are on the heap: with 4096 buckets they would
/// overflow a stack of 1 MiB.
pub(crate) struct Scatter<T, const B: usize = BUCKETS> {
    /// Each bucket's next position.
    pub(crate) pos: Box<Hist<B>>,
    pub(crate) wc: Wc<T, B>,
    /// Two keys per step (`scatter2`), else one (`scatter1`).
    pair: bool,
    /// Whether the buffers are rotated (`stagger`), else all at 0.
    staggered: bool,
    /// Buffer writes without a bounds check (`put`).
    unchecked: bool,
    /// The next input slot requested while each slot is read (`read_chains`,
    /// `prefetch`).
    prefetch: bool,
    /// The digit's shift as a constant of the per-key loop (one loop per
    /// digit, `scatter2c`): an immediate shift, one micro-op on every x86-64
    /// CPU, where a shift by a register count takes three on x86 without
    /// BMI2; pair mode without stagger only.
    const_shift: bool,
    /// The lean mode (`lean`): one pointer per bucket into its buffer.
    pub(crate) lean: Option<Box<Lean<T, B>>>,
    /// The digit counted while the next pass reads the keys
    /// (`count_ahead`): its shift, its interleaved counts.
    ahead: Option<(u32, Box<Hists>)>,
    /// The count of that pass.
    counted: Option<Hist>,
    /// The values counted instead of moved (`count_values`), and how many
    /// keys of each bucket had its own.
    values: Option<Box<[T; B]>>,
    pub(crate) with_value: Box<Hist<B>>,
    /// The buckets of an evened digit (`even_by`).
    even: Option<Box<Even>>,
}

/// The lean mode's state: each bucket's write pointer into its buffer, the buffers' ends
/// aligned (on their size, up to a power of two) so that a pointer reaching an aligned
/// address means a full buffer. A key costs a load of the pointer, a store, an increment,
/// a test of its low bits and a store of the pointer; the positions are only computed at
/// a flush and at the end of the pass.
/// Idea: write pointers whose alignment tells a full buffer (Liu, Arman, Loguinov, IEEE
/// BigData, 2025).
pub(crate) struct Lean<T, const B: usize = BUCKETS> {
    /// A fixed-size array: the digit's mask bounds the index, so no bounds
    /// check (a `Vec` here cost one per key).
    ptr: [*mut T; B],
    /// The first buffer's first key (from `Vec::as_mut_ptr`, the only base
    /// the pointers are derived from).
    base: *mut T,
    /// Where each bucket's next full buffer goes.
    out: [Out<T>; B],
}

// SAFETY: `ptr` and `base` point into the buffers of the `Scatter` that owns
// this (`Wc::buf`), and the destinations of `out` into slots its pass owns: all
// follow the scatter to the thread it moves to.
unsafe impl<T: Send, const B: usize> Send for Lean<T, B> {}

/// A bucket's next run of W keys.
struct Out<T> {
    /// Its destination, inside the bucket's current slot (null: to ask the
    /// target, `Target::dest`).
    dst: *mut T,
    /// The position of its first key (a multiple of W).
    run: usize,
}

impl<T> Clone for Out<T> {
    fn clone(&self) -> Self { *self }
}

impl<T> Copy for Out<T> {}

impl<T> Out<T> {
    /// The run after this one, whose `w` keys went to `dst`: right after
    /// them, unless they ended a slot (of `k` keys).
    #[inline(always)]
    fn next(self, w: usize, k: usize) -> Self {
        let run = self.run + w;
        let end = run & (k - 1) == 0;
        Self { dst: if end { std::ptr::null_mut() } else { self.dst.wrapping_add(w) }, run }
    }
}

/// A per-key loop over one input slot.
type Loop<T, G, const B: usize> = fn(&[T], u32, &mut Scatter<T, B>, &mut Slots<'_, T>, &mut G);

impl<T: Key, const B: usize> Scatter<T, B> {
    /// Buffers of 2^`w_log` keys per bucket; two keys per step if `pair`;
    /// the buffers rotated by `stagger` (this machine's line and page) if
    /// `staggered`; bounds checks on the buffer writes.
    pub(crate) fn new(w_log: u32, pair: bool, staggered: bool) -> Self {
        let buf = vec![T::default(); B << w_log];
        let wc_bytes = size_of::<T>() << w_log;
        let stag = if staggered {
            stagger(wc_bytes, line_bytes(), page_bytes(), size_of::<T>())
        } else {
            boxed(0)
        };
        let wc = Wc { buf, off: boxed(0), stag, w_log, skew: 0, block: wc_bytes };
        let (unchecked, prefetch, const_shift) = (false, false, false);
        Self {
            pos: boxed(0),
            wc,
            pair,
            staggered,
            unchecked,
            prefetch,
            const_shift,
            lean: None,
            ahead: None,
            counted: None,
            values: None,
            with_value: boxed(0),
            even: None,
        }
    }

    /// The buffer writes of the per-key loop without bounds checks.
    pub(crate) fn unchecked(mut self) -> Self {
        self.unchecked = true;
        self
    }

    /// The next input slot requested while each slot is read.
    pub(crate) fn prefetching(mut self) -> Self {
        self.prefetch = true;
        self
    }

    /// The digit's shift a constant of the per-key loop (pair mode without
    /// stagger; otherwise no effect).
    pub(crate) fn const_shift(mut self) -> Self {
        self.const_shift = true;
        self
    }

    /// The lean mode (pair mode without stagger; otherwise no effect): the
    /// buffers reallocated a block longer, so that they can end on an address aligned on
    /// their size, up to a power of two (three words: 8 keys of 24 bytes, in 256).
    pub(crate) fn lean(mut self) -> Self {
        if !self.pair || self.staggered {
            return self;
        }
        let keys = size_of::<T>() << self.wc.w_log;
        let block = keys.next_power_of_two();
        self.wc.buf = vec![T::default(); ((B + 1) * block).div_ceil(size_of::<T>())];
        let addr = self.wc.buf.as_ptr() as usize;
        self.wc.skew = addr.next_multiple_of(block) - addr + block - keys;
        self.wc.block = block;
        let base = self.wc.buf.as_mut_ptr().wrapping_byte_add(self.wc.skew);
        self.lean = Some(Box::new(Lean {
            ptr: [std::ptr::null_mut(); B],
            base,
            out: [Out { dst: std::ptr::null_mut(), run: 0 }; B],
        }));
        self
    }

    /// The next pass also counts the digit at `shift` of the keys it reads,
    /// whose count then costs no read of its own from RAM: in the per-key
    /// loop in the lean mode if it is the top digit, else `COUNT_BYTES` at a
    /// time just before those keys are scattered.
    pub(crate) fn count_ahead(&mut self, shift: u32) {
        self.ahead = Some((shift, Box::new([0; size_of::<Hists>() / size_of::<usize>()])));
    }

    /// The passes count the keys equal to their bucket's value of `values`
    /// instead of moving them (the lean mode only: the others move them).
    pub(crate) fn count_values(&mut self, values: &[T; B]) {
        self.values = self.lean.is_some().then(|| {
            let mut own = boxed::<T, B>(values[0]);
            own.copy_from_slice(values);
            own
        });
    }

    /// The passes split the keys into the buckets of `even` (the lean mode only), whatever
    /// the shift they are given.
    pub(crate) fn even_by(&mut self, even: Box<Even>) {
        self.even = self.lean.is_some().then_some(even);
    }

    /// Whether the digit to count is counted in a loop of its own.
    fn counts_apart(&self) -> bool {
        let top = 8 * (T::BYTES as u32 - 1);
        self.ahead.as_ref().is_some_and(|&(s, _)| self.lean.is_none() || s != top)
    }

    /// The count of the pass that followed `count_ahead`.
    pub(crate) fn counted(&self) -> Option<Hist> { self.counted }

    /// Starts a pass whose buckets begin at `off`.
    pub(crate) fn start(&mut self, off: &Hist<B>) {
        self.wc.off.copy_from_slice(off);
        self.pos.copy_from_slice(off);
        self.with_value.fill(0);
        if let Some(l) = &mut self.lean {
            let (block, mask) = (self.wc.block, (1usize << self.wc.w_log) - 1);
            for d in 0..B {
                l.out[d] = Out { dst: std::ptr::null_mut(), run: off[d] & !mask };
                l.ptr[d] = l.buffer(d, block).wrapping_add(off[d] & mask);
            }
        }
    }

    /// The lean mode's positions back into `pos` (end of a pass).
    fn lean_positions(&mut self) {
        if let Some(l) = &self.lean {
            for d in 0..B {
                let start = l.buffer(d, self.wc.block) as usize;
                self.pos[d] = l.out[d].run + (l.ptr[d] as usize - start) / size_of::<T>();
            }
        }
    }

    /// Flushes the buffers holding keys at the end of a pass.
    pub(crate) fn drain<G: Target<T>>(&mut self, slots: &mut Slots<'_, T>, tg: &mut G) {
        self.lean_positions();
        let mask = (1 << self.wc.w_log) - 1;
        for d in 0..B {
            let end = self.pos[d];
            if end > self.wc.off[d] && end & mask != 0 {
                self.wc.emit(d, end, slots, tg);
            }
        }
        slots.fence();
    }

    /// The per-key loop of this scatter's mode for the digit at `shift`.
    fn per_key<G: Target<T>>(&self, shift: u32, slots: &Slots<'_, T>) -> Loop<T, G, B> {
        if self.lean.is_some() {
            #[cfg(any(test, feature = "ab"))]
            let count = self.ahead.is_some() && !self.counts_apart();
            let wide = slots.wide_lines() && (size_of::<T>() << self.wc.w_log).is_multiple_of(64);
            if self.even.is_some() {
                return match (wide, self.values.is_some()) {
                    (false, false) => scatter2l::<T, G, B, ANY, false, false, false, true>,
                    (false, true) => scatter2l::<T, G, B, ANY, false, false, true, true>,
                    (true, false) => scatter2l::<T, G, B, ANY, false, true, false, true>,
                    (true, true) => scatter2l::<T, G, B, ANY, false, true, true, true>,
                };
            }
            if self.values.is_some() {
                return if wide {
                    scatter2l::<T, G, B, ANY, false, true, true, false>
                } else {
                    scatter2l::<T, G, B, ANY, false, false, true, false>
                };
            }
            // `const` tests: a loop that a type or a number of buckets cannot take is not
            // compiled for it.
            macro_rules! by_shift {
                ($($s:literal)*) => {$(
                    if const { B == BUCKETS && $s < 8 * size_of::<T>() } && shift == $s {
                        #[cfg(any(test, feature = "ab"))]
                        if count {
                            return match wide {
                                false => scatter2l::<T, G, B, $s, true, false, false, false>,
                                true => scatter2l::<T, G, B, $s, true, true, false, false>,
                            };
                        }
                        return match wide {
                            false => scatter2l::<T, G, B, $s, false, false, false, false>,
                            true => scatter2l::<T, G, B, $s, false, true, false, false>,
                        };
                    }
                )*};
            }
            by_shift!(0 8 16 24 32 40 48 56);
            // The first split on a digit that is no byte of the key, wide keys.
            #[cfg(any(test, feature = "ab"))]
            if count {
                return match wide {
                    false => scatter2l::<T, G, B, ANY, true, false, false, false>,
                    true => scatter2l::<T, G, B, ANY, true, true, false, false>,
                };
            }
            return match wide {
                false => scatter2l::<T, G, B, ANY, false, false, false, false>,
                true => scatter2l::<T, G, B, ANY, false, true, false, false>,
            };
        }
        // The published variants all have the lean mode.
        #[cfg(not(any(test, feature = "ab")))]
        return scatter2::<T, G, B, false, false>;
        #[cfg(any(test, feature = "ab"))]
        self.per_key_on_trial(shift)
    }

    /// `per_key` without the lean mode (tests and trials).
    #[cfg(any(test, feature = "ab"))]
    fn per_key_on_trial<G: Target<T>>(&self, shift: u32) -> Loop<T, G, B> {
        if self.const_shift && self.pair && !self.staggered {
            return match (shift, self.unchecked) {
                (0, false) => scatter2c::<T, G, B, 0, false>,
                (8, false) => scatter2c::<T, G, B, 8, false>,
                (16, false) => scatter2c::<T, G, B, 16, false>,
                (24, false) => scatter2c::<T, G, B, 24, false>,
                (32, false) => scatter2c::<T, G, B, 32, false>,
                (40, false) => scatter2c::<T, G, B, 40, false>,
                (48, false) => scatter2c::<T, G, B, 48, false>,
                (56, false) => scatter2c::<T, G, B, 56, false>,
                (0, true) => scatter2c::<T, G, B, 0, true>,
                (8, true) => scatter2c::<T, G, B, 8, true>,
                (16, true) => scatter2c::<T, G, B, 16, true>,
                (24, true) => scatter2c::<T, G, B, 24, true>,
                (32, true) => scatter2c::<T, G, B, 32, true>,
                (40, true) => scatter2c::<T, G, B, 40, true>,
                (48, true) => scatter2c::<T, G, B, 48, true>,
                (56, true) => scatter2c::<T, G, B, 56, true>,
                _ => panic!("gargantua: shift {}", shift),
            };
        }
        match (self.pair, self.staggered, self.unchecked) {
            (false, false, false) => scatter1::<T, G, B, false, false>,
            (false, true, false) => scatter1::<T, G, B, true, false>,
            (true, false, false) => scatter2::<T, G, B, false, false>,
            (true, true, false) => scatter2::<T, G, B, true, false>,
            (false, false, true) => scatter1::<T, G, B, false, true>,
            (false, true, true) => scatter1::<T, G, B, true, true>,
            (true, false, true) => scatter2::<T, G, B, false, true>,
            (true, true, true) => scatter2::<T, G, B, true, true>,
        }
    }
}

/// Fixed seed of the rotations' shuffle: the rotations only have to look
/// unrelated to the bucket numbers (an input pattern of buckets lining up
/// with them is as unlikely as with any other order); fixed, so runs repeat.
const STAGGER_SEED: u64 = 0x9E37_79B9_7F4A_7C15;

/// Each bucket's rotation, in keys, for buffers of `wc_bytes` bytes, cache
/// lines of `line` bytes and `way` bytes spanned by one way of the L1 (the
/// span over which the set index runs: at most a page on an L1 indexed by
/// virtual address, as on x86, the Snapdragon X and Apple M; 4 KiB is 64
/// sets of 64-byte lines). The `way / wc_bytes` buffers of a group already
/// start on distinct sets; group g is rotated by g lines (modulo the
/// buffer), so that buckets written in lockstep (a round-robin input) spread
/// over all the sets instead of piling onto one; then the rotations are
/// shuffled (fixed seed).
pub(crate) fn stagger<const B: usize>(
    wc_bytes: usize,
    line: usize,
    way: usize,
    key_bytes: usize,
) -> Box<Hist<B>> {
    let group = (way / wc_bytes).max(1);
    let mut stag = boxed::<usize, B>(0);
    for (i, s) in stag.iter_mut().enumerate() {
        *s = (i / group * line) % wc_bytes / key_bytes;
    }
    let mut x = STAGGER_SEED;
    for i in (1..B).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        stag.swap(i, (x % (i as u64 + 1)) as usize);
    }
    stag
}

impl<T, const B: usize> Lean<T, B> {
    /// The buffer of bucket `d`, the buffers `block` bytes apart.
    #[inline(always)]
    fn buffer(&self, d: usize, block: usize) -> *mut T { self.base.wrapping_byte_add(d * block) }
}

impl<T: Copy, const B: usize> Wc<T, B> {
    /// The `len` keys of bucket `d`'s buffer from its key `at`, all written.
    fn held(&self, d: usize, at: usize, len: usize) -> &[T] {
        assert!(d < B && at + len <= 1 << self.w_log, "gargantua: buffer");
        // SAFETY: W keys of `d < B` buffers, `block` bytes apart after `skew`, lie in
        // `buf` (`Scatter::new`, `Scatter::lean`), at a multiple of a key's alignment (a
        // key's size is one, `block` is one or whole keys); these were written.
        unsafe {
            let first = self.buf.as_ptr().byte_add(self.skew + d * self.block);
            std::slice::from_raw_parts(first.add(at), len)
        }
    }

    /// Writes bucket `d`'s buffered run ending at position `end` (exclusive):
    /// one piece, or two when the run wraps around the buffer's end.
    #[inline(never)]
    pub(crate) fn emit<G: Target<T>>(
        &self,
        d: usize,
        end: usize,
        slots: &mut Slots<'_, T>,
        tg: &mut G,
    ) {
        let w = 1 << self.w_log;
        let run = (end - 1) & !(w - 1);
        let start = run.max(self.off[d]);
        let at = (start + self.stag[d]) & (w - 1);
        let len = end - start;
        let first = len.min(w - at);
        tg.write(slots, d, start, self.held(d, at, first));
        if first < len {
            tg.write(slots, d, start + first, self.held(d, 0, len - first));
        }
    }
}

/// Key `k` to position `p` of bucket `d` (rotated if `STAG`; no bounds
/// check if `UNCHECKED`), the buffer flushed if it reaches a W boundary;
/// returns the next position.
#[inline(always)]
fn put<T: Key, G: Target<T>, const B: usize, const STAG: bool, const UNCHECKED: bool>(
    wc: &mut Wc<T, B>,
    w_log: u32,
    d: usize,
    p: usize,
    k: T,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) -> usize {
    let mask = (1 << w_log) - 1;
    let at = if STAG { p + wc.stag[d] } else { p };
    let i = (d << w_log) + (at & mask);
    if UNCHECKED {
        debug_assert!(d < B && i < wc.buf.len());
        // SAFETY: d is a digit (below B, `Key::digit_of`) and at & mask
        // below W, so i < B W, the buffer's length (`Scatter::new`).
        unsafe { *wc.buf.get_unchecked_mut(i) = k }
    } else {
        wc.buf[i] = k;
    }
    if (p + 1) & mask == 0 {
        wc.emit(d, p + 1, slots, tg);
    }
    p + 1
}

/// One key per step: each key of `input` to its bucket at digit `shift`.
#[cfg(any(test, feature = "ab"))]
#[inline(never)]
fn scatter1<T: Key, G: Target<T>, const B: usize, const STAG: bool, const UNCHECKED: bool>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    for &k in input {
        let d = k.digit_of::<B>(shift);
        pos[d] = put::<T, G, B, STAG, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// Two keys per step: both digits and both positions read before any write,
/// the second key's position taken from the first's new one when they share
/// a bucket (a select, no reload of a position just stored); an odd last
/// key alone.
#[inline(never)]
fn scatter2<T: Key, G: Target<T>, const B: usize, const STAG: bool, const UNCHECKED: bool>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    let (pairs, rest) = input.as_chunks::<2>();
    for &[k0, k1] in pairs {
        let (d0, d1) = (k0.digit_of::<B>(shift), k1.digit_of::<B>(shift));
        let (p0, p1) = (pos[d0], pos[d1]);
        let n0 = put::<T, G, B, STAG, UNCHECKED>(wc, w_log, d0, p0, k0, slots, tg);
        pos[d0] = n0;
        let p1 = if d0 == d1 { n0 } else { p1 };
        pos[d1] = put::<T, G, B, STAG, UNCHECKED>(wc, w_log, d1, p1, k1, slots, tg);
    }
    for &k in rest {
        let d = k.digit_of::<B>(shift);
        pos[d] = put::<T, G, B, STAG, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// Cells of an evened digit: two per bucket of the widest split, in an L1 (32 KiB).
pub(crate) const CELLS: usize = 8192;

/// Cells of an evened digit that may be cut, one more: number 0 is for the cells left whole.
pub(crate) const CUTS: usize = 1024;

/// A cell cut in `last` + 1 buckets that follow each other: the keys from `lo` on by
/// 2^`shift` values each, those under `lo` in the first one, those over them in the last.
/// With `last` 0, the cell whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cut {
    pub(crate) lo: u64,
    pub(crate) shift: u8,
    pub(crate) last: u8,
}

/// An evened digit (`top::even`): `CELLS` cells of 2^`shift` values from `lo` on, of the 64 bits
/// of the keys from `base` up (0 for keys of 64 bits at most), each cell in a bucket, or cut in a
/// few (its number in `cuts`); the buckets follow the cells' order. The keys under `lo` are of the
/// first cell, those over the last cell of that one.
#[derive(Clone)]
pub(crate) struct Even {
    pub(crate) lo: u64,
    pub(crate) shift: u32,
    pub(crate) base: u32,
    /// Of each cell, its bucket (its first one if it is cut) and its number in `cuts`.
    pub(crate) cells: [(u16, u16); CELLS],
    pub(crate) cuts: [Cut; CUTS],
}

impl Even {
    /// No cell cut, every key in bucket 0.
    pub(crate) const WHOLE: Self = Self {
        lo: 0,
        shift: 0,
        base: 0,
        cells: [(0, 0); CELLS],
        cuts: [Cut { lo: 0, shift: 0, last: 0 }; CUTS],
    };

    /// The bits of `k` that its bucket is read from.
    #[inline(always)]
    pub(crate) fn bits<T: Key>(&self, k: T) -> u64 {
        k.high(if T::BYTES > size_of::<u64>() { self.base } else { 0 })
    }

    /// The cell of the key whose `bits` are these.
    #[inline(always)]
    pub(crate) fn cell(&self, bits: u64) -> usize {
        (bits.saturating_sub(self.lo) >> self.shift).min(CELLS as u64 - 1) as usize
    }

    /// Its bucket: the cell's, and the place of the key in the cell's cut (0 in a cell
    /// left whole: no branch on it).
    #[inline(always)]
    pub(crate) fn bucket(&self, bits: u64) -> usize {
        let (bucket, cut) = self.cells[self.cell(bits)];
        let cut = &self.cuts[cut as usize % CUTS];
        let place = (bits.saturating_sub(cut.lo) >> cut.shift).min(u64::from(cut.last));
        bucket as usize + place as usize
    }
}

/// The table read when the digit is not evened (never used: its address only).
static WHOLE: Even = Even::WHOLE;

/// `scatter2l`'s `SHIFT` for a shift known at run time only.
const ANY: u32 = u32::MAX;

/// The lean mode's loop (`Lean`): two keys per step, both buckets' pointers
/// read before any store, the second taken from the first's new one when
/// they share a bucket; a pointer reaching the end of its buffer flushes it
/// (`flush_lean`). The digit's shift a constant (`SHIFT`), or `shift` when
/// that is `ANY` (a digit that is no byte of the key, `top`). With `COUNT`, the
/// top digit of the keys counted too (`Scatter::ahead`), the first and the
/// second key of a pair in histograms of their own: a run of equal keys then
/// does not wait on one counter. `WIDE`: the flushes by `flush_wide`
/// (`Slots::wide_lines`, buffers of whole lines). With `VALUES`, a key equal to
/// its bucket's value (`Scatter::count_values`) is counted and not kept: written
/// all the same, the pointer left where it is (no branch on it). With `EVEN`, the bucket
/// is that of an evened digit (`Scatter::even_by`).
#[inline(never)]
fn scatter2l<
    T: Key,
    G: Target<T>,
    const B: usize,
    const SHIFT: u32,
    const COUNT: bool,
    const WIDE: bool,
    const VALUES: bool,
    const EVEN: bool,
>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let shift = if SHIFT == ANY { shift } else { SHIFT };
    let Scatter { wc, lean, ahead, values, with_value, even, .. } = sc;
    // The table's address read once, as that of the values.
    let even: &Even = even.as_deref().unwrap_or(&WHOLE);
    let digit = |k: T| match EVEN {
        // Under `B` (`top::even`); the writes without bounds checks do not rely on it.
        true => even.bucket(even.bits(k)) & (B - 1),
        false => k.digit_of::<B>(shift),
    };
    let l = lean.as_mut().expect("gargantua: lean mode");
    let mut none = ([0; BUCKETS + 1], [0; BUCKETS + 1]);
    let (h0, h1) = match ahead {
        Some((_, lanes)) if COUNT => two_lanes(lanes),
        _ => (&mut none.0, &mut none.1),
    };
    let top = 8 * (T::BYTES as u32 - 1);
    let flush = |l: &mut Lean<T, B>, d: usize, slots: &mut Slots<'_, T>, tg: &mut G| {
        #[cfg(target_arch = "x86_64")]
        if WIDE {
            // SAFETY: chosen by `per_key` when `wide_lines` holds.
            return unsafe { flush_wide(wc, l, d, slots, tg) };
        }
        flush_lean(wc, l, d, slots, tg)
    };
    let full = wc.block - 1;
    // One key further, unless `k` is bucket d's value; whether the buffer is
    // full. From the offset `p` had and the step, not from the comparison, which
    // the compiler then turns into a branch, taken at random.
    // The table's address read once: the stores of keys could alias it.
    let values = values.as_deref().map_or(std::ptr::null(), |v| v.as_ptr());
    assert!(!VALUES || !values.is_null(), "gargantua: no values to count");
    let mut next = |p: *mut T, d: usize, k: T| {
        if !VALUES {
            let n = p.wrapping_add(1);
            return (n, n as usize & full == 0);
        }
        // SAFETY: the table of `B` values (not null, checked above), `d` below `B`.
        let kept = usize::from(k != unsafe { *values.add(d) });
        with_value[d] += 1 - kept;
        let step = kept * size_of::<T>();
        (p.wrapping_byte_add(step), (p as usize & full) + step > full)
    };
    let (pairs, rest) = input.as_chunks::<2>();
    for &[k0, k1] in pairs {
        let (d0, d1) = (digit(k0), digit(k1));
        if COUNT {
            h0[k0.digit(top)] += 1;
            h1[k1.digit(top)] += 1;
        }
        let (p0, p1) = (l.ptr[d0], l.ptr[d1]);
        // SAFETY (both stores): a pointer lies in its bucket's buffer, below
        // its end (a pointer reaching the end is reset by `flush_lean`), so
        // within `wc.buf` (`Scatter::lean`, `start`).
        unsafe { p0.write(k0) };
        let (mut n0, is_full) = next(p0, d0, k0);
        if is_full {
            n0 = flush(l, d0, slots, tg);
        }
        l.ptr[d0] = n0;
        let p1 = if d0 == d1 { n0 } else { p1 };
        unsafe { p1.write(k1) };
        let (mut n1, is_full) = next(p1, d1, k1);
        if is_full {
            n1 = flush(l, d1, slots, tg);
        }
        l.ptr[d1] = n1;
    }
    for &k in rest {
        let d = digit(k);
        if COUNT {
            h0[k.digit(top)] += 1;
        }
        let p = l.ptr[d];
        // SAFETY: as above.
        unsafe { p.write(k) };
        let (mut n, is_full) = next(p, d, k);
        if is_full {
            n = flush(l, d, slots, tg);
        }
        l.ptr[d] = n;
    }
}

/// Bucket `d`'s full buffer written out (its run ending at `run + W`), the
/// run advanced; returns the pointer to the buffer's start. The run's
/// destination is known (`Out::dst`) in all but the first run of a slot or
/// of a pass (`flush_first`): W keys copied, both advanced.
#[inline(never)]
fn flush_lean<T: Key, G: Target<T>, const B: usize>(
    wc: &Wc<T, B>,
    l: &mut Lean<T, B>,
    d: usize,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) -> *mut T {
    let out = l.out[d];
    if out.dst.is_null() {
        return flush_first(wc, l, d, slots, tg);
    }
    let w = 1usize << wc.w_log;
    let buffer = l.buffer(d, wc.block);
    // SAFETY: `buffer` holds the bucket's W keys (a full buffer); `dst` has
    // room for them in the bucket's slot, written by this thread only
    // (`Out::next`).
    unsafe { slots.put_run(out.dst, std::slice::from_raw_parts(buffer, w)) };
    l.out[d] = out.next(w, slots.slot_keys());
    buffer
}

/// `flush_lean` for whole lines, copied by 32-byte streaming stores without
/// a further call.
///
/// # Safety
/// The CPU has AVX2, the slots are on 64-byte lines (`Slots::wide_lines`)
/// and W keys are whole lines.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn flush_wide<T: Key, G: Target<T>, const B: usize>(
    wc: &Wc<T, B>,
    l: &mut Lean<T, B>,
    d: usize,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) -> *mut T {
    let out = l.out[d];
    if out.dst.is_null() {
        return flush_first(wc, l, d, slots, tg);
    }
    let w = 1usize << wc.w_log;
    let buffer = l.buffer(d, wc.block);
    // SAFETY: as `flush_lean`; `dst` is on a line (the slots are, and the
    // runs before it in the slot were whole lines), so is the buffer.
    unsafe { super::stream::copy_lines(buffer.cast(), out.dst.cast(), w * size_of::<T>()) };
    l.out[d] = out.next(w, slots.slot_keys());
    buffer
}

/// A full buffer whose destination is not known: asked to the target
/// (`Target::dest`), or the run written through `Wc::emit` (the target gives
/// none; the bucket's first run when it starts inside the run: the last pass).
#[cold]
#[inline(never)]
fn flush_first<T: Key, G: Target<T>, const B: usize>(
    wc: &Wc<T, B>,
    l: &mut Lean<T, B>,
    d: usize,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) -> *mut T {
    let w = 1usize << wc.w_log;
    let run = l.out[d].run;
    let buffer = l.buffer(d, wc.block);
    let dst = if run >= wc.off[d] { tg.dest(slots, d, run) } else { None };
    l.out[d] = match dst {
        Some(p) => {
            // SAFETY: `buffer` holds the bucket's W keys; `p` is position
            // `run` of the bucket in its slot (`dest`), W divides K and
            // `run`, so W keys from there stay in the slot, written by this
            // thread only (the slot was popped for it).
            unsafe { slots.put_run(p, std::slice::from_raw_parts(buffer, w)) };
            Out { dst: p, run }.next(w, slots.slot_keys())
        },
        None => {
            wc.emit(d, run + w, slots, tg);
            Out { dst: std::ptr::null_mut(), run: run + w }
        },
    };
    buffer
}

/// As `scatter2` without stagger, the digit's shift a constant (`SHIFT`, the
/// `shift` argument ignored): one loop per digit, an immediate shift.
#[cfg(any(test, feature = "ab"))]
#[inline(never)]
fn scatter2c<T: Key, G: Target<T>, const B: usize, const SHIFT: u32, const UNCHECKED: bool>(
    input: &[T],
    _shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    let (pairs, rest) = input.as_chunks::<2>();
    for &[k0, k1] in pairs {
        let (d0, d1) = (k0.digit_of::<B>(SHIFT), k1.digit_of::<B>(SHIFT));
        let (p0, p1) = (pos[d0], pos[d1]);
        let n0 = put::<T, G, B, false, UNCHECKED>(wc, w_log, d0, p0, k0, slots, tg);
        pos[d0] = n0;
        let p1 = if d0 == d1 { n0 } else { p1 };
        pos[d1] = put::<T, G, B, false, UNCHECKED>(wc, w_log, d1, p1, k1, slots, tg);
    }
    for &k in rest {
        let d = k.digit_of::<B>(SHIFT);
        pos[d] = put::<T, G, B, false, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// The per-key loop of `sc`'s mode on `input` at digit `shift`.
#[cfg(test)]
pub(crate) fn scatter<T: Key, G: Target<T>, const B: usize>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    sc.per_key::<G>(shift, slots)(input, shift, sc, slots, tg)
}

/// A run of one chain: its slots (all full but maybe the last) and its keys.
pub(crate) type Piece<'c> = (&'c [u32], usize);

/// The chains `chains` (`counts` keys each) as pieces, in order.
#[cfg(any(test, feature = "ab"))]
pub(crate) fn whole<'c>(chains: &'c [Vec<u32>], counts: &[usize]) -> Vec<Piece<'c>> {
    chains.iter().zip(counts).map(|(c, &n)| (c.as_slice(), n)).collect()
}

/// Keys counted at a time before they are scattered (`count_ahead`): a page,
/// within which the hardware prefetches, an eighth of the smallest L1 aimed
/// at.
const COUNT_BYTES: usize = 4096;

/// Reads the pieces of the previous pass's chains in order (each piece's
/// slots in order) through the per-key loop, each slot freed once read; if
/// `sc` prefetches, the next slot is requested at the pace of the reading
/// (`prefetch`).
pub(crate) fn read_chains<T: Key, G: Target<T>, const B: usize>(
    pieces: &[Piece<'_>],
    shift: u32,
    sc: &mut Scatter<T, B>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let k = slots.slot_keys();
    let per_key = sc.per_key::<G>(shift, slots);
    debug_assert!(pieces.iter().all(|&(c, n)| c.len() == n.div_ceil(k)));
    let mut seq = pieces
        .iter()
        .flat_map(|&(chain, count)| {
            chain.iter().enumerate().map(move |(i, &s)| (s, (count - i * k).min(k)))
        })
        .peekable();
    while let Some((s, len)) = seq.next() {
        // SAFETY: slot s holds `len` keys of the previous pass; it goes on
        // the free stack only after this scatter, and no target writes a
        // slot it did not pop, so nothing writes it while `input` lives.
        let input = unsafe { slots.input(s, len) };
        match seq.peek() {
            Some(&(next, _)) if sc.prefetch && sc.ahead.is_none() => {
                let mut ahead = slots.addr(next);
                for step in input.chunks(prefetch::STEP_BYTES / size_of::<T>()) {
                    prefetch::lines(ahead, size_of_val(step));
                    ahead = ahead.wrapping_add(prefetch::STEP_BYTES);
                    per_key(step, shift, sc, slots, tg);
                }
            },
            _ if sc.counts_apart() => {
                for step in input.chunks(COUNT_BYTES / size_of::<T>()) {
                    if let Some((digit, lanes)) = &mut sc.ahead {
                        count4(step, *digit, lanes);
                    }
                    per_key(step, shift, sc, slots, tg);
                }
            },
            _ => per_key(input, shift, sc, slots, tg),
        }
        slots.push(s);
    }
    if let Some((_, lanes)) = sc.ahead.take() {
        sc.counted = Some(fold(&lanes));
    }
}
