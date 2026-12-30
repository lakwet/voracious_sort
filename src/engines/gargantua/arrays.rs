//! The keys that are arrays of unsigned integers narrower than 64 bits (`[u32; N]`,
//! `[u16; N]`, `[u8; N]`), of signed integers or of floats of 32 and 64 bits, in lexicographic
//! order: the first word the most significant, as the arrays of `u64` (`words`), their bits
//! read 64 at a time across the words. A signed integer or a float is read as the unsigned
//! integer that has its place in its type's order (the floats': `total_cmp`).

use super::digits::{Key, BUCKETS};
use super::float::window;
use super::magnitude::{self, float_equal_from};
use crate::engines::elements::{before, InWords, Word};
use crate::engines::small::MERGE_MAX;
use crate::pipelines::arrays::sort_bucket;

/// `N` words, the first one the most significant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub(crate) struct Narrow<W, const N: usize>(pub(super) [W; N]);

impl<W: Word, const N: usize> Default for Narrow<W, N> {
    fn default() -> Self { Self([W::low(0); N]) }
}

impl<W: Word, const N: usize> Narrow<W, N> {
    /// The bits of a key.
    const WIDE: u32 = W::BITS * N as u32;

    /// The bits of the digit of the magnitude under the key's first one: every digit
    /// under 256 up to 256 bits (`magnitude::unsigned`'s rule).
    const UNDER_FIRST: u32 = 8u32.saturating_sub(Self::WIDE.next_power_of_two().trailing_zeros());

    /// The bits under the first word (0 for arrays of no word, which are compiled too).
    const UNDER_WORD: u32 = Self::WIDE.saturating_sub(W::BITS);

    /// The key as one integer, when it has 64 bits at most.
    #[inline(always)]
    fn whole(&self) -> u64 { self.0.iter().fold(0, |all, w| all << (W::BITS % 64) | w.wide()) }

    /// Whether it is under `o`; one integer compared when the key fits in it.
    #[inline(always)]
    fn under(&self, o: &Self) -> bool {
        if Self::WIDE <= 64 {
            self.whole() < o.whole()
        } else {
            before(&self.0, &o.0)
        }
    }

    /// The word that holds bit `bit`, and the bit's place in it.
    #[inline(always)]
    fn place(bit: u32) -> (usize, u32) { (N - 1 - (bit / W::BITS) as usize, bit % W::BITS) }
}

impl<W: Word, const N: usize> Ord for Narrow<W, N> {
    #[inline(always)]
    fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.0.cmp(&o.0) }
}

