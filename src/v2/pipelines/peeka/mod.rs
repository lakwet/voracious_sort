//! The multithread sort (`RadixSort::voracious_mt_sort`, feature `voracious_multithread`): a copy
//! of the 1.x peeka sort (the Regions sort of Obeya, Kahssay, Fan and Shun, SPAA 2019, with the
//! Verge pre-processing), in place and unstable, so that the v2 no longer calls the 1.x code. The
//! keys are sorted as unsigned integers (the v2 encodings: signed keys with their sign bit
//! flipped, floats in their total order, `char` and `bool` as they are), written back decoded;
//! the leaves and the small arrays go to the v2 single-thread chains. The 1.x parameters are
//! kept as they were (radix, block sizes, the sizes below which the standard parallel sort or
//! the single-thread sort take the array): a first version, to be measured and reworked.

mod local;
mod rec;
pub(crate) mod regions;
#[cfg(test)] mod tests;

use crate::v2::detectors::verge::verge_sort_preprocessing_fast;
use crate::v2::engines::merge::merge_runs;
use crate::v2::pipelines::devour::{devour_sort, DevourSort};
use rayon::prelude::*;
use rayon::ThreadPoolBuilder;

/// Arrays (and parts) of at most this many keys: the single-thread sort (1.x: 128 000).
pub(super) const FALLBACK: usize = 128_000;

/// The unsigned keys the peeka sort reads digits of.
pub(crate) trait Key: Copy + Ord + Send + Sync + DevourSort + 'static {
    const BITS: usize;
    /// The `bits` low bits set.
    fn low_mask(bits: usize) -> Self;
    /// `(self & mask) >> shift`.
    fn digit(self, mask: Self, shift: usize) -> usize;
    /// Bits needed to write the key.
    fn bit_len(self) -> usize;
    fn shl(self, s: usize) -> Self;
    fn shr(self, s: usize) -> Self;
}

macro_rules! key {
    ($($u:ty),*) => {$(
        impl Key for $u {
            const BITS: usize = <$u>::BITS as usize;
            #[inline(always)]
            fn low_mask(bits: usize) -> Self {
                if bits >= <$u as Key>::BITS { <$u>::MAX } else { ((1 as $u) << bits) - 1 }
            }
            #[inline(always)]
            fn digit(self, mask: Self, shift: usize) -> usize { ((self & mask) >> shift) as usize }
            #[inline(always)]
            fn bit_len(self) -> usize { (<$u>::BITS - self.leading_zeros()) as usize }
            #[inline(always)]
            fn shl(self, s: usize) -> Self { self.checked_shl(s as u32).unwrap_or(0) }
            #[inline(always)]
            fn shr(self, s: usize) -> Self { self.checked_shr(s as u32).unwrap_or(0) }
        }
    )*};
}
key!(u8, u16, u32, u64, u128);

/// The digit's place: `level` digits of `radix` bits read after `offset` bits (from the left),
/// `max_level` digits in all, `radix_range` buckets.
#[derive(Clone, Copy, Debug)]
pub(super) struct Params {
    pub(super) level: usize,
    pub(super) radix: usize,
    pub(super) offset: usize,
    pub(super) max_level: usize,
    pub(super) radix_range: usize,
}

impl Params {
    fn new(level: usize, radix: usize, offset: usize, max_level: usize) -> Params {
        Params { level, radix, offset, max_level, radix_range: 1 << radix }
    }
    fn new_level(&self, level: usize) -> Params { Params { level, ..*self } }
}

/// The bits skipped on the left (the zeros above the largest key, rounded down to whole digits
/// of `radix` bits) and the digits left, for keys whose largest is `max`.
fn offset_and_levels<U: Key>(max: U, radix: usize) -> (usize, usize) {
    let (bits, count) = (U::BITS, max.bit_len());
    let offset = if count % radix == 0 {
        bits - count
    } else {
        bits.saturating_sub((count / radix + 1) * radix)
    };
    let rest = bits - offset;
    (offset, rest.div_ceil(radix))
}

