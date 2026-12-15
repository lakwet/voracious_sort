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

*Since 1.0.* Sorts the slice on `thread_n` threads (`0`: rayon's
default); the same types as `voracious_sort`. Below a size that depends on
the type, and for `bool`, it sorts on one thread; some steps run on rayon's
global pool, whatever `thread_n`. Feature [`voracious_multithread`](05-features.md#voracious_multithread).
In 2.1.11 it is still the multithread sort of 1.x (peeka sort): the work of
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
