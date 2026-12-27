//! Large arrays of 32-bit keys on one thread: two scatters, then SIMD sorts.
//!
//! The bits that differ between the keys are found; their highest ones cut the array into
//! pieces (one scatter, into a buffer as large as the array). Each piece is then cut, in the
//! cache, into runs of about `RUN` keys by the value of its other bits, written back to the
//! piece's place in the array, and each run is sorted by the SIMD networks (the vectorised
//! quicksort for a longer one). Unstable.
//!
//! Idea: an MSD radix sort that lands on large SIMD small sorts after few levels (F5, Arman
//! and Loguinov, 2026).
//!
//! In progress. Uniform keys, Core Ultra 185H, warm, ns per key: 5.2 to 5.9 from 1M keys to
//! 30M (the bits that differ 0.2; the buffer's fresh pages 0.4, the first count and scatter
//! 1.4; the second counts and scatters 1.8 to 2.2; the networks 1.1 to 1.2), against 6.2 to
//! 6.8 for the LSD and 4.9 to 5.9 for the vectorised quicksort. The counts are what a
//! scatter without them would save (about 0.9).

use super::{simd32, vquick};
use crate::cache::{budget, Budget};
use std::mem::MaybeUninit;

/// Bits of the first scatter: 256 pieces, whose write heads hold in the first cache
/// (out of the cache a scatter costs the same from 6 to 8 bits, and more beyond: Core
/// Ultra 185H, 1.1 ns per key, 1.3 at 10 bits, 1.6 at 11).
const FIRST: u32 = 8;
/// The most bits of the first scatter, for arrays whose pieces would not fit the cache: the
/// write streams the 11-bit digits of the LSD already use.
const MOST: u32 = 11;
/// The most runs of a piece: as many write heads as `MOST` bits give.
const RUNS: usize = 1 << MOST;
/// Keys of a run on average: nearly every run then holds in 8 registers of 8 keys, the
/// networks' cheapest size per key (Core Ultra 185H: 0.6 ns per key for 64 keys, 0.7 for
/// 128, 1.1 for 256, 1.7 for 512; 1.2 for 32, half-empty registers).
const RUN: usize = 48;

/// Bytes of the cache the pieces are sized for: the L2.
fn cache_bytes() -> usize { budget(Budget::Lsd11) }

/// Sorts `keys` compared as `k ^ flip` (0: unsigned keys, the sign bit: signed ones).
pub(crate) fn sort(keys: &mut [u32], flip: u32) {
    // Keys that fit the cache with their buffer need no first scatter.
    let bytes = std::mem::size_of_val(keys);
    if bytes <= cache_bytes() / 2 {
        return vquick::sort(keys, flip);
    }
    // Pieces of half the cache at most, while the write heads allow.
    let pieces = bytes.div_ceil(cache_bytes() / 2).next_power_of_two();
    sort_by_pieces(keys, flip, pieces.trailing_zeros().clamp(FIRST, MOST));
}

/// `sort` with a first scatter on `bits` bits (fewer when fewer differ).
fn sort_by_pieces(keys: &mut [u32], flip: u32, bits: u32) {
    let n = keys.len();
    let Some(&any) = keys.first() else { return };
    let differ = keys.iter().fold(0, |d, &k| d | (k ^ any));
    // The bits from `top` up are the same in every key.
    let top = u32::BITS - differ.leading_zeros();
    if top == 0 {
        return;
    }
    let bits = bits.min(top);
    let (shift, mask) = (top - bits, (1usize << bits) - 1);
    let digit = move |k: u32| ((k ^ flip) >> shift) as usize & mask;
    let mut buffer: Vec<MaybeUninit<u32>> = Vec::with_capacity(n);
    // SAFETY: `MaybeUninit` needs no initialisation; the scatter writes the `n` places of
    // the buffer, another allocation than the keys, which are then read from it.
    let pieces = unsafe {
        buffer.set_len(n);
        std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u32>(), n)
    };
    // The networks alone where the quicksort does not exist yet (NEON).
    let direct = vquick::available() || cfg!(target_arch = "aarch64");
    let each = |from: &[u32], to: &mut [u32]| piece(from, to, flip, shift, direct);
    // The tables of counts as large as the digit needs: zeroing and summing them is the
    // cost of a small cut.
    // SAFETY: `pieces` is as long as `keys`, another allocation.
    unsafe {
        if bits <= FIRST {
            cut::<{ 1 << FIRST }, 4>(keys, pieces, digit, each)
        } else {
            cut::<RUNS, 2>(keys, pieces, digit, each)
        }
    }
}

/// The keys of `keys` scattered into `other` by their `digit` (`R` values at most), then
/// `each(piece of other, its place in keys)` for the keys of each value.
///
/// # Safety
/// `other` as long as `keys`.
unsafe fn cut<const R: usize, const L: usize>(
    keys: &mut [u32],
    other: &mut [u32],
    digit: impl Fn(u32) -> usize + Copy,
    each: impl Fn(&[u32], &mut [u32]),
) {
    // SAFETY: the contract.
    let ends = unsafe { scatter::<R, L>(keys, other.as_mut_ptr(), digit) };
    let mut start = 0;
    for &end in &ends {
        if end > start {
            each(&other[start..end], &mut keys[start..end]);
        }
        start = end;
    }
}

