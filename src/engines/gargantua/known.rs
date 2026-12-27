//! The sort of a gathered bucket's groups when their keys are known to be
//! equal from a bit up (`Config::known`): no detector, no sample, no bounds;
//! two passes on the bits right under it, as many as tell most keys apart
//! (the diverting mode's prefix, at the group's scale), then its finish.
//! Keys in tight groups, equal on the passes' bits too, are seen on the counts
//! and on a sample, before any key moves, as are keys whose bits there do not
//! vary: a third pass sorts the bits left when one digit holds them; else the
//! bits that vary are read and the digits placed on them, those of keys made of
//! fields (`Passes::place`); else the finish, `tight` or the crate's sort do it.

use super::digits::Key;
use super::finish::{insertion_within, INSERTION_BUDGET};
use super::pairs;
use super::tight::{sort_tight, Sample};
use crate::cache::crowded;
use crate::engines::STAGING_LINE;

/// Passes over a group: two, so that the keys come back where they were.
pub(super) const PASSES: u32 = 2;

/// Widest digit: 2^11 counters of 4 bytes, an L1 half full on x86 (the
/// crate's LSD's wide digits). The groups aimed at (`gather::SPLIT_BYTES`: 2^14 keys
/// of 4 bytes) need 9 bits per pass.
pub(super) const MAX_WIDTH: u32 = 11;

/// The counters of both digits.
pub(super) type Heads = [[u32; 1 << MAX_WIDTH]; PASSES as usize];

/// Bits of prefix beyond log2(n): 1 key in 64 then follows a larger one of
/// its group (uniform keys), so most blocks of 16 keys pass the finish's
/// order check at once. Two more than for the passes over the whole array:
/// a digit one bit wider costs a group in cache nothing.
const PREFIX_EXTRA: u32 = 5;

/// What a thread keeps from one group to the next: the passes' buffer, and
/// their counters and sample, of which a group clears what it uses (all of them
/// cost a group of 300 keys a third of its sort).
pub(super) struct Scratch<T> {
    pub(super) buf: Vec<T>,
    pub(super) counted: Box<Counted<T>>,
}

impl<T: Key> Scratch<T> {
    pub(super) fn new() -> Self {
        let counted = Counted {
            heads: [[0; 1 << MAX_WIDTH]; PASSES as usize],
            under: [0; 1 << MAX_WIDTH],
            sample: Sample::new(0),
            stage: Stage::new(),
        };
        Self { buf: Vec::new(), counted: Box::new(counted) }
    }
}

/// What the read of a group fills.
pub(super) struct Counted<T> {
    heads: Heads,
    /// The counters of the third digit (`Passes::third`).
    under: [u32; 1 << MAX_WIDTH],
    sample: Sample<T>,
    /// The lines of a pass whose write streams crowd (`crowds`).
    stage: Stage<T>,
}

/// What comes after the count of a group (`Passes::way`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Way {
    /// `Passes::sort`.
    Sort,
    /// The digits hold bits that hardly vary or miss those that do: to be placed again
    /// once the bits that vary are read (`Passes::place`).
    Look,
    /// By the crate's sort.
    Crate,
}

/// A digit: its shift and its width, 0 when there is none.
type Digit = (u32, u32);

/// The bits of a digit.
fn bits_of((shift, w): Digit) -> u64 { ((1 << w) - 1) << shift }

/// The keys equal on the two digits, on average, from which a third pass costs
/// less than the finish: 1M to 5M u32 keys whose groups hold 4 to 8 (64 values of
/// the high half) take x0.53 to x0.72 of the finish's time with it, and the same
/// with 2 here, x0.75 to x0.9 with 8 (Snapdragon X).
const GROUP: f64 = 4.0;

/// The two digits sorted for a group of `n` keys equal from bit `below` up:
/// the lower one's shift, the lower one's and the upper one's widths. Every
/// bit below when two digits hold them (no finish then).
pub(super) fn layout(n: usize, below: u32) -> (u32, u32, u32) {
    let most = PASSES * MAX_WIDTH;
    let bits = if below <= most { below } else { prefix_bits(n).min(most) };
    (below - bits, bits / 2, bits - bits / 2)
}

