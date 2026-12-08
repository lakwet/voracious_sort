//! Repair of nearly sorted arrays: a sorted array in which a few elements
//! are out of place (e.g. a few swaps of distant elements).
//!
//! One pass keeps the elements in order, compacted to the front, and sets
//! the misplaced ones aside: an element smaller than the last kept one is
//! set aside, unless the last kept one is the misplaced one (the element is
//! still >= the kept one before it), in which case that last kept one is set
//! aside instead. The few elements set aside are then sorted and inserted
//! back from the end, by binary search and block moves: the whole array is
//! moved once.
//!
//! The number of elements set aside is bounded along the way: beyond the
//! budget the repair gives up, after putting the elements set aside back
//! behind the kept ones (the array is then a permutation of the input whose
//! prefix is sorted), so the caller sorts it as usual. On random data it
//! gives up after a few dozen elements.

use crate::v2::runs::verge::explore_forward_asc;

/// Close moves of long blocks by our own loop on Windows x86 only: the
/// `memmove` of Windows on x86 (`rep movsb`) is several times slower when
/// source and destination are under 64 bytes apart, the case of the repair
/// (Core Ultra 185H, 5 rounds: i64 Desc1pm 5000 keys 2.03 -> 0.86 ns per key,
/// u32 Almost Asc / Desc 100k 0.41-0.45 of the time, 1M 0.60-0.63, u64 / i64
/// 10k-1M 0.55-0.93; Linux x86 and Windows ARM were already at 0.48-0.59 on
/// Desc1pm). Short blocks keep `memmove`, fast there (u32 Almost 1000-10000:
/// 1.04-1.06 with our loop on every block).
const OWN_SHIFT: bool = cfg!(all(windows, target_arch = "x86_64"));
/// Source and destination closer than this many bytes: our loop.
const OWN_SHIFT_DISTANCE: usize = 64;
/// Blocks of at least this many bytes: our loop (shorter: `memmove`).
const OWN_SHIFT_MIN_BYTES: usize = 4096;

/// Moves `arr[from..from + len]` to start at `to` (the ranges may overlap):
/// `copy_within`, or on Windows x86 a loop of our own for a long block moved
/// by a few elements (`OWN_SHIFT`).
#[inline]
fn shift<T: Copy>(arr: &mut [T], from: usize, len: usize, to: usize) {
    let size = std::mem::size_of::<T>();
    if OWN_SHIFT
        && from != to
        && from.abs_diff(to) * size < OWN_SHIFT_DISTANCE
        && len * size >= OWN_SHIFT_MIN_BYTES
    {
        assert!(from + len <= arr.len() && to + len <= arr.len());
        let p = arr.as_mut_ptr();
        // SAFETY: both ranges are inside `arr` (checked above); front to
        // back when moving down and back to front when moving up, so each
        // element is read before it is overwritten.
        unsafe {
            if to < from {
                for k in 0..len {
                    p.add(to + k).write(p.add(from + k).read());
                }
            } else {
                for k in (0..len).rev() {
                    p.add(to + k).write(p.add(from + k).read());
                }
            }
        }
    } else {
        arr.copy_within(from..from + len, to);
    }
}

/// Most kept elements set aside at once by `misplaced_tail`.
const TAIL_MAX: usize = 8;

/// When `x = arr[i]` is below the last two kept elements: either `x` is
/// misplaced (too small), or several of the last kept ones are (too large:
/// two large elements moved side by side, frequent in random swaps). In the
/// second case the next element is below the last kept one too; returns the
/// number of last kept elements above `x` (at most `TAIL_MAX`), else `None`.
/// Out of line: it runs on misplaced elements only.
#[cold]
#[inline(never)]
// `!(a < b)`, not `a >= b`: keys only partially ordered (floats).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn misplaced_tail<T: Copy + PartialOrd>(arr: &[T], kept: usize, i: usize, x: T) -> Option<usize> {
    if i + 1 >= arr.len() || !(arr[i + 1] < arr[kept - 1]) {
        return None;
    }
    let mut k = 2;
    while k <= TAIL_MAX && k <= kept {
        if k == kept || arr[kept - 1 - k] <= x {
            return Some(k);
        }
        k += 1;
    }
    None
}

