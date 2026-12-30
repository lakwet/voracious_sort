//! The keys' digits: the key trait, the histograms of every digit in one
//! read, the digits worth a pass, the buckets' offsets.

use std::convert::identity;

use super::pairs::{blocks_i32, blocks_u32};
use super::squeeze::Squeeze;
use crate::engines::small::MERGE_MAX;
#[cfg(feature = "voracious_multithread")] use crate::pipelines::devour::crowd_levels;
use crate::pipelines::devour::{chain32, chain64, devour_sort};

/// Buckets of a pass: one per value of an 8-bit digit.
pub(crate) const BUCKETS: usize = 256;

/// Buckets of a first split at most: 4096, whose write-combining buffers (512 bytes each)
/// take 2 MiB per thread. Measured up to there (Ryzen 3950X, two billion keys).
pub(crate) const WIDEST: usize = 4096;

/// `N` copies of `value`, on the heap: a table of one key per bucket, made on the stack,
/// grows with the key, and the sort keeps several at each level it goes down (keys of 64
/// bytes equal on their first bytes, level after level, overflowed a 1 MiB stack).
pub(crate) fn boxed<T: Copy, const N: usize>(value: T) -> Box<[T; N]> {
    use std::convert::TryFrom;
    let all = vec![value; N].into_boxed_slice();
    Box::<[T; N]>::try_from(all).unwrap_or_else(|_| unreachable!("gargantua: a table of N keys"))
}

/// A histogram of one digit, of `B` values.
pub(crate) type Hist<const B: usize = BUCKETS> = [usize; B];

/// Keys sorted by gargantua as the unsigned integers of their order (their bits): digit b
/// is byte b of these, from the least significant (`shift` = 8 b).
pub(crate) trait Key: Copy + Default + Send + Sync + Ord + 'static {
    /// Bytes (digits) of a key.
    const BYTES: usize;
    /// Whether `digit` is that of the key's magnitude, whatever the shift.
    const MAGNITUDE: bool = false;
    /// Whether it is a float: its engine costs more a key than an integer's of its size.
    const FLOATS: bool = false;
    /// The key itself, and the key split on its magnitude.
    type Plain: Key<Plain = Self::Plain>;
    type Split: Key<Plain = Self::Plain>;
    /// The same keys, as the one or the other.
    fn plain(keys: &mut [Self]) -> &mut [Self::Plain];
    fn split(keys: &mut [Self]) -> &mut [Self::Split];
    /// The 8-bit digit at bit `shift` (below `BUCKETS`: the buffer writes
    /// without bounds checks rely on it).
    fn digit(self, shift: u32) -> usize;
    /// The digit of `B` values (a power of two, `BUCKETS` or more) at bit `shift`, below
    /// `B`; of keys split on their magnitude, `magnitude_of` in the form `shift`.
    #[inline(always)]
    fn digit_of<const B: usize>(self, shift: u32) -> usize {
        match B == BUCKETS {
            true => self.digit(shift),
            false => self.high(shift) as usize & (B - 1),
        }
    }
    /// The key's bits from `shift` up (`shift` below the key's width): the 64 lowest of these.
    fn high(self, shift: u32) -> u64;
    /// The digit of the key's magnitude (`magnitude`, `float`) in the form `form`, below
    /// `BUCKETS`, and the bit from which the keys of that digit are equal.
    fn magnitude(self, form: u32) -> usize;
    /// The same of `B` values, in a form that `wide_form` gave; and the bit from which the
    /// keys of the digit `digit` of `buckets` values are equal.
    #[inline(always)]
    fn magnitude_of<const B: usize>(self, form: u32) -> usize { self.magnitude(form) }
    fn equal_from(digit: usize, form: u32, buckets: usize) -> u32;
    /// The form of that digit for `buckets` values, from the one for `BUCKETS`: the same
    /// values, each cut in as many; `None` if the type has none but that one.
    fn wide_form(_form: u32, _buckets: usize) -> Option<u32> { None }
    /// The form of that digit (over 0) if a sample says that `t` threads gain from it
    /// against the digit at `shift`, of `n` keys, buckets over `most` being split again.
    fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32>;
    /// The bit from which the keys are equal up, 0 if they are.
    fn apart(self, o: Self) -> u32 { u64::BITS - (self.high(0) ^ o.high(0)).leading_zeros() }
    /// The key whose bits are `bits` (`high(0)`), those over them 0.
    fn from_bits(bits: u64) -> Self;
    /// This key with `bits` as its 64 lowest.
    #[inline(always)]
    fn with_low(self, bits: u64) -> Self { Self::from_bits(bits) }
    /// All of its bits, mixed in 64.
    #[inline(always)]
    fn mixed(self) -> u64 { self.high(0) }
    /// What can be taken out of the keys' bits to count them, as a sample says; a key's
    /// place without it, and back (its other words, if any, those of `like`).
    fn squeeze(_: &[Self]) -> Squeeze { Squeeze::default() }
    #[inline(always)]
    fn squeezed(self, _: Squeeze) -> u64 { self.high(0) }
    #[inline(always)]
    fn unsqueezed(place: u64, _: Squeeze, like: Self) -> Self { like.with_low(place) }
    /// The smallest and the largest of `keys`; `None` if there are none.
    fn extremes(keys: &[Self]) -> Option<(Self, Self)>;
    /// Sorts `keys` with the crate's single-thread sort (the partition
    /// mode's buckets).
    fn leaf_sort(keys: &mut [Self]);
    /// Trial (`Config::by_word`): another sort of keys on one thread, where the type
    /// has some on trial (`which`, from 1); `leaf_sort` otherwise.
    fn trial_leaf(keys: &mut [Self], _which: usize) { Self::leaf_sort(keys) }
    /// The largest group better left to the crate's small sorts than to two
    /// passes in cache (`known`): their vectors sort u32 keys on x86 up to the end
    /// of their networks (80 to 320 keys x0.4 to x0.8 of two passes' time, Core Ultra
    /// 185H), elsewhere two passes win from 80 keys on (x0.5 to x0.9, Snapdragon X
    /// and, u64, the same Core Ultra).
    fn small_max() -> usize;
    /// The order steps, the detectors and the merges of the crate's sort,
    /// `engine` in place of its engines, which take a buffer as large as `keys`.
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self]));
    /// As `chain_with`, on an array a few times the size of a core's caches at most, with
    /// the steps that the type has of its own (the floats'), some of which take a buffer as
    /// large as `keys`. `quick`: `engine` ends with the vectorised quicksort, before which most
    /// detectors of repeated values lose time.
    #[cfg(feature = "voracious_multithread")]
    fn looks_with(keys: &mut [Self], quick: bool, engine: &dyn Fn(&mut [Self])) {
        let _ = quick; // the keys of 32 bits only
        Self::chain_with(keys, engine)
    }
    /// Puts the neighbours of the longest start of `keys` made of whole
    /// blocks of vectors in order (`pairs::settle`), and its length: 0 where
    /// vectors do it no faster than the insertion sort.
    fn settle_blocks(keys: &mut [Self]) -> usize;
}

