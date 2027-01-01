//! Against the counts of a wide range (`special/range.rs`, `wide_range`: a counter for each key is
//! enough when the sample spans no more than `n` values, most of them different; `counting.rs`:
//! counters of one byte, each value written without asking whether it is there).

use super::{mask, spread_position, Rng};

/// Changes the keys' places at random.
fn shuffle(a: &mut [u128], r: &mut Rng) {
    for i in (1..a.len()).rev() {
        a.swap(i, r.below(i as u128 + 1) as usize);
    }
}

/// Keys within `n` values, that the sample sends to the count:
///
/// - each value once, but one key half the domain away where no sample looks: the whole array is
///   read for its bounds, then not counted;
/// - 64 values where the sample looks, one value everywhere else: each increment waits for the
///   last;
/// - one value in nine, nine times each: as many copies as the blind writes do not hold, or none,
///   and no way to guess which;
/// - one value in 256, 256 times each: every counter of one byte starts again from 0, a value that
///   seems absent.
pub fn counted_traps(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 1024 || width < 16 {
        return Vec::new();
    }
    let (mut r, m, all) = (Rng(seed | 1), mask(width), n as u128);
    let base = r.below(m / 4);
    let mut once: Vec<u128> = (0..all).collect();
    shuffle(&mut once, &mut r);
    let mut far = once.clone();
    let looked = |at: usize| (0..2048).any(|i| spread_position(i, n) == at);
    let hidden = (0..n).rev().find(|&at| !looked(at)).unwrap_or(n - 1);
    far[hidden] = m / 2;
    let mut one = vec![all / 2; n];
    (0..64).for_each(|i| one[spread_position(i, n)] = once[i]);
    let mut times = |each: usize| -> Vec<u128> {
        let mut a: Vec<u128> = (0..n).map(|i| once[i / each]).collect();
        shuffle(&mut a, &mut r);
        a
    };
    let (nine, again) = (times(9), times(256));
    let named = [
        ("counted, one far", far),
        ("counted, one value", one),
        ("counted, none or nine", nine),
        ("counted, starts again", again),
    ];
    named.map(|(name, a)| (name, a.into_iter().map(|k| (base + k) & m).collect())).into()
}
