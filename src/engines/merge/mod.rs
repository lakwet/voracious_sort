//! Merging sorted segments (after Verge): rounds of 2-way merges.

mod bidir;
mod classic;
mod gallop;
mod gap;
mod organ;
pub(crate) use gap::merge_asc_desc;
pub(crate) use organ::quarters;
pub(crate) mod kway;
mod predictable;
pub(crate) mod simd;
mod two_way;

pub(crate) use predictable::{dense_merge, predictable_merge};

/// Unpredictable merges of 32- and 64-bit keys go by blocks in vector
/// registers (`simd`), where the branch-free merge waits on each load; up
/// to `SIMD_LEVELS` merge levels they are merged instead of sorting the
/// whole array by radix (`merges_unpredictable`).
pub(crate) const SIMD_LEVELS: usize = 3;

/// Whether the SIMD block merge applies to keys of type `T`.
pub(crate) fn simd_applies<T: 'static>() -> bool {
    simd_flip::<T>().is_some_and(|(w, _)| w == 64 || simd::available())
}

/// Keys the vector merge takes: (bits, mode of `simd::Lane::key`): u32,
/// i32, f32 (32 bits), u64, i64, f64 (64 bits; modes 0 unsigned, 1 signed,
/// 2 float).
fn simd_flip<T: 'static>() -> Option<(u32, u8)> {
    let w64 = simd::available64();
    use std::any::TypeId;
    let t = TypeId::of::<T>();
    if t == TypeId::of::<u32>() {
        Some((32, 0))
    } else if t == TypeId::of::<i32>() {
        Some((32, 1))
    } else if t == TypeId::of::<f32>() {
        Some((32, 2))
    } else if w64 && t == TypeId::of::<u64>() {
        Some((64, 0))
    } else if w64 && t == TypeId::of::<i64>() {
        Some((64, 1))
    } else if w64 && SIMD_F64 && t == TypeId::of::<f64>() {
        Some((64, 2))
    } else {
        None
    }
}

/// The vector merge on f64 keys: off. The f64 path (mode 2 of the 64-bit
/// network in `simd.rs`, tested correct) is kept but never runs: the f64
/// radix sort beat it on ARM, unlike for u64 / i64, and converting the keys
/// once left it mixed. To measure on x86 before removing it.
pub(crate) const SIMD_F64: bool = false;

/// Whether unpredictable merges of `n` keys of type `T` are merged by
/// vector blocks instead of sorted by radix: 32-bit keys at every size,
/// 64-bit keys from the size whose radix buffer comes as fresh pages
/// (`FRESH_BUFFER`; below, the radix sort in the cache wins). Ryzen 9 3950X,
/// cold, two loop alignments: Runs 8 17 000-50 000 keys 0.36-0.58 of the
/// time (from 2^16 keys before).
pub(crate) fn simd_rule_applies<T: 'static>(n: usize) -> bool {
    let min64 = crate::cache::FRESH_BUFFER / 8;
    simd_applies::<T>() && simd_flip::<T>().is_some_and(|(w, _)| w == 32 || n >= min64)
}

/// Dispatches an out-of-place balanced merge to the x86-64 AVX2 block merge
/// when it beats the scalar 4-chain merge: 32-bit primitive keys from 8 + 8
/// elements (the public sort on two sorted runs of 50 000 to a million keys:
/// x0.57 to x0.88 of the time; Zen 2, Core Ultra 185H, Haswell). 64-bit keys
/// stay on the 4 chains: their AVX2 block merge (`simd::avx2_64`) took mostly
/// x1.05 to x1.7 of the time on 2 to 8 runs of 32 000 to a million keys on the
/// same three processors.
pub(super) fn try_merge_avx2<T: Copy + PartialOrd + 'static>(
    a: &[T],
    b: &[T],
    dst: &mut [T],
) -> bool {
    if !simd::avx2_available() || a.len() < 8 || b.len() < 8 {
        return false;
    }
    // SAFETY: `T` is one of the primitive key types matched by `simd_flip`,
    // with the exact same layout as `u32` or `u64`.
    unsafe {
        macro_rules! go {
            ($u:ty, $f:ident, $m:literal) => {
                simd::$f::<$m>(
                    std::slice::from_raw_parts(a.as_ptr() as *const $u, a.len()),
                    std::slice::from_raw_parts(b.as_ptr() as *const $u, b.len()),
                    std::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut $u, dst.len()),
                )
            };
        }
        match simd_flip::<T>() {
            Some((32, 0)) => {
                go!(u32, merge_u32, 0);
                true
            },
            Some((32, 1)) => {
                go!(u32, merge_u32, 1);
                true
            },
            Some((32, _)) => {
                go!(u32, merge_u32, 2);
                true
            },
            _ => false,
        }
    }
}

