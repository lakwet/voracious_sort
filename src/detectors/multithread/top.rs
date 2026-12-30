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
use super::scatter::{Cut, Even, CELLS, CUTS};
use super::share::each_part;
use crate::detectors::special::spread_at;

/// Keys of the sample: as many as a pass has buckets, a few cache misses per
/// thread. On keys whose first bit is set once in 16 it is missed once in
/// 10^7 arrays, and a miss costs one read of the array, nothing else.
const SAMPLE: usize = BUCKETS;

/// The gather mode's digit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Digit {
    pub(crate) shift: u32,
    /// The value the keys' order starts from, modulo the digit's values: that of the
    /// smallest keys, or one before it that no key takes.
    pub(crate) first: usize,
}

/// The 64 bits from `base` up of the smallest and the largest keys, which are equal over
/// them; or bounds of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) lo: u64,
    pub(crate) hi: u64,
    pub(crate) base: u32,
}

impl Span {
    /// From the key `lo` to the key `hi`.
    pub(crate) fn of<T: Key>(lo: T, hi: T) -> Self {
        let base = lo.apart(hi).saturating_sub(u64::BITS);
        Self { lo: lo.high(base), hi: hi.high(base), base }
    }
}

impl Digit {
    /// The lowest digit whose values cover the span, `None` if its ends are equal.
    pub(crate) fn of_span(span: Span) -> Option<Self> { Self::of_span_in(span, BUCKETS) }

    /// `of_span` for a digit of `buckets` values, a power of two.
    pub(crate) fn of_span_in(Span { lo, hi, base }: Span, buckets: usize) -> Option<Self> {
        let bits = 64 - (hi - lo).leading_zeros();
        let shift = bits.saturating_sub(buckets.trailing_zeros());
        // One bit more when the keys start inside a value of the digit and
        // end inside another.
        let shift = shift + u32::from((hi >> shift) - (lo >> shift) >= buckets as u64);
        let first = (lo >> shift) as usize % buckets;
        (hi > lo).then_some(Self { shift: base + shift, first })
    }
}

