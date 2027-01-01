//! The floats: their raw bits, compared and read by digits in the floats' total order
//! (`total_cmp`: -NaN, -inf, ..., -0.0, +0.0, ..., +inf, +NaN), written in no other form.

use super::digits::{key_impl, small_max_32, Key, BUCKETS};
use super::squeeze::Squeeze;
use crate::engines::small::MERGE_MAX;
use crate::pipelines::devour::{chain32, chain64};
#[cfg(feature = "voracious_multithread")] use crate::pipelines::ravenous;
use crate::pipelines::ravenous::{f32_bits, f64_bits, ravenous_sort};

macro_rules! float {
    ($name:ident, $f:ident, $u:ty, $m:ident, $sort:ident, $leaf:ident, $chain:ident,
     $looks:ident, $steps:path) => {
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

        /// `Key::chain_with`: the integers' steps on the bits of the keys when none is
        /// negative (they are in the floats' order; keys in order are then left at once),
        /// else on the encoded keys, decoded around `engine` and at the end.
        fn $chain(keys: &mut [$name], engine: &dyn Fn(&mut [$name])) {
            // SAFETY: `$name` is a transparent `$u`; same borrows.
            let bits = unsafe { &mut *(keys as *mut [$name] as *mut [$u]) };
            if bits.iter().fold(0, |any, b| any | b) >> (<$u>::BITS - 1) == 0 {
                return $steps(bits, &|piece: &mut [$u]| {
                    // SAFETY: as above.
                    engine(unsafe { &mut *(piece as *mut [$u] as *mut [$name]) })
                });
            }
            bits.iter_mut().for_each(|b| *b = $m::encode(*b));
            $steps(bits, &|piece: &mut [$u]| {
                piece.iter_mut().for_each(|b| *b = $m::decode(*b));
                // SAFETY: as above.
                engine(unsafe { &mut *(piece as *mut [$u] as *mut [$name]) });
                piece.iter_mut().for_each(|b| *b = $m::encode(*b));
            });
            bits.iter_mut().for_each(|b| *b = $m::decode(*b));
        }

        /// `Key::looks_with`: the detectors of the floats' own single-thread sort.
        #[cfg(feature = "voracious_multithread")]
        fn $looks(keys: &mut [$name], quick: bool, engine: &dyn Fn(&mut [$name])) {
            // SAFETY: `$name` has the size and alignment of the float and of its bits, any
            // bits valid for the three; same borrows.
            let floats = unsafe { &mut *(keys as *mut [$name] as *mut [$f]) };
            ravenous::$f::sort_with(floats, quick, &|piece: &mut [$u]| {
                // SAFETY: as above.
                engine(unsafe { &mut *(piece as *mut [$u] as *mut [$name]) })
            })
        }
    };
}

