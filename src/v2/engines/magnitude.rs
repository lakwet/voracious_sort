//! Keys spread over many orders of magnitude (log-uniform values, heavy
//! tails), sorted on their magnitude first: one pass puts each key in the
//! class of the bit length of `key - min` (65 classes, in key order), then
//! each class, within one power of two, is sorted on its own. The DLSD of a
//! whole array sizes its prefix on the pairs of the widest magnitudes, so
//! every key pays their passes; the clustered rule sent these arrays to the
//! whole-key LSD (8 passes), and the roller had the same cost (Surface and
//! i5-4690K, cold, log-uniform 64-bit keys, 10 000-3M: 0.47-0.89 of the
//! time, ahead of `sort_unstable`).

use std::mem::MaybeUninit;

use crate::v2::detectors::records::spread;

/// Spread keys `pays` reads: 8 a class at its threshold of an eighth.
pub(crate) const SAMPLE: usize = 64;

/// The classes: the bit lengths 0 to 64 of `key - min`.
const CLASSES: usize = 65;

/// The class of the encoded key `e` (the bit length of `e - min`).
#[inline(always)]
fn class(e: u64, min: u64) -> usize { (u64::BITS - (e - min).leading_zeros()) as usize }

/// Whether the magnitude classes split `keys` (encoded by `enc`) as a digit
/// of at least 3 bits would: on `SAMPLE` spread keys (their own minimum), no
/// bit length holds more than an eighth of them. Tight clusters spread over
/// the range put half of them in the top class, uniform keys half, a
/// half-normal a third. Reads `SAMPLE` keys, nothing else.
pub(crate) fn pays(keys: &[u64], enc: impl Fn(u64) -> u64) -> bool {
    let n = keys.len();
    if n < SAMPLE {
        return false;
    }
    // `spread`: `i * n` overflows a 32-bit usize from 68 million keys.
    let sample: [u64; SAMPLE] = std::array::from_fn(|i| enc(keys[spread(i, SAMPLE, n)]));
    let min = sample.iter().fold(u64::MAX, |m, &e| m.min(e));
    let mut counts = [0usize; CLASSES];
    for &e in &sample {
        counts[class(e, min)] += 1;
    }
    counts.iter().all(|&c| 8 * c <= SAMPLE)
}

/// The keys of each class, counted on 4 lanes (consecutive keys of one
/// class would otherwise wait on the previous increment).
fn class_counts(keys: &[u64], enc: impl Fn(u64) -> u64, min: u64) -> [usize; CLASSES] {
    let mut lanes = [[0usize; CLASSES]; 4];
    let (quads, tail) = keys.as_chunks::<4>();
    for q in quads {
        for (lane, &k) in lanes.iter_mut().zip(q) {
            lane[class(enc(k), min)] += 1;
        }
    }
    for &k in tail {
        lanes[0][class(enc(k), min)] += 1;
    }
    std::array::from_fn(|c| lanes[0][c] + lanes[1][c] + lanes[2][c] + lanes[3][c])
}

/// Sorts `keys` (encoded by `enc`, whose order is the keys' order): the
/// classes in order, then `sort_class` on each class of two keys or more.
pub(crate) fn sort(
    keys: &mut [u64],
    enc: impl Fn(u64) -> u64 + Copy,
    mut sort_class: impl FnMut(&mut [u64]),
) {
    let n = keys.len();
    if n < 2 {
        return;
    }
    let min = keys.iter().fold(u64::MAX, |m, &k| m.min(enc(k)));
    let counts = class_counts(keys, enc, min);
    let mut starts = [0usize; CLASSES + 1];
    for c in 0..CLASSES {
        starts[c + 1] = starts[c] + counts[c];
    }
    let mut heads = starts;
    let mut out: Vec<MaybeUninit<u64>> = Vec::with_capacity(n);
    // SAFETY: `MaybeUninit` slots need no initialisation.
    unsafe { out.set_len(n) };
    for &k in keys.iter() {
        let c = class(enc(k), min);
        out[heads[c]].write(k);
        heads[c] += 1;
    }
    debug_assert!((0..CLASSES).all(|c| heads[c] == starts[c + 1]));
    // SAFETY: every slot was written above: the scatter reads each key's
    // class with the same `class(enc(k), min)` as `class_counts`, so class c
    // receives exactly `counts[c]` keys, at `starts[c]` to `starts[c + 1]`,
    // and the classes tile `0..n`.
    let out: &mut [u64] =
        unsafe { &mut *(out.as_mut_slice() as *mut [MaybeUninit<u64>] as *mut [u64]) };
    for c in 0..CLASSES {
        let class_keys = &mut out[starts[c]..starts[c + 1]];
        if class_keys.len() > 1 {
            sort_class(class_keys);
        }
    }
    keys.copy_from_slice(out);
}

#[cfg(test)] mod tests;
