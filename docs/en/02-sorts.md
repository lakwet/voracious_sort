# Sorting

Copy, paste, adapt: every example below is complete and compiles as it is.
Under each one: what it does, and whether it is already optimised.

| I want to sort | Copy | Optimised? |
|---|---|---|
| [numbers](#numbers) | `v.voracious().sort()` | **yes** |
| [numbers, on several threads](#numbers-on-several-threads) | `v.voracious_mt().sort()` | **yes** (32 and 64 bits) |
| [structs, equal keys kept in order](#structs-equal-keys-kept-in-order) | `v.voracious().stable().sort_by_key(key)` | in part |
| [structs, equal keys in any order](#structs-equal-keys-in-any-order) | `v.voracious().sort_by_key(key)` | in part |
| [structs, on several threads](#structs-on-several-threads) | `v.voracious_mt().sort_by_key(key)` | not yet |
| [pairs and arrays](#pairs-and-arrays) | `pairs.voracious_mt().sort()` | in part |
| [with no extra memory](#no-extra-memory) | `v.voracious().in_place().sort()` | not yet |

- **yes**: worked on and measured, this is what the library is for;
- **in part**: a radix sort of ours, not yet worked on as much as the numbers;
- **not yet**: the result is right, the speed is still to come.

The examples with `voracious_mt` need the feature
[`voracious_multithread`](05-features.md#voracious_multithread).

## Numbers

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![30u64, 10, 20];
v.voracious().sort();
assert_eq!(v, [10, 20, 30]);
```

**What it does.** Sorts from the smallest to the largest, on the calling
thread. Every integer type, `f32`, `f64`, `char` and `bool`. Works on a `Vec`,
a slice or an array.

**Optimised: yes**, for the integers of 8 to 64 bits, `f32`, `f64` and `char`.
`u128` and `i128` are sorted by a radix sort not yet worked on as much.

## Floats

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![2.5f64, f64::NAN, -1.0, 0.0, -0.0];
v.voracious().sort();
// -1.0, -0.0, 0.0, 2.5, NaN
assert!(v[0] == -1.0 && v[4].is_nan());
```

**What it does.** Nothing to unwrap, nothing to filter: NaN is accepted and
goes to the end (at the start if its sign is negative), `-0.0` before `0.0`.
It is the order of [`f64::total_cmp`](04-guarantees.md#order-of-floats).

**Optimised: yes.**

## Numbers, on several threads

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().sort();
assert!(v.is_sorted());
```

**What it does.** The same result as `voracious().sort()`, on one thread per
physical core. Call it at any size: short slices (under 65 536 keys of 32 or
64 bits) are sorted on the calling thread by themselves.

**Optimised: yes** for the keys of 32 and 64 bits; in part for the others. *In
development*: the speed and the defaults may change from one release to the
next, not the results.

## Choose the number of threads

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().threads(4).sort();
assert!(v.is_sorted());
```

**What it does.** Uses at most 4 threads, and at most those of the rayon pool
it is called in. Without `threads`, or with
`threads(0)`: one per physical core. More threads than cores is rarely faster.

**Optimised: yes**, as without it.

## In my rayon pool

```rust
use voracious_radix_sort::Voracious;

let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().with_pool(&pool).sort();
assert!(v.is_sorted());
```

**What it does.** Runs on the threads of your pool. Without `with_pool`: on
those of the pool it is called in, or of rayon's global pool. The sort never
starts a thread.

**Optimised: yes**, as without it.

## Several threads, less memory

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().low_memory(true).sort();
assert!(v.is_sorted());
```

**What it does.** Takes about 8 MiB per thread beside the slice, however large
the slice is. Without it the memory grows with the slice (5 to 10 % of a large
one), and the sort is faster on very large slices of random keys. The figures:
[Memory of the multithread sort](04-guarantees.md#memory-of-the-multithread-sort).

**Optimised: yes**, for memory first.

## Structs, equal keys kept in order

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Order { customer: u32, amount: i64 }

let mut orders = vec![
    Order { customer: 2, amount: 30 },
    Order { customer: 1, amount: 30 },
    Order { customer: 3, amount: -5 },
];
orders.voracious().stable().sort_by_key(|o| o.amount);
// Customer 2 was before customer 1, and stays before.
let customers: Vec<u32> = orders.iter().map(|o| o.customer).collect();
assert_eq!(customers, [3, 2, 1]);
```

**What it does.** Sorts by a field, or by anything computed from the element.
Two orders of the same amount stay in the order they came in. The key: any
type of [Numbers](#numbers), or [one of yours](03-keys.md#sortkey).

**Optimised: in part.**

## Structs, equal keys in any order

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Order { customer: u32, amount: i64 }

let mut orders = vec![Order { customer: 1, amount: 30 }, Order { customer: 2, amount: -5 }];
orders.voracious().sort_by_key(|o| o.amount);
assert_eq!(orders[0].customer, 2);
```

**What it does.** As above without `stable()`: two orders of the same amount
may come out in any order. Take it when that does not matter: it is sometimes
faster.

**Optimised: in part.**

## Structs, on several threads

```rust
use voracious_radix_sort::Voracious;

let mut rows: Vec<(u32, u64)> = (0..300_000u64).map(|i| ((i % 100) as u32, i)).collect();
rows.voracious_mt().sort_by_key(|row| row.0);
assert!(rows.is_sorted_by_key(|row| row.0));
```

**What it does.** Sorts by a key on several threads; equal keys keep their
order. `threads`, `with_pool` and `low_memory` work here too. Beside the slice:
8 or 16 bytes per element and room for a copy of the slice; with
`low_memory(true)`, 8 more bytes per element instead of that copy.

**Optimised: not yet.** The result is right, the speed is still to come.

## Pairs and arrays

```rust
use voracious_radix_sort::Voracious;

let mut pairs = vec![[2u64, 1], [1, 9], [1, 3]];
pairs.voracious_mt().sort();
assert_eq!(pairs, [[1, 3], [1, 9], [2, 1]]);
```

**What it does.** Sorts arrays of a fixed length of `u8`, `u16`, `u32`, `u64`
or `usize`: by the first number, then the second when the first are equal, and
so on. Arrays of more than 64 bytes are sorted on the calling thread.

**Optimised: in part.**

## No extra memory

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![9u32, 4, 7];
v.voracious().in_place().sort();
assert_eq!(v, [4, 7, 9]);
```

**What it does.** Sorts where the data is, with no buffer; the other sorts may
take a buffer as large as the slice. `in_place().sort_by_key(key)` works too,
equal keys in any order: `stable()` has no effect with `in_place()`.

**Optimised: not yet.** For now it is the standard library's unstable sort,
slower than `voracious().sort()` on most inputs. Take it only if you lack
memory.

## From the largest to the smallest

```rust
use voracious_radix_sort::Voracious;

// Numbers: sort, then reverse.
let mut v = vec![30u64, 10, 20];
v.voracious().sort();
v.reverse();
assert_eq!(v, [30, 20, 10]);

// Structs: `!` turns the order of an integer key over.
let mut scores = vec![("Ada", 12u32), ("Bob", 40), ("Cleo", 25)];
scores.voracious().stable().sort_by_key(|s| !s.1);
assert_eq!(scores[0].0, "Bob");
```

**What it does.** There is no option for it: `reverse()` costs next to nothing
beside the sort, and `!key` costs nothing.

**Optimised: yes** for the numbers, in part for the structs.

## By two fields

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Order { customer: u32, id: u32 }

let mut orders = vec![
    Order { customer: 2, id: 1 },
    Order { customer: 1, id: 8 },
    Order { customer: 1, id: 3 },
];
// The first field in the high bits, the second below.
orders.voracious().sort_by_key(|o| (o.customer as u64) << 32 | o.id as u64);
let ids: Vec<u32> = orders.iter().map(|o| o.id).collect();
assert_eq!(ids, [3, 8, 1]);
```

**What it does.** Sorts by customer, then by id: one sort, on one key made of
the two fields. Signed fields, floats, more fields: [Keys and
types](03-keys.md#several-fields).

**Optimised: in part**, and much faster than two sorts.

## Which options go together

| | `sort()` | `sort_by_key(key)` |
|---|---|---|
| `voracious()` | yes | yes |
| `voracious().stable()` | yes, changes nothing: equal numbers are identical | yes, equal keys keep their order |
| `voracious().in_place()` | yes | yes |
| `voracious().in_place()` and `stable()` | no use | **no**: equal keys do not keep their order |
| `voracious_mt()` with any of `threads`, `with_pool`, `low_memory` | yes | yes, always stable |

The order of the options does not matter. Nothing is sorted before `sort()` or
`sort_by_key(key)`: the compiler warns if you forget it.

## Rules for the key

The key function (a field, a cast, a computation) is called several times per
element: keep it cheap, return the same key for the same element every time,
and do not panic. If you break these rules the order is not guaranteed, but
memory safety always is: a panic leaves the slice with all its elements in
some order, or aborts the process if it struck while elements were being
moved; keys that change give an unspecified order, a panic, or a process that
aborts with a message. Never undefined behaviour.

Keys that spread over more than about 100 bits (random `u128`: UUIDs, hashes)
go to the standard library's sort by key: [very wide
keys](03-keys.md#very-wide-keys).

## The order without moving the keys

```rust
use voracious_radix_sort::voracious_argsort;

let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), [1, 2, 0]);
```

**What it does.** Returns the indices (`u32`) that put keys of 16 bytes in
order (UUID columns), one after the other in the slice of bytes, compared as
bytes; the keys do not move. At most `u32::MAX` keys. Equal keys may come out
in any order. Feature [`argsort`](05-features.md#argsort).

**Experimental**: this function will change (every key type, options, a
stable order).

## Coming from 1.x or 2.x

The methods of the trait `RadixSort` are removed in 3.0. Import `Voracious`
instead, then:

| Before | Now |
|---|---|
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_sort_by_key(key)` | `v.voracious().stable().sort_by_key(key)` |
| `v.voracious_sort_unstable_by_key(key)` | `v.voracious().sort_by_key(key)` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |

The old multithread sort took no buffer that grows with the slice, hence
`low_memory(true)`; without it the new one is faster on very large slices.
