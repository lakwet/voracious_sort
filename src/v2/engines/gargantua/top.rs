//! The gather mode's digit (`Config::top`): the 8 most significant bits that
//! vary, instead of the most significant byte. Keys of a narrow range share
//! their first bits; split on a whole byte they fall in a few buckets, or in
//! one, too large to be gathered.
//!
//! No bet: a sample only says whether a read of the array is worth it. If
//! the most significant bit varies in it the digit is the top byte, exactly;
//! else every key is read, by all the threads.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::crew::Crew;
use super::digits::{Key, BUCKETS};
use super::share::PARTS_PER_THREAD;
use crate::v2::detectors::records::spread;

/// Keys of the sample: as many as a pass has buckets, a few cache misses per
/// thread. On keys whose first bit is set once in 16 it is missed once in
/// 10^7 arrays, and a miss costs one read of the array, nothing else.
const SAMPLE: usize = BUCKETS;

/// The shift of the 8-bit digit holding the most significant bit that is not
/// the same in every key of `keys`, known to be equal from `bit` (1 or more)
/// up; 0 when that bit is among the last 8, `None` when all the keys are equal.
pub(super) fn shift<T: Key>(keys: &[T], bit: u32, crew: &Crew) -> Option<u32> {
    let first = *keys.first()?;
    let sample: Vec<T> = (0..SAMPLE).map(|i| keys[spread(i, SAMPLE, keys.len())]).collect();
    let seen = first.differ(&sample);
    let varying = if seen >> (bit - 1) != 0 { seen } else { varying(keys, first, crew) };
    let top = 64 - varying.leading_zeros();
    (top > 0).then(|| top.saturating_sub(BUCKETS.trailing_zeros()))
}

/// The bits that differ from `first` in some key, read by the threads of
/// `crew`, each taking the next part when it is done with one.
fn varying<T: Key>(keys: &[T], first: T, crew: &Crew) -> u64 {
    let part = keys.len().div_ceil(crew.threads() * PARTS_PER_THREAD).max(1);
    let (taken, seen) = (AtomicUsize::new(0), AtomicU64::new(0));
    crew.run(crew.threads(), &|_| {
        while let Some(keys) = keys.chunks(part).nth(taken.fetch_add(1, Relaxed)) {
            seen.fetch_or(first.differ(keys), Relaxed);
        }
    });
    seen.into_inner()
}
