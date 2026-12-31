//! The pointer-sized integers: sorted as the fixed-width integers of their size, the same
//! bits in the same order.

/// The unsigned and the signed integers as wide as `usize`.
#[cfg(target_pointer_width = "64")]
pub(crate) type Wide = (u64, i64);
#[cfg(target_pointer_width = "32")]
pub(crate) type Wide = (u32, i32);
#[cfg(target_pointer_width = "16")]
pub(crate) type Wide = (u16, i16);

/// `keys` as the unsigned integers of their width.
pub(crate) fn of_usize(keys: &mut [usize]) -> &mut [<Wide as Pair>::Unsigned] { cast(keys) }

/// `keys` as the signed integers of their width.
pub(crate) fn of_isize(keys: &mut [isize]) -> &mut [<Wide as Pair>::Signed] { cast(keys) }

/// The two integers of a width.
pub(crate) trait Pair {
    type Unsigned;
    type Signed;
}

impl<U, S> Pair for (U, S) {
    type Unsigned = U;
    type Signed = S;
}

/// Integers read as integers of the same width.
trait Same<To> {}
impl Same<<Wide as Pair>::Unsigned> for usize {}
impl Same<<Wide as Pair>::Signed> for isize {}

fn cast<From: Same<To>, To>(keys: &mut [From]) -> &mut [To] {
    const { assert!(size_of::<From>() == size_of::<To>()) };
    const { assert!(align_of::<From>() == align_of::<To>()) };
    // SAFETY: `Same` is only between integers of one width and one sign (the assertion
    // checks the layout): every value of one is a value of the other, the slice keeps its
    // length and nothing else reads it while the result lives.
    unsafe { std::slice::from_raw_parts_mut(keys.as_mut_ptr().cast(), keys.len()) }
}
