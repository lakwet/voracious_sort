# Sorting

The sorts are methods of the trait `RadixSort`, implemented for slices
(`use voracious_radix_sort::RadixSort;`). Every sort works in place and
returns nothing, except the argsort, which returns the indices of the keys in
order.

## `voracious_sort`

```rust
fn voracious_sort(&mut self)   // RadixSort, on [T] where T: Sortable
```

*Since 1.0.* Sorts the slice in ascending order. `T`: `bool`, `char`, `u8`,
`u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`,
`isize`, `f32`, `f64`. Floats are put in the [`total_cmp`
order](04-guarantees.md#order-of-floats). Stable in effect: equal elements
are identical.

```rust
use voracious_radix_sort::RadixSort;

let mut v = vec![3.5f64, -1.0, 2.0];
v.voracious_sort();
assert_eq!(v, vec![-1.0, 2.0, 3.5]);

// Floats: NaN and the sign of zero in the total_cmp order, bits kept.
let mut w = vec![1.5f32, f32::NAN, -0.0, 0.0, -2.0];
w.voracious_sort();
// -2.0, -0.0, 0.0, 1.5, NaN
assert!(w[4].is_nan() && w[1].is_sign_negative());
```

## `voracious_stable_sort`

```rust
fn voracious_stable_sort(&mut self)   // RadixSort
```

*Since 1.0.* The same sort as `voracious_sort` (kept from 1.x): for these
types every sort is stable.

## `voracious_sort_by_key`

```rust
fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Since 2.0.* Sorts any elements by a key, **stably**: elements with equal
keys keep their input order. The key: any type of `voracious_sort`, or a
type implementing [`SortKey`](03-keys.md#sortkey).

**Arguments.** `key`: computes the key of an element (a field, a cast, a
computation).

**The key function.** It is called several times per element: it should
return the same key for the same element every time and not panic. *Since
2.1.10*, whatever it does, the sort stays sound: if it panics, the panic
propagates and the slice still holds all its elements, in some order,
unless elements were being moved at that moment, in which case the process
aborts; if it returns different keys for the same element, the order is
unspecified, or the sort panics (the slice still holds its elements), or
the process aborts with a message. Never undefined
behaviour.

```rust
use voracious_radix_sort::RadixSort;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order { customer: u32, amount: i64 }
let mut orders = vec![
    Order { customer: 2, amount: 30 },
    Order { customer: 1, amount: 30 },
    Order { customer: 3, amount: -5 },
];
orders.voracious_sort_by_key(|o| o.amount);
// amount -5 first; the two orders of 30 in their input order.
assert_eq!(orders.iter().map(|o| o.customer).collect::<Vec<_>>(), vec![3, 2, 1]);
```

See [very wide keys](03-keys.md#very-wide-keys) for the one case it falls
back on the standard sort.

## `voracious_sort_unstable_by_key`

```rust
fn voracious_sort_unstable_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Since 2.0.* As `voracious_sort_by_key`, but elements with equal keys may
come out in any order; faster on some inputs.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)   // RadixSort, feature voracious_multithread
```

*Since 1.0, deprecated since 2.2: call
`voracious_mt().threads(thread_n).low_memory(true).sort()` (the same sort); it stays
until the next major version.* Sorts the slice on `thread_n` threads (`0`: one per physical
core); the same types as `voracious_sort`. Since 2.2 it is
[`voracious_mt`](#voracious_mt) with `threads(thread_n)` and
`low_memory(true)`: the multithread sort of 1.x that it replaces worked in
place, so this entry keeps a memory that does not grow with the slice. For
the fastest sort, the arrays of words or your own rayon pool, call
`voracious_mt`. Feature [`voracious_multithread`](05-features.md#voracious_multithread).

```rust
use voracious_radix_sort::RadixSort;

let mut v: Vec<u64> = (0..1_000_000u64).rev().collect();
#[allow(deprecated)]
v.voracious_mt_sort(8);
assert!(v.windows(2).all(|w| w[0] <= w[1]));
```

## `voracious_mt`

```rust
fn voracious_mt(&mut self) -> MtSort<'_, T>   // RadixSortMt, feature voracious_multithread

impl MtSort<'_, T> {
    fn threads(self, threads: usize) -> Self      // 0: one per physical core (default)
    fn pool(self, pool: &rayon::ThreadPool) -> Self
    fn low_memory(self, low_memory: bool) -> Self // false: the fastest (default)
    fn sort(self)
}
```

*Since 2.2, in development: its speed and its defaults may change from one
release to the next, not its results.* The multithread radix sort, set up
by options then started by `sort()`. Types: `bool`, `char`, every integer
type, `f32` / `f64` (in `total_cmp` order), and the arrays of a fixed
length of `u8`, `u16`, `u32`, `u64` or `usize` words (`[u64; 2]`,
`[u8; 16]`...), in the arrays' own order: the first word first.

- **Threads.** It runs on the calling thread and on threads of the rayon
  pool it is called in (the global one outside of any pool), one per
  physical core, fewer for arrays of a few MiB; it never starts a thread.
  `threads(n)` names their number, `pool(&pool)` another pool. Arrays under
  about 1 MiB of keys are sorted on the calling thread.
- **Memory.** `low_memory(false)`, the default, is the fastest sort: its
  buffers grow with the slice. `low_memory(true)` caps them: the memory
  beside the slice no longer depends on its length. Which to choose, with
  the calculation and measured examples:
  [Memory of the multithread sort](04-guarantees.md#memory-of-the-multithread-sort).

```rust
use voracious_radix_sort::RadixSortMt;

let mix = |i: u64| i.wrapping_mul(0x9E37_79B9_7F4A_7C15);
let mut keys: Vec<u64> = (0..3_000_000).map(mix).collect();
keys.voracious_mt().sort();                              // fastest, one thread per core
assert!(keys.is_sorted());

let mut pairs: Vec<[u64; 2]> = keys.iter().map(|&k| [k >> 60, mix(k)]).collect();
pairs.voracious_mt().threads(4).low_memory(true).sort(); // 4 threads, capped memory
assert!(pairs.is_sorted());

let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
keys.reverse();
keys.voracious_mt().pool(&pool).sort();                  // in a pool of yours
assert!(keys.is_sorted());
```

## `voracious_argsort`

```rust
pub fn voracious_argsort(bytes: &[u8]) -> Vec<u32>   // feature argsort
```

*Since 2.1.6, experimental.* The indices of 16-byte keys (GUID / UUID
columns, Arrow's `FixedSizeBinary(16)`), the keys one after the other in
`bytes`, compared as bytes (`memcmp`). Equal keys may come out in any order.

The indices that put the keys in order, the keys untouched: what a dataframe
or a database needs to reorder other columns the same way. Feature
[`argsort`](05-features.md#argsort); its API is changing (see below).

**Arguments.** `bytes`: the keys, a multiple of 16 bytes, at most `u32::MAX`
keys.

**Returns.** The indices (`u32`) of the keys in ascending order.

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

**What comes next.** The next version of the argsort brings every primitive key type, keys of any
byte width (several columns at once, encoded as one key per row), a second
input (the indices to sort), options (descending, nulls, NaN placement, a
limit), indices as `u32` or `u64` by the size of the array, and a stable
order guaranteed.
