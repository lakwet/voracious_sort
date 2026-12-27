//! The keys of 8 and 16 bits, `bool` and `char`. The first ones and `bool` have so few
//! values that they are counted, whatever the keys: in the window that a sample
//! spans, or over all the values of the type. No split, no slot, no buffer of keys.
//! `char` is sorted by the engine of the 32-bit keys, on its code points.

use super::crew::Crew;
use super::dense::Window;
use super::digits::{key_impl, small_max_32, Key, BUCKETS};
use super::runs::{find, Way};
use crate::v2::engines::small::MERGE_MAX;
use crate::v2::pipelines::devour::{chain32, devour_sort};
use crate::v2::pipelines::gargantua::chain;

/// The threads that reading the keys once must be worth, for more than one to sort them: one
/// alone counts a MB of them in 0.2 ms, what it takes to start two others (1M keys of 8 or 16
/// bits: one thread is 1.5 to 3 times faster than 2 to 8; 5M: slower; Snapdragon X).
const WORTH: usize = 3;

/// Sorts keys of 2 bytes or fewer. Those in order, reversed or in long plateaus first; the
/// crate's sort for those not worth a second thread, or too few for a table of all
/// their values (`dense::tables`).
///
/// `bool` always to the crate's sort: one thread counts them as fast as the memory gives
/// them (0.04 ns per key from 1M to 400M keys, 0.07 with 8 threads; Snapdragon X).
pub(super) fn sort<T: Key>(keys: &mut [T], crew: &Crew) {
    let bits = u64::BITS - T::from_bits(u64::MAX).high(0).leading_zeros();
    if bits == 1 || crew.light(size_of_val(keys)) < WORTH {
        return T::leaf_sort(keys);
    }
    if !super::top::falls(keys) && in_order(keys, crew) || super::runs::plain(keys, crew) {
        return;
    }
    let bits = 8 * T::BYTES as u32;
    let every = Window::exact(0, T::from_bits(u64::MAX).high(0));
    let sample = super::top::sample(keys);
    if !chain::in_window(keys, &sample, bits, crew) && !chain::counted(keys, every, crew) {
        T::leaf_sort(keys);
    }
}

/// Whether `keys` go up all along.
fn in_order<T: Key>(keys: &[T], crew: &Crew) -> bool {
    find(keys, crew).is_some_and(|runs| matches!(runs[..], [(_, Way::Up)] | []))
}

/// `Key::chain_with` of the narrow keys, never split: the crate's sort.
fn no_engine<T: crate::v2::pipelines::devour::DevourSort>(keys: &mut [T], _: &dyn Fn(&mut [T])) {
    devour_sort(keys)
}

/// `Key::chain_with` of `char`: the steps of the 32-bit keys on its code points.
fn chain_char(keys: &mut [char], engine: &dyn Fn(&mut [char])) {
    // SAFETY: `char` has the size and alignment of `u32`; the steps and the engine only
    // move the keys, so that every value left is one of the chars read.
    let points = unsafe { &mut *(keys as *mut [char] as *mut [u32]) };
    chain32::cu32::sort_with(points, &|piece| {
        // SAFETY: as above.
        engine(unsafe { &mut *(piece as *mut [u32] as *mut [char]) })
    })
}

/// The char of a code point, one of those read; no other is written.
#[inline(always)]
fn char_key(point: u32) -> char { char::from_u32(point).unwrap_or_default() }

/// The pairs of `char`, as those of the code points.
fn blocks_char(keys: &mut [char]) -> usize {
    // SAFETY: as in `chain_char`: the keys are only moved.
    super::pairs::blocks_u32(unsafe { &mut *(keys as *mut [char] as *mut [u32]) })
}

/// A signed key's bits in its order, and back.
macro_rules! flipped {
    ($t:ty, $u:ty) => {
        (|k: $t| k as $u ^ <$t>::MIN as $u, |bits: $u| (bits ^ <$t>::MIN as $u) as $t)
    };
}

key_impl!(
    u8 as u8: |k| k, |bits| bits, super::magnitude::unsigned, |_| 0,
        MERGE_MAX, devour_sort, no_engine;
    i8 as u8: flipped!(i8, u8).0, flipped!(i8, u8).1, super::magnitude::signed, |_| 0,
        MERGE_MAX, devour_sort, no_engine;
    u16 as u16: |k| k, |bits| bits, super::magnitude::unsigned, |_| 0,
        MERGE_MAX, devour_sort, no_engine;
    i16 as u16: flipped!(i16, u16).0, flipped!(i16, u16).1, super::magnitude::signed, |_| 0,
        MERGE_MAX, devour_sort, no_engine;
    bool as u8: u8::from, |bits| bits != 0, super::magnitude::unsigned, |_| 0,
        MERGE_MAX, devour_sort, no_engine;
    char as u32: u32::from, char_key, super::magnitude::unsigned, blocks_char,
        small_max_32(), devour_sort, chain_char
);
