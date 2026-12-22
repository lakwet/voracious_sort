//! In-place MSD radix sort.
//!
//! `msd`: records by a key, unstably (equal keys may come out in any
//! order). What the freedom buys: an in-place MSD radix sort on the records
//! (no buffer, no (key, index) pairs): each pass counts one byte of the
//! key, then moves every record to its bucket by cycles of swaps (American
//! flag sort, McIlroy, Bostic & McIlroy 1993; the cycle loop as in
//! Skarupke's ska_sort 2016; Regions sort, Obeya et al. 2019, runs the same
//! moves in parallel), and recurses in each bucket. Own code.

/// Buckets up to this many records: sorted by comparisons.
const SMALL: usize = 64;

/// Sorts `arr` by its encoded keys by the in-place MSD radix sort, keys
/// already known to lie in `lo..=hi`.
pub(crate) fn msd<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E, lo: u128, hi: u128) {
    if hi == lo {
        return;
    }
    if hi - lo <= u64::MAX as u128 {
        let key = |x: &T| (enc(x) - lo) as u64;
        pass(arr, &key, 0, (hi - lo) as u64);
    } else {
        let key = |x: &T| enc(x) - lo;
        pass(arr, &key, 0, hi - lo);
    }
}

/// Key types of the passes: u64 when the range fits.
trait Digits: Copy + Ord + std::ops::BitXor<Output = Self> {
    /// Bounds of the key type.
    const ZERO: Self;
    const MAX: Self;
    /// The byte of the key at `shift`.
    fn digit(self, shift: u32) -> usize;
    /// Significant bits of the key (its width minus its leading zeros).
    fn bits(self) -> u32;
}

impl Digits for u64 {
    const ZERO: Self = 0;
    const MAX: Self = u64::MAX;
    #[inline(always)]
    fn digit(self, shift: u32) -> usize { ((self >> shift) & 0xFF) as usize }
    #[inline(always)]
    fn bits(self) -> u32 { 64 - self.leading_zeros() }
}

impl Digits for u128 {
    const ZERO: Self = 0;
    const MAX: Self = u128::MAX;
    #[inline(always)]
    fn digit(self, shift: u32) -> usize { ((self >> shift) & 0xFF) as usize }
    #[inline(always)]
    fn bits(self) -> u32 { 128 - self.leading_zeros() }
}

/// One MSD pass on the keys of `arr`, known to lie in `lo..=hi` (`lo <
/// hi`): the byte below their common prefix, then each bucket on its own
/// range (the count notes each bucket's smallest and largest key: a bucket
/// of equal keys is done, common bytes are skipped without a pass).
fn pass<T, K: Digits, F: Fn(&T) -> K>(arr: &mut [T], key: &F, lo: K, hi: K) {
    let n = arr.len();
    if n <= SMALL {
        insertion(arr, key);
        return;
    }
    let shift = (lo ^ hi).bits().saturating_sub(8);
    let mut count = [0usize; 256];
    let mut blo = [K::MAX; 256];
    let mut bhi = [K::ZERO; 256];
    for x in arr.iter() {
        let k = key(x);
        let d = k.digit(shift);
        count[d] += 1;
        blo[d] = blo[d].min(k);
        bhi[d] = bhi[d].max(k);
    }
    let mut head = [0usize; 256];
    let mut tail = [0usize; 256];
    let mut sum = 0;
    for b in 0..256 {
        head[b] = sum;
        sum += count[b];
        tail[b] = sum;
    }
    cycles(arr, key, shift, &mut head, &tail);
    let mut start = 0;
    for b in 0..256 {
        let end = tail[b];
        if end - start > 1 && blo[b] != bhi[b] {
            // A bucket's keys share the bits above `shift`, so the next
            // pass works below it and the depth is bounded. A key function
            // that returns other keys on each call breaks that: insertion
            // then (it ends whatever the keys) instead of recursing on the
            // same range until the stack overflows.
            if (blo[b] ^ bhi[b]).bits() <= shift {
                pass(&mut arr[start..end], key, blo[b], bhi[b]);
            } else {
                #[cfg(test)]
                INSERTION_GUARD.with(|c| c.set(c.get() + 1));
                insertion(&mut arr[start..end], key);
            }
        }
        start = end;
    }
}

