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

/// The bit from which the keys of `float` digit `d` are equal.
pub(super) fn float_equal_from(d: usize, m: u32) -> u32 { ((d >> m) as u32).saturating_sub(1) }

/// The bits kept under the first one of keys of `bits` (a power of two) bits, for a digit of
/// `values` values: as many as leave each place of the first bit its share of them.
const fn under(values: usize, bits: u32) -> u32 { values.trailing_zeros() - bits.trailing_zeros() }

/// The digits of keys read as `$u`, the modules of `Key::form`, `Key::magnitude` and
/// `Key::equal_from`: `$unsigned` and `$signed`.
macro_rules! digits {
    ($unsigned:ident, $signed:ident, $float:ident, $u:ty) => {
        /// The digit of `key`: the place of its first bit above the `m` next ones, then
        /// those. Keys under 2^m are their own digit.
        #[inline(always)]
        fn $float(key: $u, m: u32) -> usize {
            let down = <$u>::BITS - 1 - (key | 1 << m).leading_zeros() - m;
            ((down << m) as usize) + (key >> down) as usize
        }

        /// Keys of `bits` (a power of two) bits, small ones near 0 (`under`: the digit stays
        /// under `B`).
        pub(super) mod $unsigned {
            use super::under;
            pub(in super::super) use super::{form, wide};

            #[inline(always)]
            pub(in super::super) fn digit<const B: usize>(key: $u, bits: u32, _: u32) -> usize {
                super::$float(key, under(B, bits))
            }

            pub(in super::super) fn equal_from(d: usize, bits: u32, _: u32, b: usize) -> u32 {
                super::float_equal_from(d, under(b, bits))
            }
        }

        /// Keys of `bits` bits whose first one says the sign, set from 0 up: small ones on
        /// both sides of the middle. Half of the digits for each sign, a bit less after the
        /// first.
        pub(super) mod $signed {
            use super::under;
            pub(in super::super) use super::{form, wide};

            #[inline(always)]
            pub(in super::super) fn digit<const B: usize>(key: $u, bits: u32, _: u32) -> usize {
                let sign = 1 << (bits - 1);
                // Below the middle, as far from it: the same digits downwards.
                let negative = (key & sign == 0) as $u;
                let far = (key ^ negative.wrapping_neg()) & (sign - 1);
                let d = super::$float(far, under(B / 2, bits));
                (B / 2 + d) ^ (negative as usize).wrapping_neg() & (B - 1)
            }

            pub(in super::super) fn equal_from(d: usize, bits: u32, _: u32, b: usize) -> u32 {
                let half = b / 2;
                let far = if d >= half { d - half } else { half - 1 - d };
                super::float_equal_from(far, under(half, bits))
            }
        }
    };
}
digits!(unsigned, signed, float, u64);
digits!(unsigned_wide, signed_wide, float_wide, u128);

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
    // In 128 bits: on a 32-bit target, a few million keys times a sample's overflow `usize`.
    let over = |c: usize| c as u128 * n as u128 > most as u128 * sample.len() as u128;
    let left = |digit: &dyn Fn(T) -> usize| {
        let mut counts = [0usize; BUCKETS];
        sample.iter().for_each(|&k| counts[digit(k)] += 1);
        counts.iter().filter(|&&c| over(c)).sum::<usize>()
    };
    let by_value = left(&|k| k.digit(shift));
    if 8 * by_value <= sample.len() {
        return false;
    }
    let by_magnitude = left(&|k| k.magnitude(FORM));
    8 * by_magnitude + sample.len() < 8 * by_value && (t == 1 || 2 * by_magnitude <= by_value)
}

/// The only form of the integers' digit.
const FORM: u32 = 1;

/// `Key::wide_form` of the integers: the number of values says it all.
pub(super) fn wide(form: u32, _: usize) -> u32 { form }

/// `Key::form` of the integers (`pays`).
pub(super) fn form<T: Key>(
    sample: &[T],
    shift: u32,
    most: usize,
    n: usize,
    t: usize,
) -> Option<u32> {
    pays(sample, shift, most, n, t).then_some(FORM)
}

impl<T: Key<Plain = T>> Key for Magnitude<T> {
    const BYTES: usize = T::BYTES;
    const MAGNITUDE: bool = true;
    const FLOATS: bool = T::FLOATS;
    type Plain = T;
    type Split = Self;
    fn plain(keys: &mut [Self]) -> &mut [T] { plain(keys) }
    fn split(keys: &mut [Self]) -> &mut [Self] { keys }
    #[inline(always)]
    fn digit(self, shift: u32) -> usize { self.0.magnitude(shift) }
    #[inline(always)]
    fn high(self, shift: u32) -> u64 { self.0.high(shift) }
    #[inline(always)]
    fn digit_of<const B: usize>(self, form: u32) -> usize { self.0.magnitude_of::<B>(form) }
    #[inline(always)]
    fn magnitude(self, form: u32) -> usize { self.0.magnitude(form) }
    #[inline(always)]
    fn magnitude_of<const B: usize>(self, form: u32) -> usize { self.0.magnitude_of::<B>(form) }
    fn equal_from(d: usize, form: u32, buckets: usize) -> u32 { T::equal_from(d, form, buckets) }
    fn wide_form(form: u32, buckets: usize) -> Option<u32> { T::wide_form(form, buckets) }
    fn form(_: &[Self], _: u32, _: usize, _: usize, _: usize) -> Option<u32> { None }
    #[inline(always)]
    fn from_bits(bits: u64) -> Self { Self(T::from_bits(bits)) }
    fn apart(self, o: Self) -> u32 { self.0.apart(o.0) }
    #[inline(always)]
    fn with_low(self, bits: u64) -> Self { Self(self.0.with_low(bits)) }
    #[inline(always)]
    fn mixed(self) -> u64 { self.0.mixed() }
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
