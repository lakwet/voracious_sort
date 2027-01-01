//! Against the samples of the split by blocks (`engines/pantagruel`): a value that most of the keys
//! looked at have is set aside before the others are sorted. These keys have it only there.

use super::{mask, Rng};

/// Keys among which nine of the sixteen looked at (`i * n / 16`) hold one value, that no other key
/// has; then, these nine gone and the others in their order, nine of sixteen again, down to a few
/// hundred keys: each turn of a loop that trusts them sets nine keys aside (3.0.1, before its
/// release: a stack as deep as a ninth of the run, and quadratic time).
///
/// - alone: for the function that sorts one run;
/// - beside packets: half of the keys, all in one packet of an array whose other keys are in 64
///   packets far from it, so that a digit leaves them together.
pub fn sixteen_liars(n: usize, width: u32, seed: u64) -> Vec<(&'static str, Vec<u128>)> {
    if n < 1024 || width < 32 {
        return Vec::new();
    }
    let (mut r, m) = (Rng(seed | 1), mask(width));
    // The low half of the bits tells the keys of a packet apart.
    let (low, mut alone) = (mask(width / 2), vec![0; n]);
    lie(&mut alone, (0..n).collect(), m >> 1, &mut r);
    let far: Vec<u128> = (0..64).map(|_| r.below(m) & !low).collect();
    let (mut beside, mut at) = (vec![0; n], Vec::new());
    for (i, key) in beside.iter_mut().enumerate() {
        match r.next() >> 63 {
            0 => at.push(i),
            _ => *key = far[r.below(64) as usize] | r.below(low),
        }
    }
    let packet = r.below(m) & !low;
    let places = at.clone();
    lie(&mut beside, at, low, &mut r);
    places.into_iter().for_each(|i| beside[i] |= packet);
    vec![("sixteen lie", alone), ("sixteen lie, beside packets", beside)]
}

/// The values of `sixteen_liars` at the places `at`, in the order that the keys there are read:
/// under `most`, each smaller than the one before.
fn lie(keys: &mut [u128], mut at: Vec<usize>, most: u128, r: &mut Rng) {
    // As many values as turns, and some left under them for the last keys.
    let step = most / (at.len() as u128 / 9 + 2) / 2;
    let mut value = most;
    while at.len() > 256 {
        value -= 1 + r.below(step);
        // The places looked at go, the others close up in their order.
        let (n, mut kept) = (at.len(), 0);
        for i in 0..9 {
            let (looked, next) = (i * n / 16, if i < 8 { (i + 1) * n / 16 } else { n });
            keys[at[looked]] = value;
            at.copy_within(looked + 1..next, kept);
            kept += next - looked - 1;
        }
        at.truncate(kept);
    }
    at.into_iter().for_each(|i| keys[i] = r.below(value));
}
