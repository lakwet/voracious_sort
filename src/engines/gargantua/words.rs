//! The keys of several 64-bit words: 128-bit integers, arrays of `u64` in lexicographic
//! order. They are split digit after digit from their first bits that differ as the others,
//! 64 bits of them read at a time (`Key::high`); what the passes in cache leave in disorder is
//! settled by comparing whole keys.

use super::digits::{key_impl, Key, BUCKETS};
use super::magnitude::{self, float_equal_from, signed_wide, unsigned_wide};
use crate::engines::small::MERGE_MAX;
use crate::pipelines::devour::devour_sort;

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
        (0..N)
            .find(differ)
            .map_or(0, |i| 64 * (N - i) as u32 - (self.0[i] ^ o.0[i]).leading_zeros())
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
    fn equal_from(d: usize, _: u32, _: usize) -> u32 {
        match Self::UNDER_FIRST {
            0 if d >= BUCKETS - 1 => u64::BITS * N as u32,
            m => float_equal_from(d, m),
        }
    }
    fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32> {
        // Over four words, more places of the first bit than digits.
        if N > 4 {
            None
        } else {
            magnitude::form(sample, shift, most, n, t)
        }
    }
    fn from_bits(bits: u64) -> Self { Self::default().with_low(bits) }
    #[inline(never)]
    fn extremes(keys: &[Self]) -> Option<(Self, Self)> {
        let first = *keys.first()?;
        Some(keys.iter().fold((first, first), |(lo, hi), &k| (lo.min(k), hi.max(k))))
    }
    #[cfg(any(test, feature = "voracious_multithread"))]
    fn leaf_sort(keys: &mut [Self]) {
        // SAFETY: `Words` is a transparent array of `u64`; same borrow.
        crate::pipelines::arrays::sort_bucket(unsafe {
            &mut *(keys as *mut [Self] as *mut [[u64; N]])
        })
    }
    #[cfg(not(any(test, feature = "voracious_multithread")))]
    fn leaf_sort(keys: &mut [Self]) { keys.sort_unstable() }
    #[cfg(feature = "voracious_multithread")]
    fn trial_leaf(keys: &mut [Self], which: usize) {
        trial(keys, which, |keys| keys.sort_unstable())
    }
    fn small_max() -> usize { MERGE_MAX }
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) { chain(keys, engine) }
    fn settle_blocks(_: &mut [Self]) -> usize { 0 }
}

/// Trial (`Config::by_word`): the sort number `which` of `keys` on one thread: 1 the
/// rollercoaster with `small` under its limit, 2 the rollercoaster with the diverting
/// LSD there, 3 the diverting LSD whole, else the diverting LSD on pieces in the L1.
#[cfg(feature = "voracious_multithread")]
fn trial<T: Key>(keys: &mut [T], which: usize, small: fn(&mut [T])) {
    match which {
        1 => super::roller::sort(keys, small),
        2 => super::roller::sort_with(keys, small, super::dlsd::sort),
        3 => super::dlsd::sort(keys, small),
        _ => super::roller::sort_fine(keys, small),
    }
}

/// A word added to a hash: the words before it multiplied by an odd constant (the golden
/// ratio's bits), so that equal words do not cancel out.
#[inline(always)]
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
        fn mixed(self) -> u64 { mix((self >> 64) as u64, self as u64) },
        #[cfg(feature = "voracious_multithread")]
        fn trial_leaf(keys: &mut [Self], which: usize) { trial(keys, which, Self::leaf_sort) };
    i128 as u128: flip, flip_back, signed_wide, |_| 0, MERGE_MAX, devour_sort, chain,
        fn apart(self, o: Self) -> u32 { u128::BITS - (self ^ o).leading_zeros() },
        fn with_low(self, bits: u64) -> Self { self >> 64 << 64 | i128::from(bits) },
        #[inline(always)]
        fn mixed(self) -> u64 { mix((self >> 64) as u64, self as u64) },
        #[cfg(feature = "voracious_multithread")]
        fn trial_leaf(keys: &mut [Self], which: usize) { trial(keys, which, Self::leaf_sort) }
);
