//! Few distinct keys: a stable counting sort.

use std::mem::MaybeUninit;

use crate::v2::pipelines::famished::safety::inconsistent_key;

#[allow(unused_imports)]
use crate::v2::detectors::special::{FEW_MAX, FEW_TABLE, FEW_TABLE_BITS};

/// Share of the sample (`DOMINANT.0 / DOMINANT.1`) from which one key is
/// left to the heavy step by `few_keys(dominant_aside)`. Measured, records
/// of 8 bytes, one key for a share of the records and 4 to 200 others,
/// 4096 to 1M records, stable sort: the count first wins up to 60 %, the
/// heavy step first from 70 % (Snapdragon X: 1.1 to 2.3 times).
const DOMINANT: (usize, usize) = (2, 3);

/// Few distinct keys: the sample rule of the few-values family first
/// (`special::few_sample`); else one pass counts the keys in a hash table (giving up
/// beyond `FEW_MAX`, nothing moved), the distinct keys are sorted, and one
/// pass moves every element to its key's next slot in a buffer (stable),
/// copied back. `dominant_aside`: also declined when one key holds
/// `DOMINANT` of the sample or more, left to the heavy step of the caller
/// (in place: one pass sets the key aside and the rest, a third of the
/// records at most, is sorted; the count moves every record to a buffer
/// and back).
pub(crate) fn few_keys<T, E: Fn(&T) -> u128>(
    arr: &mut [T],
    enc: &E,
    sample: &super::Sample,
    dominant_aside: bool,
) -> bool {
    let n = arr.len();
    if n < 128 {
        return false;
    }
    let hash = |e: u128| {
        (((e as u64) ^ ((e >> 64) as u64)).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            >> (64 - FEW_TABLE_BITS)) as usize
    };
    let mut keys = [0u128; FEW_TABLE];
    let mut used = [false; FEW_TABLE];
    let mut probes = crate::v2::detectors::special::few_probe_budget(n, FEW_TABLE);
    // None: the probe budget is spent (colliding hashes).
    let mut find = |e: u128,
                    keys: &mut [u128; FEW_TABLE],
                    used: &mut [bool; FEW_TABLE]|
     -> Option<(usize, bool)> {
        let mut h = hash(e);
        while used[h] && keys[h] != e {
            if probes == 0 {
                return None;
            }
            probes -= 1;
            h = (h + 1) & (FEW_TABLE - 1);
        }
        let new = !used[h];
        if new {
            used[h] = true;
            keys[h] = e;
        }
        Some((h, new))
    };
    // The sample rule of the family (its own small table: the count
    // below starts from an empty one).
    use crate::v2::detectors::special::{few_sample, few_sample_len};
    let s = few_sample_len(n);
    if dominant_aside && dominant_votes(s, |i| sample.at(arr, enc, i)) {
        return false;
    }
    let Some((_, top)) = few_sample(n, |i| sample.at(arr, enc, i), hash) else {
        return false;
    };
    if dominant_aside && DOMINANT.1 * top >= DOMINANT.0 * s.min(255) {
        return false;
    }
    let mut distinct = 0;
    let mut counts = [0usize; FEW_TABLE];
    for x in arr.iter() {
        let Some((h, new)) = find(enc(x), &mut keys, &mut used) else {
            return false;
        };
        if new {
            distinct += 1;
            if distinct > FEW_MAX {
                return false;
            }
        }
        counts[h] += 1;
    }
    // Slots in key order, then the start of each slot's run.
    let mut order: Vec<usize> = (0..FEW_TABLE).filter(|&h| used[h]).collect();
    order.sort_unstable_by_key(|&h| keys[h]);
    let mut heads = [0usize; FEW_TABLE];
    let mut start = 0;
    for &h in order.iter() {
        heads[h] = start;
        start += counts[h];
    }
    let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(n);
    // SAFETY: each element is copied into the buffer at its key's next
    // slot: a key not in the table, a write at n or beyond, or a run not
    // filled to its end aborts (`safety`: the key function changed its
    // mind), so every slot of 0..n was written once. Then the buffer is
    // copied back over the array. A panic of `enc` here leaves the array as
    // it was (the buffer, MaybeUninit, drops nothing).
    unsafe {
        let src = arr.as_ptr();
        let dst = buf.as_mut_ptr() as *mut T;
        for i in 0..n {
            let x = &*src.add(i);
            let h = lookup(enc(x), &keys, &used, hash, FEW_TABLE);
            let at = heads[h];
            if at >= n {
                inconsistent_key();
            }
            dst.add(at).write(std::ptr::read(x));
            heads[h] += 1;
        }
        check_runs(&order, &heads, &counts);
        std::ptr::copy_nonoverlapping(dst, arr.as_mut_ptr(), n);
    }
    true
}

/// Keys of the sample read by the first vote of `dominant_votes`: a
/// quarter of the 64 keys every sample reads first, enough for two thirds
/// to be 11 keys.
const VOTE: usize = 16;

