# Multithread

`voracious_mt()` sorts on several threads. Turn the feature
[`multithread`](05-features.md#which-one-to-use) on first. Its options
(`threads`, `with_pool`, `low_memory`, `stable`) go together, in any order.

**Optimised** says how much a sort was worked on: **yes**, measured against the best other
sorts; **in part**, a radix sort of ours, not worked on as much yet; **not yet**, the result is
right, the speed is still to come.

## Numbers

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().sort();
assert!(v.is_sorted());
```

**What it does.** The same result as `voracious().sort()`, on one thread per
physical core. Call it at any size: short slices (under 65 536 keys of 32 or
64 bits) are sorted on the calling thread by themselves.

**Optimised: yes** for the keys of 32 and 64 bits; in part for those of 8, 16 and 128 bits, which need
[a feature of their own](05-features.md#which-one-to-use). *In
development*: the speed and the defaults may change from one release to the
next, not the results.

## Structs

```rust
use voracious_radix_sort::Voracious;

let mut rows: Vec<(u32, u64)> = (0..300_000u64).map(|i| ((i % 100) as u32, i)).collect();
rows.voracious_mt().sort_by_key(|row| row.0);
assert!(rows.is_sorted_by_key(|row| row.0));
```

**What it does.** Sorts by a key on several threads.

**Stable: only with `stable()`.** Without it, equal keys may come out in any order. To keep
theirs: `rows.voracious_mt().stable().sort_by_key(|row| row.0)`.

`threads`, `with_pool` and `low_memory` work here too. Beside the slice:
8 or 16 bytes per element and room for a copy of the slice; with
`low_memory(true)`, 8 more bytes per element instead of that copy.

**Optimised: not yet.** The result is right, the speed is still to come.

## Arrays

```rust
use voracious_radix_sort::Voracious;

let mut pairs = vec![[2u64, 1], [1, 9], [1, 3]];
pairs.voracious_mt().sort();
assert_eq!(pairs, [[1, 3], [1, 9], [2, 1]]);
```

**What it does.** Sorts arrays of a fixed length of `u8`, `u16`, `u32`, `u64`,
`usize`, `i32`, `i64`, `isize`, `f32` or `f64`: by the first element, then the second when the first are equal, and
so on. Arrays of more than 64 bytes are sorted on the calling thread.

**Optimised: in part.** Up to a million arrays of more than 8 or 16 bytes (it
depends on the processor), and those that mostly start alike, are sorted by
comparing them, on every thread of the pool, unless `threads(n)` asks for
fewer; the others by digits, as the numbers.

## Number of threads

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().threads(4).sort();
assert!(v.is_sorted());
```

**What it does.** Uses at most 4 threads, and at most those of the rayon pool
it is called in. Without `threads`, or with
`threads(0)`: one per physical core, or the whole pool for the
[arrays](#arrays) sorted by comparing. More threads than cores is rarely faster.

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

If the pool's threads are busy, the calling thread sorts alone; before it
returns, it waits for one of them to be free. So do not call the sort while
holding a lock that all the pool's threads wait for: it would never return.

**Optimised: yes**, as without it.

## Less memory

```rust
use voracious_radix_sort::Voracious;

let mut v: Vec<u64> = (0..3_000_000).rev().collect();
v.voracious_mt().low_memory(true).sort();
assert!(v.is_sorted());
```

**What it does.** Takes 8 to 20 MiB per thread beside the slice, and 0.6 % of the
slice, with one thread too. Without it the sort takes more (2 to 10 % of a
large slice; with one thread, up to a buffer as large as the slice), and is
faster on very large slices of random keys. The figures:
[Memory of the multithread sort](06-guarantees.md#memory-of-the-multithread-sort).

**Optimised: yes**, for memory first.
