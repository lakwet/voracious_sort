//! Against Verge (the runs kept, the gaps sorted, everything merged):
//! the records' Verge sorts its gaps with the same path, so a gap that
//! holds a long run again recurses.

use super::{mask, Rng};

/// A run longer than Verge's bound (`compute_big_enough_run`: n / log2(n)).
fn long_run(n: usize) -> usize { (n as f64 / (n.max(2) as f64).log2()) as usize + 1 }

/// Runs nested at the end: up to 64 random keys, then ascending runs of
/// fresh keys, each just long enough to count for Verge at the length
/// where it ends. Verge keeps the last run and sorts the gap in
/// front of it, which holds the previous run as its last part, and so on:
/// one level per run (about 100 at 10 million keys), each reading the
/// whole gap. Attacks the depth and the time of the records' Verge.
pub fn nested_tail_runs(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let m = mask(width);
    // The lengths of the runs, from the last: each just long enough at the
    // length it ends.
    let mut runs = Vec::new();
    let mut len = n;
    while len > 64 {
        let run = long_run(len).min(len);
        runs.push(run);
        len -= run;
    }
    let mut a: Vec<u128> = (0..len).map(|_| r.below(m) & m).collect();
    for &run in runs.iter().rev() {
        let mut keys: Vec<u128> = (0..run).map(|_| r.below(m) & m).collect();
        keys.sort_unstable();
        a.extend(keys);
    }
    a
}

/// Against a look for runs that reads each of `parts` parts of the array only up
/// to its first short runs: what it has read says the contrary of the rest.
/// - `run_then_disorder`: a run, then random keys: every part starts with a
///   long run, nearly all of the array is in disorder.
/// - `run_then_sorted`: a run, 40 random keys, then sorted ones, taken for
///   disorder.
/// - `flat_quarters`: a single value but for one key in 40, larger ones at the
///   first quarter of each part and smaller at its last: seems to go down.
pub fn deceptive_parts(
    n: usize,
    parts: usize,
    width: u32,
    seed: u64,
) -> Vec<(&'static str, Vec<u128>)> {
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let part = n.div_ceil(parts).max(1);
    let run = (part / 8).min(1000);
    let mut random: Vec<u128> = (0..n).map(|_| r.below(m)).collect();
    let mut nearly = random.clone();
    let mut flat: Vec<u128> =
        random.iter().enumerate().map(|(i, &k)| if i % 40 == 7 { k } else { m / 2 }).collect();
    for start in (0..n).step_by(part) {
        let end = n.min(start + part);
        random[start..end.min(start + run)].sort_unstable();
        nearly[start..end.min(start + run)].sort_unstable();
        nearly[end.min(start + run + 40)..end].sort_unstable();
        let quarter = (end - start) / 4;
        (flat[start + quarter], flat[end - 1 - quarter]) = (m, 0);
    }
    vec![("run_then_disorder", random), ("run_then_sorted", nearly), ("flat_quarters", flat)]
}