/// Repairs `arr` if it is ascending except for a few misplaced elements.
/// Returns `true` if `arr` is sorted, `false` if the repair gave up (`arr`
/// is then a permutation of the input).
pub fn repair_ascending<T: Copy + PartialOrd>(arr: &mut [T]) -> bool {
    repair_ascending_from(arr, 0)
}

/// `repair_ascending` when `arr[..sorted]` is already known to be ascending.
pub fn repair_ascending_from<T: Copy + PartialOrd>(arr: &mut [T], sorted: usize) -> bool {
    #[cfg(feature = "ab")]
    if crate::v2::devour::AB_REPAIR_INPLACE.load(std::sync::atomic::Ordering::Relaxed) {
        return repair_ascending_inplace(arr, sorted);
    }
    let n = arr.len();
    let mut aside: Vec<T> = Vec::new();
    // The sorted prefix is found by the fast (vectorizable) scan: nothing is
    // written there.
    let mut kept = explore_forward_asc(arr, sorted.saturating_sub(1));
    let mut i = kept;
    // Indices of the last 8 elements set aside (ring), for the density test.
    let mut recent = [0usize; 8];
    let mut recent_count = 0;
    while i < n {
        let x = arr[i];
        let keep = if arr[kept - 1] <= x {
            arr[kept] = x;
            kept += 1;
            true
        } else if kept >= 2 && arr[kept - 2] <= x {
            // The last kept element is the misplaced one (too large).
            aside.push(arr[kept - 1]);
            arr[kept - 1] = x;
            true
        } else if let Some(k) = misplaced_tail(arr, kept, i, x) {
            // The last `k` kept elements are the misplaced ones.
            aside.extend_from_slice(&arr[kept - k..kept]);
            kept -= k;
            arr[kept] = x;
            kept += 1;
            true
        } else {
            aside.push(x);
            false
        };
        if aside.len() > recent_count {
            // Misplaced elements of a nearly sorted array are isolated: 8
            // of them within 64 elements means a disordered region.
            recent[recent_count % 8] = i;
            recent_count = aside.len();
            if recent_count >= 8 && i - recent[recent_count % 8] < 64 {
                return give_up(arr, kept, &aside);
            }
        }
        if aside.len() > 8 + (i + 1) / 32 {
            return give_up(arr, kept, &aside);
        }
        i += 1;
        if keep && i < n {
            // The ascending run following a kept element is kept as a block.
            let end = explore_forward_asc(arr, i - 1);
            if end > i {
                if kept != i {
                    shift(arr, i, end - i, kept);
                }
                kept += end - i;
                i = end;
            }
        }
    }
    if !aside.is_empty() {
        aside.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
        insert_from_end(arr, kept, &aside);
    }
    true
}

/// Dev only (feature `ab`, `AB_REPAIR_INPLACE`): `repair_ascending_from`
/// where a local inversion (the key below the last kept one but above the
/// one before, the next key not below the last kept) is swapped in place
/// instead of setting the last kept key aside: no hole, the later runs
/// stay where they are. The rest as `repair_ascending_from`.
/// Dev only (feature `ab`): repair counters (keys handled one by one, run
/// extensions, keys covered by them, keys set aside).
#[cfg(feature = "ab")]
pub static AB_REPAIR_COUNTS: [std::sync::atomic::AtomicU64; 4] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 4];

