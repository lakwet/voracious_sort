//! The keys' digits: the key trait, the histograms of every digit in one
//! read, the digits worth a pass, the buckets' offsets.

use crate::v2::engines::small::MERGE_MAX;

/// Buckets of a pass: one per value of an 8-bit digit.
pub(super) const BUCKETS: usize = 256;

/// A histogram of one digit.
pub(super) type Hist = [usize; BUCKETS];

/// Unsigned keys sorted by gargantua: digit b is byte b, from the least
/// significant (`shift` = 8 b).
pub(crate) trait Key: Copy + Default + Send + Sync + Ord + 'static {
    /// Bytes (digits) of a key.
    const BYTES: usize;
    /// The bits after the first one in the digit of a key's magnitude.
    const MANTISSA: u32;
    /// Whether `digit` is that one, whatever the shift (`magnitude`).
    const MAGNITUDE: bool = false;
    /// The key itself, and the key split on its magnitude.
    type Plain: Key<Plain = Self::Plain>;
    type Split: Key<Plain = Self::Plain>;
    /// The same keys, as the one or the other.
    fn plain(keys: &mut [Self]) -> &mut [Self::Plain];
    fn split(keys: &mut [Self]) -> &mut [Self::Split];
    /// The 8-bit digit at bit `shift` (below `BUCKETS`: the buffer writes
    /// without bounds checks rely on it).
    fn digit(self, shift: u32) -> usize;
    /// The key's bits from `shift` up (`shift` below the key's width).
    fn high(self, shift: u32) -> u64;
    /// The key whose bits are `bits` (`high(0)`).
    fn from_bits(bits: u64) -> Self;
    /// The smallest and the largest of `keys`; `None` if there are none.
    fn extremes(keys: &[Self]) -> Option<(Self, Self)>;
    /// Sorts `keys` with the crate's single-thread sort (the partition
    /// mode's buckets).
    fn leaf_sort(keys: &mut [Self]);
    /// The largest group better left to the crate's small sorts than to two
    /// passes in cache (`known`): their vectors sort u32 keys on x86 up to the end
    /// of their networks (80 to 320 keys x0.4 to x0.8 of two passes' time, Core Ultra
    /// 185H), elsewhere two passes win from 80 keys on (x0.5 to x0.9, Snapdragon X
    /// and, u64, the same Core Ultra).
    fn small_max() -> usize;
    /// The order steps, the detectors and the merges of the crate's sort,
    /// `engine` in place of its engines, which take a buffer as large as `keys`.
    fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self]));
    /// Puts the neighbours of the longest start of `keys` made of whole
    /// blocks of vectors in order (`pairs::settle`), and its length: 0 where
    /// vectors do it no faster than the insertion sort.
    fn settle_blocks(keys: &mut [Self]) -> usize;
}

macro_rules! key_impl {
    ($($t:ty, $blocks:expr, $small:expr, $chain:ident :: $cu:ident);*) => {$(
        impl Key for $t {
            const BYTES: usize = size_of::<$t>();
            const MANTISSA: u32 = 8 - <$t>::BITS.trailing_zeros();
            type Plain = Self;
            type Split = super::magnitude::Magnitude<Self>;
            fn plain(keys: &mut [Self]) -> &mut [Self] { keys }
            fn split(keys: &mut [Self]) -> &mut [Self::Split] { super::magnitude::of(keys) }
            #[inline(always)]
            fn digit(self, shift: u32) -> usize { (self >> shift) as usize & (BUCKETS - 1) }
            #[inline(always)]
            fn high(self, shift: u32) -> u64 { (self >> shift) as u64 }
            #[inline(always)]
            fn from_bits(bits: u64) -> Self { bits as $t }
            #[inline(never)]
            fn extremes(keys: &[Self]) -> Option<(Self, Self)> {
                let first = *keys.first()?;
                Some(keys.iter().fold((first, first), |(lo, hi), &k| (lo.min(k), hi.max(k))))
            }
            fn chain_with(keys: &mut [Self], engine: &dyn Fn(&mut [Self])) {
                crate::v2::pipelines::devour::$chain::$cu::sort_with(keys, engine)
            }
            fn leaf_sort(keys: &mut [Self]) {
                crate::v2::pipelines::devour::devour_sort(keys)
            }
            fn small_max() -> usize { $small }
            fn settle_blocks(keys: &mut [Self]) -> usize { $blocks(keys) }
        }
    )*};
}
// 64-bit keys: two per vector, no gain over the insertion sort (Snapdragon X).
key_impl!(u32, super::pairs::blocks_u32, small_max_32(), chain32::cu32;
          u64, |_| 0, MERGE_MAX, chain64::cu64);

/// `Key::small_max` of 32-bit keys.
fn small_max_32() -> usize {
    use crate::v2::engines::simd32::{available, SIMD_MAX};
    if cfg!(target_arch = "x86_64") && available() { SIMD_MAX } else { MERGE_MAX }
}

/// The histograms of every digit, in one read of the keys.
#[inline(never)]
pub(super) fn histograms<T: Key>(keys: &[T]) -> Vec<Hist> {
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
pub(super) fn active_digits(hist: &[Hist], n: usize) -> Vec<usize> {
    (0..hist.len()).filter(|&b| !hist[b].contains(&n)).collect()
}

/// The buckets in the keys' order when `first` holds the smallest ones
/// (`top::Digit`).
pub(super) fn from_first(first: usize) -> impl Iterator<Item = usize> {
    (first..first + BUCKETS).map(|d| d % BUCKETS)
}

/// Each bucket's first position in the sorted output (exclusive prefix sums).
pub(super) fn offsets(hist: &Hist) -> Hist {
    let mut off = [0usize; BUCKETS];
    let mut sum = 0;
    for (o, &c) in off.iter_mut().zip(hist) {
        *o = sum;
        sum += c;
    }
    off
}