impl<W: Word, const N: usize> PartialOrd for Narrow<W, N> {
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
pub(crate) fn of_narrow<E: InWords, const N: usize>(
    keys: &mut [[E; N]],
) -> &mut [Narrow<E::As, N>] {
    // SAFETY: a transparent array of words of the elements' layout and values (`InWords`); same
    // borrow.
    unsafe { &mut *(keys as *mut [[E; N]] as *mut [Narrow<E::As, N>]) }
}

/// The steps before the engine: keys in order are left as they are.
fn chain<T: Key>(keys: &mut [T], engine: &dyn Fn(&mut [T])) {
    if !keys.is_sorted() {
        engine(keys)
    }
}

impl<W: Word, const N: usize> Key for Narrow<W, N> {
    const BYTES: usize = size_of::<Self>();
    type Plain = Self;
    type Split = magnitude::Magnitude<Self>;
    fn plain(keys: &mut [Self]) -> &mut [Self] { keys }
    fn split(keys: &mut [Self]) -> &mut [Self::Split] { magnitude::of(keys) }
    #[inline(always)]
    fn digit(self, shift: u32) -> usize { self.high(shift) as usize & (BUCKETS - 1) }
    /// The words from the one of bit `shift` up, gathered until 64 bits are there.
    #[inline(always)]
    fn high(self, shift: u32) -> u64 {
        if Self::WIDE <= 64 {
            return self.whole() >> shift;
        }
        let (word, bit) = Self::place(shift);
        // The words that hold the 64 bits from `bit` up: one more than 64 bits of them.
        let words = (64 + bit).div_ceil(W::BITS) as usize;
        let up = self.0[..=word].iter().rev().take(words).enumerate();
        let at = |i: usize, w: &W| u128::from(w.wide()) << (i as u32 * W::BITS);
        let bits = up.fold(0u128, |bits, (i, w)| bits | at(i, w));
        (bits >> bit) as u64
    }
    fn apart(self, o: Self) -> u32 {
        let differ = |i: &usize| self.0[*i] != o.0[*i];
        (0..N).find(differ).map_or(0, |i| {
            let under = (self.0[i].wide() ^ o.0[i].wide()).leading_zeros() - (64 - W::BITS);
            W::BITS * (N - i) as u32 - under
        })
    }
    fn with_low(self, bits: u64) -> Self {
        let mut words = self.0;
        for (i, w) in words.iter_mut().rev().take(64usize.div_ceil(W::BITS as usize)).enumerate() {
            *w = W::low(bits >> (i as u32 * W::BITS));
        }
        Self(words)
    }
    #[inline(always)]
    fn mixed(self) -> u64 {
        if Self::WIDE <= 64 {
            return self.whole();
        }
        self.0.iter().fold(0, |mixed, w| mix(mixed, w.wide()))
    }
    /// As `magnitude::unsigned`: the place of the first bit over the `UNDER_FIRST` next
    /// ones, then those; the last digits of keys over 256 bits as one. Of floats, the digit of
    /// the first one's magnitude (`float::window`).
    #[inline(always)]
    fn magnitude(self, form: u32) -> usize {
        if W::FLOAT {
            return self.magnitude_of::<BUCKETS>(form);
        }
        let m = Self::UNDER_FIRST;
        let word = (0..N - 1).find(|&i| self.0[i] > W::default()).unwrap_or(N - 1);
        let ones = self.0[word].wide() | u64::from(word == N - 1) << m;
        let first = 63 - ones.leading_zeros();
        let down = (W::BITS * (N - 1 - word) as u32 + first).saturating_sub(m);
        (((down << m) as usize) + self.high(down) as usize).min(BUCKETS - 1)
    }
    #[inline(always)]
    fn magnitude_of<const B: usize>(self, form: u32) -> usize {
        match W::FLOAT {
            true => window::digit::<B>(self.0[0].wide(), W::BITS, form) & (B - 1),
            false => self.magnitude(form),
        }
    }
    fn wide_form(form: u32, buckets: usize) -> Option<u32> {
        W::FLOAT.then(|| window::wide(form, buckets))
    }
    fn equal_from(d: usize, form: u32, buckets: usize) -> u32 {
        if W::FLOAT {
            return Self::UNDER_WORD + window::equal_from(d, W::BITS, form, buckets);
        }
        match Self::UNDER_FIRST {
            0 if d >= BUCKETS - 1 => Self::WIDE,
            m => float_equal_from(d, m),
        }
    }
    fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32> {
        if W::FLOAT {
            return window::form_of(sample, shift, W::BITS, |k| k.0[0].wide());
        }
        // Over 256 bits, more places of the first bit than digits; and no small keys near 0
        // where the words' bits do not start there.
        if Self::WIDE > 256 || !W::UNSIGNED {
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
    fn leaf_sort(keys: &mut [Self]) {
        // SAFETY: `Narrow` is a transparent array of words; same borrow.
        sort_bucket(unsafe { &mut *(keys as *mut [Self] as *mut [[W; N]]) })
    }
    fn small_max() -> usize { MERGE_MAX }
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) { chain(keys, engine) }
    fn settle_blocks(_: &mut [Self]) -> usize { 0 }
}

/// A word added to a hash: the words before it multiplied by an odd constant (the golden
/// ratio's bits), so that equal words do not cancel out.
#[inline(always)]
fn mix(mixed: u64, word: u64) -> u64 {
    mixed.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(32) ^ word
}