/// `Key` for a type sorted as the unsigned `$u`: its bits by `$enc`, the key back by
/// `$dec` (small inline functions), its magnitude by the module `$mag`.
macro_rules! key_impl {
    ($($t:ty as $u:ty: $enc:expr, $dec:expr, $mag:path, $blocks:expr, $small:expr,
       $leaf:expr, $chain:expr $(, $squeezed:item)*);*) => {$(
        impl Key for $t {
            const BYTES: usize = size_of::<$t>();
            type Plain = Self;
            type Split = super::magnitude::Magnitude<Self>;
            fn plain(keys: &mut [Self]) -> &mut [Self] { keys }
            fn split(keys: &mut [Self]) -> &mut [Self::Split] { super::magnitude::of(keys) }
            #[inline(always)]
            fn digit(self, shift: u32) -> usize { ($enc(self) >> shift) as usize & (BUCKETS - 1) }
            #[inline(always)]
            fn high(self, shift: u32) -> u64 { ($enc(self) >> shift) as u64 }
            #[inline(always)]
            fn from_bits(bits: u64) -> Self { $dec(bits as $u) }
            #[inline(always)]
            fn magnitude(self, form: u32) -> usize { self.magnitude_of::<BUCKETS>(form) }
            #[inline(always)]
            fn magnitude_of<const B: usize>(self, form: u32) -> usize {
                use $mag as magnitude;
                magnitude::digit::<B>($enc(self).into(), <$u>::BITS, form) & (B - 1)
            }
            fn equal_from(d: usize, form: u32, buckets: usize) -> u32 {
                use $mag as magnitude;
                magnitude::equal_from(d, <$u>::BITS, form, buckets)
            }
            fn wide_form(form: u32, buckets: usize) -> Option<u32> {
                use $mag as magnitude;
                Some(magnitude::wide(form, buckets))
            }
            fn form(sample: &[Self], shift: u32, most: usize, n: usize, t: usize) -> Option<u32> {
                use $mag as magnitude;
                magnitude::form(sample, shift, most, n, t)
            }
            #[inline(never)]
            fn extremes(keys: &[Self]) -> Option<(Self, Self)> {
                let first = *keys.first()?;
                Some(keys.iter().fold((first, first), |(lo, hi), &k| (lo.min(k), hi.max(k))))
            }
            fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) { $chain(keys, engine) }
            fn leaf_sort(keys: &mut [Self]) { $leaf(keys) }
            fn small_max() -> usize { $small }
            fn settle_blocks(keys: &mut [Self]) -> usize { $blocks(keys) }
            $($squeezed)*
        }
    )*};
}
pub(crate) use key_impl;