/// The bits of prefix that tell most of `n` keys apart.
fn prefix_bits(n: usize) -> u32 { n.next_power_of_two().trailing_zeros() + PREFIX_EXTRA }

/// The bits that do not vary, among those of the two digits, from which the digits
/// are placed again: with two fewer, a group of equal digits is four times larger.
const HOLES: u32 = 2;

/// The digit from the highest of `bits` down, `most` bits wide or fewer: it ends on
/// a bit of `bits` too. None left: a width of 0.
pub(super) fn highest(bits: u64, most: u32) -> Digit {
    let top = u64::BITS - bits.leading_zeros();
    let within = bits & !((1u64 << top.saturating_sub(most)) - 1);
    if within == 0 {
        (0, 0)
    } else {
        (within.trailing_zeros(), top - within.trailing_zeros())
    }
}

/// The passes over one group of keys, given in pieces for the counts and the
/// first pass (a gathered bucket is read straight from its slots): two, or three
/// when that spares the finish or the crate's sort.
pub(super) struct Passes<'c, T> {
    n: usize,
    /// The lowest of the 64 bits whose variation is read (`varying`): under it the finish
    /// compares the keys.
    base: u32,
    /// The digits, the lowest first; the first one of width 0 for two passes.
    digits: [Digit; 3],
    /// Whether bits under the digits may vary: the finish follows.
    rest: bool,
    /// Whether the sample shows groups too tight for the finish.
    crowded: bool,
    /// Whether one of the two digits counted first has a single value.
    flat: bool,
    counted: &'c mut Counted<T>,
}

impl<'c, T: Key> Passes<'c, T> {
    /// For `n` keys equal from bit `below` up; `None`: better left to the
    /// crate's sort.
    pub(super) fn new(n: usize, below: u32, counted: &'c mut Counted<T>) -> Option<Self> {
        let (low, w0, w1) = layout(n, below);
        if n <= T::small_max() || w0 == 0 || n > u32::MAX as usize {
            return None;
        }
        counted.sample.restart(n);
        let digits = [(0, 0), (low, w0), (low + w0, w1)];
        let base = below.saturating_sub(u64::BITS);
        let mut passes =
            Self { n, base, digits, rest: low > 0, crowded: false, flat: false, counted };
        passes.clear();
        Some(passes)
    }

    /// The counters of the two upper digits, at 0.
    fn clear(&mut self) {
        for (h, (_, w)) in self.counted.heads.iter_mut().zip(&self.digits[1..]) {
            h[..1 << *w].fill(0);
        }
    }

    /// Counts the keys of `piece`, the two upper digits in one read.
    pub(super) fn count(&mut self, piece: &[T]) {
        self.recount(piece);
        if self.rest {
            self.counted.sample.take(piece);
        }
    }

    /// `count` once the digits are placed: the sample is there.
    pub(super) fn recount(&mut self, piece: &[T]) {
        count_two(piece, self.digits[1], self.digits[2], &mut self.counted.heads);
    }

    /// Once every key is counted: what comes next. A third digit is added if it holds
    /// the bits left and pays.
    pub(super) fn way(&mut self) -> Way {
        let n = self.n as u64;
        let [_, (low, w0), (_, w1)] = self.digits;
        let Counted { heads: [h0, h1], sample, .. } = &mut *self.counted;
        let (s0, s1) = (squares(&h0[..1 << w0]), squares(&h1[..1 << w1]));
        self.flat = s0 == n * n || s1 == n * n;
        let mut tight = false;
        if self.rest && !self.flat {
            let near = sample.near(low);
            self.crowded = near.crowded();
            // Equal keys cost the finish nothing.
            let grouped = grouped(self.n, &[s0, s1]) >= GROUP;
            tight = near.differ >= near.equal && (near.differ > 0 || grouped);
        }
        if !self.flat && !tight {
            return Way::Sort;
        }
        if low > MAX_WIDTH {
            return Way::Look;
        }
        (self.digits[0], self.rest) = ((0, low), false);
        Way::Sort
    }

