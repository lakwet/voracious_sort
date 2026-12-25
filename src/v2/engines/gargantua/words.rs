//! The keys of several 64-bit words: 128-bit integers, arrays of `u64` in lexicographic
//! order. They are split digit after digit from their first bits that differ as the others,
//! 64 bits of them read at a time (`Key::high`); what the passes in cache leave in disorder is
//! settled by comparing whole keys.

use super::digits::{key_impl, Key, BUCKETS};
use super::magnitude::{self, float_equal_from, signed_wide, unsigned_wide};
use crate::v2::engines::small::MERGE_MAX;
use crate::v2::pipelines::devour::devour_sort;

/// `N` words, the first one the most significant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub(crate) struct Words<const N: usize>(pub(super) [u64; N]);

impl<const N: usize> Default for Words<N> {
    fn default() -> Self { Self([0; N]) }
}

impl<const N: usize> Words<N> {
    /// The bits of the digit of the magnitude under the key's first one: up to four words,
    /// every digit under 256, or only the last one is not (four words).
    const UNDER_FIRST: u32 = 2u32.saturating_sub(N.next_power_of_two().trailing_zeros());

    /// Whether it is under `o`; two words without a branch.
    #[inline(always)]
    fn under(&self, o: &Self) -> bool {
        match (&self.0[..], &o.0[..]) {
            ([a, b], [c, d]) => pair(*a, *b) < pair(*c, *d),
            (a, b) => a < b,
        }
    }
}

/// Two words as one integer.
#[inline(always)]
fn pair(first: u64, second: u64) -> u128 { u128::from(first) << 64 | u128::from(second) }

impl<const N: usize> Ord for Words<N> {
    #[inline(always)]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.0.cmp(&o.0) }
}

impl<const N: usize> PartialOrd for Words<N> {
    #[inline(always)]
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) }
    #[inline(always)]
    fn lt(&self, o: &Self) -> bool { self.under(o) }
    #[inline(always)]
    fn le(&self, o: &Self) -> bool { !o.under(self) }
    #[inline(always)]
    fn gt(&self, o: &Self) -> bool { o.under(self) }
    #[inline(always)]
    fn ge(&self, o: &Self) -> bool { !self.under(o) }
}

/// The arrays as such keys.
pub(crate) fn of_arrays<const N: usize>(keys: &mut [[u64; N]]) -> &mut [Words<N>] {
    // SAFETY: a transparent array of the same type; same borrow.
    unsafe { &mut *(keys as *mut [[u64; N]] as *mut [Words<N>]) }
}

/// The steps before the engine: keys in order are left as they are.
fn chain<T: Key>(keys: &mut [T], engine: &dyn Fn(&mut [T])) {
    if !keys.is_sorted() {
        engine(keys)
    }
}

impl<const N: usize> Key for Words<N> {
    const BYTES: usize = size_of::<Self>();
    type Plain = Self;
    type Split = magnitude::Magnitude<Self>;
    fn plain(keys: &mut [Self]) -> &mut [Self] { keys }
    fn split(keys: &mut [Self]) -> &mut [Self::Split] { magnitude::of(keys) }
    #[inline(always)]
    fn digit(self, shift: u32) -> usize { self.high(shift) as usize & (BUCKETS - 1) }
    #[inline(always)]
    fn high(self, shift: u32) -> u64 {
        let (word, bit) = (N - 1 - (shift / 64) as usize, shift % 64);
        let before = if word > 0 { self.0[word - 1] } else { 0 };
        (pair(before, self.0[word]) >> bit) as u64
    }
    fn apart(self, o: Self) -> u32 {
        let differ = |i: &usize| self.0[*i] != o.0[*i];
        (0..N).find(differ).map_or(0, |i| {
            64 * (N - i) as u32 - (self.0[i] ^ o.0[i]).leading_zeros()
        })
    }
    fn with_low(self, bits: u64) -> Self {
        let mut words = self.0;
        words[N - 1] = bits;
        Self(words)
    }
    #[inline(always)]
    fn mixed(self) -> u64 { self.0.iter().fold(0, |mixed, &word| mix(mixed, word)) }
    /// As `magnitude::unsigned`; the last two digits of four words as one.
    #[inline(always)]
    fn magnitude(self, _: u32) -> usize {
        let m = Self::UNDER_FIRST;
        let word = (0..N - 1).find(|&i| self.0[i] > 0).unwrap_or(N - 1);
        let ones = self.0[word] | u64::from(word == N - 1) << m;
        let down = 64 * (N - word) as u32 - 1 - ones.leading_zeros() - m;
        (((down << m) as usize) + self.high(down) as usize).min(BUCKETS - 1)
    }
    fn equal_from(d: usize, _: u32) -> u32 {
        match Self::UNDER_FIRST {
            0 if d >= BUCKETS - 1 => u64::BITS * N as u32,
            m => float_equal_from(d, m),
        }
    }
    fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32> {
        // Over four words, more places of the first bit than digits.
        if N > 4 { None } else { magnitude::form(sample, shift, most, n, t) }
    }
    fn from_bits(bits: u64) -> Self { Self::default().with_low(bits) }
    #[inline(never)]
    fn extremes(keys: &[Self]) -> Option<(Self, Self)> {
        let first = *keys.first()?;
        Some(keys.iter().fold((first, first), |(lo, hi), &k| (lo.min(k), hi.max(k))))
    }
    fn leaf_sort(keys: &mut [Self]) { keys.sort_unstable() }
    #[cfg(feature = "voracious_multithread")]
    fn trial_leaf(keys: &mut [Self]) { sort_roller(keys) }
    fn small_max() -> usize { MERGE_MAX }
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) { chain(keys, engine) }
    fn settle_blocks(_: &mut [Self]) -> usize { 0 }
}