/// A dominant key found without the sample's table: the majority of the
/// first `VOTE` sampled keys (Boyer-Moore) holds `DOMINANT` of them, then of
/// the `s` sampled keys. A shortcut of the rule of `few_keys` (which
/// decides on the whole sample when this one says no): on a dominant key
/// the table's hashing was 3 to 8 % of the sort at 4096 to 10 000 records
/// (Ryzen 9 3950X), for an answer the comparisons give.
pub(crate) fn dominant_votes(s: usize, mut key: impl FnMut(usize) -> u128) -> bool {
    let (mut candidate, mut votes) = (key(0), 0usize);
    for i in 0..VOTE.min(s) {
        let k = key(i);
        if votes == 0 {
            candidate = k;
        }
        votes = if k == candidate { votes + 1 } else { votes - 1 };
    }
    let copies = |upto: usize, key: &mut dyn FnMut(usize) -> u128| {
        (0..upto).filter(|&i| key(i) == candidate).count()
    };
    let first = VOTE.min(s);
    DOMINANT.1 * copies(first, &mut key) >= DOMINANT.0 * first
        && DOMINANT.1 * copies(s, &mut key) >= DOMINANT.0 * s
}

/// The slot of key `e` in a table with at least one free slot; a key not in
/// the table aborts (the key function returned a key it had not before).
#[inline(always)]
fn lookup(
    e: u128,
    keys: &[u128],
    used: &[bool],
    hash: impl Fn(u128) -> usize,
    size: usize,
) -> usize {
    let mut h = hash(e);
    while used[h] && keys[h] != e {
        h = (h + 1) & (size - 1);
    }
    if !used[h] {
        inconsistent_key();
    }
    h
}

/// After the scatter: each slot's head (slots in key order) at the end of
/// its run, else abort.
fn check_runs(order: &[usize], heads: &[usize], counts: &[usize]) {
    let mut end = 0;
    for &h in order {
        end += counts[h];
        if heads[h] != end {
            inconsistent_key();
        }
    }
}

/// Up to `WIDE_MAX` distinct keys (tried only when the keys change
/// direction rarely, e.g. long blocks of equal keys): the same stable
/// counting sort with a larger table on the heap; consecutive equal keys
/// skip the lookup (the previous slot kept). Gives up beyond `WIDE_MAX`
/// distinct keys, nothing moved.
pub(crate) fn few_keys_wide<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E) -> bool {
    // At most 4096 distinct keys in a table of 8192 slots (half full).
    const WIDE_MAX: usize = 4096;
    const BITS: u32 = 13;
    const TABLE: usize = 1 << BITS;
    let n = arr.len();
    let hash = |e: u128| {
        (((e as u64) ^ ((e >> 64) as u64)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> (64 - BITS))
            as usize
    };
    let mut keys = vec![0u128; TABLE];
    let mut used = vec![false; TABLE];
    let mut counts = vec![0usize; TABLE];
    let mut distinct = 0;
    let mut probes = crate::v2::detectors::special::few_probe_budget(n, TABLE);
    let (mut last_key, mut last_slot) = (enc(&arr[0]), usize::MAX);
    for x in arr.iter() {
        let e = enc(x);
        if e != last_key || last_slot == usize::MAX {
            let mut h = hash(e);
            while used[h] && keys[h] != e {
                // Colliding hashes: give up past the budget.
                if probes == 0 {
                    return false;
                }
                probes -= 1;
                h = (h + 1) & (TABLE - 1);
            }
            if !used[h] {
                used[h] = true;
                keys[h] = e;
                distinct += 1;
                if distinct > WIDE_MAX {
                    return false;
                }
            }
            last_key = e;
            last_slot = h;
        }
        counts[last_slot] += 1;
    }
    // Every slot in the table is counted (inserted by the count).
    let mut order: Vec<usize> = (0..TABLE).filter(|&h| used[h]).collect();
    order.sort_unstable_by_key(|&h| keys[h]);
    let mut heads = vec![0usize; TABLE];
    let mut start = 0;
    for &h in order.iter() {
        heads[h] = start;
        start += counts[h];
    }
    let mut buf: Vec<MaybeUninit<T>> = Vec::with_capacity(n);
    crate::v2::pipelines::famished::merge::prefault(&mut buf);
    // SAFETY: as `few_keys` (the same checks).
    unsafe {
        let src = arr.as_ptr();
        let dst = buf.as_mut_ptr() as *mut T;
        let (mut last_key, mut last_slot) = (enc(&*src), usize::MAX);
        for i in 0..n {
            let x = &*src.add(i);
            let e = enc(x);
            if e != last_key || last_slot == usize::MAX {
                last_key = e;
                last_slot = lookup(e, &keys, &used, hash, TABLE);
            }
            let at = heads[last_slot];
            if at >= n {
                inconsistent_key();
            }
            dst.add(at).write(std::ptr::read(x));
            heads[last_slot] += 1;
        }
        check_runs(&order, &heads, &counts);
        std::ptr::copy_nonoverlapping(dst, arr.as_mut_ptr(), n);
    }
    true
}
