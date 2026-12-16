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
