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

use super::digits::{Hist, Key, BUCKETS};
use super::prefetch;
use super::slots::Slots;
use crate::v2::cache::{line_bytes, page_bytes};

/// Where a pass writes its flushes.
pub(super) trait Target<T> {
    /// Writes `keys`, the positions from `start` of bucket `d`.
    fn write(&mut self, slots: &mut Slots<'_, T>, d: usize, start: usize, keys: &[T]);
}

/// The write-combining buffers.
pub(super) struct Wc<T> {
    /// W keys per bucket.
    pub(super) buf: Vec<T>,
    /// Each bucket's first position.
    off: Hist,
    /// Each bucket's rotation in its buffer, in keys (below W).
    pub(super) stag: Hist,
    /// log2 of W.
    w_log: u32,
}

/// The buffers, the buckets' write positions and the per-key loop to use.
pub(super) struct Scatter<T> {
    /// Each bucket's next position.
    pub(super) pos: Hist,
    pub(super) wc: Wc<T>,
    /// Two keys per step (`scatter2`), else one (`scatter1`).
    pair: bool,
    /// Whether the buffers are rotated (`stagger`), else all at 0.
    staggered: bool,
    /// Buffer writes without a bounds check (`put`).
    unchecked: bool,
    /// The next input slot's first lines requested near the end of each
    /// slot (`read_chains`, `prefetch`).
    prefetch: bool,
    /// The digit's shift as a constant of the per-key loop (one loop per
    /// digit, `scatter2c`): an immediate shift, one micro-op on every x86-64
    /// CPU, where a shift by a register count takes three on x86 without
    /// BMI2; pair mode without stagger only.
    const_shift: bool,
}

/// A per-key loop over one input slot.
type Loop<T, G> = fn(&[T], u32, &mut Scatter<T>, &mut Slots<'_, T>, &mut G);

impl<T: Key> Scatter<T> {
    /// Buffers of 2^`w_log` keys per bucket; two keys per step if `pair`;
    /// the buffers rotated by `stagger` (this machine's line and page) if
    /// `staggered`; bounds checks on the buffer writes.
    pub(super) fn new(w_log: u32, pair: bool, staggered: bool) -> Self {
        let buf = vec![T::default(); BUCKETS << w_log];
        let wc_bytes = size_of::<T>() << w_log;
        let stag = if staggered {
            stagger(wc_bytes, line_bytes(), page_bytes(), size_of::<T>())
        } else {
            [0; BUCKETS]
        };
        let wc = Wc { buf, off: [0; BUCKETS], stag, w_log };
        let (unchecked, prefetch, const_shift) = (false, false, false);
        Self { pos: [0; BUCKETS], wc, pair, staggered, unchecked, prefetch, const_shift }
    }

    /// The buffer writes of the per-key loop without bounds checks.
    pub(super) fn unchecked(mut self) -> Self {
        self.unchecked = true;
        self
    }

    /// The next input slot requested near the end of each slot.
    pub(super) fn prefetching(mut self) -> Self {
        self.prefetch = true;
        self
    }

    /// The digit's shift a constant of the per-key loop (pair mode without
    /// stagger; otherwise no effect).
    pub(super) fn const_shift(mut self) -> Self {
        self.const_shift = true;
        self
    }

    /// Starts a pass whose buckets begin at `off`.
    pub(super) fn start(&mut self, off: &Hist) {
        self.wc.off = *off;
        self.pos = *off;
    }

    /// Flushes the buffers holding keys at the end of a pass.
    pub(super) fn drain<G: Target<T>>(&self, slots: &mut Slots<'_, T>, tg: &mut G) {
        let mask = (1 << self.wc.w_log) - 1;
        for d in 0..BUCKETS {
            let end = self.pos[d];
            if end > self.wc.off[d] && end & mask != 0 {
                self.wc.emit(d, end, slots, tg);
            }
        }
        slots.fence();
    }

    /// The per-key loop of this scatter's mode for the digit at `shift`.
    fn per_key<G: Target<T>>(&self, shift: u32) -> Loop<T, G> {
        if self.const_shift && self.pair && !self.staggered {
            return match (shift, self.unchecked) {
                (0, false) => scatter2c::<T, G, 0, false>,
                (8, false) => scatter2c::<T, G, 8, false>,
                (16, false) => scatter2c::<T, G, 16, false>,
                (24, false) => scatter2c::<T, G, 24, false>,
                (32, false) => scatter2c::<T, G, 32, false>,
                (40, false) => scatter2c::<T, G, 40, false>,
                (48, false) => scatter2c::<T, G, 48, false>,
                (56, false) => scatter2c::<T, G, 56, false>,
                (0, true) => scatter2c::<T, G, 0, true>,
                (8, true) => scatter2c::<T, G, 8, true>,
                (16, true) => scatter2c::<T, G, 16, true>,
                (24, true) => scatter2c::<T, G, 24, true>,
                (32, true) => scatter2c::<T, G, 32, true>,
                (40, true) => scatter2c::<T, G, 40, true>,
                (48, true) => scatter2c::<T, G, 48, true>,
                (56, true) => scatter2c::<T, G, 56, true>,
                _ => panic!("gargantua: shift {}", shift),
            };
        }
        match (self.pair, self.staggered, self.unchecked) {
            (false, false, false) => scatter1::<T, G, false, false>,
            (false, true, false) => scatter1::<T, G, true, false>,
            (true, false, false) => scatter2::<T, G, false, false>,
            (true, true, false) => scatter2::<T, G, true, false>,
            (false, false, true) => scatter1::<T, G, false, true>,
            (false, true, true) => scatter1::<T, G, true, true>,
            (true, false, true) => scatter2::<T, G, false, true>,
            (true, true, true) => scatter2::<T, G, true, true>,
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
pub(super) fn stagger(wc_bytes: usize, line: usize, way: usize, key_bytes: usize) -> Hist {
    let group = (way / wc_bytes).max(1);
    let mut stag = [0; BUCKETS];
    for (i, s) in stag.iter_mut().enumerate() {
        *s = (i / group * line) % wc_bytes / key_bytes;
    }
    let mut x = STAGGER_SEED;
    for i in (1..BUCKETS).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        stag.swap(i, (x % (i as u64 + 1)) as usize);
    }
    stag
}

impl<T: Copy> Wc<T> {
    /// Writes bucket `d`'s buffered run ending at position `end` (exclusive):
    /// one piece, or two when the run wraps around the buffer's end.
    #[inline(never)]
    pub(super) fn emit<G: Target<T>>(&self, d: usize, end: usize, slots: &mut Slots<'_, T>,
                                     tg: &mut G) {
        let w = 1 << self.w_log;
        let run = (end - 1) & !(w - 1);
        let start = run.max(self.off[d]);
        let base = d << self.w_log;
        let at = (start + self.stag[d]) & (w - 1);
        let len = end - start;
        let first = len.min(w - at);
        tg.write(slots, d, start, &self.buf[base + at..base + at + first]);
        if first < len {
            tg.write(slots, d, start + first, &self.buf[base..base + len - first]);
        }
    }
}

/// Key `k` to position `p` of bucket `d` (rotated if `STAG`; no bounds
/// check if `UNCHECKED`), the buffer flushed if it reaches a W boundary;
/// returns the next position.
#[inline(always)]
fn put<T: Key, G: Target<T>, const STAG: bool, const UNCHECKED: bool>(
    wc: &mut Wc<T>,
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
        debug_assert!(d < BUCKETS && i < wc.buf.len());
        // SAFETY: d is a digit (below BUCKETS, `Key::digit`) and at & mask
        // below W, so i < BUCKETS W, the buffer's length (`Scatter::new`).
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
#[inline(never)]
fn scatter1<T: Key, G: Target<T>, const STAG: bool, const UNCHECKED: bool>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    for &k in input {
        let d = k.digit(shift);
        pos[d] = put::<T, G, STAG, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// Two keys per step: both digits and both positions read before any write,
/// the second key's position taken from the first's new one when they share
/// a bucket (a select, no reload of a position just stored); an odd last
/// key alone.
#[inline(never)]
fn scatter2<T: Key, G: Target<T>, const STAG: bool, const UNCHECKED: bool>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    let (pairs, rest) = input.as_chunks::<2>();
    for &[k0, k1] in pairs {
        let (d0, d1) = (k0.digit(shift), k1.digit(shift));
        let (p0, p1) = (pos[d0], pos[d1]);
        let n0 = put::<T, G, STAG, UNCHECKED>(wc, w_log, d0, p0, k0, slots, tg);
        pos[d0] = n0;
        let p1 = if d0 == d1 { n0 } else { p1 };
        pos[d1] = put::<T, G, STAG, UNCHECKED>(wc, w_log, d1, p1, k1, slots, tg);
    }
    for &k in rest {
        let d = k.digit(shift);
        pos[d] = put::<T, G, STAG, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// As `scatter2` without stagger, the digit's shift a constant (`SHIFT`, the
/// `shift` argument ignored): one loop per digit, an immediate shift.
#[inline(never)]
fn scatter2c<T: Key, G: Target<T>, const SHIFT: u32, const UNCHECKED: bool>(
    input: &[T],
    _shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let Scatter { pos, wc, .. } = sc;
    let w_log = wc.w_log;
    let (pairs, rest) = input.as_chunks::<2>();
    for &[k0, k1] in pairs {
        let (d0, d1) = (k0.digit(SHIFT), k1.digit(SHIFT));
        let (p0, p1) = (pos[d0], pos[d1]);
        let n0 = put::<T, G, false, UNCHECKED>(wc, w_log, d0, p0, k0, slots, tg);
        pos[d0] = n0;
        let p1 = if d0 == d1 { n0 } else { p1 };
        pos[d1] = put::<T, G, false, UNCHECKED>(wc, w_log, d1, p1, k1, slots, tg);
    }
    for &k in rest {
        let d = k.digit(SHIFT);
        pos[d] = put::<T, G, false, UNCHECKED>(wc, w_log, d, pos[d], k, slots, tg);
    }
}

/// The per-key loop of `sc`'s mode on `input` at digit `shift`.
#[cfg(test)]
pub(super) fn scatter<T: Key, G: Target<T>>(
    input: &[T],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    sc.per_key::<G>(shift)(input, shift, sc, slots, tg)
}

/// A run of one chain: its slots (all full but maybe the last) and its keys.
pub(super) type Piece<'c> = (&'c [u32], usize);

/// The chains `chains` (`counts` keys each) as pieces, in order.
pub(super) fn whole<'c>(chains: &'c [Vec<u32>], counts: &[usize]) -> Vec<Piece<'c>> {
    chains.iter().zip(counts).map(|(c, &n)| (c.as_slice(), n)).collect()
}

/// Reads the pieces of the previous pass's chains in order (each piece's
/// slots in order) through the per-key loop, each slot freed once read; if
/// `sc` prefetches, the next slot's first lines are requested before the
/// last eighth of each slot (`prefetch`).
pub(super) fn read_chains<T: Key, G: Target<T>>(
    pieces: &[Piece<'_>],
    shift: u32,
    sc: &mut Scatter<T>,
    slots: &mut Slots<'_, T>,
    tg: &mut G,
) {
    let k = slots.slot_keys();
    let per_key = sc.per_key::<G>(shift);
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
            Some(&(next, _)) if sc.prefetch => {
                let (head, tail) = input.split_at(prefetch::split_at(len));
                per_key(head, shift, sc, slots, tg);
                prefetch::lines(slots.addr(next), prefetch::PREFETCH_BYTES);
                per_key(tail, shift, sc, slots, tg);
            }
            _ => per_key(input, shift, sc, slots, tg),
        }
        slots.push(s);
    }
}
