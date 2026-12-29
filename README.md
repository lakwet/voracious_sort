# Voracious sort

![CI](https://github.com/lakwet/voracious_sort/workflows/CI/badge.svg)
![docs.rs](https://docs.rs/voracious_radix_sort/badge.svg)

State-of-the-art radix sort for Rust: every primitive type (`bool`, `char`,
`u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`,
`isize`, `f32`, `f64`) and any struct sorted by a key.

## Website

Everything to use and follow the crate is on
**[voracioussort.fr](https://voracioussort.fr/)**:

- [the documentation](https://voracioussort.fr/docs.html), in English and in
  French: every sort function by function, keys and types, guarantees
  (order of floats, stability, memory, platforms), the argsort, the Cargo
  features;
- [the bench viewer](https://voracioussort.fr/viewer.html): the benchmark
  results published in this repository (curves, heatmaps, losses, one type
  across machines), or your own files;
- [the publications](https://voracioussort.fr/publications.html): the
  articles on how the sort is built, measured and tested.

The reference of every public item stays on
[docs.rs](https://docs.rs/voracious_radix_sort/).

## Version 2.0: a word before you upgrade

Version 2.0 is a complete rewrite of the single-thread sort, and a
**breaking change** (see [RELEASES.md](RELEASES.md)). It is still young: if
you prefer something that has been used for years, version **1.2.2** remains
a good choice and stays available on crates.io. Both are yours to pick.

The multithread sort was the code of 1.x, unchanged, until 2.1.13. **Version
2.2 replaces it by a new one** (`voracious_mt()`), with a new way to call
the sorts: options first, then `sort()` (see [Usage](#usage)). The methods
of 2.0 and 2.1 still work and are deprecated; the new multithread sort is
marked *in development* (its speed and its defaults may still change, not
its results).

**What comes next.** The performance is worked on one family of key types
at a time: each family has its own code path, so improving one cannot slow
down another. Version 2.1 reworked the 16-bit integers (`u16`, `i16`), and
2.1.2 and 2.1.3 bring a new sort for the 32-bit integers (`u32`, `i32`),
2.1.4 one for `char`; 2.1.5 fixes an undefined behaviour in the SIMD code of
small arrays (2.1.3 and 2.1.4); 2.1.6 brings `u64` and `i64`, 2.1.7 reads the
caches right on Apple Silicon and hybrid Intel processors, 2.1.8 brings `f32`,
2.1.9 the 8-bit integers (`u8`, `i8`); 2.1.10 fixes a wrong order of `f32`
(2.1.8 and 2.1.9) and makes the sorts by key sound whatever the key function does;
2.1.11 fixes the short `u32`, `i32` and `f32` arrays (2.1.9 and 2.1.10);
2.1.12 widens the tests and has the detectors read and judge their samples once;
2.1.13 speeds up the primitive types, above all the 64-bit integers and `f64`;
2.2 brings the new multithread sort and the sorts set up by options;
the other types follow, one small release each, listed in [RELEASES.md](RELEASES.md).

The benchmark results of 2.1.13 (every primitive type but `bool` and the
128-bit integers) are in `resultsbenchs/benchmark_2_1_13/`, summed up in
[Results of 2.1.13](#results-of-2113): they are the baseline the next
releases are measured against. You can run the benchmarks on your own machine
(see below): they show how long each sort takes there.

> **How version 2.0 was made.** Version 2.0 was written with the help of
> Claude Opus 5.5 (Anthropic's AI model), used as a pair programmer:
> designing, coding, testing and benchmarking with me. Where other sorts had
> good ideas (glidesort, blazing-radix, the Rust standard sorts, research
> papers), we did not copy their code: we rewrote those algorithms our own
> way, for what this crate needed, and each idea is credited in the code.

## Usage

```toml
[dependencies]
voracious_radix_sort = "2.1"
# The multithread sort:
# voracious_radix_sort = { version = "2.1", features = ["voracious_multithread"] }
```

```rust
use voracious_radix_sort::Voracious;

let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious().sort();

// Structs: sorted by a key, stably (equal keys keep their order).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious().stable().sort_by_key(|e| e.time);
// Or unstably (equal keys in any order, sometimes faster):
events.voracious().sort_by_key(|e| e.time);

// On several threads (feature `voracious_multithread`):
let mut keys: Vec<u64> = (0..3_000_000u64).rev().collect();
keys.voracious_mt().sort();
keys.voracious_mt().threads(4).low_memory(true).sort();
```

Since 2.2 a sort is set up by options, then started. The trait `Voracious`
works on slices, `Vec` and arrays, and has two methods:

| call | sorts |
|---|---|
| `voracious().sort()` | `bool`, `char`, `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`, `f32`, `f64` |
| `voracious().stable().sort_by_key(key)` | any element, by a key of one of the types above, or of a type implementing `SortKey`; equal keys keep their order |
| `voracious().sort_by_key(key)` | the same, equal keys in any order |
| `voracious().in_place().sort()` / `.sort_by_key(key)` | with no buffer (*in development*: the standard library's unstable sort for now, slower) |
| `voracious_mt().sort()` | the types of `voracious().sort()` and the arrays of `u8`, `u16`, `u32`, `u64` or `usize` words (`[u64; 2]`, `[u8; 16]`...), on several threads (feature `voracious_multithread`, *in development*) |
| `voracious_mt().sort_by_key(key)` | any element by a key, stably, on several threads (*in development*: right, not yet as fast as it will be) |

Options of `voracious_mt()`: `threads(n)` (default: one per physical core),
`with_pool(&pool)` (a rayon pool of yours; the sort never starts a thread),
`low_memory(true)` (a memory beside the slice that does not grow with it).

The methods of the trait `RadixSort` (`voracious_sort`,
`voracious_stable_sort`, `voracious_sort_by_key`,
`voracious_sort_unstable_by_key`, `voracious_mt_sort`) still work and are
**deprecated since 2.2**; they will be removed at the next major version.
What replaces each one is in
[the documentation](https://voracioussort.fr/docs.html?lang=en&page=02-sorts).

Free functions do the same as the single-thread calls, one family of types
each: `devour_sort` (`bool`, `char`, `u8`, `u16`, `u32`, `u64`, `u128`,
`usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`), `ravenous_sort` (`f32`,
`f64`), and `famished_sort_by_key` / `famished_sort_unstable_by_key` (any
element by a key).

Floats are sorted in the order of [`f64::total_cmp`]: negative NaNs first,
then the negative values, -0.0, +0.0, the positive values, positive NaNs.

A key of your own (a date, a composite key...) only needs to be encoded into
an unsigned integer of the same order: implement `SortKey` (see
[Keys and types](https://voracioussort.fr/docs.html?lang=en&page=03-keys#sortkey) in the
documentation).

> **⚠ Sorts by key: no radix sort for very wide keys.** The sorts by key
> pack each key (minus the smallest) with its position into a 128-bit
> integer. **When the key range needs more than 128 − log2(n) bits, the
> slice is sorted by the standard library's `sort_by_key` instead**, at its
> speed: typically `u128` / `i128` keys spread over their whole range
> (UUIDs, hashes). Slices of `u128` / `i128` themselves
> (`voracious().sort()`) are not affected.

### Stable or not

A sort is stable when elements that compare equal keep their order from
the input. Each sort of the library, explicitly:

| sort | stable | why |
|---|---|---|
| `voracious().sort()`, `devour_sort`, `ravenous_sort` | yes | equal elements are identical, bit for bit (floats too: two floats equal in the `total_cmp` order have the same bits), so no order between them can be seen |
| `voracious_mt().sort()` | yes | the same reason: identical equal elements |
| `voracious().stable().sort_by_key(key)`, `voracious_mt().sort_by_key(key)`, `famished_sort_by_key` | **yes, guaranteed** | elements with equal keys keep their input order |
| `voracious().sort_by_key(key)` without `stable()`, `voracious().in_place().sort_by_key(key)`, `famished_sort_unstable_by_key` | **no** | elements with equal keys may come out in any order (faster on some inputs) |
| `voracious_argsort` (feature `argsort`, experimental) | **not guaranteed yet** | the indices of equal keys may come out in any order; its options, stability included, are still being designed |

The deprecated methods keep the stability they had: `voracious_sort`,
`voracious_stable_sort`, `voracious_mt_sort` and `voracious_sort_by_key` are
stable, `voracious_sort_unstable_by_key` is not.

### Memory

Some paths of the sort use a buffer as large as the array or half of it
(allocated by each call and freed at its end). Small arrays and many large
ones are sorted in place, but which path is taken depends on the data, so
**plan for a buffer as large as the array** to avoid a bad surprise on
memory. `voracious().in_place()` sorts with no buffer at all (in
development: slower for now).

The sort also uses some stack: up to about 260 KiB for `u16` and `i16` arrays
of 65 536 keys or more (a table of counters over the whole 16-bit domain,
faster there than on the heap, whose new pages fault at each call), and
buffers and counters for the other keys at any size: at most about 50 KiB
for 32-bit keys, 60 KiB for 64-bit integers and 80 KiB for `f64`. The
default stacks (1 MiB for the main thread on Windows, 2 MiB for the threads
of Rust, rayon or tokio, 8 MiB on Linux and macOS) hold it; a thread
created with a smaller stack may not.

The multithread sort allocates, beside the slice and for the time of the
call: in low memory mode about 8 MiB per thread, whatever the slice; by
default a share of the slice (about 5 % on 8 threads and 9 % on 16 from 4 GB
of evenly spread keys, more of a smaller slice). It uses more stack: plan for 512 KiB per
thread, the pool's included. Elements of more than 64 bytes are sorted on
the calling thread. The calculation and measured examples are in
[Guarantees](https://voracioussort.fr/docs.html?lang=en&page=04-guarantees#memory-of-the-multithread-sort).

## How it works

Each key type has its own chain of decisions (one chain shared by the
signed and unsigned integers of a size once that size is reworked: `u16`
and `i16` in 2.1, `u32` and `i32` in 2.1.2): very small arrays go to
sorting networks and merges (for `u32` / `i32`, comparison networks in SIMD
registers, AVX2 detected at run time or NEON, up to a few hundred keys); already sorted or reversed arrays are found in
one scan; then the array is read for its shape (nearly sorted, long sorted
runs, few distinct values, narrow ranges, heavy duplicates, clusters...) and
the cheapest method is chosen: a counting sort, an LSD or MSD radix sort, a
merge of the runs found, or a fallback to the standard sort where it is
better. The thresholds follow the cache sizes of the machine, read at run
time.

### Credits

Voracious stands on the work of many people. Every idea below was
rewritten in our own code (no code was copied) and is credited again where
it is used in the source.

Algorithms of voracious itself (1.x, reworked in 2.0). Many parts of the
1.x code were heavily modified to be integrated into 2.0 (the engines, the
run detection, the merges, the codecs of the keys):

- **DLSD**, diverting LSD radix sort: a simpler variant of
  [DFR sort](https://github.com/ramou/dfr), with a different diversion and a
  variable radix.
- **Rollercoaster sort**: an MSD radix sort that switches to an LSD radix
  sort on its buckets.
- **Peeka sort** (the multithread sort of 1.x to 2.1, replaced in 2.2): an
  improvement of
  [Regions sort](https://people.csail.mit.edu/jshun/RegionsSort.pdf)
  (Obeya et al., MIT, 2019).

Algorithms and ideas from others:

- **Slice-scrambled LSD** (Liu, Arman & Loguinov, IEEE BigData 2025): the
  passes of the multithread sort of 2.2, whose buckets are chains of slots
  of the array itself, put back in order at the end; and its splitter,
  whose write pointers tell a full buffer by their alignment.
- **Verge sort** pre-processing ([Morwenn](https://github.com/Morwenn/vergesort)):
  long sorted runs are kept and merged instead of sorted again.
- **American flag sort** (McIlroy, Bostic & McIlroy, 1993) and the swap
  loop of **Ska sort** (Malte Skarupke, 2016): the in-place MSD passes.
- **Powersort** (Munro & Wild, 2018): the order in which the k-way merge
  merges the runs.
- **Galloping** in skewed merges: exponential search (Bentley & Yao,
  1976), used in merges by Peter McIlroy (SODA 1993).
- **glidesort** (Orson Peters, 2023): gap merges split at the crossover
  point.
- **blazing-radix** (Max Tikhomirov, 2026, MIT license): the float detectors
  for integer-valued floats and power-of-two grids.
- **Chao1** (Anne Chao, 1984): estimating the number of distinct values from
  the values seen once and twice in a sample.
- **IPS4o / IPS²Ra** (Axtmann, Witt, Ferizovic & Sanders, 2017 / 2022):
  the in-place distribution by blocks of the large MSD passes.
- **Sorting networks in SIMD registers** (Chhugani et al., VLDB 2008):
  networks on the register columns, a transpose, then bitonic merges, for
  small `u32` / `i32` arrays.
- **Vectorized bitonic merges** of sorted blocks: AA-sort (Inoue et al.,
  2007), Chhugani et al. (VLDB 2008), and for NEON arXiv 2409.03970.
- **Batcher's odd-even merge networks** (Batcher, 1968), pruned: the sorting
  networks of very small arrays.
- **Boyer-Moore majority vote**: finding a dominant value on a sample.
- **The Rust standard library sorts** (ipnsort and driftsort, Lukas Bergdoll
  and Orson Peters): the fallback where they are faster, and the
  `random_binary` distribution of their benchmark suite
  ([sort-research-rs](https://github.com/Voultapher/sort-research-rs)).
- **Benchmark distributions**: Exponential (Shun et al., PBBS, SPAA 2012);
  RootDup, TwoDup and EightDup (Edelkamp & Weiß, BlockQuicksort, ESA 2016),
  as used in the benchmarks of IPS4o.
- **Fast radix sort** ([AwardOfSky](https://github.com/AwardOfSky/Fast-Radix-Sort))
  and **Ska sort**: kept from 1.x as references.

The other crates in the benchmarks (glidesort, blazing-radix, rdst,
radsort, turbosort) are compared as they are published, untouched.

## Tests

```sh
make test         # the correctness tests (what the CI runs)
make test-miri    # memory checks under Miri
make test-fuzzy   # random arrays, for a while
```

- **`make test`** (or `cargo test --release --features voracious_multithread`):
  every key type on many distributions of the keys (uniform, sorted, reversed,
  sawtooth, runs, few values, Zipf, clusters, timestamps, NaNs...), at every
  size where the sort changes its method and at the benchmark sizes, compared
  with the standard library sort. The duration on a reference machine is
  printed first; `QUICK=1 make test` stops at 100 000 elements.
- **`make test-miri`**: runs the sorts under
  [Miri](https://github.com/rust-lang/miri), an interpreter of Rust that checks
  every memory access of the unsafe code: reads out of bounds, reads of
  uninitialized memory, invalid aliasing, leaks. It is very slow, so it uses
  small arrays, with the cache sizes forced small so that the methods meant
  for large arrays run too. Needs the nightly toolchain.
- **`make test-fuzzy`**: builds random arrays by combining random choices
  (type, size, range of values, duplicates, sorted or reversed parts, special
  float values), sorts them and compares with the standard sort, for
  `FUZZ_SECONDS` seconds (60 by default). A failure prints the seed of its
  case; `FUZZ_SEED=<seed>` replays it.

## Benchmarks

The results can be explored online, with nothing to install, in the
**[bench viewer](https://voracioussort.fr/viewer.html)**: curves per size,
heatmaps, losses, one type across machines.

### Results of 2.1.13

**In short:** on the median cell (30 648 cells on four processors),
voracious 2.1.13 sorts **4.2 times faster than `slice::sort_unstable`**, 4.7
times faster than glidesort, 5.1 times faster than radsort, 6.7 times faster
than rdst (`u64`), 2.5 times faster than turbosort and 1.3 times faster than
blazing-radix, the fastest other radix sort; it beats the standard sort in
99 % of the cells, and its own 1.x by 2.7 times.

The baseline of the next releases: every primitive type but `bool` and the
128-bit integers, on four processors. Each cell is one distribution of the
keys at one array size; voracious 2.1.13 is compared with the fastest other
sort of that cell. **The counts are cells won / tied / lost,** with their
share of the cells on the line below; a cell is a tie when the gap is within
3 % or under 2 ns per sort (the bench viewer's rule).

- Sizes: 500 to 30 million keys (15 sizes), plus 32, 48 and 64 keys for `u8`
  and `i8`.
- Distributions per type: `u8` / `i8` 27, `u16` / `i16` 34, `u32` / `i32` 49,
  `u64` 62, `i64` 61, `f32` 48, `f64` 59, `char` 32. Nine (`f32`) or ten more,
  keys of both signs mostly, were added while the benchmarks ran: `f32`, `i16`
  and `i8` have them on the Ryzen 9 3950X and the Snapdragon X Elite, `i32` on
  the Snapdragon X Elite only. So the counts of these four types do not cover
  the same distributions on every processor.
- The other sorts, the ones the official bench keeps for each type:
  `slice::sort_unstable` of Rust 1.100 (every type), blazing-radix 0.1.0 (all
  but `f64`), glidesort 0.1.2 (all but `u8`, `i8`, `u16`), turbosort 0.2.2 (`u8`,
  `u16`, `u32`, `i32`, `i64`, `f32`, `f64`), radsort 0.1.1 (`i8`, `i16`, `f64`,
  `char`), rdst (`u64`); voracious 1.2.2 is measured too but left out of the
  counts.
- Cold calls, as a program makes them: a fresh copy of the arrays for each
  sort, no buffer kept from one call to the next, pinned to one fast core
  (macOS chooses the core itself), single thread, median of the measurements.
- Compiled as a user compiles the crate (release, no CPU flag). The native
  build was not measured again: its last results are those of 2.1.9.
- The files were measured while 2.1.13 was being finished: their header still
  says 2.1.12, the version number was raised after. The commits after the first
  files are fixes, tests and the order checks of keys of both signs; for those
  checks, the decision trace shows that only the distributions added with them
  take another path.

| Type | Ryzen 9 3950X | Core Ultra 9 185H | Apple M2 | Snapdragon X Elite |
|---|---|---|---|---|
| `u8` | 442/38/6<br>91 / 8 / 1 % | 314/109/63<br>65 / 22 / 13 % | 342/130/14<br>70 / 27 / 3 % | 291/181/14<br>60 / 37 / 3 % |
| `i8` | 626/29/11<br>94 / 4 / 2 % | 352/94/40<br>72 / 19 / 8 % | 370/111/5<br>76 / 23 / 1 % | 509/143/14<br>76 / 21 / 2 % |
| `u16` | 452/24/34<br>89 / 5 / 7 % | 365/72/73<br>72 / 14 / 14 % | 395/70/45<br>77 / 14 / 9 % | 396/68/46<br>78 / 13 / 9 % |
| `i16` | 538/79/43<br>82 / 12 / 7 % | 364/65/81<br>71 / 13 / 16 % | 384/68/58<br>75 / 13 / 11 % | 480/107/73<br>73 / 16 / 11 % |
| `u32` | 588/57/90<br>80 / 8 / 12 % | 513/111/111<br>70 / 15 / 15 % | 570/101/64<br>78 / 14 / 9 % | 608/81/46<br>83 / 11 / 6 % |
| `i32` | 586/60/89<br>80 / 8 / 12 % | 554/93/88<br>75 / 13 / 12 % | 555/103/77<br>76 / 14 / 10 % | 685/131/69<br>77 / 15 / 8 % |
| `u64` | 692/154/84<br>74 / 17 / 9 % | 684/131/115<br>74 / 14 / 12 % | 712/87/131<br>77 / 9 / 14 % | 720/127/83<br>77 / 14 / 9 % |
| `i64` | 692/127/96<br>76 / 14 / 10 % | 683/108/124<br>75 / 12 / 14 % | 704/74/137<br>77 / 8 / 15 % | 713/90/112<br>78 / 10 / 12 % |
| `f32` | 706/73/76<br>83 / 9 / 9 % | 614/55/51<br>85 / 8 / 7 % | 624/53/43<br>87 / 7 / 6 % | 779/33/43<br>91 / 4 / 5 % |
| `f64` | 879/2/4<br>99 / 0 / 0 % | 871/10/4<br>98 / 1 / 0 % | 877/4/4<br>99 / 0 / 0 % | 876/4/5<br>99 / 0 / 1 % |
| `char` | 449/21/10<br>94 / 4 / 2 % | 422/25/33<br>88 / 5 / 7 % | 426/39/15<br>89 / 8 / 3 % | 444/19/17<br>92 / 4 / 4 % |

The four processors summed, by array size:

| Type | 32 - 1 000 | 5 000 - 100 000 | 200 000 - 2 000 000 | 5 000 000 - 30 000 000 |
|---|---|---|---|---|
| `u8` | 439/82/19<br>81 / 15 / 4 % | 458/153/37<br>71 / 24 / 6 % | 285/121/26<br>66 / 28 / 6 % | 207/102/15<br>64 / 31 / 5 % |
| `i8` | 542/69/29<br>85 / 11 / 5 % | 634/114/20<br>83 / 15 / 3 % | 400/97/15<br>78 / 19 / 3 % | 281/97/6<br>73 / 25 / 2 % |
| `u16` | 163/58/51<br>60 / 21 / 19 % | 639/88/89<br>78 / 11 / 11 % | 476/37/31<br>88 / 7 / 6 % | 330/51/27<br>81 / 12 / 7 % |
| `i16` | 184/67/61<br>59 / 21 / 20 % | 691/140/105<br>74 / 15 / 11 % | 527/58/39<br>84 / 9 / 6 % | 364/54/50<br>78 / 12 / 11 % |
| `u32` | 264/55/73<br>67 / 14 / 19 % | 924/146/106<br>79 / 12 / 9 % | 607/85/92<br>77 / 11 / 12 % | 484/64/40<br>82 / 11 / 7 % |
| `i32` | 267/60/85<br>65 / 15 / 21 % | 971/161/104<br>79 / 13 / 8 % | 632/103/89<br>77 / 12 / 11 % | 510/63/45<br>83 / 10 / 7 % |
| `u64` | 218/143/135<br>44 / 29 / 27 % | 1121/194/173<br>75 / 13 / 12 % | 821/97/74<br>83 / 10 / 7 % | 648/65/31<br>87 / 9 / 4 % |
| `i64` | 260/97/131<br>53 / 20 / 27 % | 1081/174/209<br>74 / 12 / 14 % | 812/73/91<br>83 / 7 / 9 % | 639/55/38<br>87 / 8 / 5 % |
| `f32` | 258/78/84<br>61 / 19 / 20 % | 1152/61/47<br>91 / 5 / 4 % | 729/58/53<br>87 / 7 / 6 % | 584/17/29<br>93 / 3 / 5 % |
| `f64` | 460/7/5<br>97 / 1 / 1 % | 1408/2/6<br>99 / 0 / 0 % | 937/7/0<br>99 / 1 / 0 % | 698/4/6<br>99 / 1 / 1 % |
| `char` | 206/18/32<br>80 / 7 / 12 % | 686/56/26<br>89 / 7 / 3 % | 487/18/7<br>95 / 4 / 1 % | 362/12/10<br>94 / 3 / 3 % |

`bool`: its sort has not changed since 2.1.3, so its latest results stand
(13 distributions × 15 sizes, 500 to 30 million keys, against
`slice::sort`, `slice::sort_unstable`, glidesort and radsort):

| Processor | Generic | Native |
|---|---|---|
| Ryzen 9 3950X (2.1.3) | 195/0/0<br>100 / 0 / 0 % | 195/0/0<br>100 / 0 / 0 % |
| Snapdragon X Elite (2.1.3) | 195/0/0<br>100 / 0 / 0 % | 195/0/0<br>100 / 0 / 0 % |
| Ryzen AI 9 HX 370 (2.1.4) | 195/0/0<br>100 / 0 / 0 % | — |
| Apple M4 Pro (2.1.4) | 195/0/0<br>100 / 0 / 0 % | — |

Where it still loses:

- short arrays (500 and 1 000 keys): 16 to 35 % of the cells for the 32 and
  64-bit integers, the most on `u64` and `i64`; 28 to 32 % for `f32` on x86;
  up to 26 % for the 16-bit integers (the Ryzen 9 3950X apart);
- the 32-bit integers from 200 000 to 2 million keys on x86: 10 to 17 % of the
  cells;
- the 64-bit integers from 5 000 to 100 000 keys: 11 to 17 % of the cells, and
  up to 2 million keys on the Apple M2: 14 to 17 %;
- `u8` from 5 000 keys and the 16-bit integers from 5 000 to 100 000 keys on
  the Core Ultra 9 185H: 14 to 17 % of the cells; `i16` from 5 million keys
  there: 18 %.

Each file says, cell by cell, which sort was faster; the bench viewer shows
them as heatmaps.

The files are in [`resultsbenchs/benchmark_2_1_13/`](resultsbenchs/benchmark_2_1_13/),
one folder per processor; those of `bool` in
[`benchmark_2_1_3/`](resultsbenchs/benchmark_2_1_3/) and
[`benchmark_2_1_4/`](resultsbenchs/benchmark_2_1_4/), the native build in
[`benchmark_2_1_9/`](resultsbenchs/benchmark_2_1_9/); the bench viewer above
reads them all. The results of 1.x stay in their own folders.

### Running them

```sh
make bench                  # every key type, 1 000 to 10 000 000 elements
make bench-type T=u64       # one key type (u8 ... i128, f32, f64, char), 500 to 30 000 000, cold
make bench-16               # u16 and i16, generic then native build (4 runs)
make bench-records          # structs sorted by key (T=u64: keys of one type)
make bench-big              # 30 million elements and more, as far as the RAM allows
make bench-big-type T=u64
NATIVE=1 make bench         # any of them, compiled for this CPU (see below)
```

**Your results are welcome.** If you run a benchmark on your machine, please
send us the files it writes: see [Contributing](#contributing).

The benchmarks live in their own crate, `bench-vora/` (not published), with
the rival sorts as its dependencies: the library itself depends on nothing but
`rayon` (optional), and `make test` and the CI do not build them. By hand:
`cargo run --release --manifest-path bench-vora/Cargo.toml --bin bench_cpu`
(with the `BENCH_*` variables the `make` targets set).

### How they are built

- **The inputs**: for each key type, dozens of distributions of the keys
  (about fifty for the integers, `src/generators/`): uniform over the whole
  range or a narrower one, sorted, reversed, nearly sorted, sawtooth, pipe
  organ, sorted runs, few distinct values, all equal, Zipf, normal laws,
  clusters, timestamps, aligned addresses, common prefixes, sparse data, heavy
  duplicates, composite keys, and the distributions of other benchmarks
  (binary keys; the exponential of PBBS, the RootDup, TwoDup and EightDup of
  BlockQuicksort, as in IPS4o's benchmarks), plus
  the worst cases of our own detectors (a late outlier, a late extra value, a
  random tail). Floats add NaNs, infinities and signed zeros; records add
  sizes from 8 to 128 bytes. Each family and why it is there:
  [The data we sort](articles/03-generators.md).
- **The sizes**: 1 000 to 10 000 000 elements for `make bench`, 500 to
  30 000 000 for one type (`make bench-type`, `make bench-16`), 500 to
  10 000 000 for the records, and from 30 million up to what the memory
  holds for the large benchmarks
  (the array, its copy and a buffer within half the RAM; a size that does
  not fit is written as skipped).
- **Very small arrays are not my focus**, even though there is code for
  them: below a few hundred elements, the sort is mostly no longer a radix
  sort but other techniques, another kind of engineering, and the results
  at these sizes say little about the radix sort. Even a ratio of 2
  between two sorts is, at these sizes, a gap of a few microseconds, and
  sometimes only nanoseconds: a single interrupt, a context switch, a page
  fault or a burst of cache misses elsewhere in the program costs as much or
  more. In real use, such a gap is lost in the noise, which is of another
  order of magnitude. By key type:
  - integers up to 64 bits, `char` and floats: sorting networks up to 32
    elements; integers and `char`: then small blocks merged together up to
    64;
  - 32-, 64- and 128-bit integers, `char` and floats: then a check for
    sorted or reversed input and the standard library's `sort_unstable`, up
    to 96 elements for 32-bit keys, 150 for 64-bit keys, 64 for 128-bit
    keys, 200 for `char`, 350 for `f32` and 700 for `f64`;
  - `u8` / `i8`: one counting pass (256 counters) right after the merge;
    `u16` / `i16`: a short byte LSD with its buffer on the stack; `bool`: one
    counting pass and two fills;
  - records: their own path at every size, except large records sorted
    unstably, which take the standard library's quicksort below 32 768.
- **The sorts**: voracious 2.1.x, voracious 1.x, the standard library sort
  (stable or unstable, as the case) and the best other crates of each type:
  the two fastest on that type, and a third one where it beats voracious on
  cases the two others do not (chosen on an earlier full benchmark over three
  machines).
- **The measure**, to be close to real use: every sort sorts the same arrays
  (fresh copies, made outside the timer); each sort is called once per array, as a
  program would, and pays for its own memory (no buffer kept from one call
  to the next; freed memory is given back to the system between sorts, so
  that page faults are paid as in an isolated call); small arrays are sorted
  several per measurement so that it lasts long enough; the order of the
  sorts changes at each measurement; one thread, pinned to a fast core;
  results are checked to be in order (in the cold measure, the first array
  of each cell).
- **Cold, for one type** (`make bench-type`): an array is rarely sorted
  again while it still sits in the caches, so each measurement sorts arrays
  of 12 million keys in all, more than the caches hold (generated once per
  cell), each array once, on a fresh copy made outside the timer; nothing is
  subtracted. The time of one array is the measured time divided by the
  number of arrays (the clock adds some tens of ns per sort, the same for
  every sort); the median of 11 measurements is kept.
  `BENCH_COLD=0` gives the warm measure below.
- **The time of one array** (the other benchmarks): a measurement times each sort on a batch of
  new arrays of the same size, many for small sizes (4 000 arrays of 1 000
  keys, for example) and one for the largest. The time of one array in that
  measurement is the time of the whole batch divided by the number of
  arrays. This is repeated (3 measurements, more for the large sizes, each
  on new arrays) and the median of these times is kept: it is the duration
  shown in the report; the time per element is that duration divided by the
  size. One clock around the whole batch, rather than one per array, keeps
  the cost and the resolution of the clock out of the result for small
  arrays, which take a few microseconds each; these arrays are sorted one
  after the other, as in a program that sorts often.

**Real life first.** By default the benchmarks compile every sort the way
a user of the crate gets it: a release build with no CPU-specific flags
(cargo never adds `-C target-cpu=native` by itself). That is what most
programs run, so that is what we measure, for voracious and for every other
sort alike. `NATIVE=1` compiles all of them for the CPU of the machine
instead, to see how far each sort goes when it may use every instruction of
that CPU; the report lists the target features used.

### What you get

Each run writes two files in `resultsbenchs/<cpu>/` (the processor's name, no machine name), named `bench-<cpu>-<type>-<generic|native>-<YYYYMMDDHHMM>`:

- a **report** to read (`.txt`, also printed while it runs): the machine
  (CPU, caches, memory, OS, compiler, commit), how the report reads, then
  for every type and size a table with one line per distribution and, for
  each sort, the duration of one sort, the time per element and the ratio
  to voracious 2.1.x (above 1: voracious is faster); the title of each table
  gives the array size, the arrays per measurement and the number of
  measurements; summary lines give the geometric mean and median of each
  column and how many distributions voracious wins;
- the **raw data** (`.csv`), for the tools.

### Tooling

- **The bench viewer** (online at
  [voracioussort.fr/viewer.html](https://voracioussort.fr/viewer.html), or
  offline: open `website/viewer.html` in a browser): drop one or more `.csv`
  files on it. No server, no build, no dependency. It draws an overview of every type and size, the curves (time
  per element, duration or ratio per size), a heatmap of the distributions
  and sizes, the detail of one size, the losses, and one type across several
  machines. A ratio within a noise band (± 3 %) or a gap below a floor
  (2 ns per sort) counts as equal; sizes and distributions can be left out.
  See [website/README.md](website/README.md).
- `python tools/bench_report.py <files or folders>`: summarises any number of
  raw files, from several machines: where voracious loses, by how much,
  against which sort, the geometric mean and median of the ratios per sort,
  size, type and distribution. Options pick the reference column (`--ref`),
  the sorts compared (`--vs`, for an A/B of two variants), types, sizes,
  distributions, a loss threshold, a CSV of the losses (`--help`).
- `python tools/gen_networks.py`: generates the sorting networks of the small
  arrays (`src/engines/small/networks.rs`).

## Articles

How the sort is built, measured and tested, in [`articles/`](articles/)
(also read online in the
[publications](https://voracioussort.fr/publications.html) of the website):

- [How to benchmark a sort without fooling yourself](articles/01-how_to_bench.md):
  the traps of measuring a sort, and the tools we built against them;
- [Testing for a correct sort](articles/02-testing_for_a_correct_sort.md): how
  the library is tested, so that you can trust it with your data;
- [The data we sort: the input generators](articles/03-generators.md): the
  arrays the tests and the benchmarks use, and why each family is there.

## How we change the code

Each key type or family has its own chain of decisions
(`src/pipelines/devour/` for the integers, `src/pipelines/ravenous/`
for the floats, `src/pipelines/famished/` for the structs), so a change for one cannot move another. A change goes through the steps below
before it is kept.

1. **The decision trace** (`make trace`, `make trace-ab`, `make trace-write`;
   feature `v2_trace`): for every cell (type, size, distribution, with the
   same seeded inputs at each run), the path the sort takes: presorted check,
   detectors, Verge, engines. No timing. Each machine family has a reference
   trace in `traces/` (named after the architecture and the cache sizes the
   rules read); `make trace` lists the cells whose path differs from it. A
   rule under test is written behind a dev switch (feature `ab`, removed once
   the rule is decided); `make trace-ab` traces every cell with it off
   then on and writes the cells it moves to `traces/moved.txt`. So a change
   shows exactly which cells it touches, and only those need timing.
2. **A short cold measure** of each change (`bench-vora/examples/ab_u16.rs`,
   `ab_u32.rs`): the rule off against on, in one process, on the moved cells
   plus control cells (one per family of types, size band and shape), one
   round, one code placement; the controls give the noise of the machine.
3. **One large measure per batch** of changes that passed step 2: several
   rounds, two code placements, cold and warm, on several machines, against
   the library and the fastest other sorts; it decides what ships. Then the
   switches go, the winners are written into the code, and the reference
   trace is rewritten (`make trace-write`) when cells moved. The full tests
   (`make test`, `make test-miri`, `make test-fuzzy`) run at each release.

## Contributing

Pull requests are welcome. The CI checks that the code is formatted
(`cargo +nightly fmt`) and that the correctness tests pass on Linux, Windows
and macOS. Line endings are LF only, never CRLF, on every platform
(`.gitattributes` enforces it; on Windows, set your editor to LF).

**You can also help without writing code: run a benchmark on your machine.**
One key type is enough, for example `make bench-type T=u64` (or `T=u32`,
`T=f64`..., or `make bench-16` for the 16-bit integers), and send the two files it writes in `resultsbenchs/<cpu>/`
(`.txt` and `.csv`) to the email address in `Cargo.toml`. Each file records
the characteristics of the machine (CPU, cores, caches, memory, operating
system, compiler, commit), so results from many machines can be compared:
that is how the thresholds of each type get tuned beyond the few machines
we own.

Before a benchmark, put the CPU in its performance mode, so that the clock
does not change during the run: on Linux the `performance` governor (for
example `sudo cpupower frequency-set -g performance`); on Windows the power
mode "Best performance", plugged in; on macOS plugged in, low power mode
off. Close what keeps the machine busy. The report records the power
setting it ran under.

### Windows with the GNU toolchain

The test dependencies (`rand` → `getrandom`) need `dlltool` on the
`x86_64-pc-windows-gnu` toolchain (`error calling dlltool`). Either install
the MinGW binutils, use the MSVC toolchain, or make `getrandom` use `RDRAND`:
`RUSTFLAGS='--cfg getrandom_backend="rdrand" -C target-feature=+rdrand'`.
This only concerns building the tests, not crates that depend on this one.

## The name

A colleague proposed Voracious sort: _Variation Of Radixsort Axelle Cleverly
Imagined Over Uncountable Sessions_. Or someone very voracious of radish.

## References

- [What is radixsort](https://axelle.me/2020/11/08/what-is-radixsort/)
- [Voracious sort](https://axelle.me/2020/11/21/voracious-sort/)
- [DLSD sort](https://axelle.me/2022/04/19/diverting-lsd-sort/)
- [Rollercoaster sort](https://axelle.me/2022/04/19/rollercoaster-sort-the-best-of-the-two-worlds/)
- [Ska sort](https://probablydance.com/2016/12/27/i-wrote-a-faster-sorting-algorithm/)
- [Verge sort](https://github.com/Morwenn/vergesort)
- [Regions sort](https://github.com/omarobeya/parallel-inplace-radixsort):
  [Theoretically-Efficient and Practical Parallel In-Place Radix Sorting](https://people.csail.mit.edu/jshun/RegionsSort.pdf)
- Slice-scrambled LSD radix sort (Liu, Arman, Loguinov, IEEE BigData 2025)
- [DFR sort](https://github.com/ramou/dfr)
- [Fast radix sort](https://github.com/AwardOfSky/Fast-Radix-Sort):
  [Relaxing the Counting Requirement for Least Significant Digit Radix Sorts](https://users.encs.concordia.ca/~sthiel/DS/SEA2015_FastRadix.pdf)
- [Powersort](https://www.wild-inter.net/publications/munro-wild-2018) (Munro, Wild)
- [glidesort](https://github.com/orlp/glidesort), [PDQ sort](https://github.com/orlp/pdqsort)
- [IPS4o](https://arxiv.org/abs/1705.02257), [IPS²Ra](https://arxiv.org/abs/2009.13569)
  (Axtmann, Witt, Ferizovic, Sanders)
- [Efficient implementation of sorting on multi-core SIMD CPU architecture](https://www.vldb.org/pvldb/vol1/1454171.pdf)
  (Chhugani et al., VLDB 2008)

## License

MIT, see the [LICENSE](LICENSE) file.
