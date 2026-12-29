//! The keys that are arrays of unsigned integers narrower than 64 bits (`[u32; N]`,
//! `[u16; N]`, `[u8; N]`), in lexicographic order: the first word the most significant, as
//! the arrays of 64-bit words (`words`), their bits read 64 at a time across the words.

use super::digits::{Key, BUCKETS};
use super::magnitude::{self, float_equal_from};
use crate::engines::small::MERGE_MAX;

/// A word of such a key.
pub(crate) trait Word:
    Copy + Default + Ord + Send + Sync + std::fmt::Debug + 'static
{
    const BITS: u32;
    fn wide(self) -> u64;
    /// The word of the low bits of `bits`.
    fn low(bits: u64) -> Self;
}

macro_rules! word {
    ($($t:ty),*) => {$(
        impl Word for $t {
            const BITS: u32 = <$t>::BITS;
            #[inline(always)]
            fn wide(self) -> u64 { u64::from(self) }
            #[inline(always)]
            fn low(bits: u64) -> Self { bits as $t }
        }
    )*};
}
word!(u8, u16, u32);

/// `N` words, the first one the most significant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub(crate) struct Narrow<W, const N: usize>(pub(super) [W; N]);

impl<W: Word, const N: usize> Default for Narrow<W, N> {
    fn default() -> Self { Self([W::default(); N]) }
}

impl<W: Word, const N: usize> Narrow<W, N> {
    /// The bits of a key.
    const WIDE: u32 = W::BITS * N as u32;

    /// The bits of the digit of the magnitude under the key's first one: every digit
    /// under 256 up to 256 bits (`magnitude::unsigned`'s rule).
    const UNDER_FIRST: u32 = 8u32.saturating_sub(Self::WIDE.next_power_of_two().trailing_zeros());

    /// The key as one integer, when it has 64 bits at most.
    #[inline(always)]
    fn whole(&self) -> u64 { self.0.iter().fold(0, |all, w| all << (W::BITS % 64) | w.wide()) }

    /// Whether it is under `o`; one integer compared when the key fits in it.
    #[inline(always)]
    fn under(&self, o: &Self) -> bool {
        if Self::WIDE <= 64 {
            self.whole() < o.whole()
        } else {
            self.0 < o.0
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
pub(crate) fn of_narrow<W: Word, const N: usize>(keys: &mut [[W; N]]) -> &mut [Narrow<W, N>] {
    // SAFETY: a transparent array of the same type; same borrow.
    unsafe { &mut *(keys as *mut [[W; N]] as *mut [Narrow<W, N>]) }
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
    /// ones, then those; the last digits of keys over 256 bits as one.
    #[inline(always)]
    fn magnitude(self, _: u32) -> usize {
        let m = Self::UNDER_FIRST;
        let word = (0..N - 1).find(|&i| self.0[i] > W::default()).unwrap_or(N - 1);
        let ones = self.0[word].wide() | u64::from(word == N - 1) << m;
        let first = 63 - ones.leading_zeros();
        let down = (W::BITS * (N - 1 - word) as u32 + first).saturating_sub(m);
        (((down << m) as usize) + self.high(down) as usize).min(BUCKETS - 1)
    }
    fn equal_from(d: usize, _: u32, _: usize) -> u32 {
        match Self::UNDER_FIRST {
            0 if d >= BUCKETS - 1 => Self::WIDE,
            m => float_equal_from(d, m),
        }
    }
    fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32> {
        // Over 256 bits, more places of the first bit than digits.
        if Self::WIDE > 256 {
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
    fn leaf_sort(keys: &mut [Self]) { keys.sort_unstable() }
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
