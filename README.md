# Voracious sort

![CI](https://github.com/lakwet/voracious_sort/workflows/CI/badge.svg)
![docs.rs](https://docs.rs/voracious_radix_sort/badge.svg)

A state-of-the-art radix sort for Rust, on one thread or on several: every
primitive type, arrays of them, and any struct by a key.

**[Documentation](https://voracioussort.fr/docs.html)** (English, French) ·
[Benchmark viewer](https://voracioussort.fr/viewer.html) ·
[Articles](https://voracioussort.fr/publications.html) ·
[docs.rs](https://docs.rs/voracious_radix_sort/) ·
[Release notes](RELEASES.md)

## Install

```toml
[dependencies]
voracious_radix_sort = "3.0"
```

On several threads:

```toml
[dependencies]
voracious_radix_sort = { version = "3.0", features = ["multithread"] }
```

| Feature | Adds |
|---|---|
| none | every sort on one thread |
| `multithread` | several threads: integers of 32 and 64 bits, `char`, floats, arrays, sorts by a key |
| `multithread_small`, `multithread_128`, `multithread_all` | several threads for the 8 and 16-bit integers and `bool`, for the 128-bit ones, for all |
| `argsort` | the order of the elements without moving them (experimental) |

The minimum Rust version is 1.89.

## Use

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious().sort();
assert_eq!(v, [0, 3, 5, 12, 40]);

// Structs, by a key. `stable()`: equal keys keep their order.
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious().stable().sort_by_key(|event| event.time);
assert_eq!(events[0].id, 2);

// Arrays, in dictionary order.
let mut edges = vec![[2u64, 7], [1, 9], [2, 3]];
edges.voracious().sort();
assert_eq!(edges, [[1, 9], [2, 3], [2, 7]]);

// On several threads (feature `multithread`).
let mut keys: Vec<u64> = (0..3_000_000).rev().collect();
keys.voracious_mt().sort();
assert!(keys.is_sorted());
```

## Which call

| Call | Sorts | Equal keys keep their order |
|---|---|---|
| `voracious().sort()` | integers, `f32`, `f64`, `char`, `bool`, arrays of a fixed length of some of them | not visible: they are identical |
| `voracious().sort_by_key(key)` | anything, by a key | no |
| `voracious().stable().sort_by_key(key)` | anything, by a key | **yes** |
| `voracious().in_place().sort()` | the same, with no buffer (in development: slower) | not visible |
| `voracious_mt().sort()`, `voracious_mt().sort_by_key(key)` | the same on several threads | as above; `stable()` too |
| `voracious_arg().sort()` | returns the order of a slice of `[u8; 16]` (experimental) | not guaranteed yet |

`voracious_mt()` takes `threads(n)`, `with_pool(&pool)` (a rayon pool of yours)
and `low_memory(true)`. A type of your own as a key: implement `SortKey`
([how](https://voracioussort.fr/docs.html?lang=en&page=02-single-thread#my-own-key-type)).

## How fast

One thread, December 2026, median of 30 648 comparisons: every primitive type,
27 to 62 distributions of the keys, 500 to 30 million of them, on four
processors.

| Against | Version | Voracious 2.1.13 is faster by |
|---|---|---|
| `slice::sort_unstable` | Rust 1.100 | 4.2 times |
| radsort | 0.1.1 | 5.1 times |
| glidesort | 0.1.2 | 4.7 times |
| rdst (`u64`) | 0.20.14 | 6.7 times |
| turbosort | 0.2.2 | 2.5 times |
| blazing-radix | 0.1.0 | 1.3 times |

It wins or ties against the best of them in 9 cases out of 10. Where it does
not, by how much, and how it is measured: [BENCHMARKS.md](BENCHMARKS.md), or
cell by cell in the [viewer](https://voracioussort.fr/viewer.html).

**3.0.1**, January 2027, `u32` only for now (the other types follow), median of
1 862 comparisons: 49 distributions, 50 to 30 million keys, an Apple M2 and a
Core Ultra 9 185H.

| Against | Version | Voracious 3.0.1 is faster by |
|---|---|---|
| glidesort | 0.1.2 | 6.0 times |
| `slice::sort_unstable` | Rust 1.100 | 4.0 times |
| turbosort | 0.2.2 | 2.6 times |
| tessera-order | 0.2.0 | 2.0 times |
| blazing-radix | 0.1.0 | 1.9 times |

It wins or ties against the best of them in 86 cases out of 100.

**Several threads**, voracious 3.0.0, median of 6 894 comparisons: integers of
32 and 64 bits, `f32`, `f64` and `char`, 32 to 71 distributions, 50 000 to 2
billion keys, on the 8 cores of an Apple M2 (other processors to follow).

| Against | Version | `voracious_mt()` is faster by |
|---|---|---|
| rayon (`par_sort_unstable`) | 1.12.0 | 4.7 times |
| rdst | 0.20.14 | 4.0 times |
| tessera-order | 0.2.0 | 2.6 times |
| voracious 1.2.2 (`voracious_mt_sort`) | 1.2.2 | 3.2 times |

It wins or ties against the best of the first three in 97 cases out of 100. On
arrays of a fixed length (`[u32; 3]`, `[u8; 16]`...) it is not there yet: 66
cases out of 100.

## Good to know

- **Memory.** Plan for a buffer as large as the slice. On several threads:
  a few percent of a large slice, or 0.6 % of it and 8 to 20 MiB per thread
  with `low_memory(true)`
  ([details](https://voracioussort.fr/docs.html?lang=en&page=06-guarantees#memory-and-stack)).
- **Floats** come out in the order of `f64::total_cmp`: `-0.0` before `0.0`,
  the NaNs at both ends.
- **Very wide keys.** Sorting structs by a key that spreads over more than
  about 100 bits (random `u128`, UUIDs) goes to the standard library's sort.
- **In development:** `voracious_mt()` and `in_place()`. Their results are
  right; their speed and their defaults may change.
- **From version 1 or 2:** the calls changed in 3.0,
  [here is what replaces each one](https://voracioussort.fr/docs.html?lang=en&page=01-start).

## Credits

Voracious stands on the work of many people: the LSD, MSD and in-place radix
sorts, the merges, the sorting networks and the detectors it is built on, and
the sorts it is measured against. Every idea was written again in our own code
and is credited where it is used. All of them, with their papers:
[CREDITS.md](CREDITS.md).

Since version 2.0 it is written with the help of Claude (Anthropic's AI model),
used as a pair programmer: designing, coding, testing and benchmarking with me.

**The name.** A colleague proposed Voracious sort: _Variation Of Radixsort
Axelle Cleverly Imagined Over Uncountable Sessions_. Or someone very voracious
of radish.

## Contributing

Pull requests are welcome, and so are the results of a benchmark run on your
machine, without writing any code: [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT, see the [LICENSE](LICENSE) file.
