//! The floats of few possible values (on a grid, read from 16-bit floats or small
//! integers), as neighbouring integers to count: their low bits are all 0, and the
//! magnitudes between 0 and the smallest one are not used. In the order of
//! `total_cmp`, both of these are lost: the bits of the negative keys are flipped, and the
//! unused exponents lie in the middle of the keys.

use super::digits::Key;

/// What is taken out of the keys' bits. None: `step` is 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Squeeze {
    /// The magnitudes are multiples of it, a power of two.
    pub(crate) step: u64,
    /// Those over 0 are over it.
    pub(crate) cut: u64,
}

/// Where the positive keys start; the negative ones are under it.
const MIDDLE: u64 = 1 << 63;

/// Whether `key` (its bits in the floats' order) is negative, its bits without its sign.
#[inline(always)]
pub(crate) fn sides(key: u64, bits: u32) -> (bool, u64) {
    let sign = 1 << (bits - 1);
    let negative = key & sign == 0;
    (negative, (if negative { !key } else { key }) & (sign - 1))
}

impl Squeeze {
    /// What a sample of floats of `bits` bits lets be taken out, with a margin for the smaller
    /// magnitudes it missed; nothing if the magnitudes have no low bits in common, or, of 64
    /// bits, if the largest negative ones would have no place left (`place`): a step as large
    /// as the smallest magnitude (2.0, one bit set, beside its opposite).
    pub(crate) fn of<T: Key>(sample: &[T], bits: u32) -> Self {
        let far = || sample.iter().map(|k| sides(k.high(0), bits).1).filter(|&far| far > 0);
        let any = far().fold(0, |any, far| any | far);
        let (Some(least), Some(most)) = (far().min(), far().max()) else {
            return Self::default();
        };
        let step = any & any.wrapping_neg();
        if step == 1 {
            return Self::default();
        }
        // As the margin of `Window::around`.
        let margin = ((most - least) / 32) & !(step - 1);
        let cut = (least - step).saturating_sub(margin);
        if bits == u64::BITS && cut < step {
            return Self::default();
        }
        Self { step, cut }
    }

    /// The key's place among the squeezed ones: multiples of `step` in the keys' order, no
    /// multiple of it for a key that is none or that is under the cut. Every key has its place
    /// when the cut is a step or more, or the keys of 32 bits; otherwise (`Window::spanning`) a
    /// negative key less than a step from the last one wraps, to no multiple of the step.
    #[inline(always)]
    pub(crate) fn place(self, key: u64, bits: u32) -> u64 {
        if self.step == 0 {
            return key;
        }
        let (negative, far) = sides(key, bits);
        let far = if far > self.cut { far - self.cut } else { u64::from(far != 0) };
        if negative {
            (MIDDLE - self.step).wrapping_sub(far)
        } else {
            MIDDLE + far
        }
    }

    /// The key at `place`, one of its multiples of `step`; past the last one, a key never
    /// written.
    #[inline(always)]
    pub(crate) fn key(self, place: u64, bits: u32) -> u64 {
        if self.step == 0 {
            return place;
        }
        let (sign, negative) = (1 << (bits - 1), place < MIDDLE);
        let far = match negative {
            true => (MIDDLE - self.step).wrapping_sub(place),
            false => place - MIDDLE,
        };
        let far = if far == 0 { 0 } else { far.wrapping_add(self.cut) };
        if negative {
            !far & (sign - 1)
        } else {
            far | sign
        }
    }
}
