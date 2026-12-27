//! The floats: their raw bits, compared and read by digits in the floats' total order
//! (`total_cmp`: -NaN, -inf, ..., -0.0, +0.0, ..., +inf, +NaN), written in no other form.

use super::digits::{key_impl, small_max_32, Key, BUCKETS};
use super::squeeze::Squeeze;
use crate::v2::engines::small::MERGE_MAX;
use crate::v2::pipelines::devour::{chain32, chain64};
use crate::v2::pipelines::ravenous::{f32_bits, f64_bits, ravenous_sort};

macro_rules! float {
    ($name:ident, $f:ty, $u:ty, $m:ident, $sort:ident, $leaf:ident, $chain:ident,
     $steps:path) => {
        /// The raw bits of a float.
        #[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
        #[repr(transparent)]
        pub(crate) struct $name(pub(super) $u);

        impl Ord for $name {
            #[inline(always)]
            fn cmp(&self, o: &Self) -> std::cmp::Ordering {
                $m::encode(self.0).cmp(&$m::encode(o.0))
            }
        }

        // The operators by themselves: the loops that compare keys vectorise.
        impl PartialOrd for $name {
            #[inline(always)]
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) }
            #[inline(always)]
            fn lt(&self, o: &Self) -> bool { $m::encode(self.0) < $m::encode(o.0) }
            #[inline(always)]
            fn le(&self, o: &Self) -> bool { $m::encode(self.0) <= $m::encode(o.0) }
            #[inline(always)]
            fn gt(&self, o: &Self) -> bool { $m::encode(self.0) > $m::encode(o.0) }
            #[inline(always)]
            fn ge(&self, o: &Self) -> bool { $m::encode(self.0) >= $m::encode(o.0) }
        }

        /// The floats as such keys.
        pub(crate) fn $sort(keys: &mut [$f]) -> &mut [$name] {
            // SAFETY: a transparent integer of the size and alignment of the float, any
            // bits valid for both; same borrow.
            unsafe { &mut *(keys as *mut [$f] as *mut [$name]) }
        }

        /// The crate's sort of these floats.
        fn $leaf(keys: &mut [$name]) {
            // SAFETY: as above.
            ravenous_sort(unsafe { &mut *(keys as *mut [$name] as *mut [$f]) })
        }

        /// `Key::chain_with`: the integers' steps on the encoded keys, decoded around
        /// `engine` and at the end.
        fn $chain(keys: &mut [$name], engine: &dyn Fn(&mut [$name])) {
            // SAFETY: `$name` is a transparent `$u`; same borrows.
            let bits = unsafe { &mut *(keys as *mut [$name] as *mut [$u]) };
            bits.iter_mut().for_each(|b| *b = $m::encode(*b));
            $steps(bits, &|piece: &mut [$u]| {
                piece.iter_mut().for_each(|b| *b = $m::decode(*b));
                // SAFETY: as above.
                engine(unsafe { &mut *(piece as *mut [$u] as *mut [$name]) });
                piece.iter_mut().for_each(|b| *b = $m::encode(*b));
            });
            bits.iter_mut().for_each(|b| *b = $m::decode(*b));
        }
    };
}

float!(F32, f32, u32, f32_bits, of_f32, leaf_f32, chain_f32, chain32::cu32::sort_with);
float!(F64, f64, u64, f64_bits, of_f64, leaf_f64, chain_f64, chain64::cu64::sort_with);

/// The digit of the floats' magnitude: a window of the bits under the largest exponent
/// that a sample shows, on each side of 0. The first byte of a float is its sign and most
/// of its exponent: of keys from 0 to 1 or around 0, two of its values hold three quarters.
/// Here each exponent takes 2^`m` values from the largest one down, as many as the
/// sample chooses; the smaller keys share the value next to 0.
///
/// No bet: keys over the sample's largest one share the last value of their side, and
/// these shared values are said to hold any keys (`equal_from`).
///
/// A form: the shift of the window's values in its 6 low bits, the signs in the 2 next ones,
/// then the largest value.
pub(super) mod window {
    use super::super::digits::{Key, BUCKETS};
    use super::super::squeeze::{sides, sides_masked};

    /// The signs of the sample's keys, and the values next to 0 of the negative then
    /// the positive ones: a key of the sign not sampled gets that value.
    const NEXT_TO_ZERO: [(u32, u32); 3] = [(LAST / 2, LAST / 2 + 1), (0, 0), (LAST, LAST)];
    const LAST: u32 = BUCKETS as u32 - 1;

