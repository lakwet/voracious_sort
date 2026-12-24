//! The gather mode's digit (`Config::again`): the lowest one whose 256 values
//! cover the keys, smallest to largest, instead of the most significant byte.
//! Keys of a narrow range share their first bits; split on a whole byte they
//! fall in a few buckets, or in one, too large to be gathered. The values the
//! digit takes follow each other modulo 256, so each bucket still holds one
//! value of the keys' high bits, and only the buckets' order starts elsewhere
//! than at 0 (keys around 2^31 vary on 32 bits however close they are).
//!
//! No bet: a sample only says whether a read of the array is worth it. If it
//! takes more than half of the first digit's values, no lower digit covers the
//! keys; else every key is read, by all the threads.

use std::sync::Mutex;

use super::crew::Crew;
use super::digits::{Key, BUCKETS};
use super::gather::whole_bytes;
use super::scatter::{Even, CELLS};
use super::share::each_part;
use crate::v2::detectors::special::spread_at;

/// Keys of the sample: as many as a pass has buckets, a few cache misses per
/// thread. On keys whose first bit is set once in 16 it is missed once in
/// 10^7 arrays, and a miss costs one read of the array, nothing else.
const SAMPLE: usize = BUCKETS;

/// The gather mode's digit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Digit {
    pub(super) shift: u32,
    /// The value the keys' order starts from, modulo `BUCKETS`: that of the
    /// smallest keys, or one before it that no key takes.
    pub(super) first: usize,
}

/// The 64 bits from `base` up of the smallest and the largest keys, which are equal over
/// them; or bounds of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) lo: u64,
    pub(super) hi: u64,
    pub(super) base: u32,
}

impl Span {
    /// From the key `lo` to the key `hi`.
    pub(super) fn of<T: Key>(lo: T, hi: T) -> Self {
        let base = lo.apart(hi).saturating_sub(u64::BITS);
        Self { lo: lo.high(base), hi: hi.high(base), base }
    }
}

impl Digit {
    /// The lowest digit whose values cover the span, `None` if its ends are equal.
    pub(super) fn of_span(Span { lo, hi, base }: Span) -> Option<Self> {
        let bits = 64 - (hi - lo).leading_zeros();
        let shift = bits.saturating_sub(BUCKETS.trailing_zeros());
        // One bit more when the keys start inside a value of the digit and
        // end inside another.
        let shift = shift + u32::from((hi >> shift) - (lo >> shift) >= BUCKETS as u64);
        let first = (lo >> shift) as usize % BUCKETS;
        (hi > lo).then_some(Self { shift: base + shift, first })
    }
}

/// The span of `keys`, equal from `bit` (1 or more) up, or bounds of it: those of the keys
/// that share the bits from `bit` up, when the sample already takes more than half of the
/// values of the first digit under it. `None` without keys.
pub(super) fn span<T: Key>(keys: &[T], bit: u32, crew: &Crew) -> Option<Span> {
    let shift = bit.saturating_sub(BUCKETS.trailing_zeros());
    let (lo, hi) = T::extremes(&sample(keys))?;
    if hi.high(shift) - lo.high(shift) > BUCKETS as u64 / 2 {
        let base = bit.saturating_sub(u64::BITS);
        let (lo, low) = (lo.high(base), u64::MAX >> (u64::BITS - (bit - base)));
        return Some(Span { lo: lo & !low, hi: lo | low, base });
    }
    let all = Mutex::new((lo, hi));
    each_part(keys, crew, |r| if let Some((lo, hi)) = T::extremes(&keys[r]) {
        let mut all = all.lock().expect("gargantua: lock");
        *all = (all.0.min(lo), all.1.max(hi));
    });
    let (lo, hi) = all.into_inner().expect("gargantua: lock");
    Some(Span::of(lo, hi))
}

/// Keys of the sample an evened digit is drawn from: 16 per bucket on even keys, so that
/// a bucket's share of the keys is known to a quarter or so; a few thousand cache misses,
/// for arrays of millions of keys.
const EVEN_SAMPLE: usize = 16 * BUCKETS;

/// The share of the sample (one key in `HEAVY`) in buckets too large for the gather from
/// which the digit is evened: those keys cost a sort of their own, several times what the
/// gathered ones do.
const HEAVY: usize = 16;

/// The buckets of an evened digit, and the bit from which the keys of each one are equal.
pub(super) struct Evened {
    pub(super) even: Even,
    pub(super) bits: [u32; BUCKETS],
}

/// How many keys of the sample are in buckets (`counts` of the sample's keys each) that
/// would hold more than `most` of the `n` keys.
fn heavy(counts: &[usize], most: usize, n: usize) -> usize {
    let sample: usize = counts.iter().sum();
    counts.iter().filter(|&&c| c as u128 * n as u128 > most as u128 * sample as u128).sum()
}