/// A signed integer's bits in its order: the sign bit flipped; and the integer back.
macro_rules! flipped {
    ($bits:ident, $key:ident, $t:ty, $u:ty) => {
        #[inline(always)]
        fn $bits(k: $t) -> $u { k as $u ^ 1 << (<$u>::BITS - 1) }
        #[inline(always)]
        fn $key(bits: $u) -> $t { (bits ^ 1 << (<$u>::BITS - 1)) as $t }
    };
}
flipped!(i32_bits, i32_key, i32, u32);
flipped!(i64_bits, i64_key, i64, u64);

// 64-bit keys: two per vector, no gain over the insertion sort (Snapdragon X).
key_impl!(
    u32 as u32: identity, identity, super::magnitude::unsigned, blocks_u32,
        small_max_32(), devour_sort, chain32::cu32::sort_with,
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], quick: bool, engine: &dyn Fn(&mut [Self])) {
            match quick {
                true => chain32::cu32::sort_before_crowd(keys, crowd_levels(false), engine),
                false => chain32::cu32::sort_merging(keys, crowd_levels(false), engine),
            }
        };
    i32 as u32: i32_bits, i32_key, super::magnitude::signed, blocks_i32,
        small_max_32(), devour_sort, chain32::ci32::sort_with,
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], quick: bool, engine: &dyn Fn(&mut [Self])) {
            match quick {
                true => chain32::ci32::sort_before_crowd(keys, crowd_levels(false), engine),
                false => chain32::ci32::sort_merging(keys, crowd_levels(false), engine),
            }
        };
    u64 as u64: identity, identity, super::magnitude::unsigned, |_| 0,
        MERGE_MAX, devour_sort, chain64::cu64::sort_with,
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], _: bool, engine: &dyn Fn(&mut [Self])) {
            chain64::cu64::sort_merging(keys, crowd_levels(false), engine)
        };
    i64 as u64: i64_bits, i64_key, super::magnitude::signed, |_| 0,
        MERGE_MAX, devour_sort, chain64::ci64::sort_with,
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], _: bool, engine: &dyn Fn(&mut [Self])) {
            chain64::ci64::sort_merging(keys, crowd_levels(false), engine)
        }
);

/// `Key::small_max` of 32-bit keys.
pub(crate) fn small_max_32() -> usize {
    use crate::engines::simd32::{available, SIMD_MAX};
    if cfg!(target_arch = "x86_64") && available() {
        SIMD_MAX
    } else {
        MERGE_MAX
    }
}

/// The histograms of every digit, in one read of the keys.
#[inline(never)]
pub(crate) fn histograms<T: Key>(keys: &[T]) -> Vec<Hist> {
    let mut hist = vec![[0usize; BUCKETS]; T::BYTES];
    for &k in keys {
        for (b, h) in hist.iter_mut().enumerate() {
            h[k.digit(8 * b as u32)] += 1;
        }
    }
    hist
}

/// The digits worth a pass, least significant first: those where the n
/// keys do not all share one value.
pub(crate) fn active_digits(hist: &[Hist], n: usize) -> Vec<usize> {
    (0..hist.len()).filter(|&b| !hist[b].contains(&n)).collect()
}

/// The `buckets` buckets in the keys' order when `first` holds the smallest ones
/// (`top::Digit`).
pub(crate) fn from_first(first: usize, buckets: usize) -> impl Iterator<Item = usize> {
    (first..first + buckets).map(move |d| d % buckets)
}

/// Each bucket's first position in the sorted output (exclusive prefix sums).
pub(crate) fn offsets(hist: &Hist) -> Hist {
    let mut off = [0usize; BUCKETS];
    let mut sum = 0;
    for (o, &c) in off.iter_mut().zip(hist) {
        *o = sum;
        sum += c;
    }
    off
}