/// Balanced merge of `a` and `b` into `dst`, two-ended: branchy when the
/// interleaving is predictable, else the SIMD block merge where it applies,
/// else branch-free.
fn merge_balanced<T: Copy + PartialOrd + 'static>(a: &[T], b: &[T], dst: &mut [T]) {
    // Predictable interleavings: the branchy two-ended merge (the branch
    // predictor runs ahead); irregular ones: SIMD blocks, else branch-free.
    let predictable = predictable::predictable_pair(a, b);
    if predictable {
        merge_bidir::<T, true>(a, b, dst);
        return;
    }
    if simd_applies::<T>() && a.len() >= 4 && b.len() >= 4 {
        // SAFETY: `T` is one of the key types of `simd_flip` (checked by
        // `TypeId`), of the width given there: the same layout as u32 / u64.
        unsafe {
            macro_rules! go {
                ($u:ty, $f:ident, $m:literal) => {
                    simd::$f::<$m>(
                        std::slice::from_raw_parts(a.as_ptr() as *const $u, a.len()),
                        std::slice::from_raw_parts(b.as_ptr() as *const $u, b.len()),
                        std::slice::from_raw_parts_mut(dst.as_mut_ptr() as *mut $u, dst.len()),
                    )
                };
            }
            match simd_flip::<T>() {
                Some((32, 0)) => go!(u32, merge_u32, 0),
                Some((32, 1)) => go!(u32, merge_u32, 1),
                Some((32, _)) => go!(u32, merge_u32, 2),
                Some((_, 0)) => go!(u64, merge_u64, 0),
                Some((_, 1)) => go!(u64, merge_u64, 1),
                _ => go!(u64, merge_u64, 2),
            }
        }
        return;
    }
    merge_bidir::<T, false>(a, b, dst);
}

use bidir::merge_bidir;
use gallop::GALLOP_MIN;
use two_way::{merge_in_place, INSERT_MAX};

/// Merges the sorted segments delimited by `separators` (stable), pairs of
/// neighbours per round. From 3 segments, in the cache, the rounds alternate
/// between the array and a buffer (ping-pong: no copy back after each
/// merge); else each merge is done in place.
pub(crate) fn merge_runs<T: Copy + PartialOrd + 'static>(
    arr: &mut [T],
    separators: &mut Vec<usize>,
) {
    if separators.len() <= 2 {
        return;
    }
    // Ping-pong while the array and its buffer fit in a quarter of the L2,
    // from 4096 keys.
    let bytes = 2 * arr.len() * std::mem::size_of::<T>();
    if separators.len() >= 4
        && arr.len() >= 4096
        && bytes <= crate::cache::budget(crate::cache::Budget::PingPong) / 4
    {
        pingpong(arr, separators);
        return;
    }
    // Beyond the cache: the k-way merge of kwaymerge (buffer n / 2, allocated
    // here). In the cache the older merges stay faster: ping-pong, or
    // two-ended into the scratch and copied back (by SIMD blocks for 32-bit
    // keys).
    let in_cache =
        std::mem::size_of_val(arr) <= crate::cache::budget(crate::cache::Budget::MergeTwoWay) / 2;
    if !in_cache {
        kway::hybrid(arr, separators, &mut Vec::new());
        let n = arr.len();
        separators.clear();
        separators.extend([0, n]);
        return;
    }
    // Several merges: allocate the scratch once (as the original merge).
    let mut copy: Vec<T> =
        if separators.len() > 3 { vec![arr[0]; arr.len() / 2 + 2] } else { Vec::new() };
    while separators.len() > 2 {
        let half = (separators.len() - 1) / 2;
        for i in 0..half {
            let i2 = i * 2;
            merge_in_place(
                arr,
                &mut copy,
                separators[i2],
                separators[i2 + 1],
                separators[i2 + 2],
                separators.len() == 3,
            );
        }
        for i in 0..half {
            separators.remove(i + 1);
        }
    }
}

