//! Run explorations: blocks of 32 pairs compared without branches (the
//! comparisons combined with `&`, so the loop vectorizes), only the failing
//! block searched for the exact position.

use std::convert::TryInto;

/// Pairs compared per block (one vectorized comparison).
const BLOCK: usize = 32;

/// First index `j > start` such that `ok(arr[j - 1], arr[j])` is false, or
/// `arr.len()`.
#[inline(always)]
fn scan_forward<T, F: Fn(&T, &T) -> bool>(arr: &[T], start: usize, ok: F) -> usize {
    let n = arr.len();
    if start + 1 >= n {
        return n;
    }
    let mut i = start;
    while i + BLOCK < n {
        let block: &[T; BLOCK + 1] = arr[i..i + BLOCK + 1].try_into().unwrap();
        let mut good = true;
        for k in 0..BLOCK {
            good &= ok(&block[k], &block[k + 1]);
        }
        if !good {
            break;
        }
        i += BLOCK;
    }
    while i + 1 < n {
        if ok(&arr[i], &arr[i + 1]) {
            i += 1;
        } else {
            return i + 1;
        }
    }
    n
}

/// Smallest `j` in `min..=start` such that `ok(arr[k - 1], arr[k])` holds for
/// every `k` in `j + 1..=start`.
#[inline(always)]
fn scan_backward<T, F: Fn(&T, &T) -> bool>(arr: &[T], start: usize, min: usize, ok: F) -> usize {
    let mut i = start;
    while i >= min + BLOCK {
        let block: &[T; BLOCK + 1] = arr[i - BLOCK..i + 1].try_into().unwrap();
        let mut good = true;
        for k in 0..BLOCK {
            good &= ok(&block[k], &block[k + 1]);
        }
        if !good {
            break;
        }
        i -= BLOCK;
    }
    while i > min {
        if ok(&arr[i - 1], &arr[i]) {
            i -= 1;
        } else {
            break;
        }
    }
    i
}

/// Defines a forward scan, and on x86-64 the one of long arrays, which its twin compiled for AVX2
/// takes over once `LONG` pairs are in order: registers twice as wide, and compares of unsigned
/// keys that the baseline has not (two instructions more per register). Out of line, both: the scan
/// of short arrays stays as small as it was where it is called.
macro_rules! forward {
    ($(#[$doc:meta])* $name:ident, $long:ident, $twin:ident, $ok:tt) => {
        $(#[$doc])*
        #[inline]
        pub fn $name<T: PartialOrd>(arr: &[T], start: usize) -> usize {
            #[cfg(target_arch = "x86_64")]
            if in_registers::<T>() && arr.len() > start + LONGER && x86_detected!("avx2") {
                return $long(arr, start);
            }
            scan_forward(arr, start, |a, b| a $ok b)
        }

        /// The scan of more than `LONGER` keys, by a CPU with AVX2.
        #[cfg(target_arch = "x86_64")]
        #[inline(never)]
        fn $long<T: PartialOrd>(arr: &[T], start: usize) -> usize {
            assert!(x86_detected!("avx2"));
            let end = start + LONG + 1;
            let run = scan_forward(&arr[..end], start, |a, b| a $ok b);
            // SAFETY: the CPU has AVX2.
            if run < end { run } else { unsafe { $twin(arr, end - 1) } }
        }

        #[cfg(target_arch = "x86_64")]
        #[target_feature(enable = "avx2")]
        #[inline(never)]
        unsafe fn $twin<T: PartialOrd>(arr: &[T], start: usize) -> usize {
            scan_forward_by::<LONG, T, _>(arr, start, |a, b| a $ok b)
        }
    };
}

/// Whether the registers compare several of these keys at once: numbers of 8 bytes at most, not
/// arrays, compared one element after the other (`[f32; 2]` in order: the twins take 1.6 times as
/// long), nor 128 bits. A number is aligned on its size.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
const fn in_registers<T>() -> bool { size_of::<T>() <= 8 && align_of::<T>() == size_of::<T>() }

/// Pairs in order before the AVX2 twin of a scan is called, and compared at once by it: an array in
/// disorder leaves before.
#[cfg(target_arch = "x86_64")]
const LONG: usize = 64;

/// The fewest pairs left for which the twin pays its call (keys in order, of 32 and 64 bits, in two
/// code placements: 700 of them 0.91 to 1.16 of the time with it, 2000 0.57 to 0.93, 10 000 0.56 to
/// 0.9; Ryzen 9 3950X and i5-4690K).
#[cfg(target_arch = "x86_64")]
const LONGER: usize = 1000;

forward!(
    /// End (exclusive) of the ascending, descending or constant run from
    /// `start`; the backward scans: its start, not below `min`.
    explore_forward_asc, asc_long, asc_avx2, <=
);
forward!(explore_forward_desc, desc_long, desc_avx2, >=);

/// `scan_forward` with `B` pairs per block (two arrays of `B` keys offset by
/// one, so no bound check either): 16 for 64-bit keys on ARM.
#[inline(always)]
fn scan_forward_by<const B: usize, T, F: Fn(&T, &T) -> bool>(
    arr: &[T],
    start: usize,
    ok: F,
) -> usize {
    let n = arr.len();
    if start + 1 >= n {
        return n;
    }
    let mut i = start;
    while i + B < n {
        let x: &[T; B] = arr[i..i + B].try_into().unwrap();
        let y: &[T; B] = arr[i + 1..i + B + 1].try_into().unwrap();
        let mut good = true;
        for k in 0..B {
            good &= ok(&x[k], &y[k]);
        }
        if !good {
            break;
        }
        i += B;
    }
    while i + 1 < n {
        if ok(&arr[i], &arr[i + 1]) {
            i += 1;
        } else {
            return i + 1;
        }
    }
    n
}

/// `explore_forward_asc` with `B` pairs per block; on x86-64 with AVX2, over `LONGER` keys, by
/// `asc_long` whatever `B` is.
#[inline]
pub fn explore_forward_asc_by<const B: usize, T: PartialOrd>(arr: &[T], start: usize) -> usize {
    #[cfg(target_arch = "x86_64")]
    if in_registers::<T>() && arr.len() > start + LONGER && x86_detected!("avx2") {
        return asc_long(arr, start);
    }
    scan_forward_by::<B, T, _>(arr, start, |a, b| a <= b)
}

/// `explore_forward_desc` with `B` pairs per block; over `LONGER` keys as `explore_forward_asc_by`.
#[inline]
pub fn explore_forward_desc_by<const B: usize, T: PartialOrd>(arr: &[T], start: usize) -> usize {
    #[cfg(target_arch = "x86_64")]
    if in_registers::<T>() && arr.len() > start + LONGER && x86_detected!("avx2") {
        return desc_long(arr, start);
    }
    scan_forward_by::<B, T, _>(arr, start, |a, b| a >= b)
}

#[inline]
pub fn explore_forward_plateau<T: PartialOrd>(arr: &[T], start: usize) -> usize {
    scan_forward(arr, start, |a, b| a == b)
}

#[inline]
pub fn explore_backward_asc<T: PartialOrd>(arr: &[T], start: usize, min: usize) -> usize {
    scan_backward(arr, start, min, |a, b| a <= b)
}

#[inline]
pub fn explore_backward_desc<T: PartialOrd>(arr: &[T], start: usize, min: usize) -> usize {
    scan_backward(arr, start, min, |a, b| a >= b)
}

#[inline]
pub fn explore_backward_plateau<T: PartialOrd>(arr: &[T], start: usize, min: usize) -> usize {
    scan_backward(arr, start, min, |a, b| a == b)
}

#[cfg(test)] mod tests;
