//! Keys in tight groups: many equal on the bits two passes sort (`known`),
//! different under them (ids or measures around a few thousand values). The
//! finish's insertion sort would be quadratic there: a sample taken during
//! the count sends such keys straight to `sort_tight`, and when the sample
//! misses them the insertion sort's budget does. A wrong guess costs time
//! only: `sort_tight` sorts any keys sorted on their prefix.

use super::digits::Key;
use super::known::{count_two, scatter, starts, Heads, MAX_WIDTH};

/// Keys of a sample at most: 2 KiB on the stack, what sqrt(n / 4) asks for
/// up to 2^18 keys, more than a part in cache holds.
const SAMPLE_MAX: usize = 256;

/// The pairs of unequal neighbours of a sorted sample that share their prefix
/// from which the keys are called crowded: what groups of 32 keys leave
/// (`Sample`), hardly fewer than two passes take. Uniform keys, 5 bits of prefix beyond log2(n),
/// leave 1 / 256 of a pair.
const PAIRS: usize = 4;

/// Keys taken at a regular step while they are counted: sqrt(n / 4) of them,
/// so that groups of g keys with the same prefix leave about g / 8 pairs of
/// neighbours in the sorted sample, whatever n.
pub(super) struct Sample {
    keys: [u64; SAMPLE_MAX],
    len: usize,
    step: usize,
    /// The next one's position in the next piece.
    next: usize,
}

impl Sample {
    /// For `n` keys.
    pub(super) fn new(n: usize) -> Self {
        let mut sample = Self { keys: [0; SAMPLE_MAX], len: 0, step: 1, next: 0 };
        sample.restart(n);
        sample
    }

    /// Emptied, for `n` other keys.
    pub(super) fn restart(&mut self, n: usize) {
        let size = (n / 4).isqrt().clamp(1, SAMPLE_MAX);
        self.step = n.div_ceil(size).max(1);
        (self.len, self.next) = (0, self.step / 2);
    }

    /// Takes its keys of `piece`, the next ones of the `n`.
    pub(super) fn take<T: Key>(&mut self, piece: &[T]) {
        while self.next < piece.len() {
            self.keys[self.len] = piece[self.next].high(0);
            self.len += 1;
            self.next += self.step;
        }
        self.next -= piece.len();
    }

    /// The pairs of neighbours of the sorted sample that share their bits from
    /// `low` up.
    pub(super) fn near(&mut self, low: u32) -> Near {
        let keys = &mut self.keys[..self.len];
        keys.sort_unstable();
        let same = || keys.windows(2).filter(|w| w[0] >> low == w[1] >> low);
        let equal = same().filter(|w| w[0] == w[1]).count();
        Near { differ: same().count() - equal, equal }
    }
}

/// Pairs of neighbours of a sample with one prefix (`Sample::near`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Near {
    /// Those that differ under it.
    pub(super) differ: usize,
    /// Those that are equal.
    pub(super) equal: usize,
}

impl Near {
    /// Whether many keys share their prefix without being equal.
    pub(super) fn crowded(self) -> bool { self.differ >= PAIRS }
}

/// Sorts `keys`, sorted on their bits from `low` up: each group equal there by
/// two passes on the bits its keys do not share when they pay (`two_tight`),
/// else by the crate's sort. `buf`: as many keys; `heads`: overwritten.
pub(super) fn sort_tight<T: Key>(keys: &mut [T], buf: &mut [T], low: u32, heads: &mut Heads) {
    let mut start = 0;
    while start < keys.len() {
        let prefix = keys[start].high(low);
        let same = keys[start..].iter().take_while(|k| k.high(low) == prefix).count();
        let group = &mut keys[start..start + same];
        start += same;
        if same > 1 && !two_tight(group, buf, heads) {
            T::leaf_sort(group);
        }
    }
}

/// Two passes over a group, on the bits its smallest and largest keys do not
/// share; false, nothing moved, when they do not pay: a small group, a digit
/// with more values than the group has keys (or than `MAX_WIDTH` holds), or
/// one with a single value.
pub(super) fn two_tight<T: Key>(group: &mut [T], buf: &mut [T], heads: &mut Heads) -> bool {
    let n = group.len();
    if n <= T::small_max() || n > u32::MAX as usize {
        return false;
    }
    let Some((lo, hi)) = T::extremes(group) else { return false };
    let bits = u64::BITS - (lo.high(0) ^ hi.high(0)).leading_zeros();
    let (w0, w1) = (bits / 2, bits - bits / 2);
    if w0 == 0 || w1 > MAX_WIDTH.min(n.ilog2()) {
        return false;
    }
    heads[0][..1 << w0].fill(0);
    heads[1][..1 << w1].fill(0);
    count_two(group, (0, w0), (w0, w1), heads);
    let [h0, h1] = heads;
    if !starts(&mut h0[..1 << w0], n) || !starts(&mut h1[..1 << w1], n) {
        return false;
    }
    scatter(group, &mut buf[..n], (0, w0), h0);
    scatter(&buf[..n], group, (w0, w1), h1);
    true
}
