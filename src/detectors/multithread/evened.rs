//! The first split of wide keys (more than 64 bits: arrays, 128-bit integers) into buckets that
//! hold about as many keys each, when their digit leaves much of them in buckets too large to be
//! gathered: keys in a bell, first words that come back often (Zipf). Those buckets are written
//! home as they are, then sorted again from there: a second pass over the memory for their keys.
//!
//! The buckets are those of an evened digit (`scatter::Even`) on 64 bits of the keys; a value of
//! these bits that holds half of a bucket's share or more gets a bucket of its own, whose keys go
//! on with the bits under it, where a digit would split them from their few neighbours again and
//! again.
//! Idea: equality buckets (Sanders, Winkel, Super scalar sample sort, ESA, 2004).
//!
//! No bet: the buckets follow the keys' order whatever the sample; one far from the keys only
//! leaves large buckets, as the digit does.

use super::digits::Key;
use super::scatter::{Cut, Even, CELLS, CUTS};
use super::top::{bits_of, Digit, Evened, Span};
use crate::detectors::special::spread_at;

/// Keys of the sample per bucket: a bucket's share of the keys is then known to a quarter or so.
const PER_BUCKET: usize = 16;

/// The share of the sample (one key in `CROWDED`) in buckets too large for the gather from which
/// the split is evened, and the keys of the array per key of the sample at least. The time does
/// not depend on it: 4, 16 and 64 differ no more than two runs of one program do (3 and 30
/// million keys of 32 and 64 bits, 16 threads, Ryzen 9 3950X and Core Ultra 185H).
const CROWDED: usize = 16;

/// The buckets of `keys` in place of those of the digit `top` of `buckets` values, over their
/// `span`; `bit`: the bit from which they are equal; `most`: the largest bucket gathered. `None`
/// when the digit does as well: half as many keys in buckets over `most` at least are asked for.
pub(crate) fn even_wide<T: Key>(
    keys: &[T],
    top: Digit,
    span: Span,
    bit: u32,
    most: usize,
    buckets: usize,
) -> Option<Evened> {
    let (n, size) = (keys.len(), PER_BUCKET * buckets);
    if T::BYTES <= size_of::<u64>() || n < CROWDED * size {
        return None;
    }
    let mut sample: Vec<u64> = (0..size).map(|i| keys[spread_at(i, n)].high(span.base)).collect();
    sample.sort_unstable();
    // Over the span's 64 bits, the keys are equal: they are in the order of these.
    let digit = |bits: u64| (bits >> (top.shift - span.base)) as usize & (buckets - 1);
    let before = crowded(&sample, buckets, most, n, digit);
    if before * CROWDED < size {
        return None;
    }
    let even = cells(&sample, span.base, buckets);
    let after = crowded(&sample, buckets, most, n, |bits| even.bucket(bits));
    (2 * after <= before).then(|| Evened { bits: bits_of(&even, bit, buckets), even })
}

/// How many keys of `sample` (sorted) are in a bucket that would hold more than `most` of the `n`
/// keys; but in a bucket of one value, which no split divides.
fn crowded(
    sample: &[u64],
    buckets: usize,
    most: usize,
    n: usize,
    bucket: impl Fn(u64) -> usize,
) -> usize {
    let mut held = vec![(0usize, u64::MAX, 0u64); buckets];
    for &bits in sample {
        let (count, lo, hi) = &mut held[bucket(bits)];
        (*count, *lo, *hi) = (*count + 1, bits.min(*lo), bits.max(*hi));
    }
    let over = |count: usize| count as u128 * n as u128 > most as u128 * sample.len() as u128;
    held.iter().filter(|&&(count, lo, hi)| over(count) && lo < hi).map(|(count, ..)| count).sum()
}

/// The values of `sample` (sorted) that get a bucket of their own, in order, with their keys: the
/// most frequent ones, one for eight of `buckets` at most.
fn frequent(sample: &[u64], buckets: usize) -> Vec<(u64, usize)> {
    let same = sample.chunk_by(|a, b| a == b).filter(|same| 2 * same.len() >= PER_BUCKET);
    let mut values: Vec<_> = same.map(|same| (same[0], same.len())).collect();
    values.sort_unstable_by_key(|&(_, times)| std::cmp::Reverse(times));
    values.truncate((buckets / 8).min(CUTS - 1));
    values.sort_unstable();
    values
}

/// The table of `buckets` buckets for keys like `sample` (sorted): `CELLS` cells over it but its
/// ends, given to the buckets in order; a cell that holds a frequent value cut before it and after
/// it. Each of these values takes two buckets more than the others share out.
fn cells(sample: &[u64], base: u32, buckets: usize) -> Box<Even> {
    let outside = 2 * PER_BUCKET;
    let (lo, hi) = (sample[outside], sample[sample.len() - 1 - outside]);
    let mut shift = (u64::BITS - (hi - lo).leading_zeros()).saturating_sub(CELLS.trailing_zeros());
    shift += u32::from((hi >> shift) - (lo >> shift) >= CELLS as u64);
    let mut even = Box::new(Even { lo: lo >> shift << shift, shift, base, ..Even::WHOLE });
    let values = frequent(sample, buckets);
    let shared = buckets - 2 * values.len();
    let others = sample.len() - values.iter().map(|(_, times)| times).sum::<usize>();
    let mut values = values.into_iter().peekable();
    // The keys seen of those that share out the buckets, the cells cut.
    let (mut at, mut seen, mut cuts) = (0, 0, 0);
    for cell in 0..CELLS {
        let first = (seen * shared / others.max(1)).min(shared - 1) + 2 * cuts;
        let mut cut = 0;
        while at < sample.len() && even.cell(sample[at]) == cell {
            let Some((value, times)) = values.next_if(|&(value, _)| value == sample[at]) else {
                (at, seen) = (at + 1, seen + 1);
                continue;
            };
            at += times;
            if cut == 0 {
                (cuts, cut) = (cuts + 1, cuts + 1);
                even.cuts[cut] = match value {
                    0 => Cut { lo: 0, shift: 0, last: 1 },
                    _ => Cut { lo: value - 1, shift: 0, last: 2 },
                };
            }
        }
        even.cells[cell] = (first as u16, cut as u16);
    }
    even
}
