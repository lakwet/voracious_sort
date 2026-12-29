//! # Devour sort: radix sort for integers (and `char`; `bool`: count and fills)
//!
//! The public entry and its trait, and the decision chain of each type (one
//! file per type; u16 and i16 share the generic `narrow16`, u32 and i32
//! `chain32`, u64 and i64 `chain64`). Shared here:
//! the key encodings (`keys`) and the 128-bit helpers (`wide128`). The
//! chains order the steps; the detectors (`detectors`), the engines and
//! merges (`engines`) and the shared path (`pipelines`) live apart, the
//! parts proper to one chain as macros invoked in its module.

pub(crate) mod keys;
pub(crate) mod wide128;

pub(crate) mod bool;
pub(crate) mod char;
pub(crate) mod i128;
pub(crate) mod i16;
pub(crate) mod i32;
pub(crate) mod i64;
pub(crate) mod i8;
#[macro_use]
pub(crate) mod narrow16;

#[macro_use]
pub(crate) mod profile32;
#[macro_use]
pub(crate) mod chain32;
pub(crate) mod chain64;
pub(crate) mod narrow64;
pub(crate) mod profile64;
pub(crate) mod u128;
pub(crate) mod u16;
pub(crate) mod u32;
pub(crate) mod u64;
pub(crate) mod u8;

/// The levels of sorted runs that one thread merges at most before a sort on several: 16 runs. On
/// 2 to 64 runs of random keys of 32 and 64 bits, 100 000 to 500 000 of them (Apple M2, Snapdragon
/// X, Core Ultra 185H): 2 % over the best choice of each case on average; 4 runs, 9 %; any number
/// of runs, 5 %. With 8 runs, saws of floats took 1.8 times as long (M2).
#[cfg(feature = "voracious_multithread")]
pub(crate) fn crowd_levels() -> usize {
    use crate::engines::gargantua::tuned::{get, Tuned};
    get(Tuned::Levels, 5) - 1
}

#[cfg(test)] mod tests;

mod sealed {
    pub trait Sealed {}
    macro_rules! sealed {
        ($($t:ty),*) => { $(impl Sealed for $t {})* };
    }
    sealed!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, char, bool);
}

/// Integer types, `char` and `bool`, sortable by [`devour_sort`].
pub trait DevourSort: sealed::Sealed + Copy + Ord {
    #[doc(hidden)]
    /// Sorts `arr` by the chain of the type.
    fn devour_sort_impl(arr: &mut [Self]);
}

/// Sorts slices of `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`,
/// `i32`, `i64`, `i128`, `isize`, `char` or `bool`.
///
/// ```
/// use voracious_radix_sort::devour_sort;
///
/// let mut v = vec![5i64, -3, 12, 0, -40];
/// devour_sort(&mut v);
/// assert_eq!(v, vec![-40, -3, 0, 5, 12]);
/// ```
#[inline]
pub fn devour_sort<T: DevourSort>(arr: &mut [T]) { T::devour_sort_impl(arr); }

/// Each type: its own chain (`types`).
macro_rules! own_chain {
    ($($t:ident),*) => {$(
        impl DevourSort for $t {
            #[inline]
            fn devour_sort_impl(arr: &mut [$t]) {
                crate::pipelines::devour::$t::sort(arr);
            }
        }
    )*};
}
own_chain!(u8, i8, u16, i16, u32, i32, u64, i64, u128, i128, char, bool);

/// `usize` / `isize`: sorted as the integer of the same width.
macro_rules! pointer_width {
    ($t:ty, $as:ty) => {
        impl DevourSort for $t {
            #[inline]
            fn devour_sort_impl(arr: &mut [$t]) {
                const _: () = assert!(std::mem::size_of::<$t>() == std::mem::size_of::<$as>());
                // SAFETY: same size, alignment and value representation.
                let same = unsafe {
                    std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut $as, arr.len())
                };
                <$as as DevourSort>::devour_sort_impl(same);
            }
        }
    };
}

#[cfg(target_pointer_width = "64")]
pointer_width!(usize, u64);
#[cfg(target_pointer_width = "64")]
pointer_width!(isize, i64);
#[cfg(target_pointer_width = "32")]
pointer_width!(usize, u32);
#[cfg(target_pointer_width = "32")]
pointer_width!(isize, i32);
#[cfg(target_pointer_width = "16")]
pointer_width!(usize, u16);
#[cfg(target_pointer_width = "16")]
pointer_width!(isize, i16);

/// Dev only (feature `ab`): the switches and helpers of the A/B trials of this
/// module (`ab_flags.rs`), re-exported here so that their paths stay the same.
#[cfg(feature = "ab")]
mod ab_flags;
#[cfg(feature = "ab")]
#[allow(unused_imports)]
pub(crate) use ab_flags::*;

// The 32-bit chains (u32 / i32 / f32 and char): the large keys back to the
// DLSD.
/// Beyond `DLSD_MAX` keys, keys whose `key - min` fits this many
/// bits on a sample go to the DLSD (two exact digits), except on
/// older Intel cores (Ryzen: Normale 16, EightDup, Bimodal
/// 0.62-0.70; Haswell: Prefix 20b, Int 0..n 1.12-1.21).
pub(crate) const BIG_BITS: u32 = 22;

/// With large pages (Apple), spans up to 24 bits: two exact 12-bit
/// digits, their 4096 write streams within reach of the TLB. M2,
/// cold, against the rivals: Timestamps 1M 0.84-0.90 of the time,
/// Int 0..n 5M-10M 0.54-0.60; u32 / i32 lost cells at 5M-10M
/// 3-5 -> 2-4.
pub(crate) const BIG_BITS_LARGE_PAGES: u32 = 25;

/// The span limit of `big_to_dlsd`: `BIG_BITS_LARGE_PAGES` with
/// large pages, else `BIG_BITS`.
#[inline(always)]
pub(crate) fn big_bits() -> u32 {
    if crate::cache::large_pages() {
        BIG_BITS_LARGE_PAGES
    } else {
        BIG_BITS
    }
}
