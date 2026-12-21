//! The diverting mode (`Config::divert`, as the DLSD): the passes sort only
//! the top digits, enough to tell most keys apart, then one sequential pass
//! finishes the groups of keys sharing that prefix. 64-bit keys take 4 or 5
//! passes instead of 8. In place: the finish is an insertion sort, or
//! `sort_unstable` on each group when the prefix leaves large groups.

use super::digits::Key;

/// Bits of prefix beyond log2(n): with 2^(log2 n + 3) prefix values for n
/// keys, a group of uniform keys holds an eighth of a key on average, so
/// most keys are alone and the finish's insertion sort mostly checks order.
const PREFIX_EXTRA: u32 = 3;

/// Moves per key the insertion sort may make before the finish gives up for
/// the groups one by one: the DLSD's budget (a few neighbours out of order
/// per key; beyond, the groups are large and an n log n sort of each is
/// cheaper than quadratic insertion).
const INSERTION_BUDGET: usize = 2;

/// The digits the passes sort in the diverting mode: the most significant of
/// `digits` (least significant first), as many as ceil((log2 n + 3) / 8);
/// all of them when they are fewer.
pub(super) fn prefix_digits(digits: &[usize], n: usize) -> &[usize] {
    let bits = n.next_power_of_two().trailing_zeros() + PREFIX_EXTRA;
    let need = bits.div_ceil(8) as usize;
    &digits[digits.len().saturating_sub(need)..]
}

/// Finishes `keys`, sorted on their bits from `shift` up (the prefix): an
/// insertion sort within the budget, else `sort_unstable` on each group of
/// keys equal on the prefix (plain keys: stability is not observable).
pub(super) fn finish<T: Key + Ord>(keys: &mut [T], shift: u32) {
    if !insertion_within(keys, INSERTION_BUDGET * keys.len()) {
        sort_groups(keys, shift);
    }
}

/// Insertion sort of `keys` making at most `budget` moves; false when it
/// stops early (`keys` then still a permutation of the input, sorted on the
/// prefix as before: an insertion only moves keys within their group).
pub(super) fn insertion_within<T: Ord + Copy>(keys: &mut [T], budget: usize) -> bool {
    let mut moves = 0;
    for i in 1..keys.len() {
        let v = keys[i];
        if keys[i - 1] <= v {
            continue;
        }
        let mut j = i;
        while j > 0 && keys[j - 1] > v {
            keys[j] = keys[j - 1];
            j -= 1;
        }
        keys[j] = v;
        moves += i - j;
        if moves > budget {
            return false;
        }
    }
    true
}

/// `sort_unstable` on each run of keys equal on their bits from `shift` up.
pub(super) fn sort_groups<T: Key + Ord>(keys: &mut [T], shift: u32) {
    let mut i = 0;
    while i < keys.len() {
        let group = keys[i].high(shift);
        let mut j = i + 1;
        while j < keys.len() && keys[j].high(shift) == group {
            j += 1;
        }
        keys[i..j].sort_unstable();
        i = j;
    }
}

/// The finish on `t` threads: `keys` cut into about t parts at prefix
/// changes (the keys are sorted on the prefix, so each cut moves forward to
/// the first key of a larger prefix, found by a binary search), each part
/// finished on its own thread (a group never spans two parts).
pub(super) fn par_finish<T: Key + Ord>(keys: &mut [T], shift: u32, t: usize) {
    let cuts = cuts(keys, shift, t);
    std::thread::scope(|s| {
        let mut rest = keys;
        let mut at = 0;
        for &c in &cuts {
            let (part, tail) = rest.split_at_mut(c - at);
            rest = tail;
            at = c;
            s.spawn(move || finish(part, shift));
        }
        finish(rest, shift);
    });
}

/// The cut positions of `par_finish` (increasing, inside the array, each at a
/// prefix change), at most t - 1 of them.
pub(super) fn cuts<T: Key>(keys: &[T], shift: u32, t: usize) -> Vec<usize> {
    let n = keys.len();
    let mut out: Vec<usize> = Vec::new();
    for p in 1..t.max(1) {
        let nominal = n * p / t;
        if nominal == 0 || nominal >= n {
            continue;
        }
        let g = keys[nominal - 1].high(shift);
        let c = nominal + keys[nominal..].partition_point(|k| k.high(shift) == g);
        if c < n && out.last().is_none_or(|&l| c > l) {
            out.push(c);
        }
    }
    out
}