/// The peeka sort of unsigned keys: in the current rayon pool (the caller's when called from a
/// pool's task: no thread created, idle threads steal its tasks) when `thread_n` is 0, else in a
/// pool of `thread_n` threads built for the call (1.x's behaviour). Runs found and set aside by
/// Verge, the rest sorted by the regions recursion, then the runs merged.
pub(crate) fn peeka<U: Key>(arr: &mut [U], radix: usize, block_size: usize, thread_n: usize) {
    if arr.len() <= FALLBACK {
        devour_sort(arr);
        return;
    }
    if thread_n == 0 {
        peeka_here(arr, radix, block_size);
    } else {
        let pool = ThreadPoolBuilder::new().num_threads(thread_n).build().unwrap();
        pool.install(|| peeka_here(arr, radix, block_size));
    }
}

/// `peeka` in the current rayon pool.
fn peeka_here<U: Key>(arr: &mut [U], radix: usize, block_size: usize) {
    let size = arr.len();
    let mut separators = verge_sort_preprocessing_fast::<U, false>(arr, &|part: &mut [U]| {
        if part.is_empty() {
            return;
        }
        let max = part.par_iter().copied().max().unwrap();
        let (offset, max_level) = offset_and_levels(max, radix);
        if max_level > 0 {
            rec::peeka_rec(part, Params::new(0, radix, offset, max_level), block_size, size);
        }
    });
    merge_runs(arr, &mut separators);
}

/// The block size of the 1.x integers: 1 150 000 keys up to 32 bits, 650 000 beyond; from 5e9
/// keys the Regions sort's blocks (5000).
fn int_blocks<U: Key>(n: usize) -> usize {
    if (n as u64) >= 5_000_000_000 {
        5000
    } else if U::BITS <= 32 {
        1_150_000
    } else {
        650_000
    }
}

/// Unsigned keys: up to 256 keys and below `FALLBACK` the single-thread sort, else peeka.
pub(crate) fn sort_unsigned<U: Key>(arr: &mut [U], thread_n: usize) {
    let blocks = int_blocks::<U>(arr.len());
    peeka(arr, 8, blocks, thread_n);
}

/// The 1.x chunk sizes of `f32` / `f64` / `char` by array size (beyond 5e9 keys: 5000).
fn chunk_size(table: &[(u64, usize)], n: usize) -> usize {
    table.iter().find(|&&(below, _)| (n as u64) < below).map_or(5000, |&(_, c)| c)
}

const F32_CHUNKS: [(u64, usize); 5] = [
    (1_000_000, 100_000),
    (2_000_000, 150_000),
    (10_000_000, 200_000),
    (600_000_000, 150_000),
    (5_000_000_000, 200_000),
];
const F64_CHUNKS: [(u64, usize); 5] = [
    (1_000_000, 75_000),
    (7_000_000, 100_000),
    (10_000_000, 150_000),
    (300_000_000, 200_000),
    (5_000_000_000, 300_000),
];
const CHAR_CHUNKS: [(u64, usize); 3] =
    [(5_000_000, 100_000), (900_000_000, 200_000), (5_000_000_000, 300_000)];

/// `f64` in the total order: up to 800 000 keys the standard parallel sort (1.x), else the
/// encoded bits through peeka, decoded.
pub(crate) fn sort_f64(arr: &mut [f64], thread_n: usize) {
    use crate::v2::pipelines::ravenous::f64_bits;
    if arr.len() <= 800_000 {
        arr.par_sort_unstable_by(|a, b| a.total_cmp(b));
        return;
    }
    let chunk = chunk_size(&F64_CHUNKS, arr.len());
    let bits = f64_bits::bits(arr);
    bits.par_iter_mut().for_each(|b| *b = f64_bits::encode(*b));
    peeka(bits, 8, chunk, thread_n);
    bits.par_iter_mut().for_each(|b| *b = f64_bits::decode(*b));
}

