# Single thread

`voracious()` sorts on the thread that calls it.

**Optimised** says how much a sort was worked on: **yes**, measured against the best other
sorts; **in part**, a radix sort of ours, not worked on as much yet; **not yet**, the result is
right, the speed is still to come.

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
It is the order of [`f64::total_cmp`](06-guarantees.md#order-of-floats).

**Optimised: yes.**

## Arrays

```rust
use voracious_radix_sort::Voracious;

let mut pairs = vec![[2u64, 1], [1, 9], [1, 3]];
pairs.voracious().sort();
assert_eq!(pairs, [[1, 3], [1, 9], [2, 1]]);
```

**What it does.** Sorts arrays of a fixed length of `u8`, `u16`, `u32`, `u64`, `usize`, `i32`,
`i64`, `isize`, `f32` or `f64`: by the first element, then the second when the first are equal,
and so on. Good for pairs of columns, hashes, or a value with its index.

**Optimised: in part.** Arrays of up to 128 bits (`[u32; 2]`, `[u64; 2]`, `[u8; 16]`...)
go to our own sorts, those of 32 or 64 bits from 24 arrays on, those over 64 bits from 257 on;
the longer ones and the smaller slices to the standard library's.

## Structs

```rust
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Order { customer: u32, amount: i64 }

let mut orders = vec![Order { customer: 1, amount: 30 }, Order { customer: 2, amount: -5 }];
orders.voracious().sort_by_key(|o| o.amount);
assert_eq!(orders[0].customer, 2);
```

**What it does.** Sorts by a field, or by anything computed from the element.
Two orders of the same amount may come out in any order; to keep the one they came in,
add [`stable()`](#stable). The key: any type of [Numbers](#numbers), or [one of
yours](#my-own-key-type).

**Optimised: in part.**

## Stable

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

**What it does.** With `stable()`, two orders of the same amount stay in the order they
came in. It only matters for `sort_by_key`: equal numbers are identical.

> **⚠ `stable()` and [`in_place()`](#in-place) do not go together:** the sort in place is not
> stable, so asking for both does not compile.

**Optimised: in part.**

## In place

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![9u32, 4, 7];
v.voracious().in_place().sort();
assert_eq!(v, [4, 7, 9]);
```

**What it does.** Sorts where the data is, with no buffer; the other sorts may
take a buffer as large as the slice. `in_place().sort_by_key(key)` works too,
equal keys in any order.

> **⚠ `in_place()` and [`stable()`](#stable) do not go together:** the sort in place is not
> stable, so asking for both does not compile.

**Optimised: not yet.** For now it is the standard library's unstable sort,
slower than `voracious().sort()` on most inputs. Take it only if you lack
memory.

## Largest first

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

## Several fields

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
the two fields. Signed fields or floats: see
the rules of [My own key type](#my-own-key-type).

**Optimised: in part**, and much faster than two sorts.

## My own key type

```rust
use voracious_radix_sort::{SortKey, Voracious};

#[derive(Clone, Copy)]
struct Date { year: u16, month: u8, day: u8 }

impl SortKey for Date {
    fn encode(self) -> u128 {
        (self.year as u128) << 16 | (self.month as u128) << 8 | self.day as u128
    }
}

#[derive(Clone, Copy)]
struct Payment { date: Date, amount: u32 }
let mut payments = vec![
    Payment { date: Date { year: 2026, month: 12, day: 1 }, amount: 10 },
    Payment { date: Date { year: 2025, month: 3, day: 9 }, amount: 20 },
];
payments.voracious().stable().sort_by_key(|p| p.date);
assert_eq!(payments[0].amount, 20);
```

**What it does.** Gives an order to a type of yours: `encode` packs it into a `u128` that
goes up as you want the elements to. Once done, the type is a key like any other, for
`voracious_mt()` too.

Rules of the encoding:
- the main field in the high bits, the next ones below;
- a signed field: flip its sign bit (`x as u32 ^ 0x8000_0000`);
- a descending field: invert it (`!x` on its bits);
- a float: its bits in the total order (every bit flipped when negative, the
  sign bit set otherwise).

**Optimised: in part.**