/// Keys of the sample left under the cells, and over them: half of what a bucket may hold
/// (`gather::MAX_SHARES` even shares), so that the first and the last bucket, which take
/// the keys outside, stay under it on keys like the sample.
const OUTSIDE: usize = EVEN_SAMPLE / BUCKETS * 2;

/// Buckets that hold about as many keys each, when the digit `top` over the keys' span
/// leaves much of a sample in buckets of more than `most` keys (keys in a bell, in
/// clusters, a few far from the others): `CELLS` cells cover the sample but its ends
/// (`OUTSIDE`), the cells are given to the buckets in order, a bucket closed once it has
/// its share of the sample; the keys outside the cells go to the first and the last
/// bucket. The order of the buckets is that of the keys whatever the sample: one far from
/// the keys only leaves large buckets, as the digit does. `bit`: the bit from which the
/// keys are equal. `None` when the digit does as well (half as many such keys at least
/// are asked for), on few keys, on keys wider than 64 bits, or when an even share of the
/// keys is more than a bucket sorted whole (`gather::whole_bytes`): the buckets then go
/// out of the cache evened or not, and the table only costs (100M 32-bit keys of a small
/// range, a billion keys: 15 to 24 % slower evened, Core Ultra 185H).
pub(super) fn even<T: Key>(keys: &[T], top: Digit, bit: u32, most: usize) -> Option<Evened> {
    let n = keys.len();
    let share = n.div_ceil(BUCKETS) * size_of::<T>();
    if T::BYTES > size_of::<u64>() || n < HEAVY * EVEN_SAMPLE || share > whole_bytes() {
        return None;
    }
    let mut sample: Vec<T> = (0..EVEN_SAMPLE).map(|i| keys[spread_at(i, n)]).collect();
    let mut plain = [0; BUCKETS];
    sample.iter().for_each(|k| plain[k.digit(top.shift)] += 1);
    let before = heavy(&plain, most, n);
    if before * HEAVY < EVEN_SAMPLE {
        return None;
    }
    sample.sort_unstable();
    let (lo, hi) = (sample[OUTSIDE].high(0), sample[EVEN_SAMPLE - 1 - OUTSIDE].high(0));
    // Cells of 2^shift values, the first one on a multiple of that: the keys of a cell
    // share their bits from `shift` up.
    let cells = CELLS.trailing_zeros();
    let mut shift = (u64::BITS - (hi - lo).leading_zeros()).saturating_sub(cells);
    shift += u32::from((hi >> shift) - (lo >> shift) >= CELLS as u64);
    let mut even = Even { lo: lo >> shift << shift, shift, cells: [0; CELLS] };
    let mut count = [0usize; CELLS];
    sample.iter().for_each(|k| count[even.cell(k.high(0))] += 1);
    let (mut seen, mut evened) = (0, [0; BUCKETS]);
    for (cell, &c) in count.iter().enumerate() {
        // The bucket of the keys before this cell's: a cell is never cut.
        let bucket = (seen * BUCKETS / EVEN_SAMPLE).min(BUCKETS - 1);
        even.cells[cell] = bucket as u8;
        evened[bucket] += c;
        seen += c;
    }
    (heavy(&evened, most, n) * 2 <= before).then(|| Evened { bits: bits_of(&even, bit), even })
}

/// The bit from which the keys of each bucket of `even` are equal: those of its first
/// cell's first value and of its last cell's last one; `bit`, that of all the keys, for
/// the buckets of the first and of the last cell, which take the keys outside.
fn bits_of(even: &Even, bit: u32) -> [u32; BUCKETS] {
    let mut ends = [(u64::MAX, 0); BUCKETS];
    for (cell, &bucket) in even.cells.iter().enumerate() {
        let first = even.lo.wrapping_add((cell as u64) << even.shift);
        let last = first.wrapping_add((1u64 << even.shift) - 1);
        let (lo, hi) = &mut ends[bucket as usize];
        (*lo, *hi) = ((*lo).min(first), (*hi).max(last));
    }
    let apart = |(lo, hi): (u64, u64)| match lo > hi {
        true => 0,
        false => u64::BITS - (lo ^ hi).leading_zeros(),
    };
    let mut bits = ends.map(apart);
    bits[even.cells[0] as usize] = bit;
    bits[even.cells[CELLS - 1] as usize] = bit;
    bits
}

/// Whether a key of the sample is over the next one of the array: keys in order,
/// or in a few runs, are not (the same cache lines as the sample).
pub(super) fn falls<T: Key>(keys: &[T]) -> bool {
    let over = |i| keys[i + 1..].first().is_some_and(|next| *next < keys[i]);
    !keys.is_empty() && (0..SAMPLE).any(|i| over(spread_at(i, keys.len())))
}

/// `SAMPLE` keys spread over `keys` (not empty), or none; not evenly: every
/// 40th key may be out of an even spread, however many keys there are.
pub(super) fn sample<T: Key>(keys: &[T]) -> Vec<T> {
    let n = if keys.is_empty() { 0 } else { SAMPLE };
    (0..n).map(|i| keys[spread_at(i, keys.len())]).collect()
}
