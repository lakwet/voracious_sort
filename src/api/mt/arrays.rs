//! The arrays of a fixed length on several threads.

use super::{sealed, MtSortable};
use crate::engines::gargantua::arrays::of_narrow;
use crate::engines::gargantua::words::of_arrays;
use crate::pipelines::arrays::sort_arrays;
use crate::pipelines::gargantua::{self as pipeline, comparing, Small};

impl<const N: usize> sealed::Sealed for [u64; N] {}
impl<const N: usize> MtSortable for [u64; N] {
    const SMALL: Small = Small::Arrays;

    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        pipeline::sort(of_arrays(keys), Self::SMALL, threads, low_memory)
    }

    fn compared(keys: &mut [Self], threads: usize, low_memory: bool) -> bool {
        comparing::sort(of_arrays(keys), threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { sort_arrays(keys) }
}

macro_rules! mt_sortable_arrays {
    ($($w:ty),*) => {$(
        impl<const N: usize> sealed::Sealed for [$w; N] {}
        impl<const N: usize> MtSortable for [$w; N] {
            const SMALL: Small = Small::Arrays;

            fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
                pipeline::sort(of_narrow(keys), Self::SMALL, threads, low_memory)
            }

            fn compared(keys: &mut [Self], threads: usize, low_memory: bool) -> bool {
                comparing::sort(of_narrow(keys), threads, low_memory)
            }

            fn alone_sort(keys: &mut [Self]) { sort_arrays(keys) }
        }
    )*};
}
mt_sortable_arrays!(u8, u16, u32, i32, i64, isize, f32, f64);

/// The arrays of `usize` as arrays of the words of that width.
#[cfg(target_pointer_width = "64")]
type SizedWord = u64;
#[cfg(target_pointer_width = "32")]
type SizedWord = u32;
#[cfg(target_pointer_width = "16")]
type SizedWord = u16;

fn sized<const N: usize>(keys: &mut [[usize; N]]) -> &mut [[SizedWord; N]] {
    // SAFETY: `usize` has the size, the alignment and the values of `SizedWord` on this target,
    // so the arrays have those of the arrays of it; same borrow.
    unsafe { &mut *(keys as *mut [[usize; N]] as *mut [[SizedWord; N]]) }
}

impl<const N: usize> sealed::Sealed for [usize; N] {}
impl<const N: usize> MtSortable for [usize; N] {
    const SMALL: Small = Small::Arrays;

    fn crew_sort(keys: &mut [Self], threads: usize, low_memory: bool) {
        <[SizedWord; N]>::crew_sort(sized(keys), threads, low_memory)
    }

    fn compared(keys: &mut [Self], threads: usize, low_memory: bool) -> bool {
        <[SizedWord; N]>::compared(sized(keys), threads, low_memory)
    }

    fn alone_sort(keys: &mut [Self]) { sort_arrays(keys) }
}