    /// The bits, from `base` up, in which the keys that `read` hands out differ; `base`
    /// brought down to 64 bits under the first of these when they are too few to tell the
    /// keys apart.
    pub(super) fn varying(&mut self, mut read: impl FnMut(&mut dyn FnMut(&[T]))) -> u64 {
        loop {
            let bits = varying(&mut read, self.base);
            let down = bits.leading_zeros().min(self.base);
            if down == 0 || bits.count_ones() >= prefix_bits(self.n) {
                return bits;
            }
            self.base -= down;
        }
    }

    /// `Way::Look`, `varying` the bits in which the keys differ: places the digits on
    /// them, to be counted again (`true`), unless those counted hold few others
    /// or the sample's keys would still be in groups (a few values far apart make
    /// many bits vary).
    pub(super) fn place(&mut self, varying: u64) -> bool {
        let before = (self.digits, self.rest);
        // The bits of a digit that do not vary, those over the 64 read too.
        let holes = |(shift, w): Digit| {
            let read = varying.checked_shr(shift - self.base).unwrap_or(0);
            w - (read & bits_of((0, w))).count_ones()
        };
        if holes(self.digits[1]) + holes(self.digits[2]) < HOLES {
            return false;
        }
        // Two digits without holes tell the keys apart, no wider.
        let most = MAX_WIDTH.min(prefix_bits(self.n).div_ceil(PASSES));
        let mut left = varying;
        for i in [2, 1, 0] {
            // Two digits that tell the keys apart are enough.
            let enough = (varying & !left).count_ones() >= prefix_bits(self.n);
            let (shift, w) = if i == 0 && enough { (0, 0) } else { highest(left, most) };
            left &= !bits_of((shift, w));
            self.digits[i] = (self.base + shift, w);
        }
        self.rest = left > 0 || self.base > 0;
        if self.rest {
            let near = self.counted.sample.near(self.low());
            if near.differ > near.equal {
                (self.digits, self.rest) = before;
                return false;
            }
            self.crowded = false;
        }
        self.clear();
        true
    }

    /// `Way::Look` when the digits stay where they are.
    pub(super) fn unplaced(&self) -> Way {
        if self.flat {
            Way::Crate
        } else {
            Way::Sort
        }
    }

    /// Once the digits placed are counted, all of them: whether they leave the keys in
    /// groups still, better left to the crate's sort than to the finish.
    pub(super) fn placed(&self) -> Way {
        let Counted { heads: [h0, h1], under, .. } = &*self.counted;
        let of = |h: &[u32], (_, w): Digit| squares(&h[..1 << w]);
        let [d0, d1, d2] = self.digits;
        let mut sums = [of(h0, d1), of(h1, d2), (self.n as u64).saturating_mul(self.n as u64)];
        if self.third() {
            sums[2] = of(under, d0);
        }
        if self.rest && grouped(self.n, &sums) >= GROUP {
            Way::Crate
        } else {
            Way::Sort
        }
    }

    /// The lowest bit of the digits.
    fn low(&self) -> u32 {
        let [under, lower, _] = self.digits;
        if under.1 > 0 {
            under.0
        } else {
            lower.0
        }
    }

    /// Whether there is a third digit, to be counted (`count_under`).
    pub(super) fn third(&self) -> bool { self.digits[0].1 > 0 }

    /// Counts the third digit in the group that `read` hands out.
    pub(super) fn count_under(&mut self, read: impl FnOnce(&mut dyn FnMut(&[T]))) {
        let (digit, under) = (self.digits[0], &mut self.counted.under);
        under[..1 << digit.1].fill(0);
        read(&mut |piece| count_one(piece, digit, under));
    }

