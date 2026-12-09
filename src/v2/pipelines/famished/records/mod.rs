//! Records sorted by a key: two chains, every key type (each key arrives
//! encoded as a u128 of the same order, `SortKey`): records of at most 8
//! bytes (`small`), larger ones (`large`). They were one copy per key type
//! and record class (r1 ... r64), all identical; factored back (2.1.0).

pub(crate) mod large;
pub(crate) mod small;

/// Sorts `arr` by the encoded keys `enc`, through the chain of its size.
#[inline]
pub(crate) fn sort<T, E: Fn(&T) -> u128>(arr: &mut [T], enc: &E, unstable: bool) {
    if std::mem::size_of::<T>() <= 8 {
        if unstable {
            small::sort_unstable(arr, enc)
        } else {
            small::sort_stable(arr, enc)
        }
    } else if unstable {
        large::sort_unstable(arr, enc)
    } else {
        large::sort_stable(arr, enc)
    }
}

/// Unstable sort (small and large records): the rules toward the standard
/// library's unstable sort (ipnsort) from this many records (below, the
/// radix sort in the cache is faster: Saw 16 B 10k 4.2 against 7.8 ns;
/// above, ipnsort beats it on repeated keys: FakeZipf 16 B 1.4 against 8.8).
/// Measured on one machine, the crossover not located (between 10k and
/// 100k): to measure in bytes (n x record size against the L2).
const UNSTABLE_STD_MIN: usize = 65536;
