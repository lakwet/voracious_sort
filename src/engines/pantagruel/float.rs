//! The digit of a key's magnitude: the key as a small float, the place of its first bit, then a few
//! bits under it. Keys over many orders of magnitude (log-uniform values, heavy tails) crowd under
//! the highest bits of a key, whatever their number: here each power of two has its share of the
//! values.

/// A digit of magnitude, of `VALUES` values at most, in the order of the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Float {
    /// The bits of the key, from the highest that varies down: those over it are the same in every
    /// key.
    own: u64,
    /// The bits kept under the first one.
    under: u32,
}

/// The values of the digit, at most: a map of a page, which the L1 holds.
pub(super) const VALUES: usize = 1 << 12;

impl Float {
    /// For keys whose bits `vary` (some do).
    pub(super) fn of(vary: u64) -> Self {
        let bits = u64::BITS - vary.leading_zeros();
        // 32 places of the first bit and 7 bits, or 64 and 6.
        let places = bits.next_power_of_two().max(32);
        let under = VALUES.trailing_zeros() - places.trailing_zeros();
        Self { own: u64::MAX >> (u64::BITS - bits), under }
    }

    /// The digit of a key's bits; keys under `1 << under` are their own digit.
    #[inline(always)]
    pub(super) fn pick(&self, key: u64) -> usize {
        let (key, under) = (key & self.own, self.under);
        let down = u64::BITS - 1 - (key | 1 << under).leading_zeros() - under;
        ((down << under) as usize) + (key >> down) as usize
    }

    /// The lowest key of this digit, or of a later one if no key has it; the highest key and over
    /// when there is none.
    fn lowest(&self, digit: usize) -> u64 {
        let (top, under) = (digit as u64 >> self.under, self.under);
        if top == 0 {
            return digit as u64;
        }
        let (down, first) = (top as u32 - 1, digit as u64 & ((1 << under) - 1) | 1 << under);
        match down + under < u64::BITS {
            true => first << down,
            false => u64::MAX,
        }
    }

    /// The bits that may vary among the keys of `values` digits from `from` on.
    pub(super) fn may(&self, from: usize, values: usize) -> u64 {
        let (low, high) = (self.lowest(from), self.lowest(from + values).saturating_sub(1));
        let differ = low.min(self.own) ^ high.min(self.own).max(low.min(self.own));
        u64::MAX.checked_shr(differ.leading_zeros()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;

    /// The digit follows the order of the keys, stays under `VALUES`, and the keys of digits side
    /// by side differ in no other bits than those told.
    #[test]
    fn pantagruel_float() {
        let mut r = Rng(17);
        for bits in [1u32, 5, 7, 31, 32, 33, 50, 63, 64] {
            let float = Float::of(u64::MAX >> (64 - bits));
            let key = |r: &mut Rng| r.next() >> (64 - bits) >> (r.next() % u64::from(bits));
            let mut keys: Vec<u64> = (0..3000).map(|_| key(&mut r)).collect();
            keys.extend([0, 1, u64::MAX >> (64 - bits)]);
            keys.sort_unstable();
            for pair in keys.windows(2) {
                let (a, b) = (float.pick(pair[0]), float.pick(pair[1]));
                assert!(a <= b && b < VALUES, "{} bits: {:?}", bits, pair);
                assert!(float.lowest(a) <= pair[0] && float.lowest(b) <= pair[1]);
                let may = float.may(a, b - a + 1);
                assert_eq!((pair[0] ^ pair[1]) & !may, 0, "{} bits: {:?}", bits, pair);
            }
            // Keys that share higher bits: these are not looked at.
            if bits < 60 {
                let shared = 5u64 << 61;
                assert!(keys.iter().all(|&k| float.pick(k | shared) == float.pick(k)));
            }
        }
    }
}
