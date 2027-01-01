# Getting started

*voracious_radix_sort 1.2.2, the last version 1.* It still works, and gets no new
feature: new projects should take the latest version. To move an existing project,
see [From version 1](https://voracioussort.fr/docs.html?lang=en&page=01-start&version=dev#from-version-1), which goes straight to version 3. The reference of every item is on
[docs.rs](https://docs.rs/voracious_radix_sort/1.2.2/).

## Install

```toml
[dependencies]
voracious_radix_sort = "1.2.2"
```

With the sort on several threads (it brings `rayon`):

```toml
[dependencies]
voracious_radix_sort = { version = "1.2.2", features = ["voracious_multithread"] }
```

Take 1.2.2, not an earlier 1.x: 1.2.1 and 1.2.2 fix panics on some `f64` arrays and on
floats that contain NaN.

## Quick start

```rust
use voracious_radix_sort::RadixSort;

let mut v = vec![2, 45, 8, 7, 9, 65, 8, 74, 1];
v.voracious_sort();
assert_eq!(v, vec![1, 2, 7, 8, 8, 9, 45, 65, 74]);
```

`RadixSort` works on slices and on `Vec`, in ascending order; call `reverse()`
afterwards for the other one.

## `voracious_sort`

```rust
fn voracious_sort(&mut self)
```

Sorts on one thread. Elements with equal keys may change places. May use a buffer as
large as the slice.

## `voracious_stable_sort`

```rust
fn voracious_stable_sort(&mut self)
```

Sorts on one thread; elements with equal keys keep their order. May use a buffer as large
as the slice.

## `voracious_mt_sort`

```rust
fn voracious_mt_sort(&mut self, thread_n: usize)
```

Sorts on `thread_n` threads (feature `voracious_multithread`). Not stable. Meant for large
arrays: under a million elements or so, one thread often does as well.

```rust
let mut v: Vec<u64> = (0..10_000_000u64).rev().collect();
v.voracious_mt_sort(4);
```

## Types

`bool`, `char`, `u8` to `u128`, `usize`, `i8` to `i128`, `isize`, `f32`, `f64`, and
[structs by a key](02-structs.md). Not `String`, tuples nor arrays.

Floats: NaN are set aside, the negative ones first and the positive ones last; the other
values are sorted between them.
