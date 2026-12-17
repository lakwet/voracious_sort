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
