//! Keys of several words that defeat the sorts reading 64 bits of them at a time.

use super::{spread_position, Rng};
use std::collections::HashSet;

/// Keys of four words, the first the most significant. Attacks: a span read on 64 bits (keys
/// that differ in their last word only, or by one bit; one key elsewhere that a sample of 256
/// misses, under or over the others), passes in cache that see 64 bits at most (large groups
/// equal on the first words, the last ones random, or equal but for one bit), an order that a
/// carry crosses (values around a multiple of 2^64).
pub fn far_words(n: usize, seed: u64) -> Vec<(&'static str, Vec<[u64; 4]>)> {
    let mut r = Rng(seed | 1);
    let mut any = move || r.next();
    let firsts: Vec<[u64; 3]> = (0..5).map(|_| [any(), any(), any()]).collect();
    let last: Vec<_> = (0..n).map(|_| [9, 9, 9, any()]).collect();
    let plant = |word: usize, value: u64| {
        let mut keys = last.clone();
        if let Some(i) = (n / 2..n).find(|&i| (0..256).all(|s| spread_position(s, n) != i)) {
            keys[i][word] = value;
        }
        keys
    };
    let (under, over) = (plant(0, 8), plant(2, u64::MAX));
    let mut grouped = |low: &mut dyn FnMut(u64) -> u64| -> Vec<[u64; 4]> {
        let mut key = || {
            let [a, b, c] = firsts[any() as usize % 5];
            [a, b, c, low(any())]
        };
        (0..n).map(|_| key()).collect()
    };
    vec![
        ("groups", grouped(&mut |x| x)),
        ("groups, one bit", grouped(&mut |x| (x & 1) << 40)),
        ("groups, equal", grouped(&mut |_| 3)),
        (
            "carry",
            (0..n)
                .map(|_| any() % 4096)
                .map(|x| match x {
                    0..2048 => [0, 5, 6, u64::MAX - x],
                    _ => [0, 5, 7, x - 2048],
                })
                .collect(),
        ),
        ("middle words", (0..n).map(|_| [1, any() % 3, any(), 0]).collect()),
        ("last word", last),
        ("last word, one under", under),
        ("last word, one over", over),
    ]
}

/// Arrays of three words whose `sampled` spread positions tell another story than the others.
/// Attacks what a sample decides for arrays (compared or split on a digit, the first split
/// evened, most of them copies): alike on their first word there and different elsewhere, or
/// the other way round; different in their last 32 bits only there, by their first word
/// elsewhere; copies there, or copies everywhere else. The answer may be wrong, the arrays must
/// come out sorted.
pub fn misled_words(n: usize, sampled: usize, seed: u64) -> Vec<(&'static str, Vec<[u64; 3]>)> {
    let mut r = Rng(seed | 1);
    let seen: HashSet<usize> = (0..sampled).map(|i| spread_position(i, n.max(1))).collect();
    let mut make = |there: fn(u64) -> [u64; 3], elsewhere: fn(u64) -> [u64; 3]| {
        let mut one = |i| if seen.contains(&i) { there(r.next()) } else { elsewhere(r.next()) };
        (0..n).map(&mut one).collect::<Vec<_>>()
    };
    let alike = |x: u64| [7, x >> 9, x];
    let apart = |x: u64| [x, x >> 9, 5];
    let ends = |x: u64| [7, 7, x >> 40];
    let copy = |_: u64| [7, 7, 7];
    vec![
        ("sample alike", make(alike, apart)),
        ("sample apart", make(apart, alike)),
        ("sample of ends", make(ends, apart)),
        ("sample of copies", make(copy, apart)),
        ("copies but the sample", make(apart, copy)),
    ]
}