/// `f32`, as `f64`.
pub(crate) fn sort_f32(arr: &mut [f32], thread_n: usize) {
    use crate::v2::pipelines::ravenous::f32_bits;
    if arr.len() <= 800_000 {
        arr.par_sort_unstable_by(|a, b| a.total_cmp(b));
        return;
    }
    let chunk = chunk_size(&F32_CHUNKS, arr.len());
    let bits = f32_bits::bits(arr);
    bits.par_iter_mut().for_each(|b| *b = f32_bits::encode(*b));
    peeka(bits, 8, chunk, thread_n);
    bits.par_iter_mut().for_each(|b| *b = f32_bits::decode(*b));
}

/// `char` as `u32` (their order), digits of 7 bits (1.x); up to 900 000 keys the standard
/// parallel sort.
pub(crate) fn sort_char(arr: &mut [char], thread_n: usize) {
    if arr.len() <= 900_000 {
        arr.par_sort_unstable();
        return;
    }
    let chunk = chunk_size(&CHAR_CHUNKS, arr.len());
    // SAFETY: char and u32 have the same size and alignment; the sort only moves the values
    // (a permutation), so every u32 written back is one of the chars read.
    let keys = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<u32>(), arr.len()) };
    peeka(keys, 7, chunk, thread_n);
}

/// `bool` as `u8`, one-bit digits, blocks of 75 000 (1.x); below 1 000 000 keys the standard
/// parallel sort.
pub(crate) fn sort_bool(arr: &mut [bool], thread_n: usize) {
    if arr.len() < 1_000_000 {
        arr.par_sort_unstable();
        return;
    }
    // SAFETY: bool and u8 have the same size and alignment; the sort only moves the values
    // (0 and 1), so every byte written back is a valid bool.
    let keys = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<u8>(), arr.len()) };
    peeka(keys, 1, 75_000, thread_n);
}

/// Signed keys through their unsigned twin with the sign bit flipped (the integers' order), back.
macro_rules! signed {
    ($name:ident, $s:ty, $u:ty) => {
        pub(crate) fn $name(arr: &mut [$s], thread_n: usize) {
            const TOP: $u = 1 << (<$u>::BITS - 1);
            if arr.len() <= FALLBACK {
                devour_sort(arr);
                return;
            }
            // SAFETY: same size and alignment, every bit pattern valid for both types.
            let keys =
                unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<$u>(), arr.len()) };
            keys.par_iter_mut().for_each(|k| *k ^= TOP);
            sort_unsigned(keys, thread_n);
            keys.par_iter_mut().for_each(|k| *k ^= TOP);
        }
    };
}
signed!(sort_i8, i8, u8);
signed!(sort_i16, i16, u16);
signed!(sort_i32, i32, u32);
signed!(sort_i64, i64, u64);
signed!(sort_i128, i128, u128);

/// `usize` / `isize` as the unsigned / signed integers of the pointer width.
pub(crate) fn sort_usize(arr: &mut [usize], thread_n: usize) {
    #[cfg(target_pointer_width = "64")]
    type W = u64;
    #[cfg(target_pointer_width = "32")]
    type W = u32;
    #[cfg(target_pointer_width = "16")]
    type W = u16;
    // SAFETY: usize and W have the same size, alignment and bit patterns.
    let keys = unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<W>(), arr.len()) };
    sort_unsigned(keys, thread_n);
}

pub(crate) fn sort_isize(arr: &mut [isize], thread_n: usize) {
    // SAFETY: isize and the signed integer of the pointer width have the same layout.
    #[cfg(target_pointer_width = "64")]
    sort_i64(
        unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<i64>(), arr.len()) },
        thread_n,
    );
    #[cfg(target_pointer_width = "32")]
    sort_i32(
        unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<i32>(), arr.len()) },
        thread_n,
    );
    #[cfg(target_pointer_width = "16")]
    sort_i16(
        unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr().cast::<i16>(), arr.len()) },
        thread_n,
    );
}