    /// The group that `read` hands out sorted into `out`: a pass for each digit
    /// that varies, the first one from the pieces, then the finish if bits are
    /// left.
    pub(super) fn sort(
        &mut self,
        read: impl FnOnce(&mut dyn FnMut(&[T])),
        buf: &mut [T],
        out: &mut [T],
    ) {
        let (n, [d0, d1, d2]) = (self.n, self.digits);
        let Counted { heads: [h0, h1], under, stage, .. } = &mut *self.counted;
        let mut digits = [(d0, under), (d1, h0), (d2, h1)];
        // Those that vary, the others last; no allocation for a small group.
        let mut passes = 0;
        for i in 0..digits.len() {
            let ((_, w), h) = &mut digits[i];
            if *w > 0 && starts(&mut h[..1 << *w], n) {
                digits.swap(passes, i);
                passes += 1;
            }
        }
        {
            // The last pass writes `out`.
            let (mut to, mut other) =
                if passes % 2 == 0 { (&mut *buf, &mut *out) } else { (&mut *out, &mut *buf) };
            match digits[..passes].split_first_mut() {
                None => copy(read, other),
                Some((&mut (digit, ref mut h), next)) => {
                    if staged::<T>() && crowds::<T>(&h[..1 << digit.1], n) {
                        stage.begin(&h[..1 << digit.1]);
                        read(&mut |piece| stage.put(piece, to, digit, h));
                        stage.end(to, digit, h);
                    } else {
                        read(&mut |piece| scatter(piece, to, digit, h));
                    }
                    for (digit, h) in next {
                        std::mem::swap(&mut to, &mut other);
                        if staged::<T>() && crowds::<T>(&h[..1 << digit.1], n) {
                            stage.begin(&h[..1 << digit.1]);
                            stage.put(other, to, *digit, h);
                            stage.end(to, *digit, h);
                        } else {
                            scatter(other, to, *digit, h);
                        }
                    }
                },
            }
        }
        if self.rest {
            self.finish(buf, out);
        }
    }

    /// The finish: `keys`, sorted on their bits from the digits' lowest up, sorted.
    fn finish(&mut self, buf: &mut [T], keys: &mut [T]) {
        if !self.crowded {
            pairs::settle(keys);
            if insertion_within(keys, INSERTION_BUDGET * keys.len()) {
                return;
            }
        }
        let low = self.low();
        sort_tight(keys, buf, low, &mut self.counted.heads);
    }
}

/// The keys that share their digits with a key, on average, if the digits were
/// independent: `sums`, the `squares` of each one's counts, of `n` keys.
fn grouped(n: usize, sums: &[u64]) -> f64 {
    let n = n as f64;
    sums.iter().fold(n, |keys, &s| keys * (s as f64 / n / n))
}

/// The sum of the squares of the counts `h`: n^2 when one value holds all n keys.
#[inline(never)]
fn squares(h: &[u32]) -> u64 { h.iter().map(|&c| c as u64 * c as u64).sum() }

/// The pieces that `read` hands out, one after the other in `out`.
pub(super) fn copy<T: Key>(read: impl FnOnce(&mut dyn FnMut(&[T])), out: &mut [T]) {
    let mut at = 0;
    read(&mut |piece| {
        out[at..at + piece.len()].copy_from_slice(piece);
        at += piece.len();
    });
}

/// The first `n` keys of `scratch`, grown when needed.
pub(super) fn room<T: Key>(scratch: &mut Vec<T>, n: usize) -> &mut [T] {
    if scratch.len() < n {
        scratch.resize(n, T::default());
    }
    &mut scratch[..n]
}

/// The mask of a digit of `w` bits, `MAX_WIDTH` at most for the compiler too:
/// an index it is applied to is in the counters, with no other mask nor
/// check per key.
#[inline(always)]
fn mask(w: u32) -> usize { ((1 << w) - 1) & ((1 << MAX_WIDTH) - 1) }