/// The span of `keys`, equal from `bit` (1 or more) up, or bounds of it: those of the keys
/// that share the bits from `bit` up, when the sample already takes more than half of the
/// values of the first digit under it. `None` without keys.
pub(crate) fn span<T: Key>(keys: &[T], bit: u32, crew: &Crew) -> Option<Span> {
    let shift = bit.saturating_sub(BUCKETS.trailing_zeros());
    let (lo, hi) = T::extremes(&sample(keys))?;
    if hi.high(shift) - lo.high(shift) > BUCKETS as u64 / 2 {
        let base = bit.saturating_sub(u64::BITS);
        let (lo, low) = (lo.high(base), u64::MAX >> (u64::BITS - (bit - base)));
        return Some(Span { lo: lo & !low, hi: lo | low, base });
    }
    let all = Mutex::new((lo, hi));
    each_part(keys, crew, |r| {
        if let Some((lo, hi)) = T::extremes(&keys[r]) {
            let mut all = all.lock().expect("gargantua: lock");
            *all = (all.0.min(lo), all.1.max(hi));
        }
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
pub(crate) struct Evened {
    /// On the heap: 48 KiB, and the sort calls itself.
    pub(crate) even: Box<Even>,
    pub(crate) bits: Vec<u32>,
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
///
/// With `cut` (trial), a cell whose keys of the sample are worth several buckets is cut in
/// as many (`Cut`), from its smallest key of the sample to its largest: keys in narrow
/// clusters far apart, or made of fields, whose cells else hold a cluster each. The buckets
/// still follow the keys' order whatever the sample: a key of the cell outside these goes
/// to the first or the last bucket of its cut.
///
/// With `large` (trial), also when an even share is over a bucket sorted whole.
pub(crate) fn even<T: Key>(
    keys: &[T],
    top: Digit,
    bit: u32,
    most: usize,
    cut: bool,
    large: bool,
) -> Option<Evened> {
    let n = keys.len();
    let share = n.div_ceil(BUCKETS) * size_of::<T>();
    let fits = large || share <= whole_bytes();
    if T::BYTES > size_of::<u64>() || n < HEAVY * EVEN_SAMPLE || !fits {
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
    let mut even = Box::new(Even { lo: lo >> shift << shift, shift, ..Even::WHOLE });
    let mut count = [0usize; CELLS];
    sample.iter().for_each(|k| count[even.cell(k.high(0))] += 1);
    let bucket_at = |seen: usize| (seen * BUCKETS / EVEN_SAMPLE).min(BUCKETS - 1);
    let (mut seen, mut cuts) = (0, 1);
    for (cell, &c) in count.iter().enumerate() {
        // The bucket of the keys before this cell's.
        even.cells[cell].0 = bucket_at(seen) as u16;
        // The cell's keys of the sample (sorted, as the cells are): `seen..seen + c`; cut
        // between those of its own values (the first and the last cell also take the
        // sample's ends, far from the others).
        let made = (cut && c > 0 && cuts < CUTS).then(|| {
            let last = bucket_at(seen + c - 1) - bucket_at(seen);
            let first = even.lo.saturating_add((cell as u64) << shift);
            let inside = |k: &&T| k.high(0) >= first && (k.high(0) - first) >> shift == 0;
            let mut inside = sample[seen..seen + c].iter().filter(inside);
            let lo = inside.next()?.high(0);
            cut_of(lo, inside.next_back().map_or(lo, |k| k.high(0)), last)
        });
        if let Some(Some(made)) = made {
            (even.cuts[cuts], even.cells[cell].1) = (made, cuts as u16);
            cuts += 1;
        }
        seen += c;
    }
    let mut evened = [0; BUCKETS];
    sample.iter().for_each(|k| evened[even.bucket(k.high(0))] += 1);
    (heavy(&evened, most, n) * 2 <= before)
        .then(|| Evened { bits: bits_of(&even, bit, BUCKETS), even })
}

/// The cut of a cell whose keys of the sample go from `lo` to `hi` and are worth `last` + 1
/// buckets: the narrowest parts that put `hi` in the last one at most. `None` for one
/// bucket, or one value (nothing to cut).
pub(crate) fn cut_of(lo: u64, hi: u64, last: usize) -> Option<Cut> {
    let shift = (0..u64::BITS).find(|&s| (hi - lo) >> s <= last as u64)?;
    (last > 0 && hi > lo).then_some(Cut { lo, shift: shift as u8, last: last as u8 })
}

/// The bit from which the keys of each of the `buckets` of `even` are equal: those of the first
/// value and of the last one of its cells, or of its parts of the cells that are cut; the
/// first cell from 0 and the last one to the largest value, since they take the keys
/// outside the cells; `bit`, that of all the keys, at most.
pub(crate) fn bits_of(even: &Even, bit: u32, buckets: usize) -> Vec<u32> {
    let mut ends = vec![(u64::MAX, 0); buckets];
    for (cell, &(bucket, cut)) in even.cells.iter().enumerate() {
        let first = even.lo.wrapping_add((cell as u64) << even.shift);
        let last = first.wrapping_add((1u64 << even.shift) - 1);
        let first = if cell == 0 { 0 } else { first };
        let last = if cell == CELLS - 1 { u64::MAX } else { last };
        let Cut { lo: from, shift, last: parts } = even.cuts[cut as usize];
        for part in 0..=u64::from(parts) {
            // The part's values, the first part from the cell's first value, the last one
            // to its last; none when the cell ends before the part.
            let at = |part: u64| (u128::from(from) + (u128::from(part) << shift)).min(1 << 64);
            let start = if part == 0 { first } else { at(part).min(u128::from(u64::MAX)) as u64 };
            let end = match part == u64::from(parts) {
                true => last,
                false => ((at(part + 1) - 1) as u64).min(last),
            };
            if start <= end {
                let (lo, hi) = &mut ends[bucket as usize + part as usize];
                (*lo, *hi) = ((*lo).min(start), (*hi).max(end));
            }
        }
    }
    let apart = |(lo, hi): (u64, u64)| match lo > hi {
        true => 0,
        false => even.base + u64::BITS - (lo ^ hi).leading_zeros(),
    };
    ends.into_iter().map(|ends| apart(ends).min(bit)).collect()
}

/// Whether a key of the sample is over the next one of the array: keys in order,
/// or in a few runs, are not (the same cache lines as the sample).
pub(crate) fn falls<T: Key>(keys: &[T]) -> bool { over_next(keys).any(|over| over) }

/// Whether the keys of the sample are over the next one of the array about as often as not, a
/// quarter to three quarters of them: as in disorder, not in order, in the reverse one, nearly so
/// or in long runs.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn shuffled<T: Key>(keys: &[T]) -> bool {
    let over = over_next(keys).filter(|&over| over).count();
    (SAMPLE / 4..=SAMPLE / 4 * 3).contains(&over)
}

/// Whether each key of the sample is over the next one of the array; none without keys.
fn over_next<T: Key>(keys: &[T]) -> impl Iterator<Item = bool> + '_ {
    let over = move |i: usize| keys[i + 1..].first().is_some_and(|next| *next < keys[i]);
    let count = if keys.is_empty() { 0 } else { SAMPLE };
    (0..count).map(move |i| over(spread_at(i, keys.len())))
}

/// `SAMPLE` keys spread over `keys` (not empty), or none; not evenly: every
/// 40th key may be out of an even spread, however many keys there are.
pub(crate) fn sample<T: Key>(keys: &[T]) -> Vec<T> { sample_of(keys, SAMPLE) }

/// Whether most of `keys` are copies of one another: at most a quarter of them are `others`. With
/// half of the keys copies of a few values and the others random, the sorts for other keys win
/// again.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn copies<T: Key>(keys: &[T]) -> bool { others(keys) <= keys.len() / 4 }

/// How many of `keys` are no copy of another one, estimated on a sample: the first key of each
/// value there. A value too rare to be met twice in the sample counts for all its keys.
#[cfg(feature = "voracious_multithread")]
pub(crate) fn others<T: Key>(keys: &[T]) -> usize {
    let mut sample = sample(keys);
    sample.sort_unstable();
    let copies = sample.windows(2).filter(|pair| pair[0] == pair[1]).count();
    keys.len() - (keys.len() as u128 * copies as u128 / sample.len().max(1) as u128) as usize
}

/// `count` keys spread over `keys` (not empty), or none, as `sample`.
pub(crate) fn sample_of<T: Key>(keys: &[T], count: usize) -> Vec<T> {
    let n = if keys.is_empty() { 0 } else { count };
    (0..n).map(|i| keys[spread_at(i, keys.len())]).collect()
}

/// Keys of the sample that chooses the digit of the magnitude (`Key::form`) among `n`: one
/// key in `SAMPLED_IN`, from `SAMPLE` (one per bucket) to `EVEN_SAMPLE` (16 per bucket),
/// never more however large the array. One per bucket left the choice to chance on keys in
/// a bell: 30 million f32 keys took 0.86 to 1.20 ns per key from one sort to the next,
/// 0.86 to 0.91 with 16 per bucket (Apple M2, 10 sorts of each array).
pub(crate) fn form_sample(n: usize) -> usize { (n / SAMPLED_IN).clamp(SAMPLE, EVEN_SAMPLE) }

/// Keys of the array per key of the sample that grows with it (`form_sample`): a sampled
/// key costs a cache miss and its share of the sample's sort, about what sorting 50 keys
/// of the array costs a thread, so that one in 4096 keeps the sample near 1 % of the
/// sort. Measured, 8 sorts of each of 16 to 18 float distributions: `EVEN_SAMPLE` keys
/// whatever the array cost 8 to 11 % at 1 million keys, 3 to 5 % at 3 million, 0 to 2 %
/// from 10 million (Apple M2, Snapdragon X); one key in 1024 with no upper bound, 8 % at 30
/// million; this rule, 0 to 2 % from 1 to 100 million (Snapdragon X), nothing at 100 and
/// 300 million (Apple M2, Core Ultra 185H).
const SAMPLED_IN: usize = 1 << 12;