/// `merge_runs` of the two runs `arr[..m]` and `arr[m..]` without a vector
/// of separators (a heap allocation per call: a fifth of a 500-key sort with
/// one key out of place); the k-way merge beyond the cache as there.
pub(crate) fn merge_two<T: Copy + PartialOrd + 'static>(arr: &mut [T], m: usize) {
    let n = arr.len();
    if m == 0 || m >= n {
        return;
    }
    let in_cache =
        std::mem::size_of_val(arr) <= crate::cache::budget(crate::cache::Budget::MergeTwoWay) / 2;
    if !in_cache {
        kway::hybrid(arr, &[0, m, n], &mut Vec::new());
        return;
    }
    merge_in_place(arr, &mut Vec::new(), 0, m, n, true);
}

/// Whether the `n - p` keys after a sorted prefix of `p` keys are few
/// enough for the merge's insertion path (at most `INSERT_MAX`): sorted and
/// inserted (`insert_tail`), they cost less than any pass that reads every
/// key (a count, a radix pass, a detector).
#[inline(always)]
pub(crate) fn short_tail(n: usize, p: usize) -> bool { p < n && n - p <= INSERT_MAX }

/// The short tail `arr[p..]` (`short_tail`) after the sorted prefix
/// `arr[..p]`: sorted, then inserted by the merge's insertion path (binary
/// searches and block moves, each key of the prefix moved at most once) at
/// every size (`merge_two` takes the k-way merge beyond the cache).
pub(crate) fn insert_tail<T: Copy + Ord + 'static>(arr: &mut [T], p: usize) {
    debug_assert!(short_tail(arr.len(), p));
    arr[p..].sort_unstable();
    merge_in_place(arr, &mut Vec::new(), 0, p, arr.len(), true);
}

/// The sorted runs `arr[..m]` and `arr[m..]` merged: a short right run
/// (`short_tail`) inserted at every size, else `merge_two`.
pub(crate) fn merge_tail<T: Copy + PartialOrd + 'static>(arr: &mut [T], m: usize) {
    if short_tail(arr.len(), m) {
        merge_in_place(arr, &mut Vec::new(), 0, m, arr.len(), true);
    } else {
        merge_two(arr, m);
    }
}

/// Unpredictable merges of runs by SIMD blocks (instead of the radix sort):
/// 32-bit keys by ping-pong rounds at every size (the block merges stream
/// through memory, buffer n); 64-bit keys by the k-way merge (buffer n / 2:
/// they reach this from `FRESH_BUFFER` bytes, where every page of the
/// buffer faults).
pub(crate) fn merge_runs_simd<T: Copy + PartialOrd + 'static>(
    arr: &mut [T],
    separators: &mut Vec<usize>,
) {
    if separators.len() <= 2 {
        return;
    }
    // Floats: the whole array turned into unsigned keys of the same order
    // once, merged as u32 / u64, turned back. Converting each block inside
    // the vector merge cost twice as much: LLVM no longer kept the four
    // streams in registers and the block choice became a branch.
    match simd_flip::<T>() {
        Some((32, 2)) => {
            // SAFETY: `T` is f32 (checked by `TypeId` in `simd_flip`): 32 bits.
            let keys =
                unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut u32, arr.len()) };
            keys.iter_mut().for_each(|k| *k ^= (((*k as i32) >> 31) as u32) | (1 << 31));
            pingpong(keys, separators);
            keys.iter_mut().for_each(|k| *k ^= (*k >> 31).wrapping_sub(1) | (1 << 31));
            return;
        },
        Some((64, 2)) => {
            // SAFETY: `T` is f64 (checked by `TypeId` in `simd_flip`): 64 bits.
            let keys =
                unsafe { std::slice::from_raw_parts_mut(arr.as_mut_ptr() as *mut u64, arr.len()) };
            keys.iter_mut().for_each(|k| *k ^= (((*k as i64) >> 63) as u64) | (1 << 63));
            pingpong(keys, separators);
            keys.iter_mut().for_each(|k| *k ^= (*k >> 63).wrapping_sub(1) | (1 << 63));
            return;
        },
        _ => {},
    }
    if std::mem::size_of::<T>() == 8 {
        kway::hybrid(arr, separators, &mut Vec::new());
        let n = arr.len();
        separators.clear();
        separators.extend([0, n]);
        return;
    }
    pingpong(arr, separators);
}

