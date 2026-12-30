//! The elements of the arrays of a fixed length (`[u32; 4]`, `[f64; 2]`...) sorted in
//! dictionary order, each read as an unsigned integer that has its place in its type's order
//! (the floats': `total_cmp`): on several threads by `gargantua::arrays`, on one by
//! `pipelines::arrays`.

/// An element of a fixed array that is sorted as one key.
pub(crate) trait Word:
    Copy + Default + Ord + Send + Sync + std::fmt::Debug + 'static
{
    const BITS: u32;
    /// Whether the small words are those of small bits: the keys may then be split on their
    /// magnitude.
    #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
    const UNSIGNED: bool;
    /// Whether it is a float: its high bits are its exponent, which most keys share.
    #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
    const FLOAT: bool = false;
    /// Bits in the words' order.
    fn wide(self) -> u64;
    /// The word whose `wide` is the low bits of `bits`.
    fn low(bits: u64) -> Self;
}

macro_rules! word {
    ($($t:ty),*) => {$(
        impl Word for $t {
            const BITS: u32 = <$t>::BITS;
            #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
            const UNSIGNED: bool = true;
            #[inline(always)]
            fn wide(self) -> u64 { u64::from(self) }
            #[inline(always)]
            fn low(bits: u64) -> Self { bits as $t }
        }
    )*};
}
word!(u8, u16, u32, u64);

macro_rules! signed_word {
    ($($t:ty: $u:ty),*) => {$(
        impl Word for $t {
            const BITS: u32 = <$t>::BITS;
            #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
            const UNSIGNED: bool = false;
            #[inline(always)]
            fn wide(self) -> u64 { (self ^ <$t>::MIN) as $u as u64 }
            #[inline(always)]
            fn low(bits: u64) -> Self { bits as $t ^ <$t>::MIN }
        }
    )*};
}
signed_word!(i32: u32, i64: u64);

/// A float's bits, in the order of `total_cmp`: `$word`.
macro_rules! float_word {
    ($word:ident, $u:ty, $i:ty) => {
        #[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
        #[repr(transparent)]
        pub(crate) struct $word($u);

        impl $word {
            const SIGN: $u = 1 << (<$u>::BITS - 1);
        }

        impl Word for $word {
            const BITS: u32 = <$u>::BITS;
            #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
            const UNSIGNED: bool = false;
            #[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
            const FLOAT: bool = true;
            /// The sign turned over, and with it every bit of a negative float.
            #[inline(always)]
            fn wide(self) -> u64 {
                let negative = (self.0 as $i >> (<$u>::BITS - 1)) as $u;
                (self.0 ^ (negative | Self::SIGN)) as u64
            }
            #[inline(always)]
            fn low(bits: u64) -> Self {
                let bits = bits as $u;
                let negative = (!bits as $i >> (<$u>::BITS - 1)) as $u;
                Self(bits ^ (negative | Self::SIGN))
            }
        }

        impl Ord for $word {
            #[inline(always)]
            fn cmp(&self, o: &Self) -> std::cmp::Ordering { self.wide().cmp(&o.wide()) }
        }

        impl PartialOrd for $word {
            #[inline(always)]
            fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> { Some(self.cmp(o)) }
        }
    };
}
float_word!(F32Word, u32, i32);
float_word!(F64Word, u64, i64);

/// The types whose arrays are sorted as arrays of the words `As`, or of the integers `Int` once
/// they are turned.
///
/// # Safety
/// `As` and `Int` have the size and the alignment of the type, and every bit pattern is a value of
/// the three.
pub(crate) unsafe trait InWords: Copy {
    type As: Word;
    type Int: InWords + Ord + Send + Sync;
    /// Whether `turn` changes anything: the floats'.
    const TURNED: bool = false;
    /// The integer that has in its type's order the place of the element of these bits in its
    /// own; turned again, the element's bits.
    #[inline(always)]
    fn turn(bits: Self::Int) -> Self::Int { bits }
}

macro_rules! in_words {
    ($($t:ty: $as:ty, $int:ty),*) => {$(
        // SAFETY: the same type, or transparent integers of its size and alignment; every bit
        // pattern is a value of an integer.
        unsafe impl InWords for $t { type As = $as; type Int = $int; }
    )*};
}
in_words!(u8: u8, u8, u16: u16, u16, u32: u32, u32, u64: u64, u64, i32: i32, i32, i64: i64, i64);
#[cfg(target_pointer_width = "64")]
in_words!(usize: u64, u64, isize: i64, i64);
#[cfg(target_pointer_width = "32")]
in_words!(usize: u32, u32, isize: i32, i32);

macro_rules! floats_in_words {
    ($($t:ty: $as:ty, $int:ty, $u:ty);*) => {$(
        // SAFETY: integers of the float's size and alignment; every bit pattern is a value of
        // the three.
        unsafe impl InWords for $t {
            type As = $as;
            type Int = $int;
            const TURNED: bool = true;
            /// The bits under the sign of a negative float turned over.
            #[inline(always)]
            fn turn(bits: $int) -> $int { bits ^ ((bits >> (<$int>::BITS - 1)) as $u >> 1) as $int }
        }
    )*};
}
floats_in_words!(f32: F32Word, i32, u32; f64: F64Word, i64, u64);