#[cfg(test)]
thread_local! {
    /// Buckets finished by insertion because their keys did not share the
    /// bits above the pass (a key function returning other keys): tests.
    pub(crate) static INSERTION_GUARD: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Cycles: the record at the head of bucket `b` goes to the head of its own
/// bucket, the record found there comes back, until one belongs. For records
/// the cycles beat the rounds of `permute`.
fn cycles<T, K: Digits, F: Fn(&T) -> K>(
    arr: &mut [T],
    key: &F,
    shift: u32,
    head: &mut [usize; 256],
    tail: &[usize; 256],
) {
    for b in 0..256 {
        while head[b] < tail[b] {
            let i = head[b];
            let mut d = key(&arr[i]).digit(shift);
            while d != b {
                let j = head[d];
                head[d] = j + 1;
                arr.swap(i, j);
                d = key(&arr[i]).digit(shift);
            }
            head[b] = i + 1;
        }
    }
}

/// Insertion sort by key (small buckets).
fn insertion<T, K: Digits, F: Fn(&T) -> K>(arr: &mut [T], key: &F) {
    for i in 1..arr.len() {
        let k = key(&arr[i]);
        let mut j = i;
        while j > 0 && key(&arr[j - 1]) > k {
            j -= 1;
        }
        if j < i {
            arr[j..=i].rotate_right(1);
        }
    }
}

/// In-place permutation of `arr` into buckets (ska sort's swap loop): bucket
/// `b` spans `heads[b]..ends[b]` (its first free slot to its end), `digit`
/// gives the bucket of an element. Rounds over the unsorted part of every
/// bucket, each element swapped to the next free slot of its bucket. The
/// largest bucket is never scanned: it is complete when the others are.
/// Used by the rollercoaster (`roller`) on keys; records take `cycles`.
///
/// # Safety
///
/// The regions `heads[b]..ends[b]` split `0..arr.len()` in order, and the
/// length of each is the number of elements of `arr` whose `digit` is `b`
/// (so every digit is below `heads.len()`): the writes go unchecked to the
/// next free slot of a digit's region.
#[inline(always)]
pub(crate) unsafe fn permute<T, D: Fn(&T) -> usize>(
    arr: &mut [T],
    heads: &mut [usize],
    ends: &[usize],
    digit: D,
) {
    let mut todo: Vec<usize> = (0..heads.len()).filter(|&b| ends[b] > heads[b]).collect();
    if let Some(pos) = (0..todo.len()).max_by_key(|&i| ends[todo[i]] - heads[todo[i]]) {
        todo.swap_remove(pos);
    }
    let p = arr.as_mut_ptr();
    // SAFETY: every index read or written is a slot of a bucket region,
    // below `arr.len()`: `o` runs over `heads[b]..ends[b]` and the head of a
    // bucket stays below its end while elements of that bucket remain to
    // place (the contract: the regions hold exactly the elements of each
    // digit).
    while !todo.is_empty() {
        todo.retain(|&b| {
            let (start, end) = (heads[b], ends[b]);
            let mut o = start;
            unsafe {
                while o + 4 <= end {
                    let d0 = digit(&*p.add(o));
                    let d1 = digit(&*p.add(o + 1));
                    let d2 = digit(&*p.add(o + 2));
                    let d3 = digit(&*p.add(o + 3));
                    if d0 == d1 && d0 == d2 && d0 == d3 {
                        // Same bucket: one counter update instead of a chain
                        // of 4 dependent ones (same swaps as below).
                        let i = heads[d0];
                        heads[d0] += 4;
                        std::ptr::swap(p.add(o), p.add(i));
                        std::ptr::swap(p.add(o + 1), p.add(i + 1));
                        std::ptr::swap(p.add(o + 2), p.add(i + 2));
                        std::ptr::swap(p.add(o + 3), p.add(i + 3));
                        o += 4;
                        continue;
                    }
                    let i0 = heads[d0];
                    heads[d0] += 1;
                    let i1 = heads[d1];
                    heads[d1] += 1;
                    let i2 = heads[d2];
                    heads[d2] += 1;
                    let i3 = heads[d3];
                    heads[d3] += 1;
                    std::ptr::swap(p.add(o), p.add(i0));
                    std::ptr::swap(p.add(o + 1), p.add(i1));
                    std::ptr::swap(p.add(o + 2), p.add(i2));
                    std::ptr::swap(p.add(o + 3), p.add(i3));
                    o += 4;
                }
                while o < end {
                    let d = digit(&*p.add(o));
                    std::ptr::swap(p.add(o), p.add(heads[d]));
                    heads[d] += 1;
                    o += 1;
                }
            }
            heads[b] < ends[b]
        });
    }
}

/// A distribution in place into `k` buckets by blocks of `B` elements (idea:
/// IPS4o / IPS²Ra, Axtmann et al., ESA 2017 / TOPC 2022), so that the
/// scattered writes are whole blocks (one page and a few
/// lines each) instead of single elements; `digit` the bucket of an
/// element. Returns the end of each bucket (counted by the classification:
/// no histogram pass needed). 1. Classification: each element goes to its
/// bucket's buffer of `B`; a full buffer is written back as one block at
/// the front of the array (never past the elements read). 2. Block
/// permutation: bucket `c` owns the block slots of `[round(start),
/// round(end))` (rounded up to `b`); each unplaced block is swapped into
/// the next free slot of its bucket (one block past the end of the array
/// goes to an overflow block). 3. Cleanup, buckets in order: the elements
/// past a bucket's exact end, its buffer and its overflow fill the gaps at
/// its head and tail.
///
/// # Safety
///
/// Every element's `digit` is below `k` (the classification writes to that
/// bucket's buffer unchecked).
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
pub(crate) unsafe fn distribute_blocks<const B: usize, T: Copy + Default, D: Fn(&T) -> usize>(
    arr: &mut [T],
    k: usize,
    digit: D,
) -> Vec<usize> {
    let b = B;
    let mut bufs = vec![T::default(); k * b];
    let mut fill = vec![0usize; k];
    let mut blocks = vec![0usize; k];
    // SAFETY: the digits are below `k` (the contract), the length of `fill`
    // and `blocks` and the number of buffers in `bufs`.
    let w = unsafe { classify_blocks::<B, T, D>(arr, &digit, &mut bufs, &mut fill, &mut blocks) };
    let mut starts = vec![0usize; k];
    let mut ends = vec![0usize; k];
    let mut sum = 0;
    for c in 0..k {
        starts[c] = sum;
        sum += blocks[c] * b + fill[c];
        ends[c] = sum;
    }
    let round = |x: usize| x.div_ceil(b) * b;
    let mut wp: Vec<usize> = starts.iter().map(|&s| round(s)).collect();
    let mut rp: Vec<isize> = (0..k).map(|c| round(ends[c]).min(w) as isize - b as isize).collect();
    let mut overflow = vec![T::default(); b];
    let over = permute_full_blocks::<B, T, D>(arr, &digit, &mut wp, &mut rp, &mut overflow);
    let mut extra: Vec<T> = Vec::with_capacity(2 * b);
    for c in 0..k {
        let lo = round(starts[c]);
        let mut hi = wp[c].max(lo);
        extra.clear();
        extra.extend_from_slice(&bufs[c * b..c * b + fill[c]]);
        if over == Some(c) {
            hi -= b;
            extra.extend_from_slice(&overflow);
        }
        let (d0, d1) = (starts[c], ends[c]);
        // (`lo` may lie past the array's end: a last bucket of under `b`
        // keys has no block.)
        if hi > d1.max(lo) {
            extra.extend_from_slice(&arr[d1.max(lo)..hi]);
        }
        let head = d0..lo.min(d1);
        let tail = hi.min(d1).max(lo.min(d1))..d1;
        let (h, t) = (head.len(), tail.len());
        debug_assert_eq!(h + t, extra.len());
        arr[head].copy_from_slice(&extra[..h]);
        arr[tail].copy_from_slice(&extra[h..h + t]);
    }
    ends
}

/// Phase 1 of `distribute_blocks`: returns the end of the full blocks
/// written at the front; `bufs` / `fill` keep each bucket's partial buffer,
/// `blocks` counts its full blocks.
///
/// # Safety
///
/// Every element's `digit` is below `fill.len()`, `blocks.len()` and
/// `bufs.len() / B`.
#[inline(never)]
unsafe fn classify_blocks<const B: usize, T: Copy, D: Fn(&T) -> usize>(
    arr: &mut [T],
    digit: &D,
    bufs: &mut [T],
    fill: &mut [usize],
    blocks: &mut [usize],
) -> usize {
    let n = arr.len();
    let p = arr.as_mut_ptr();
    let q = bufs.as_mut_ptr();
    let mut w = 0;
    // SAFETY: `c < k` (the contract), slots `< B`; a block is written
    // at `w` only once `B` more elements than written have been read, so
    // `w + B <= r + 1 <= n` and no unread element is overwritten.
    unsafe {
        for r in 0..n {
            let x = *p.add(r);
            let c = digit(&x);
            let f = *fill.get_unchecked(c);
            q.add(c * B + f).write(x);
            if f + 1 == B {
                std::ptr::copy_nonoverlapping(
                    q.add(c * B) as *const [T; B],
                    p.add(w) as *mut [T; B],
                    1,
                );
                w += B;
                *fill.get_unchecked_mut(c) = 0;
                *blocks.get_unchecked_mut(c) += 1;
            } else {
                *fill.get_unchecked_mut(c) = f + 1;
            }
        }
    }
    w
}

/// Phase 2 of `distribute_blocks`: `wp[c]` the next free slot of bucket `c`,
/// `rp[c]` its last unplaced block (below `wp[c]`: none). Returns the
/// bucket whose last block went to `overflow` (past the array's end).
#[inline(never)]
fn permute_full_blocks<const B: usize, T: Copy + Default, D: Fn(&T) -> usize>(
    arr: &mut [T],
    digit: &D,
    wp: &mut [usize],
    rp: &mut [isize],
    overflow: &mut [T],
) -> Option<usize> {
    let n = arr.len();
    let b = B;
    let mut cur = vec![T::default(); b];
    let mut other = vec![T::default(); b];
    let mut over = None;
    for c0 in 0..wp.len() {
        while rp[c0] >= wp[c0] as isize {
            let src = rp[c0] as usize;
            rp[c0] -= b as isize;
            cur.copy_from_slice(&arr[src..src + b]);
            loop {
                let c = digit(&cur[0]);
                let dst = wp[c];
                wp[c] += b;
                if dst as isize <= rp[c] {
                    other.copy_from_slice(&arr[dst..dst + b]);
                    arr[dst..dst + b].copy_from_slice(&cur);
                    std::mem::swap(&mut cur, &mut other);
                } else {
                    if dst + b > n {
                        overflow.copy_from_slice(&cur);
                        over = Some(c);
                    } else {
                        arr[dst..dst + b].copy_from_slice(&cur);
                    }
                    break;
                }
            }
        }
    }
    over
}

#[cfg(test)] mod tests;