/// One piece: `from` (its keys, equal above the bit `left`) sorted into `to`, as long.
/// `direct`: the networks are called without the quicksort's entry for the runs they hold.
fn piece(from: &[u32], to: &mut [u32], flip: u32, left: u32, direct: bool) {
    let runs = from.len().div_ceil(RUN).min(RUNS);
    if left == 0 || runs <= 1 {
        // Equal keys, or few: no second cut.
        to.copy_from_slice(from);
        if left > 0 {
            finish(to, flip, direct);
        }
        return;
    }
    // A run for each share of the values the `left` low bits take, in order: about `RUN`
    // keys in each when the keys are spread evenly, any number otherwise.
    let low = (1u64 << left) - 1;
    let digit = move |k: u32| (((u64::from(k) & low) * runs as u64) >> left) as usize;
    // SAFETY (the three): `to` is as long as `from` and borrowed apart from it.
    unsafe {
        match runs {
            0..=64 => runs_of::<64, 4>(from, to, digit, flip, direct),
            65..=512 => runs_of::<512, 4>(from, to, digit, flip, direct),
            _ => runs_of::<RUNS, 2>(from, to, digit, flip, direct),
        }
    }
}

/// The keys of `from` scattered into `to` by their `digit` (`R` values at most), each
/// value's keys then sorted.
///
/// # Safety
/// `to` as long as `from`.
unsafe fn runs_of<const R: usize, const L: usize>(
    from: &[u32],
    to: &mut [u32],
    digit: impl Fn(u32) -> usize + Copy,
    flip: u32,
    direct: bool,
) {
    // SAFETY: the contract.
    let ends = unsafe { scatter::<R, L>(from, to.as_mut_ptr(), digit) };
    let mut start = 0;
    for &end in &ends {
        if end - start > 1 {
            finish(&mut to[start..end], flip, direct);
        }
        start = end;
    }
}

/// A run sorted: by the networks when they hold it, else by the vectorised quicksort (the
/// standard sort where the CPU has neither).
#[inline]
fn finish(run: &mut [u32], flip: u32, direct: bool) {
    #[cfg(test)]
    if tests::SKIP_FINISH.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if direct && run.len() <= simd32::COLUMNS_MAX {
        simd32::sort_columns(run, flip);
    } else {
        vquick::sort(run, flip)
    }
}

/// The keys of `from` written at `to` by their `digit` (`R` values at most, in the keys'
/// order), the keys of a value in their order; the end of each value's keys.
///
/// # Safety
/// `to` valid for `from.len()` writes, apart from `from`.
unsafe fn scatter<const R: usize, const L: usize>(
    from: &[u32],
    to: *mut u32,
    digit: impl Fn(u32) -> usize + Copy,
) -> [usize; R] {
    let mut heads = count::<R, L>(from, digit);
    // SAFETY: the contract; the counts are these keys'.
    unsafe { spread(from, to, digit, &mut heads) };
    heads
}

/// How many keys of `from` have each `digit` (`R` values at most). `L` tables in turn: keys
/// that follow each other with the same digit do not wait for one counter.
fn count<const R: usize, const L: usize>(from: &[u32], digit: impl Fn(u32) -> usize) -> [usize; R] {
    const { assert!(R.is_power_of_two() && L >= 1) };
    let mut lanes = [[0u32; R]; L];
    let (blocks, rest) = from.as_chunks::<L>();
    for block in blocks {
        for (lane, &k) in lanes.iter_mut().zip(block) {
            lane[digit(k) & (R - 1)] += 1;
        }
    }
    for &k in rest {
        lanes[0][digit(k) & (R - 1)] += 1;
    }
    std::array::from_fn(|i| lanes.iter().map(|lane| lane[i] as usize).sum())
}

/// The keys of `from` written at `to` by their `digit`, from the counts of `count`, which
/// become the end of each digit's keys. Four keys read and their digits taken before the
/// first write.
///
/// # Safety
/// `to` valid for `from.len()` writes, apart from `from`; `heads` the counts of these keys.
unsafe fn spread<const R: usize>(
    from: &[u32],
    to: *mut u32,
    digit: impl Fn(u32) -> usize,
    heads: &mut [usize; R],
) {
    let mut sum = 0;
    for head in heads.iter_mut() {
        (*head, sum) = (sum, sum + *head);
    }
    debug_assert_eq!(sum, from.len());
    let digit = |k: u32| digit(k) & (R - 1);
    let (blocks, rest) = from.as_chunks::<4>();
    // SAFETY (the writes): each head starts at its digit's first place and moves once per
    // key of the digit: inside the `from.len()` places.
    for block in blocks {
        let d = [digit(block[0]), digit(block[1]), digit(block[2]), digit(block[3])];
        for (&k, &d) in block.iter().zip(&d) {
            unsafe { to.add(heads[d]).write(k) };
            heads[d] += 1;
        }
    }
    for &k in rest {
        let d = digit(k);
        unsafe { to.add(heads[d]).write(k) };
        heads[d] += 1;
    }
}

#[cfg(test)] mod tests;