float!(F32, f32, u32, f32_bits, of_f32, leaf_f32, chain_f32, looks_f32, chain32::cu32::sort_with);
float!(F64, f64, u64, f64_bits, of_f64, leaf_f64, chain_f64, looks_f64, chain64::cu64::sort_with);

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
    use super::super::squeeze::sides;

    /// The values next to 0 of the negative then the positive keys, for each of the sample's
    /// signs, in a window whose last value is `last`: a key of the sign not sampled gets that
    /// value, or, where the window goes past 0, one that its high bits have for themselves.
    const fn next_to_zero(last: u32) -> [(u32, u32); 3] {
        [(last / 2, last / 2 + 1), (0, 0), (last, last)]
    }

    /// The values per exponent tried, as powers of two: 16 leave 16 exponents of one sign, 8 of
    /// both, in the window.
    const TRIED: std::ops::Range<u32> = 2..7;

    /// The value of a key's float (`key`, its `bits` bits in the floats' order). They follow
    /// the keys' order whatever the keys: a window of successive values of their high bits, the
    /// keys on each side of it in its first and last ones; one window for keys of one sign, else
    /// one on each side of 0. No branch on a key, and few steps: each one is read twice.
    #[inline(always)]
    pub(in super::super) fn digit<const B: usize>(key: u64, bits: u32, form: u32) -> usize {
        let (shift, signs, largest) = (form % 64, (form >> 6) % 4, form >> 8);
        let last = B as u32 - 1;
        if signs != 0 {
            // The high bits of the float 0, then those of the window's first value.
            let zero = 1u32 << (bits - 1 - shift);
            let first = if signs == 1 { zero + largest - last } else { zero - 1 - largest };
            return ((key >> shift) as u32).saturating_sub(first).min(last) as usize;
        }
        // The high bits as a signed number: 0 and up for the positive keys, -1 and down; turned
        // over for these ones, and the value with them. Nothing is chosen on the sign: a form with
        // a clamp for each took up to 40 % more time (keys in a bell, Core Ultra 185H).
        let top = u64::BITS - bits;
        let high = ((key << top ^ 1 << 63) as i64 >> (top + shift)) as i32;
        let negative = high >> (i32::BITS - 1);
        let half = last / 2;
        let far = ((high ^ negative) as u32).saturating_sub(largest.saturating_sub(half));
        ((far.min(half) + half + 1) ^ (negative as u32 & last)) as usize
    }

    pub(in super::super) fn equal_from(d: usize, bits: u32, form: u32, buckets: usize) -> u32 {
        let last = buckets as u32 - 1;
        let (under, over) = next_to_zero(last)[(form >> 6) as usize % 4 % 3];
        match [0, last, under, over].contains(&(d as u32)) {
            true => bits,
            false => form % 64,
        }
    }

    /// The window of `buckets` values over the exponents of the window `form` of `BUCKETS`:
    /// each value cut in as many as there are more, by the bits under its own. They fit in the
    /// form: a float has 52 bits at least under its exponent and 23 at least, `TRIED` and the
    /// widest split take 10 of them.
    pub(in super::super) fn wide(form: u32, buckets: usize) -> u32 {
        let more = (buckets / BUCKETS).trailing_zeros();
        let largest = (((form >> 8) + 1) << more) - 1;
        (form % 64 - more) | form & 0xC0 | largest << 8
    }

    /// The window whose values the sample fills most evenly (its values per exponent and
    /// its largest exponent, both tried), if it does so twice as much as the digit at
    /// `shift`: the sum of the squares of its keys in each value, which the buckets'
    /// sizes follow.
    pub(in super::super) fn form<T: Key>(
        sample: &[T],
        shift: u32,
        _: usize,
        _: usize,
        _: usize,
    ) -> Option<u32> {
        form_of(sample, shift, 8 * T::BYTES as u32, |k| k.high(0))
    }

    /// `form` on the float of `bits` bits that `float` reads at the top of a key.
    pub(in super::super) fn form_of<T: Key>(
        sample: &[T],
        shift: u32,
        bits: u32,
        float: impl Fn(T) -> u64,
    ) -> Option<u32> {
        let squares = |counts: &[usize; BUCKETS]| counts.iter().map(|c| c * c).sum::<usize>();
        let mantissa = if bits == 32 { f32::MANTISSA_DIGITS } else { f64::MANTISSA_DIGITS } - 1;
        // The sample in the keys' order: the keys of one value of a window follow each other.
        let mut keys: Vec<u64> = sample.iter().map(|&k| float(k)).collect();
        keys.sort_unstable();
        let negative = keys.iter().filter(|&&k| sides(k, bits).0).count();
        let signs = if negative == 0 {
            1
        } else if negative == keys.len() {
            2
        } else {
            0
        };
        // The largest exponent of the window: the sample's largest key, or one of its
        // keys of rank 1, 2, 4, 8... from the largest (as shares of the sample, 1 / 256 of
        // it each): a few keys far over the others (NaN, infinities among keys around 1)
        // else put the others in the value next to 0, 4 keys in 5 in one bucket. The keys
        // over it share the last value of their side, as said above.
        let mut fars: Vec<u64> = keys.iter().map(|&k| sides(k, bits).1).collect();
        fars.sort_unstable_by(|a, b| b.cmp(a));
        let scale = (fars.len() / BUCKETS).max(1);
        let ranks = std::iter::successors(Some(0usize), |&r| Some((2 * r).max(1)));
        let ranks = ranks.take_while(|&r| r < BUCKETS).map(|r| r * scale);
        let fars: Vec<u64> = ranks.take_while(|&r| r < fars.len()).map(|r| fars[r]).collect();
        let tried = TRIED.flat_map(|m| {
            let shift = mantissa - m;
            // The keys that share their sign and their bits from `shift` up take one value
            // of a window of 2^`m` values per exponent wherever it ends: counted once for
            // all of them, then placed as one key for each end tried.
            let class = |k: u64| {
                let (negative, far) = sides(k, bits);
                (negative, far >> shift)
            };
            let runs = keys.chunk_by(|&a, &b| class(a) == class(b));
            let runs: Vec<(u64, usize)> = runs.map(|run| (run[0], run.len())).collect();
            let uneven = move |far: u64| {
                let form = shift | signs << 6 | ((far >> shift) as u32) << 8;
                let mut counts = [0usize; BUCKETS];
                runs.iter().for_each(|&(k, keys)| counts[digit::<BUCKETS>(k, bits, form)] += keys);
                (squares(&counts), form)
            };
            fars.clone().into_iter().map(uneven)
        });
        let (window, form) = tried.min()?;
        let mut plain = [0usize; BUCKETS];
        sample.iter().for_each(|&k| plain[k.digit(shift)] += 1);
        (2 * window < squares(&plain)).then_some(form)
    }
}

key_impl!(
    F32 as u32: |k: F32| f32_bits::encode(k.0), |b| F32(f32_bits::decode(b)), window, |_| 0,
        small_max_32(), leaf_f32, chain_f32,
        const FLOATS: bool = true;,
        fn squeeze(sample: &[Self]) -> Squeeze { Squeeze::of(sample, u32::BITS) },
        #[inline(always)]
        fn squeezed(self, squeeze: Squeeze) -> u64 { squeeze.place(self.high(0), u32::BITS) },
        #[inline(always)]
        fn unsqueezed(place: u64, squeeze: Squeeze, _: Self) -> Self {
            Self::from_bits(squeeze.key(place, u32::BITS))
        },
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], quick: bool, engine: &dyn Fn(&mut [Self])) {
            looks_f32(keys, quick, engine)
        };
    F64 as u64: |k: F64| f64_bits::encode(k.0), |b| F64(f64_bits::decode(b)), window, |_| 0,
        MERGE_MAX, leaf_f64, chain_f64,
        const FLOATS: bool = true;,
        fn squeeze(sample: &[Self]) -> Squeeze { Squeeze::of(sample, u64::BITS) },
        #[inline(always)]
        fn squeezed(self, squeeze: Squeeze) -> u64 { squeeze.place(self.high(0), u64::BITS) },
        #[inline(always)]
        fn unsqueezed(place: u64, squeeze: Squeeze, _: Self) -> Self {
            Self::from_bits(squeeze.key(place, u64::BITS))
        },
        #[cfg(feature = "voracious_multithread")]
        fn looks_with(keys: &mut [Self], quick: bool, engine: &dyn Fn(&mut [Self])) {
            looks_f64(keys, quick, engine)
        }
);