/// Counts both digits in one read, four keys per step.
#[inline(never)]
pub(super) fn count_two<T: Key>(keys: &[T], (low, w0): Digit, (up, w1): Digit, h: &mut Heads) {
    let (m0, m1) = (mask(w0), mask(w1));
    let [h0, h1] = h;
    let mut add = |k: T| {
        h0[k.high(low) as usize & m0] += 1;
        h1[k.high(up) as usize & m1] += 1;
    };
    let (fours, rest) = keys.as_chunks::<4>();
    for &[a, b, c, d] in fours {
        add(a);
        add(b);
        add(c);
        add(d);
    }
    rest.iter().for_each(|&k| add(k));
}

/// Counts to start positions; false (`h` then meaningless) when one value
/// holds all the `n` keys.
pub(super) fn starts(h: &mut [u32], n: usize) -> bool {
    let mut sum = 0;
    for c in h.iter_mut() {
        if *c as usize == n {
            return false;
        }
        sum += std::mem::replace(c, sum);
    }
    true
}

/// Counts one digit of the keys, added to `h`.
#[inline(never)]
fn count_one<T: Key>(keys: &[T], (shift, w): Digit, h: &mut [u32; 1 << MAX_WIDTH]) {
    keys.iter().for_each(|k| h[k.high(shift) as usize & mask(w)] += 1);
}

/// The bits, 64 of them from `base` up, in which the keys that `read` hands out differ.
pub(super) fn varying<T: Key>(read: impl FnOnce(&mut dyn FnMut(&[T])), base: u32) -> u64 {
    let (mut first, mut bits) = (None, 0);
    read(&mut |piece| {
        let Some(&k) = piece.first() else { return };
        bits |= differ(piece, first.get_or_insert(k).high(base), base);
    });
    bits
}

/// The bits from `base` up in which some of `keys` differ from `first`.
#[inline(never)]
fn differ<T: Key>(keys: &[T], first: u64, base: u32) -> u64 {
    keys.iter().fold(0, |bits, k| bits | (k.high(base) ^ first))
}

/// One pass over the keys of `src`: each to its digit's head in `dst`; four
/// keys read, then written in order.
#[inline(never)]
pub(super) fn scatter<T: Key>(
    src: &[T],
    dst: &mut [T],
    (shift, w): Digit,
    h: &mut [u32; 1 << MAX_WIDTH],
) {
    let m = mask(w);
    let mut put = |k: T, d: usize| {
        let head = &mut h[d & m];
        dst[*head as usize] = k;
        *head += 1;
    };
    let (fours, rest) = src.as_chunks::<4>();
    for &[a, b, c, d] in fours {
        let i = [a, b, c, d].map(|k| k.high(shift) as usize);
        put(a, i[0]);
        put(b, i[1]);
        put(c, i[2]);
        put(d, i[3]);
    }
    rest.iter().for_each(|&k| put(k, k.high(shift) as usize));
}

/// Whether a pass whose write streams crowd (`crowds`) goes through staging lines
/// (`Stage`): on x86-64, for keys of 8 bytes at most. On a permutation of 0..n (10 and 30
/// million 32 and 64-bit keys), whose groups hold every value of the passes' digits once,
/// the staged passes take 0.62 to 0.80 of the time on 4 and 8 threads, 0.86 to 0.94 on 16,
/// and change nothing on the other keys (Core Ultra 185H). Keys of 16 bytes are 1.17 to
/// 1.25 slower staged on the same CPU, and 32 and 64-bit keys 1.08 to 1.14 slower on an
/// Apple M2: left to the plain passes.
#[inline]
pub(super) fn staged<T>() -> bool {
    cfg!(target_arch = "x86_64") && size_of::<T>() <= size_of::<u64>()
}

/// The most bytes of staging lines: the smallest L1 of the CPUs aimed at (32 KiB, x86
/// before Ice Lake), so that the lines stay in it whatever the digit.
pub(super) const STAGE_BYTES: usize = 32 << 10;

