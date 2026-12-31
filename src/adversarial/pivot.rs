//! Keys that defeat the pivots of a quicksort.

use super::mask;

/// Rising keys but at the places where the vectorised quicksorts read their sample of nine keys
/// (the middle of each ninth), which hold the smallest ones. Attacks a pivot drawn from the
/// sample: each cut sets a few keys apart and leaves all the others, so that the sort needs a
/// bound on its depth and another sort under it.
pub fn pivots_smallest(n: usize, width: u32) -> Vec<u128> {
    let mut keys: Vec<u128> = (0..n as u128).map(|i| (i + 1000) & mask(width)).collect();
    let step = n / 9;
    if step > 0 {
        (0..9).for_each(|i| keys[i * step + step / 2] = i as u128);
    }
    keys
}
