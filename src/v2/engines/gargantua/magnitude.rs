//! The split of keys over many orders of magnitude (log-uniform values, heavy
//! tails): on a byte of the key, or on the lowest digit that covers them, most
//! keys fall in the bucket of the small values, split again and again, 8 bits
//! at a time. Here the digit is the key as a small float: the place of its
//! first bit, then the few bits under it. The values still follow the keys'
//! order, each holds keys equal from a bit up (`Key::equal_from`), and
//! no value of the keys takes more than its share of one binade.
//!
//! No bet: a sample only chooses between two digits, both right on any keys.

use super::digits::{Key, BUCKETS};

/// A key split on its magnitude: `T` itself but for `Key::digit`.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(transparent)]
pub(crate) struct Magnitude<T>(T);

/// The digit of `key` of 2^`log` bits: the place of its first bit above the
/// `m` next ones (`m` = 8 - `log`, so that it stays under 256), then those.
/// Keys under 2^m are their own digit.
#[inline(always)]
pub(super) fn digit(key: u64, m: u32) -> usize {
    let down = 63 - (key | 1 << m).leading_zeros() - m;
    ((down << m) as usize) + (key >> down) as usize
}

/// The bit from which the keys of digit `d` are equal.
pub(super) fn equal_from(d: usize, m: u32) -> u32 { ((d >> m) as u32).saturating_sub(1) }

/// The slice as keys split on their magnitude.
pub(super) fn of<T>(keys: &mut [T]) -> &mut [Magnitude<T>] {
    // SAFETY: `Magnitude<T>` is a transparent `T`; same borrow.
    unsafe { &mut *(keys as *mut [T] as *mut [Magnitude<T>]) }
}

/// The keys back.
pub(super) fn plain<T>(keys: &mut [Magnitude<T>]) -> &mut [T] {
    // SAFETY: as `of`.
    unsafe { &mut *(keys as *mut [Magnitude<T>] as *mut [T]) }
}

/// Whether the digit of the magnitude is worth it for `t` threads: of the keys of
/// `sample` that the digit at `shift` leaves in buckets of more than `most` of
/// the `n` keys (one more pass over each), it saves that pass on an eighth of all
/// keys at least. Several threads also need buckets they can share out: it must
/// leave half of those keys or fewer. Keys at both ends of the range, of which it
/// splits one end only, gain 1.2 on one thread (Core Ultra 185H, Snapdragon X)
/// but lose as much on 16 (the Core Ultra).
pub(super) fn pays<T: Key>(sample: &[T], shift: u32, most: usize, n: usize, t: usize) -> bool {
    let left = |digit: &dyn Fn(T) -> usize| {
        let mut counts = [0usize; BUCKETS];
        sample.iter().for_each(|&k| counts[digit(k)] += 1);
        counts.iter().filter(|&&c| c * n > most * sample.len()).sum::<usize>()
    };
    let by_value = left(&|k| k.digit(shift));
    if 8 * by_value <= sample.len() {
        return false;
    }
    let by_magnitude = left(&|k| digit(k.high(0), T::MANTISSA));
    8 * by_magnitude + sample.len() < 8 * by_value && (t == 1 || 2 * by_magnitude <= by_value)
}

impl<T: Key<Plain = T>> Key for Magnitude<T> {
    const BYTES: usize = T::BYTES;
    const MANTISSA: u32 = T::MANTISSA;
    const MAGNITUDE: bool = true;
    type Plain = T;
    type Split = Self;
    fn plain(keys: &mut [Self]) -> &mut [T] { plain(keys) }
    fn split(keys: &mut [Self]) -> &mut [Self] { keys }
    #[inline(always)]
    fn digit(self, _: u32) -> usize { digit(self.0.high(0), T::MANTISSA) & (BUCKETS - 1) }
    #[inline(always)]
    fn high(self, shift: u32) -> u64 { self.0.high(shift) }
    #[inline(always)]
    fn from_bits(bits: u64) -> Self { Self(T::from_bits(bits)) }
    fn extremes(keys: &[Self]) -> Option<(Self, Self)> {
        let first = *keys.first()?;
        Some(keys.iter().fold((first, first), |(lo, hi), &k| (lo.min(k), hi.max(k))))
    }
    fn leaf_sort(keys: &mut [Self]) { T::leaf_sort(plain(keys)) }
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) {
        T::chain_with(plain(keys), &|keys| engine(of(keys)))
    }
    fn small_max() -> usize { T::small_max() }
    fn settle_blocks(keys: &mut [Self]) -> usize { T::settle_blocks(plain(keys)) }
}
