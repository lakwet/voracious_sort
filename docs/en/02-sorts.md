# Sorting

The sorts are methods of the trait `RadixSort`, implemented for slices, and
free functions doing the same for one family of types. Every sort works in
place and returns nothing, except the argsort, which returns the indices of
the keys in order.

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
```

## `voracious_stable_sort`

```rust
fn voracious_stable_sort(&mut self)   // RadixSort
```

*Since 1.0.* The same sort as `voracious_sort` (kept from 1.x): for these
types every sort is stable.

## `devour_sort`

```rust
pub fn devour_sort<T: DevourSort>(arr: &mut [T])
```

*Since 2.0.* The sort of `voracious_sort` for `bool`, `char` and the
integers (`usize` / `isize` sorted as the integer of their width). For a
function generic over integers only (bound `T: DevourSort`).

```rust
use voracious_radix_sort::devour_sort;

let mut ids = vec![42u64, 7, 19];
devour_sort(&mut ids);
assert_eq!(ids, vec![7, 19, 42]);
```

## `ravenous_sort`

```rust
pub fn ravenous_sort<T: RavenousSort>(arr: &mut [T])
```

*Since 2.0.* The sort of `voracious_sort` for `f32` and `f64`, in the
`total_cmp` order, every bit kept (NaN payloads, the sign of zero).

```rust
use voracious_radix_sort::ravenous_sort;

let mut v = vec![1.5f32, f32::NAN, -0.0, 0.0, -2.0];
ravenous_sort(&mut v);
// -2.0, -0.0, 0.0, 1.5, NaN
assert!(v[4].is_nan() && v[1].is_sign_negative());
```

## `voracious_sort_by_key`

```rust
fn voracious_sort_by_key<K: SortKey, F: Fn(&T) -> K>(&mut self, key: F)   // RadixSort
```

*Since 2.0.* Sorts any elements by a key, **stably**: elements with equal
keys keep their input order. The key: any type of `voracious_sort`, or a
type implementing [`SortKey`](03-keys.md#sortkey).

**Arguments.** `key`: computes the key of an element (a field, a cast, a
computation).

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

## `famished_sort_by_key`

```rust
pub fn famished_sort_by_key<T, K: SortKey, F: Fn(&T) -> K>(arr: &mut [T], key: F)
```

*Since 2.1.* The free function of `voracious_sort_by_key` (stable).

## `famished_sort_unstable_by_key`

```rust
pub fn famished_sort_unstable_by_key<T, K: SortKey, F: Fn(&T) -> K>(arr: &mut [T], key: F)
```

*Since 2.1.* The free function of `voracious_sort_unstable_by_key`.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)   // RadixSort, feature voracious_multithread
```

*Since 1.0.* Sorts the slice on `thread_n` threads; the same types as
`voracious_sort`. Feature [`voracious_multithread`](05-features.md#voracious_multithread).
In 2.1.9 it is still the multithread sort of 1.x (peeka sort): the work of
2.x is not in it yet, its rework is planned.

```rust
use voracious_radix_sort::RadixSort;

let mut v: Vec<u64> = (0..1_000_000u64).rev().collect();
v.voracious_mt_sort(8);
assert!(v.windows(2).all(|w| w[0] <= w[1]));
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
