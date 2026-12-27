//! Against the DLSD's prefix (`dlsd/prefix.rs`: the bits of the prefix
//! read from a sorted sample; a prefix too short leaves groups that the
//! insertion finish gives up on, each sorted again with its own bounds).

use super::{mask, Rng};

/// A narrow cluster of keys, and keys at `2^(width - 1 - 3j)` for j = 0 to
/// 20, 17 copies each: every group the prefix leaves holds one rung of the
/// ladder and the rungs below it, so the sort of a group recurses into the
/// next one, 20 to 30 levels with its counters on the stack. 64 bits and
/// more, 400 keys and more (21 rungs of 17).
pub fn dlsd_ladder(n: usize, width: u32, seed: u64) -> Vec<u128> {
    assert!(width >= 64 && n >= 400, "dlsd_ladder: 64 bits and 400 keys or more");
    let mut r = Rng(seed | 1);
    let m = mask(width);
    let mut a: Vec<u128> = Vec::with_capacity(n);
    for j in 0..21u32 {
        let rung = 1u128 << (width - 1 - 3 * j);
        for _ in 0..17 {
            a.push((rung | r.below(8)) & m);
        }
    }
    while a.len() < n {
        a.push(r.below(1 << 10));
    }
    for i in (1..n).rev() {
        a.swap(i, r.next() as usize % (i + 1));
    }
    a
}

/// Against the magnitude classes' gate (`engines::magnitude::pays`, 64
/// spread keys at positions `i * n / 64`): those keys log-uniform over the
/// bit lengths of `width` (they pass), every other key in one class of
/// `width / 2` bits: the classes' pass is paid, then one class holds
/// nearly the whole array.
pub fn magnitude_late(n: usize, width: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let mut a: Vec<u128> =
        (0..n).map(|_| (1u128 << (width / 2 - 1)) | r.below(1u128 << (width / 2 - 1))).collect();
    if n >= 64 {
        for i in 0..64 {
            let j = (r.next() % width as u64) as u32;
            let low = 1u128 << j;
            a[i * n / 64] = (low | r.below(low)) & mask(width);
        }
    }
    a
}

/// Against the gapped digits' gate (`sort_gapped`: 16 spread keys show a
/// constant run of `GAP_BITS` bits or more, then the full OR of the XORs
/// confirms it): Snowflake-like ids (a constant run at bits 17-21), but one
/// key in 500 (at least one) with bits in the run, so the sample sees the
/// run and the keys do not (the full read paid for nothing). 64 bits and
/// more.
pub fn gap_filled(n: usize, width: u32, seed: u64) -> Vec<u128> {
    assert!(width >= 64, "gap_filled: 64 bits or more");
    let mut r = Rng(seed | 1);
    let base = 1_700_000_000_000u128;
    let mut a: Vec<u128> = (0..n)
        .map(|i| ((base + i as u128 / 4) << 22) | (r.below(32) << 12) | r.below(4096))
        .collect();
    if n > 0 {
        for _ in 0..(n / 500).max(1) {
            let at = r.next() as usize % n;
            a[at] |= (r.below(31) + 1) << 17;
        }
    }
    a
}

/// Against `above_run` (the gapped digits on keys whose range crosses a
/// power of two above a constant run): keys from 2^40 - 2^28 up across
/// 2^40, a constant run of `run` bits just below bit 22 (the raw keys vary
/// on every bit from 22 to 40, `key - min` on fewer). 64 bits and more.
pub fn straddle_gap(n: usize, width: u32, run: u32, seed: u64) -> Vec<u128> {
    assert!(width >= 64 && (1..=16).contains(&run), "straddle_gap: 64 bits, a run of 1-16");
    let mut r = Rng(seed | 1);
    let base = (1u128 << 40) - (1 << 28);
    (0..n).map(|_| base + ((r.below(128) << 22) | r.below(1 << (22 - run)))).collect()
}

/// Keys of `width` bits whose half above bit `half` varies in one key of two only, the
/// half under it in the others: against a guess of the groups of equal keys
/// drawn from the counts of each half as if they were independent
/// (`engines::gargantua::known::Passes::way`): it expects n / 16 keys in each,
/// nearly all are alone in theirs.
pub fn halves_apart(n: usize, width: u32, half: u32, seed: u64) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let (m, under) = (mask(width), (1u128 << half) - 1);
    let one = (r.next() as u128) << 64 | r.next() as u128;
    (0..n)
        .map(|i| {
            let any = (r.next() as u128) << 64 | r.next() as u128;
            (if i % 2 == 0 { one & under | any & !under } else { one & !under | any & under }) & m
        })
        .collect()
}

/// Keys in groups of near ones (the same bits from `low` up, random
/// under them) or far apart (random), `n` of them, the ones at positions
/// `step / 2 + i * step` of the other kind: against a sample taken at a
/// regular step that tells tight groups (`engines::gargantua::tight`). With
/// `crowd` the sample alone is in groups (called crowded for nothing), else
/// it alone is spread (the groups missed).
pub fn tight_sampled(
    n: usize,
    width: u32,
    low: u32,
    step: usize,
    crowd: bool,
    seed: u64,
) -> Vec<u128> {
    let mut r = Rng(seed | 1);
    let (m, under) = (mask(width), (1u128 << low) - 1);
    let centres: Vec<u128> =
        (0..(n / 200).max(1)).map(|_| (r.next() as u128) << 64 | r.next() as u128).collect();
    (0..n)
        .map(|i| {
            let sampled = i % step == step / 2;
            let any = (r.next() as u128) << 64 | r.next() as u128;
            // The sample alone in groups: around one centre, to be seen.
            let centre = if crowd { centres[0] } else { centres[any as usize % centres.len()] };
            (if sampled == crowd { centre & !under | any >> 64 & under } else { any }) & m
        })
        .collect()
}
