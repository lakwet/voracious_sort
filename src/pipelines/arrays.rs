//! The arrays of a fixed length of numbers (`[u32; 2]`, `[f64; 2]`, `[u8; 16]`...) on one
//! thread, in dictionary order: the first element first, each in its type's order. Those of 128
//! bits at most are sorted as one integer, in place when an integer has their size, else by that
//! integer as a key; the longer ones by comparing, the floats as the integers of their bits (by
//! their first 128 bits as a key, then by comparing: no faster but where the first elements
//! repeat).

use super::devour::{devour_sort, DevourSort};
use super::famished::famished_sort_unstable_by_key;
use crate::detectors::inspect::presorted::presorted;
use crate::engines::elements::{ints, sort_compared, turn, InWords, Word};

/// Arrays under which comparing costs less than two more passes over them.
const SMALL: usize = 64;

/// An integer as large as some arrays: their elements side by side, the first one on top.
trait Packed: Copy {
    fn pack<W: Word, const N: usize>(words: [W; N]) -> Self;
    fn unpack<W: Word, const N: usize>(self) -> [W; N];
}

macro_rules! packed {
    ($($t:ty),*) => {$(
        impl Packed for $t {
            #[inline(always)]
            fn pack<W: Word, const N: usize>(words: [W; N]) -> Self {
                // The shift is under the integer's width: one element alone has no other above.
                words.iter().fold(0, |all, w| all.unbounded_shl(W::BITS) | w.wide() as $t)
            }
            #[inline(always)]
            fn unpack<W: Word, const N: usize>(self) -> [W; N] {
                std::array::from_fn(|i| W::low((self >> ((N - 1 - i) as u32 * W::BITS)) as u64))
            }
        }
    )*};
}
packed!(u32, u64, u128);

/// The arrays as arrays of words, in the words' order.
fn words<E: InWords, const N: usize>(arr: &mut [[E; N]]) -> &mut [[E::As; N]] {
    // SAFETY: arrays of the elements' layout and values (`InWords`); same borrow.
    unsafe { &mut *(arr as *mut [[E; N]] as *mut [[E::As; N]]) }
}

/// Sorts arrays as large as an integer `U`, as such integers, where they are; false, nothing
/// done, if they do not lie where such integers may.
fn as_integers<W: Word, const N: usize, U: Packed + DevourSort>(arr: &mut [[W; N]]) -> bool {
    assert_eq!(size_of::<U>(), size_of::<[W; N]>());
    if !(arr.as_ptr() as usize).is_multiple_of(align_of::<U>()) {
        return false;
    }
    // SAFETY: of one size, aligned for `U` (just checked); an integer has a value for every bit
    // pattern, and so do the words (`InWords`), so each place may be read as one or the other.
    let keys = unsafe { &mut *(arr as *mut [[W; N]] as *mut [U]) };
    let at = |key: &U| -> [W; N] {
        // SAFETY: as above.
        unsafe { *(key as *const U).cast::<[W; N]>() }
    };
    keys.iter_mut().for_each(|key| *key = U::pack(at(key)));
    devour_sort(keys);
    arr.iter_mut().for_each(|array| {
        // SAFETY: as above.
        let key = unsafe { *(array as *const [W; N]).cast::<U>() };
        *array = key.unpack();
    });
    true
}

/// Sorts the arrays.
pub(crate) fn sort_arrays<E: InWords, const N: usize>(arr: &mut [[E; N]]) {
    match packs(arr) {
        // Arrays in order, or in the reverse one, need no integers made of them.
        true => {
            if presorted(words(arr)).is_err() {
                sort_packed(words(arr))
            }
        },
        false => by_comparing(arr),
    }
}

/// Whether `arr` is worth sorting by integers that hold its arrays (`sort_packed`).
fn packs<A>(arr: &[A]) -> bool { arr.len() >= SMALL && size_of::<A>() <= size_of::<u128>() }

/// Sorts a bucket of the multithread sort on the calling thread, as `sort_arrays` but for the
/// longer arrays of floats, compared in their own order. By comparing, without the buffer that
/// the integers take, the buckets of 128 KiB and more: up to three times slower (Apple M2).
#[cfg(any(test, feature = "ab", feature = "voracious_multithread"))]
pub(crate) fn sort_bucket<W: Word, const N: usize>(arr: &mut [[W; N]]) {
    match packs(arr) {
        true => sort_packed(arr),
        false => sort_compared(arr),
    }
}

/// Sorts arrays of 128 bits at most as one integer each, or by it.
fn sort_packed<W: Word, const N: usize>(arr: &mut [[W; N]]) {
    let done = match size_of::<[W; N]>() {
        4 => as_integers::<_, N, u32>(arr),
        8 => as_integers::<_, N, u64>(arr),
        16 => as_integers::<_, N, u128>(arr),
        _ => false,
    };
    match size_of::<[W; N]>() {
        _ if done => {},
        0..=8 => famished_sort_unstable_by_key(arr, |&k| u64::pack(k)),
        _ => famished_sort_unstable_by_key(arr, |&k| u128::pack(k)),
    }
}

/// Sorts the arrays by comparing. The floats turned into integers first, and back: comparing
/// them in their own order, two or three operations more each time, takes a third to a half
/// more (Apple M2, `[f32; 3]` and `[f64; 2]` against the integers of their size).
fn by_comparing<E: InWords, const N: usize>(arr: &mut [[E; N]]) {
    turn(arr);
    sort_compared(words(ints(arr)));
    turn(arr);
}

/// Sorts the arrays with no buffer.
pub(crate) fn sort_arrays_in_place<E: InWords, const N: usize>(arr: &mut [[E; N]]) {
    by_comparing(arr)
}

#[cfg(test)] mod tests;