/// Keys of a staging line.
pub(super) const fn line_keys<T>() -> usize { STAGING_LINE / size_of::<T>() }

/// Whether the write streams of a pass over `n` keys, from the starts `heads` of its
/// digit's values, evict each other from the L1 (`cache::crowded`: many of them on one
/// line position of a page), and a pass through staging lines can spare that: keys that
/// are every value of a range once, or on a grid, fill each value of a digit alike, so
/// its streams start a power of two apart (64 000 keys of 16 bits, 256 streams 1 KiB
/// apart: 4 positions in a 4 KiB page for 64 streams each, and an L1 keeps 8 to 12).
/// Not when the keys fit in an L1 as they are, nor when the lines would not (`STAGE_BYTES`),
/// nor for keys of more than half a line.
pub(super) fn crowds<T: Key>(heads: &[u32], n: usize) -> bool {
    let size = size_of::<T>();
    let fits = line_keys::<T>() >= 2 && (STAGING_LINE / size) * size == STAGING_LINE;
    fits && heads.len() * STAGING_LINE <= STAGE_BYTES
        && n * size > STAGE_BYTES
        && crowded(heads.iter().enumerate().map(|(b, &start)| {
            let end = heads.get(b + 1).map_or(n, |&e| e as usize);
            (start as usize * size, (end - start as usize) * size)
        }))
}

/// A pass through staging lines: each value of the digit has a line of `line_keys`
/// keys, side by side, written to the destination when full, so that the destination's
/// lines need not stay in the L1 together (`crowds`). `begin`, `put` for each piece of
/// the keys, `end`.
pub(super) struct Stage<T> {
    lines: Vec<T>,
    /// Where each value's keys start.
    starts: Vec<u32>,
}

impl<T: Key> Stage<T> {
    pub(super) fn new() -> Self { Self { lines: Vec::new(), starts: Vec::new() } }

    /// For a pass from the starts `heads` of its digit's values.
    pub(super) fn begin(&mut self, heads: &[u32]) {
        self.starts.clear();
        self.starts.extend_from_slice(heads);
        if self.lines.len() < heads.len() * line_keys::<T>() {
            self.lines.resize(heads.len() * line_keys::<T>(), T::default());
        }
    }

    /// The keys of `src`, each to its value's line: a key bound to position p is at
    /// p modulo the line in it, and the line goes to `dst` once its last key is there
    /// (from the value's start at most).
    #[inline(never)]
    pub(super) fn put(
        &mut self,
        src: &[T],
        dst: &mut [T],
        (shift, w): Digit,
        h: &mut [u32; 1 << MAX_WIDTH],
    ) {
        let (m, wb) = (mask(w), line_keys::<T>());
        let (lines, starts) = (&mut self.lines[..(m + 1) * wb], &self.starts[..m + 1]);
        for &k in src {
            let b = k.high(shift) as usize & m;
            let p = h[b] as usize;
            h[b] += 1;
            let slot = p & (wb - 1);
            lines[b * wb + slot] = k;
            if slot == wb - 1 {
                let (line, start) = (p + 1 - wb, starts[b] as usize);
                if line >= start {
                    dst[line..line + wb].copy_from_slice(&lines[b * wb..b * wb + wb]);
                } else {
                    let first = b * wb + (start & (wb - 1));
                    dst[start..=p].copy_from_slice(&lines[first..(b + 1) * wb]);
                }
            }
        }
    }

    /// The keys left in the lines, to `dst`: `h`, the ends of the digit's values.
    pub(super) fn end(&mut self, dst: &mut [T], (_, w): Digit, h: &[u32; 1 << MAX_WIDTH]) {
        let wb = line_keys::<T>();
        for b in 0..1 << w {
            let end = h[b] as usize;
            let from = (end & !(wb - 1)).max(self.starts[b] as usize);
            if end > from {
                let line = &self.lines[b * wb..(b + 1) * wb];
                dst[from..end].copy_from_slice(&line[from & (wb - 1)..end & (wb - 1)]);
            }
        }
    }
}
