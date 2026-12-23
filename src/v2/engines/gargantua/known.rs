//! The sort of a gathered bucket's groups when their keys are known to be
//! equal from a bit up (`Config::known`): no detector, no sample, no bounds;
//! two passes on the bits right under it, as many as tell most keys apart
//! (the diverting mode's prefix, at the group's scale), then its finish.
//! Keys whose bits there do not vary go to the crate's sort instead: seen on
//! the counts, before any key moves. Keys in tight groups, equal on the
//! passes' bits too: seen on a sample or by the finish, sorted by `tight`.

use super::digits::Key;
use super::finish::{insertion_within, INSERTION_BUDGET};
use super::pairs;
use super::tight::{sort_tight, Sample};

/// Passes over a group: two, so that the keys come back where they were.
const PASSES: u32 = 2;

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
    pub(super) counted: Box<Counted>,
}

impl<T> Scratch<T> {
    pub(super) fn new() -> Self {
        let counted = Counted { heads: [[0; 1 << MAX_WIDTH]; PASSES as usize],
                                sample: Sample::new(0) };
        Self { buf: Vec::new(), counted: Box::new(counted) }
    }
}

/// What the read of a group fills.
pub(super) struct Counted {
    heads: Heads,
    sample: Sample,
}

/// The two digits sorted for a group of `n` keys equal from bit `below` up:
/// the lower one's shift, the lower one's and the upper one's widths. Every
/// bit below when two digits hold them (no finish then).
pub(super) fn layout(n: usize, below: u32) -> (u32, u32, u32) {
    let need = n.next_power_of_two().trailing_zeros() + PREFIX_EXTRA;
    let most = PASSES * MAX_WIDTH;
    let bits = if below <= most { below } else { need.min(most) };
    (below - bits, bits / 2, bits - bits / 2)
}

/// The two passes over one group of keys, given in pieces for the count and
/// the first pass (a gathered bucket is read straight from its slots).
pub(super) struct TwoPasses<'c> {
    n: usize,
    low: u32,
    w0: u32,
    w1: u32,
    /// Whether the sample shows tight groups (`start`).
    crowded: bool,
    counted: &'c mut Counted,
}

impl<'c> TwoPasses<'c> {
    /// For `n` keys equal from bit `below` up; `None`: better left to the
    /// crate's sort.
    pub(super) fn new<T: Key>(n: usize, below: u32, counted: &'c mut Counted) -> Option<Self> {
        let (low, w0, w1) = layout(n, below);
        if n <= T::small_max() || w0 == 0 || n > u32::MAX as usize {
            return None;
        }
        counted.heads[0][..1 << w0].fill(0);
        counted.heads[1][..1 << w1].fill(0);
        counted.sample.restart(n);
        Some(Self { n, low, w0, w1, crowded: false, counted })
    }

    /// Counts the keys of `piece`, both digits in one read.
    pub(super) fn count<T: Key>(&mut self, piece: &[T]) {
        count_two(piece, self.low, self.w0, self.w1, &mut self.counted.heads);
        if self.low > 0 {
            self.counted.sample.take(piece);
        }
    }

    /// Once every key is counted: whether both digits vary (else the passes
    /// are not to be run).
    pub(super) fn start(&mut self) -> bool {
        self.crowded = self.low > 0 && self.counted.sample.crowded(self.low);
        let [h0, h1] = &mut self.counted.heads;
        starts(&mut h0[..1 << self.w0], self.n) && starts(&mut h1[..1 << self.w1], self.n)
    }

    /// The first pass over `piece`, the next keys of the group, into `buf`.
    pub(super) fn first<T: Key>(&mut self, piece: &[T], buf: &mut [T]) {
        scatter(piece, buf, self.low, self.w0, &mut self.counted.heads[0])
    }

    /// The second pass, `buf` to `keys`, and the finish: `keys` sorted.
    pub(super) fn second<T: Key>(&mut self, buf: &mut [T], keys: &mut [T]) {
        scatter(buf, keys, self.low + self.w0, self.w1, &mut self.counted.heads[1]);
        if self.low == 0 {
            return;
        }
        if !self.crowded {
            pairs::settle(keys);
            if insertion_within(keys, INSERTION_BUDGET * keys.len()) {
                return;
            }
        }
        sort_tight(keys, buf, self.low, &mut self.counted.heads);
    }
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
pub(super) fn count_two<T: Key>(keys: &[T], low: u32, w0: u32, w1: u32, h: &mut Heads) {
    let (m0, m1, up) = (mask(w0), mask(w1), low + w0);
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

/// One pass over the keys of `src`: each to its digit's head in `dst`; four
/// keys read, then written in order.
#[inline(never)]
pub(super) fn scatter<T: Key>(src: &[T], dst: &mut [T], shift: u32, w: u32,
                              h: &mut [u32; 1 << MAX_WIDTH]) {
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
