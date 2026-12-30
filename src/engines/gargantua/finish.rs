//! The finish of keys sorted on their top bits (`known`'s last pass): one sequential pass
//! by insertion, given up when it would make too many moves.

/// Moves per key the insertion sort may make before the finish gives up for
/// the groups one by one: the DLSD's budget (a few neighbours out of order
/// per key; beyond, the groups are large and an n log n sort of each is
/// cheaper than quadratic insertion).
pub(super) const INSERTION_BUDGET: usize = 2;

/// Insertion sort of `keys` making at most `budget` moves; false when it
/// stops early (`keys` then still a permutation of the input, sorted on the
/// prefix as before: an insertion only moves keys within their group). A
/// block of `BLOCK` keys already in order is passed on one branch.
pub(super) fn insertion_within<T: Ord + Copy>(keys: &mut [T], budget: usize) -> bool {
    let (n, mut i, mut test_at) = (keys.len(), 1, 1);
    let mut moves = 0;
    while i < n {
        if i >= test_at && i + BLOCK <= n {
            if in_order(&keys[i - 1..i + BLOCK]) {
                i += BLOCK;
                continue;
            }
            // Its keys one by one.
            test_at = i + BLOCK;
        }
        let v = keys[i];
        i += 1;
        if keys[i - 2] <= v {
            continue;
        }
        let mut j = i - 1;
        while j > 0 && keys[j - 1] > v {
            keys[j] = keys[j - 1];
            j -= 1;
        }
        keys[j] = v;
        moves += i - 1 - j;
        if moves > budget {
            return false;
        }
    }
    true
}

/// Keys whose order one branch checks in `insertion_within` (the DLSD's
/// block: a few vectors of keys, short enough to be in order often).
const BLOCK: usize = 16;

/// Whether `keys` do not decrease, without a branch per key.
#[inline(always)]
fn in_order<T: Ord + Copy>(keys: &[T]) -> bool {
    keys.windows(2).fold(true, |ok, w| ok & (w[0] <= w[1]))
}