    /// The values per exponent tried, as powers of two: 16 leave 16 exponents of one sign, 8 of
    /// both, in the window.
    const TRIED: std::ops::Range<u32> = 2..7;

    #[inline(always)]
    pub(in super::super) fn digit(key: u64, bits: u32, form: u32) -> usize {
        let (negative, far) = sides_masked(key, bits);
        let (under, over) = NEXT_TO_ZERO[(form >> 6) as usize % 4 % 3];
        let down = (form >> 8).saturating_sub((far >> (form % 64)) as u32).min(LAST);
        // Both sides computed, one kept by a mask: no branch on the sign (`sides_masked`).
        let (below, above) = (down.min(under), (LAST - down).max(over));
        (above ^ ((below ^ above) & (negative as u32).wrapping_neg())) as usize
    }

    pub(in super::super) fn equal_from(d: usize, bits: u32, form: u32) -> u32 {
        let (under, over) = NEXT_TO_ZERO[(form >> 6) as usize % 4 % 3];
        match [0, LAST, under, over].contains(&(d as u32)) {
            true => bits,
            false => form % 64,
        }
    }

    /// The window whose values the sample fills most evenly (its values per exponent and
    /// its largest exponent, both tried), if it does so twice as much as the digit at
    /// `shift`: the sum of the squares of its keys in each value, which the buckets'
    /// sizes follow.
    pub(in super::super) fn form<T: Key>(sample: &[T], shift: u32, _: usize, _: usize, _: usize)
    -> Option<u32> {
        let uneven = |digit: &dyn Fn(T) -> usize| {
            let mut counts = [0usize; BUCKETS];
            sample.iter().for_each(|&k| counts[digit(k)] += 1);
            counts.iter().map(|c| c * c).sum::<usize>()
        };
        let bits = 8 * T::BYTES as u32;
        let mantissa = if bits == 32 { f32::MANTISSA_DIGITS } else { f64::MANTISSA_DIGITS } - 1;
        let negative = sample.iter().filter(|k| sides(k.high(0), bits).0).count();
        let signs = if negative == 0 { 1 } else if negative == sample.len() { 2 } else { 0 };
        // The largest exponent of the window: the sample's largest key, or one of its
        // keys of rank 1, 2, 4, 8... from the largest: a few keys far over the others
        // (NaN, infinities among keys around 1) else put the others in the value next to
        // 0, 4 keys in 5 in one bucket. The keys over it share the last value of their
        // side, as said above.
        let mut fars: Vec<u64> = sample.iter().map(|k| sides(k.high(0), bits).1).collect();
        fars.sort_unstable_by(|a, b| b.cmp(a));
        let ranks = std::iter::successors(Some(0usize), |&r| Some((2 * r).max(1)));
        let fars = ranks.take_while(|&r| r < fars.len()).map(|r| fars[r]);
        let forms = fars.flat_map(|far| TRIED.map(move |m| {
            let shift = mantissa - m;
            shift | signs << 6 | ((far >> shift) as u32) << 8
        }));
        let tried = forms.map(|form| (uneven(&|k| digit(k.high(0), bits, form)), form));
        let (window, form) = tried.min()?;
        (2 * window < uneven(&|k| k.digit(shift))).then_some(form)
    }
}

key_impl!(
    F32 as u32: |k: F32| f32_bits::encode(k.0), |b| F32(f32_bits::decode(b)), window, |_| 0,
        small_max_32(), leaf_f32, chain_f32,
        fn squeeze(sample: &[Self]) -> Squeeze { Squeeze::of(sample, u32::BITS) },
        #[inline(always)]
        fn squeezed(self, squeeze: Squeeze) -> u64 { squeeze.place(self.high(0), u32::BITS) },
        #[inline(always)]
        fn unsqueezed(place: u64, squeeze: Squeeze, _: Self) -> Self {
            Self::from_bits(squeeze.key(place, u32::BITS))
        };
    F64 as u64: |k: F64| f64_bits::encode(k.0), |b| F64(f64_bits::decode(b)), window, |_| 0,
        MERGE_MAX, leaf_f64, chain_f64,
        fn squeeze(sample: &[Self]) -> Squeeze { Squeeze::of(sample, u64::BITS) },
        #[inline(always)]
        fn squeezed(self, squeeze: Squeeze) -> u64 { squeeze.place(self.high(0), u64::BITS) },
        #[inline(always)]
        fn unsqueezed(place: u64, squeeze: Squeeze, _: Self) -> Self {
            Self::from_bits(squeeze.key(place, u64::BITS))
        }
);
