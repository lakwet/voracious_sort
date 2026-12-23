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
