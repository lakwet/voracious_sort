# Using voracious_radix_sort

*Last updated: 12 December 2026. voracious_radix_sort 2.1.9.*

A guide to the API: which function to call, what it guarantees, and how to
sort your own types. The full reference of every item is on
[docs.rs](https://docs.rs/voracious_radix_sort/); the benchmark results are
in the [bench viewer](https://voracioussort.fr/).

---

## 1. In two minutes

```toml
[dependencies]
voracious_radix_sort = "2.1"
```

```rust
use voracious_radix_sort::RadixSort;

// Numbers: integers, floats, char, bool.
let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious_sort();
assert_eq!(v, vec![0, 3, 5, 12, 40]);

// Structs: sorted by a key, stably (equal keys keep their order).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious_sort_by_key(|e| e.time);
assert_eq!(events[0].id, 2);
```

`RadixSort` is implemented for slices, so it works on `&mut [T]`, `Vec<T>`
and arrays alike.

---

## 2. Which function for what

| I want to sort | I call | Notes |
|---|---|---|
| a slice of numbers, `char` or `bool` | `v.voracious_sort()` | the general entry |
| the same, in a function generic over integers only | `devour_sort(&mut v)` | `bool`, `char`, `u8`..`u128`, `usize`, `i8`..`i128`, `isize` |
| the same, floats only | `ravenous_sort(&mut v)` | `f32`, `f64` |
| structs by a key, keeping the order of equal keys | `v.voracious_sort_by_key(\|x\| key)` or `famished_sort_by_key(&mut v, \|x\| key)` | stable |
| structs by a key, order of equal keys free | `v.voracious_sort_unstable_by_key(\|x\| key)` or `famished_sort_unstable_by_key` | faster on some inputs |
| on several threads | `v.voracious_mt_sort(threads)` | feature `voracious_multithread` (see 7) |
| the order (indices) of keys, keys untouched | `voracious_argsort` | feature `argsort`, experimental (see 6) |

`voracious_stable_sort()` is kept from 1.x: for numbers it is the same sort
as `voracious_sort()`.

A key of the sorts by key is any of the types above, or a type of yours
implementing `SortKey` (section 5).

---

## 3. What is guaranteed

**Order of floats.** Floats are put in the order of
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp):
negative NaNs first, then the negative values, -0.0, +0.0, the positive
values, positive NaNs. Every value comes back with its bits untouched (NaN
payloads, the sign of zero).

**Stable or not.** A sort is stable when elements that compare equal keep
their order from the input.

| sort | stable |
|---|---|
| `voracious_sort`, `devour_sort`, `ravenous_sort`, `voracious_stable_sort`, `voracious_mt_sort` | yes: equal elements are identical bit for bit, no order between them can be seen |
| `voracious_sort_by_key`, `famished_sort_by_key` | **yes, guaranteed** |
| `voracious_sort_unstable_by_key`, `famished_sort_unstable_by_key` | **no** |
| `voracious_argsort` (experimental) | not guaranteed yet |

**Memory.** Some paths use a buffer as large as the array (allocated and
freed by each call): plan for it. A few paths use the stack: up to 256 KiB
for `u16` / `i16` arrays of 131 072 keys or more, a few tens of KiB for
32-bit keys below 4096 keys; the default stacks of the main thread and of
Rust, rayon or tokio threads hold it, a thread created with a smaller stack
may not.

**Platforms.** Pure Rust; the SIMD paths (NEON on ARM, AVX2 / BMI2 on x86)
are chosen at run time, so a generic build runs everywhere and uses what
the processor has. Tested on x86-64 (Linux, Windows) and ARM64 (Windows,
macOS). `usize` / `isize` are sorted as the integer of their width.

**Minimum Rust version:** 1.88.

---

## 4. Sorting structs

```rust
use voracious_radix_sort::RadixSort;

#[derive(Clone, Copy, Debug)]
struct Order { customer: u32, amount_cents: i64, id: u64 }

let mut orders: Vec<Order> = load();
// By amount, stably: orders of the same amount stay in their input order.
orders.voracious_sort_by_key(|o| o.amount_cents);
```

The key is computed from each element by your closure; it can be a field, a
cast or a computation (`|o| o.amount_cents / 100`).

**Sorting by several fields.** Either one key that combines them (section
5), or successive stable sorts from the last field to the first:

```rust
orders.voracious_sort_by_key(|o| o.id);       // last criterion first
orders.voracious_sort_by_key(|o| o.customer); // then the main one: stable
```

> **⚠ Very wide keys.** The sorts by key pack each key (minus the smallest)
> with its position into 128 bits. When the range of the keys needs more
> than 128 − log2(n) bits (typically random `u128` / `i128`: UUIDs, hashes),
> the slice is sorted by the standard library's `sort_by_key` instead, at its
> speed. Slices of `u128` / `i128` themselves (`voracious_sort`) are not
> affected.

---

## 5. Keys of your own: `SortKey`

A key only has to be encoded into an unsigned integer (`u128`) of the same
order:

```rust
use voracious_radix_sort::{RadixSort, SortKey};

#[derive(Clone, Copy)]
struct Date { year: u16, month: u8, day: u8 }

impl SortKey for Date {
    fn encode(self) -> u128 {
        (self.year as u128) << 16 | (self.month as u128) << 8 | self.day as u128
    }
}

#[derive(Clone, Copy)]
struct Payment { date: Date, amount: u32 }
let mut payments: Vec<Payment> = load();
payments.voracious_sort_by_key(|p| p.date);
```

Rules for the encoding: the unsigned order of `encode` must be the order you
want. Signed fields: flip the sign bit (`(x as u32 ^ 0x8000_0000)`).
Descending fields: invert them (`!x`). Floats: the bits in their total
order. Several fields: the main one in the high bits.

---

## 6. Argsort (experimental)

```toml
voracious_radix_sort = { version = "2.1", features = ["argsort"] }
```

```rust
use voracious_radix_sort::voracious_argsort;

// 16-byte keys (GUID / UUID columns), one after the other, compared as bytes.
let keys: [[u8; 16]; 3] = [[9; 16], [1; 16], [5; 16]];
assert_eq!(voracious_argsort(keys.as_flattened()), vec![1, 2, 0]);
```

It returns the indices (`u32`) that put the keys in order, without moving
the keys: what a dataframe or a database needs to reorder other columns the
same way. In 2.1.9 it takes 16-byte keys only and equal keys may come out in
any order. Its API is changing: the next version brings every primitive key
type, keys of any byte width, a second input (the indices to sort), options
(descending, nulls, NaN placement, a limit) and a guaranteed stable order.

---

## 7. Multithread

```toml
voracious_radix_sort = { version = "2.1", features = ["voracious_multithread"] }
```

```rust
use voracious_radix_sort::RadixSort;
let mut v: Vec<u64> = load();
v.voracious_mt_sort(8); // 8 threads
```

In 2.1.9 it is still the multithread sort of 1.x (peeka sort): the
single-thread work of 2.x is not in it yet. Its rework is planned.

---

## 8. Performance in short

Against the best other sort of each case (blazing-radix, the sorts of the
standard library, glidesort, radsort, turbosort), on five machines (AMD
Zen 2, Intel Haswell and Core Ultra, Snapdragon X, Apple M2), version 2.1.9
wins most cases of 32-bit integers and `f32` from 500 keys up; the lost ones
are mostly small arrays (500 to 10 000 keys) and, on x86, 8-bit keys. Every
result, case by case, is in the [bench viewer](https://voracioussort.fr/).