/// Ping-pong rounds (see `merge_runs`).
fn pingpong<T: Copy + PartialOrd + 'static>(arr: &mut [T], separators: &mut Vec<usize>) {
    let n = arr.len();
    let mut buf: Vec<T> = vec![arr[0]; n];
    let mut in_buf = false;
    while separators.len() > 2 {
        {
            let (src, dst): (&[T], &mut [T]) =
                if in_buf { (&buf[..], &mut arr[..]) } else { (&arr[..], &mut buf[..]) };
            let segs = separators.len() - 1;
            let mut i = 0;
            while i + 1 < segs {
                let (s, m, e) = (separators[i], separators[i + 1], separators[i + 2]);
                merge_out(&src[s..m], &src[m..e], &mut dst[s..e]);
                i += 2;
            }
            if i < segs {
                let (s, e) = (separators[i], separators[i + 1]);
                dst[s..e].copy_from_slice(&src[s..e]);
            }
        }
        in_buf = !in_buf;
        let half = (separators.len() - 1) / 2;
        for i in 0..half {
            separators.remove(i + 1);
        }
    }
    if in_buf {
        arr.copy_from_slice(&buf[..n]);
    }
}

/// Stable merge of the sorted runs `a` (first) and `b` into `dst`, out of
/// place: blocks already in order copied whole; balanced runs by the
/// two-ended branch-free merge; skewed runs by stretches, element by
/// element up to `GALLOP_MIN`, then galloping and one block copy.
fn merge_out<T: Copy + PartialOrd + 'static>(a: &[T], b: &[T], dst: &mut [T]) {
    if a.is_empty() || b.is_empty() || a[a.len() - 1] <= b[0] {
        dst[..a.len()].copy_from_slice(a);
        dst[a.len()..].copy_from_slice(b);
        return;
    }
    // Head and tail blocks already ordered against the other run.
    let head = b.partition_point(|x| *x < a[0]);
    let tail = a.len() - a.partition_point(|x| *x <= b[b.len() - 1]);
    let len = dst.len();
    dst[..head].copy_from_slice(&b[..head]);
    dst[len - tail..].copy_from_slice(&a[a.len() - tail..]);
    let (a, b) = (&a[..a.len() - tail], &b[head..]);
    let dst = &mut dst[head..len - tail];
    if a.is_empty() || b.is_empty() {
        dst[..a.len()].copy_from_slice(a);
        dst[a.len()..].copy_from_slice(b);
        return;
    }
    // Balanced runs: the two-ended merge (as the in-place version).
    if 4 * (a.len().min(b.len()) as u64) >= a.len() as u64 + b.len() as u64 {
        merge_balanced(a, b, dst);
        return;
    }
    // Skewed runs: stretches, galloping from `GALLOP_MIN` on.
    let (mut i, mut j, mut k) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        // Stretch of `a` not above b[j] (stable: a first on ties).
        let v = b[j];
        let mut c = 0;
        while c < GALLOP_MIN && i + c < a.len() && a[i + c] <= v {
            c += 1;
        }
        if c == GALLOP_MIN {
            c += a[i + c..].partition_point(|x| *x <= v);
        }
        dst[k..k + c].copy_from_slice(&a[i..i + c]);
        i += c;
        k += c;
        if i == a.len() {
            break;
        }
        // Stretch of `b` below a[i].
        let v = a[i];
        let mut c = 0;
        while c < GALLOP_MIN && j + c < b.len() && b[j + c] < v {
            c += 1;
        }
        if c == GALLOP_MIN {
            c += b[j + c..].partition_point(|x| *x < v);
        }
        dst[k..k + c].copy_from_slice(&b[j..j + c]);
        j += c;
        k += c;
    }
    dst[k..k + (a.len() - i)].copy_from_slice(&a[i..]);
    k += a.len() - i;
    dst[k..].copy_from_slice(&b[j..]);
}

/// `merge_out`, for the engines that merge runs of their own.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn merge_two_out<T: Copy + PartialOrd + 'static>(a: &[T], b: &[T], dst: &mut [T]) {
    merge_out(a, b, dst)
}

#[cfg(test)] mod tests;