/// A word added to a hash: the words before it multiplied by an odd constant (the golden
/// ratio's bits), so that equal words do not cancel out.
#[inline(always)]
/// The first word from `word` on that varies among `keys`, and the bit from which it is
/// the same in all of them (those above the highest bit where its smallest and its
/// largest values differ); `None` when the keys are equal from `word` on.
pub(super) fn varying<const N: usize>(keys: &[Words<N>], word: usize) -> Option<(usize, u32)> {
    (word..N).find_map(|w| {
        let bounds = |(lo, hi): (u64, u64), k: &Words<N>| (lo.min(k.0[w]), hi.max(k.0[w]));
        let (lo, hi) = keys.iter().fold((u64::MAX, 0), bounds);
        (lo < hi).then(|| (w, u64::BITS - (lo ^ hi).leading_zeros()))
    })
}

/// The keys from which the split of `sort_roller` pays: its buckets then hold more keys
/// than the small sorts take (`MERGE_MAX`); under it they would each go to the standard
/// sort, which sorts the whole faster (pairs, Core Ultra 185H, one thread: the standard
/// sort ahead up to 15 000 keys, the split from 20 000).
#[cfg(feature = "voracious_multithread")]
const ROLL_MIN: usize = BUCKETS * MERGE_MAX;

/// The bytes of the largest bucket sorted in cache with a copy of it: both in the L2.
#[cfg(feature = "voracious_multithread")]
fn leaf_bytes() -> usize { crate::v2::cache::l2_bytes() / 2 }

/// Trial (`Config::by_word`): the rollercoaster, word by word. The keys are split in
/// place on the top byte of the first word that varies (`light::swap_by`); a bucket
/// still over the cache is split again, on the bits under it, then on the next word
/// when this one is the same in all its keys; a bucket in cache is sorted on the bits
/// left by the passes of the gathered buckets (`gather::sort_pieces`), through a copy.
/// The words after the first that varies are read only by the keys that share it.
#[cfg(feature = "voracious_multithread")]
pub(super) fn sort_roller<const N: usize>(keys: &mut [Words<N>]) {
    roll(keys, 0, &mut Vec::new(), &mut super::known::Scratch::new());
}

/// `sort_roller` on `keys`, equal on the words before `word`.
#[cfg(feature = "voracious_multithread")]
fn roll<const N: usize>(keys: &mut [Words<N>], word: usize, copy: &mut Vec<Words<N>>,
                        scratch: &mut super::known::Scratch<Words<N>>) {
    use super::gather::{sort_pieces, Below};
    use super::light::{count_by, swap_by};
    if keys.len() <= ROLL_MIN {
        return keys.sort_unstable();
    }
    let Some((word, top)) = varying(keys, word) else { return };
    let shift = top.saturating_sub(BUCKETS.trailing_zeros());
    let place = |k: &Words<N>| (k.0[word] >> shift) as usize & (BUCKETS - 1);
    let hist = count_by(keys, place);
    swap_by(keys, place, &hist);
    let mut start = 0;
    for count in hist {
        let bucket = &mut keys[start..start + count];
        start += count;
        if shift == 0 {
            roll(bucket, word + 1, copy, scratch);
        } else if bucket.len() <= MERGE_MAX {
            bucket.sort_unstable();
        } else if size_of_val(bucket) > leaf_bytes() {
            roll(bucket, word, copy, scratch);
        } else {
            copy.clear();
            copy.extend_from_slice(bucket);
            let bit = u64::BITS * (N - 1 - word) as u32 + shift;
            let below = Below { bit, split: false, huge: false, known: true };
            let read = |_, f: &mut dyn FnMut(&[Words<N>])| f(copy);
            let leaf = |keys: &mut [Words<N>]| keys.sort_unstable();
            sort_pieces(read, bucket, below, scratch, &leaf);
        }
    }
}

fn mix(mixed: u64, word: u64) -> u64 {
    mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(32) ^ word
}

/// An `i128`'s bits in its order, and back.
#[inline(always)]
fn flip(k: i128) -> u128 { k as u128 ^ 1 << 127 }
#[inline(always)]
fn flip_back(bits: u128) -> i128 { (bits ^ 1 << 127) as i128 }

key_impl!(
    u128 as u128: |k| k, |bits| bits, unsigned_wide, |_| 0, MERGE_MAX, devour_sort, chain,
        fn apart(self, o: Self) -> u32 { u128::BITS - (self ^ o).leading_zeros() },
        fn with_low(self, bits: u64) -> Self { self >> 64 << 64 | u128::from(bits) },
        #[inline(always)]
        fn mixed(self) -> u64 { mix((self >> 64) as u64, self as u64) };
    i128 as u128: flip, flip_back, signed_wide, |_| 0, MERGE_MAX, devour_sort, chain,
        fn apart(self, o: Self) -> u32 { u128::BITS - (self ^ o).leading_zeros() },
        fn with_low(self, bits: u64) -> Self { self >> 64 << 64 | i128::from(bits) },
        #[inline(always)]
        fn mixed(self) -> u64 { mix((self >> 64) as u64, self as u64) }
);
