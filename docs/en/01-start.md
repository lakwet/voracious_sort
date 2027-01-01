# Getting started

*voracious_radix_sort 3.0, in development.* A state-of-the-art sort for Rust: integers, floats, `char`,
`bool`, and structs by key. The reference of every item is also on
[docs.rs](https://docs.rs/voracious_radix_sort/). How fast it is, cell by
cell against the other sorts: the [bench viewer](https://voracioussort.fr/viewer.html); how it is
built, measured and tested: the [publications](https://voracioussort.fr/publications.html).

## Install

```toml
[dependencies]
voracious_radix_sort = "3.0"
```

No dependency by default. The features `multithread` and `argsort`
are described in [Cargo features](05-features.md).

## Quick start

```rust
use voracious_radix_sort::Voracious;

// Numbers: integers, floats, char, bool.
let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious().sort();
assert_eq!(v, vec![0, 3, 5, 12, 40]);

// Structs: sorted by a key, stably (equal keys keep their order).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious().stable().sort_by_key(|e| e.time);
assert_eq!(events[0].id, 2);
```

`Voracious` is implemented for slices: it works on `&mut [T]`, `Vec<T>` and
arrays.

## Which sort to use

| I want to sort | I copy | Optimised? |
|---|---|---|
| [numbers](02-single-thread.md#numbers) | `v.voracious().sort()` | yes |
| [arrays, `[u64; 2]`...](02-single-thread.md#arrays) | `v.voracious().sort()` | in part |
| [structs, by a key](02-single-thread.md#structs) | `v.voracious().sort_by_key(key)` | in part |
| [structs, equal keys kept in order](02-single-thread.md#stable) | `v.voracious().stable().sort_by_key(key)` | in part |
| [with no extra memory](02-single-thread.md#in-place) | `v.voracious().in_place().sort()` | not yet |
| [numbers, on several threads](03-multithread.md#numbers) | `v.voracious_mt().sort()` | yes (32 and 64 bits) |
| [arrays, on several threads](03-multithread.md#arrays) | `v.voracious_mt().sort()` | in part |
| [structs, on several threads](03-multithread.md#structs) | `v.voracious_mt().sort_by_key(key)` | not yet |
| [the order only (indices)](04-argsort.md) | `v.voracious_arg().sort()` | experimental |

**Optimised** says how much a sort was worked on: **yes**, measured against the best other
sorts; **in part**, a radix sort of ours, not worked on as much yet; **not yet**, the result is
right, the speed is still to come.

## From version 1

Rust 1.89 at least.

**Numbers.** Change the import and the calls:

| Before | Now |
|---|---|
| `use voracious_radix_sort::RadixSort;` | `use voracious_radix_sort::Voracious;` |
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |

`low_memory(true)` is the closest to the old multithread sort, which took almost no memory beside
the slice (under 1 % of a large one now); without it the new one is faster on many slices. `threads(n)` takes at
most the threads of the [rayon pool](03-multithread.md#in-my-rayon-pool) it is called in.

**Structs.** Remove `Radixable`, and `PartialOrd` / `PartialEq` if only the sort used them. Give
the key where you sort:

```rust,ignore
// Version 1
impl Radixable<f32> for Item {
    type Key = f32;
    fn key(&self) -> f32 { self.value }
}
items.voracious_sort();
```

```rust
// Version 3
use voracious_radix_sort::Voracious;

#[derive(Clone, Copy)]
struct Item { value: f32, id: usize }

let mut items = vec![Item { value: 5.7, id: 29 }, Item { value: 2.7, id: 23 }];
items.voracious().sort_by_key(|item| item.value);
assert_eq!(items[0].id, 23);
```

If you called `voracious_stable_sort()` on structs, add `stable()`:
`items.voracious().stable().sort_by_key(|item| item.value)`.

**Floats.** `-0.0` now always comes before `0.0`.

**Removed.** The sorts called one by one (`american_flag_sort`, `lsd_radixsort`, `ska_sort`,
`peeka_sort`...): `voracious()` chooses for you.

## From version 2

Rust 1.89 at least. Change the import and the calls; the results are the same:

| Before | Now |
|---|---|
| `use voracious_radix_sort::RadixSort;` | `use voracious_radix_sort::Voracious;` |
| `v.voracious_sort()` | `v.voracious().sort()` |
| `v.voracious_stable_sort()` | `v.voracious().sort()` |
| `v.voracious_mt_sort(threads)` | `v.voracious_mt().threads(threads).low_memory(true).sort()` |
| `v.voracious_sort_by_key(key)` | `v.voracious().stable().sort_by_key(key)` |
| `v.voracious_sort_unstable_by_key(key)` | `v.voracious().sort_by_key(key)` |
| `devour_sort(&mut v)`, `ravenous_sort(&mut v)` | `v.voracious().sort()` |
| `famished_sort_by_key(&mut v, key)` | `v.voracious().stable().sort_by_key(key)` |
| `famished_sort_unstable_by_key(&mut v, key)` | `v.voracious().sort_by_key(key)` |
| `voracious_argsort(bytes)` | `v.voracious_arg().sort()`, on a slice of `[u8; 16]` |

`low_memory(true)` is the closest to the old multithread sort, which took almost no memory beside
the slice (under 1 % of a large one now); without it the new one is faster on many slices. `threads(n)` takes at
most the threads of the [rayon pool](03-multithread.md#in-my-rayon-pool) it is called in.

`SortKey` does not change.
