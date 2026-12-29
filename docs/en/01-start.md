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

No dependency by default. The features `voracious_multithread` and `argsort`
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

## Which function for what

| I want to sort | I call |
|---|---|
| numbers, `char` or `bool` | [`voracious().sort()`](02-sorts.md#numbers) |
| structs by a key, equal keys in their order | [`voracious().stable().sort_by_key(key)`](02-sorts.md#structs-equal-keys-kept-in-order) |
| structs by a key, equal keys in any order | [`voracious().sort_by_key(key)`](02-sorts.md#structs-equal-keys-in-any-order) |
| with no buffer | [`voracious().in_place()`](02-sorts.md#no-extra-memory) (in development) |
| on several threads | [`voracious_mt()`](02-sorts.md#numbers-on-several-threads), with `.sort()` or `.sort_by_key(key)` |
| the order of keys (indices), keys untouched | [`voracious_argsort`](02-sorts.md#the-order-without-moving-the-keys) |
| by a key type of my own | [`SortKey`](03-keys.md#sortkey) |