/// The arrays as arrays of the integers of their bits.
pub(crate) fn ints<E: InWords, const N: usize>(arr: &mut [[E; N]]) -> &mut [[E::Int; N]] {
    // SAFETY: arrays of the elements' layout and values (`InWords`); same borrow.
    unsafe { &mut *(arr as *mut [[E; N]] as *mut [[E::Int; N]]) }
}

/// Every element turned (`InWords::turn`): into the integers sorted in its place, or back.
pub(crate) fn turn<E: InWords, const N: usize>(arr: &mut [[E; N]]) {
    if E::TURNED {
        ints(arr).iter_mut().for_each(|array| *array = array.map(E::turn));
    }
}

/// The most words of 32 bits compared as one integer (`before`). Four took 1.2 to 1.7 times as long
/// as one after the other in random arrays (Ryzen 9 3950X, Core Ultra 185H), 1.05 on an Apple M2.
const PACKED: usize = 3;

/// Whether more than 16 bytes, or 8, are compared by their first 16, or 8, as one integer before
/// all of them are (`memcmp`, a call: with it alone, arrays of 32 bytes took up to twice as long on
/// x86; on an Apple M2, 0.93 of the time).
const FIRST_BYTES: bool = !cfg!(target_arch = "aarch64");

/// Whether the array `a` comes before `b`. Up to `PACKED` words of 32 or 64 bits that 128 bits
/// hold, or 16 bytes: compared as one integer, with no branch on each word. The other bytes: all at
/// once (`FIRST_BYTES`). The other words: one after the other up to the first ones that differ.
#[inline(always)]
pub(crate) fn before<W: Word, const N: usize>(a: &[W; N], b: &[W; N]) -> bool {
    const WIDE: usize = size_of::<u128>();
    let bytes = |words: &[W; N]| -> u128 {
        u128::from_be_bytes(std::array::from_fn(|i| words[i].wide() as u8))
    };
    let half = |words: &[W; N]| -> u64 {
        u64::from_be_bytes(std::array::from_fn(|i| words[i].wide() as u8))
    };
    let whole = |words: &[W; N]| -> u128 {
        words.iter().fold(0, |all, word| all.unbounded_shl(W::BITS) | u128::from(word.wide()))
    };
    match W::BITS {
        8 if N == WIDE => bytes(a) < bytes(b),
        8 if FIRST_BYTES && N > WIDE => match (bytes(a), bytes(b)) {
            (x, y) if x != y => x < y,
            _ => a < b,
        },
        8 if FIRST_BYTES && N > WIDE / 2 && N < WIDE => match (half(a), half(b)) {
            (x, y) if x != y => x < y,
            _ => a < b,
        },
        32 | 64 if N <= PACKED && size_of::<[W; N]>() <= WIDE => whole(a) < whole(b),
        _ => a < b,
    }
}

/// Sorts the arrays by comparing them (`before`), where they are.
pub(crate) fn sort_compared<W: Word, const N: usize>(arr: &mut [[W; N]]) {
    use std::cmp::Ordering::{Equal, Greater, Less};
    // The sort asks for `Less` alone.
    arr.sort_unstable_by(|a, b| match (before(a, b), before(b, a)) {
        (true, _) => Less,
        (_, true) => Greater,
        _ => Equal,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Rng;

    /// `before` and `sort_compared` against the arrays' own order: arrays of every width up to 32
    /// bytes, which differ from one word on, the first, the last or none; every element type.
    #[test]
    fn miri_arrays_compared() {
        fn check<W: Word, const N: usize>() {
            let mut rng = Rng(91);
            let mut arrays: Vec<[W; N]> = vec![[W::low(5); N]; 4];
            for at in 0..N {
                for bits in [0, 1, u64::MAX, rng.next(), rng.next() >> 40] {
                    let mut array = [W::low(5); N];
                    array[at] = W::low(bits);
                    array[N - 1 - at / 2] = W::low(rng.next());
                    arrays.push(array);
                }
            }
            for a in &arrays {
                for b in &arrays {
                    assert_eq!(before(a, b), a < b, "{:?} {:?}", a, b);
                }
            }
            let mut want = arrays.clone();
            want.sort();
            sort_compared(&mut arrays);
            assert_eq!(arrays, want);
        }
        check::<u8, 1>();
        check::<u8, 5>();
        check::<u8, 8>();
        check::<u8, 9>();
        check::<u8, 16>();
        check::<u8, 17>();
        check::<u8, 32>();
        check::<u16, 3>();
        check::<u16, 8>();
        check::<u16, 9>();
        check::<u32, 1>();
        check::<u32, 3>();
        check::<u32, 4>();
        check::<i32, 5>();
        check::<F32Word, 3>();
        check::<u64, 1>();
        check::<u64, 2>();
        check::<i64, 3>();
        check::<F64Word, 2>();
        check::<F64Word, 4>();
        sort_compared::<u32, 0>(&mut [[]; 9]);
    }
}
