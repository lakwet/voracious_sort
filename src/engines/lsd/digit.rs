//! Where an LSD digit is taken in a key. The library takes plain windows
//! (`Shift`); trials can pass other digits (packed bits) to the same
//! histograms and passes.

/// A digit of a key: its bucket among `R`.
pub(crate) trait Digit<K>: Copy {
    /// Bucket of `key` (below `R`).
    fn get<const R: usize>(self, key: K) -> usize;
    /// The digit holds the top bits of a `bits`-bit key.
    fn is_top<const R: usize>(self, bits: u32) -> bool;
    /// The shift of a plain window of `log2(R)` bits, else `None`.
    fn shift(self) -> Option<u32>;
}

/// The window of `log2(R)` bits at this shift.
#[derive(Clone, Copy)]
pub(crate) struct Shift(pub(crate) u32);

macro_rules! shift_digit {
    ($($uint:ty),*) => {$(
        impl Digit<$uint> for Shift {
            #[inline(always)]
            fn get<const R: usize>(self, key: $uint) -> usize {
                ((key >> self.0) as usize) & (R - 1)
            }

            #[inline(always)]
            fn is_top<const R: usize>(self, bits: u32) -> bool {
                self.0 as usize + R.trailing_zeros() as usize >= bits as usize
            }

            #[inline(always)]
            fn shift(self) -> Option<u32> { Some(self.0) }
        }
    )*};
}

shift_digit!(u8, u16, u32, u64, u128);
