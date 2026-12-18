//! Order of the records' keys: locally sorted (long runs likely), or
//! ascending order broken only locally.

use super::sample::spread;
use crate::v2::pipelines::famished::{Scan, DROPS_MAX};

/// Ascending order broken only locally (the stable passes repair it for
/// little; the MSD would move every record): few breaks, most of them a
/// single key out of place (the keys around it in order: random swaps in
/// sorted data, not the long runs of a sawtooth), or keys in order at a
/// distance of 64 on a sample (local disorder: timestamps with jitter).
pub(crate) fn nearly_sorted<T, E: Fn(&T) -> u128>(
    arr: &[T],
    enc: &E,
    s: &Scan,
    drops: &[usize],
) -> bool {
    let n = arr.len();
    if s.drops <= DROPS_MAX {
        let k = |i: usize| enc(&arr[i]);
        let isolated = drops[..s.drops]
            .iter()
            .filter(|&&j| {
                (j + 1 < n && j >= 1 && k(j + 1) >= k(j - 1)) || (j >= 2 && k(j) >= k(j - 2))
            })
            .count();
        return 2 * isolated >= s.drops;
    }
    // The distance between the two keys compared in each sample.
    const W: usize = 64;
    let samples = 256.min(n / W);
    (0..samples).all(|i| {
        let a = i * (n - W) / samples;
        enc(&arr[a]) <= enc(&arr[a + W])
    })
}

/// 32 pairs of neighbours spread over the array all in order: long runs
/// likely (random keys pass with odds 2^-32).
pub(crate) fn locally_sorted<T, E: Fn(&T) -> u128>(arr: &[T], enc: &E) -> bool {
    let n = arr.len();
    (0..32).all(|i| {
        let j = spread(2 * i + 1, 64, n - 1);
        enc(&arr[j]) <= enc(&arr[j + 1])
    })
}
