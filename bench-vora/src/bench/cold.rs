//! Cold measure (`BENCH_COLD=1`, the default of `make bench-type`): in real
//! life an array is not sorted again and again while it sits in the caches.
//!
//! ```text
//! warm:  batch of arrays, then per sort: copy the batch, sort sort sort ...
//! cold:  arrays of KEYS keys in all (beyond the caches), then per
//!        repetition and per sort (order rotating): for each array, a
//!        fresh copy (not timed), sorted once (timed);
//!        time per array = sum of the sorts / arrays
//! ```
//!
//! The same measure as the work benches (`make abench-u16`, `abench-i16`),
//! so the published numbers and the work ones can be compared.

use std::time::Instant;

/// `BENCH_COLD=1`: the cold measure.
pub(crate) fn enabled() -> bool { std::env::var("BENCH_COLD").is_ok_and(|v| v == "1") }

/// Keys of all the arrays of one measurement: 12 M, as the work benches.
const KEYS: usize = 12_000_000;
/// Most bytes of them (large records).
const BYTES: usize = 256 << 20;
/// From this size an array is copied into a buffer kept between
/// repetitions (a fresh allocation of a large array measures the system's
/// page faults more than the sort; the work benches do the same).
const FRESH_BELOW: usize = 1_000_000;

/// Arrays per measurement at `size`.
pub(crate) fn arrays<T>(size: usize) -> usize {
    let bytes = std::mem::size_of::<T>().max(1);
    (KEYS / size).min(BYTES / (size * bytes)).max(1)
}

/// Copies kept between repetitions (large arrays), empty below FRESH_BELOW.
pub(crate) fn buffers<T: Clone>(arrays: &[Vec<T>]) -> Vec<Vec<T>> {
    if arrays.first().is_some_and(|a| a.len() >= FRESH_BELOW) {
        arrays.to_vec()
    } else {
        Vec::new()
    }
}

/// ns of sorting every array once, each sort timed on its own: the fresh
/// copy of each array is made just before its sort (same cache state as a
/// sort called on data just written) but outside the timer, so nothing is
/// subtracted (subtracting the copies timed apart gave 0.00 on sorts as
/// fast as a copy, 1-7 cells per published file since 2.1.2). The clock read
/// costs some tens of ns per sort, the same for every sort.
pub(crate) fn time<T: Clone>(
    arrays: &[Vec<T>],
    work: &mut [Vec<T>],
    sort: &dyn Fn(&mut [T]),
) -> f64 {
    let mut total = std::time::Duration::ZERO;
    if work.is_empty() {
        for a in arrays {
            let mut w = a.clone();
            // The array escapes before the clock is read: the compiler may
            // otherwise move an inlined sort after the second read (the
            // array is local and the clock cannot see it), which timed sorts
            // of 100k keys at 0.000-0.004 ns per key.
            let w = std::hint::black_box(&mut w[..]);
            let start = Instant::now();
            sort(w);
            total += start.elapsed();
            std::hint::black_box(&w);
        }
    } else {
        for (w, a) in work.iter_mut().zip(arrays) {
            w.clone_from_slice(a);
            let w = std::hint::black_box(&mut w[..]);
            let start = Instant::now();
            sort(w);
            total += start.elapsed();
            std::hint::black_box(&w);
        }
    }
    total.as_nanos() as f64
}
