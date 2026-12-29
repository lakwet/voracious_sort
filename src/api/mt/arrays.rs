//! The arrays of a fixed length on several threads.

use super::{sealed, MtSortable};
use crate::engines::gargantua::arrays::of_narrow;
use crate::engines::gargantua::words::of_arrays;
use crate::pipelines::gargantua as pipeline;

impl<const N: usize> sealed::Sealed for [u64; N] {}
impl<const N: usize> MtSortable for [u64; N] {
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        pipeline::sort(of_arrays(keys), Self::SMALL, threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
}

macro_rules! mt_sortable_arrays {
    ($($w:ty),*) => {$(
        impl<const N: usize> sealed::Sealed for [$w; N] {}
        impl<const N: usize> MtSortable for [$w; N] {
            fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
                pipeline::sort(of_narrow(keys), Self::SMALL, threads, low_memory)
            }

            fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
        }
    )*};
}
mt_sortable_arrays!(u8, u16, u32);

/// The arrays of `usize` as arrays of the words of that width.
#[cfg(target_pointer_width = "64")]
type SizedWord = u64;
#[cfg(target_pointer_width = "32")]
type SizedWord = u32;
#[cfg(target_pointer_width = "16")]
type SizedWord = u16;

impl<const N: usize> sealed::Sealed for [usize; N] {}
impl<const N: usize> MtSortable for [usize; N] {
    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        // SAFETY: `usize` has the size, the alignment and the values of `SizedWord` on
        // this target, so the arrays have those of the arrays of it; same borrow.
        let words = unsafe { &mut *(keys as *mut [Self] as *mut [[SizedWord; N]]) };
        <[SizedWord; N]>::crew_sort(words, threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { keys.sort_unstable() }
}