#[cfg(feature = "ab")]
fn repair_ascending_inplace<T: Copy + PartialOrd>(arr: &mut [T], sorted: usize) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    let n = arr.len();
    let mut aside: Vec<T> = Vec::new();
    let mut kept = explore_forward_asc(arr, sorted.saturating_sub(1));
    let mut i = kept;
    let mut recent = [0usize; 8];
    let mut recent_count = 0;
    while i < n {
        AB_REPAIR_COUNTS[0].fetch_add(1, Relaxed);
        let x = arr[i];
        let keep = if arr[kept - 1] <= x {
            arr[kept] = x;
            kept += 1;
            true
        } else if kept >= 2 && arr[kept - 2] <= x {
            if far_outlier(arr, kept, i) {
                // The last kept key is above this one and the next: it is
                // the misplaced one (as `repair_ascending_from`).
                aside.push(arr[kept - 1]);
                arr[kept - 1] = x;
                true
            } else {
                // A local inversion (the next key is not below the last
                // kept one): `x` goes before it, no hole left (Timestamps
                // f32: noise at each step of the values).
                arr[kept] = arr[kept - 1];
                arr[kept - 1] = x;
                kept += 1;
                false
            }
        } else if let Some(j) = local_slot(arr, kept, i, x) {
            // Local noise (the next key is not below the last kept one and
            // `x` fits within `REACH` keys back): inserted there, no hole.
            arr.copy_within(j..kept, j + 1);
            arr[j] = x;
            kept += 1;
            false
        } else if let Some(k) = misplaced_tail(arr, kept, i, x) {
            aside.extend_from_slice(&arr[kept - k..kept]);
            kept -= k;
            arr[kept] = x;
            kept += 1;
            true
        } else {
            aside.push(x);
            false
        };
        if aside.len() > recent_count {
            recent[recent_count % 8] = i;
            recent_count = aside.len();
            if recent_count >= 8 && i - recent[recent_count % 8] < 64 {
                return give_up(arr, kept, &aside);
            }
        }
        if aside.len() > 8 + (i + 1) / 32 {
            return give_up(arr, kept, &aside);
        }
        i += 1;
        if keep && i < n {
            let end = explore_forward_asc(arr, i - 1);
            AB_REPAIR_COUNTS[1].fetch_add(1, Relaxed);
            AB_REPAIR_COUNTS[2].fetch_add((end - i) as u64, Relaxed);
            if end > i {
                if kept != i {
                    shift(arr, i, end - i, kept);
                }
                kept += end - i;
                i = end;
            }
        }
    }
    AB_REPAIR_COUNTS[3].fetch_add(aside.len() as u64, Relaxed);
    if !aside.is_empty() {
        aside.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap());
        insert_from_end(arr, kept, &aside);
    }
    true
}

/// Dev only (feature `ab`): the last kept key is a far outlier when the next
/// `OUTLIER_REACH` keys all stay below it (Almost Asc: a large key swapped
/// far ahead): set aside as `repair_ascending_from` does; otherwise the keys
/// below it are local noise (Timestamps f32), handled in place.
#[cfg(feature = "ab")]
fn far_outlier<T: Copy + PartialOrd>(arr: &[T], kept: usize, i: usize) -> bool {
    const OUTLIER_REACH: usize = 16;
    let last = arr[kept - 1];
    let end = (i + 1 + OUTLIER_REACH).min(arr.len());
    end > i + 1 && arr[i + 1..end].iter().all(|&y| y < last)
}

/// Dev only (feature `ab`): where `x = arr[i]`, below the last two kept keys,
/// goes when it is local noise: some of the next `REACH` keys come back to the
/// last kept one (not a far outlier) and a kept key `<= x` lies within
/// `REACH` keys back; the slot after it.
#[cfg(feature = "ab")]
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn local_slot<T: Copy + PartialOrd>(arr: &[T], kept: usize, i: usize, x: T) -> Option<usize> {
    const REACH: usize = 16;
    if far_outlier(arr, kept, i) {
        return None;
    }
    let lo = kept.saturating_sub(REACH);
    let mut j = kept - 1;
    while j > lo && arr[j - 1] > x {
        j -= 1;
    }
    if j == 0 || arr[j - 1] <= x {
        Some(j)
    } else {
        None
    }
}

/// The repair gives up: the elements set aside go back behind the kept ones
/// (the array is a permutation of the input, to be sorted as usual).
#[cold]
fn give_up<T: Copy>(arr: &mut [T], kept: usize, aside: &[T]) -> bool {
    arr[kept..kept + aside.len()].copy_from_slice(aside);
    false
}

/// Inserts the sorted `aside` into the sorted `arr[..kept]` (the array has
/// room for them after it), from the end: each element set aside goes after
/// the kept elements <= it, the kept elements above it move once.
fn insert_from_end<T: Copy + PartialOrd>(arr: &mut [T], kept: usize, aside: &[T]) {
    let (mut end, mut write) = (kept, arr.len());
    for &x in aside.iter().rev() {
        let p = arr[..end].partition_point(|y| *y <= x);
        let len = end - p;
        shift(arr, p, len, write - len);
        write -= len + 1;
        arr[write] = x;
        end = p;
    }
    debug_assert_eq!(write, end);
}

#[cfg(test)] mod tests;
