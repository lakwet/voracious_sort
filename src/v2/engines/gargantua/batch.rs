//! The work split of a multithread pass. After a pass, bucket d of thread j
//! is sub-bucket (d, j) of a matrix; its keys are seen in row-major order
//! (bucket, then thread, then position), which is the order of a stable
//! sort so far. Thread p takes the p-th of T consecutive batches of n / T
//! keys in that order and reads it in that order: its bucket d then holds
//! keys that all come after thread p - 1's bucket d in the stable order, so
//! reading the sub-buckets (d, 0), (d, 1)... in turn keeps the sort stable.
//!
//! A border is rounded down to the start of its slot within its sub-bucket,
//! so a slot is never read by two threads (a batch then holds a few keys
//! more or less than n / T, under a slot).

use super::scatter::Piece;

/// A position in the row-major order: sub-bucket (`row`, `th`), its slot
/// `slot` (in its chain).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct At {
    pub(super) row: usize,
    pub(super) th: usize,
    pub(super) slot: usize,
}

/// Thread p's first key in the row-major order of n keys split T ways.
pub(super) fn batch_start(n: usize, t: usize, p: usize) -> usize {
    (n as u128 * p as u128 / t as u128) as usize
}

/// Where key `pos` lies, rounded down to its slot's start (slots of
/// 2^`k_log` keys); `counts[j][d]` is sub-bucket (d, j)'s keys. Past the
/// last key: the row after the last one.
pub(super) fn locate(counts: &[&[usize]], pos: usize, k_log: u32) -> At {
    let rows = counts[0].len();
    let mut seen = 0;
    for row in 0..rows {
        for (th, c) in counts.iter().enumerate() {
            if seen + c[row] > pos {
                return At { row, th, slot: (pos - seen) >> k_log };
            }
            seen += c[row];
        }
    }
    At { row: rows, th: 0, slot: 0 }
}

/// The pieces from `from` to `to` (exclusive) in row-major order:
/// `chains[j][d]` holds sub-bucket (d, j)'s slots, `counts[j][d]` its keys.
pub(super) fn pieces<'c>(chains: &[&'c [Vec<u32>]], counts: &[&[usize]], from: At, to: At,
                         k_log: u32) -> Vec<Piece<'c>> {
    let (t, rows) = (chains.len(), counts[0].len());
    let mut out = Vec::new();
    let (mut row, mut th) = (from.row, from.th);
    while row < rows && (row, th) <= (to.row, to.th) {
        let (chain, count) = (&chains[th][row], counts[th][row]);
        let lo = if (row, th) == (from.row, from.th) { from.slot } else { 0 };
        let hi = if (row, th) == (to.row, to.th) { to.slot } else { chain.len() };
        if lo < hi {
            out.push((&chain[lo..hi], count.min(hi << k_log) - (lo << k_log)));
        }
        th += 1;
        if th == t {
            (row, th) = (row + 1, 0);
        }
    }
    out
}

/// Thread p's batch of T: its pieces of the matrix (`chains`, `counts` as
/// in `pieces`).
pub(super) fn batch<'c>(chains: &[&'c [Vec<u32>]], counts: &[&[usize]], t: usize, p: usize,
                        k_log: u32) -> Vec<Piece<'c>> {
    let n = counts.iter().map(|c| c.iter().sum::<usize>()).sum();
    let from = locate(counts, batch_start(n, t, p), k_log);
    let to = locate(counts, batch_start(n, t, p + 1), k_log);
    pieces(chains, counts, from, to, k_log)
}
