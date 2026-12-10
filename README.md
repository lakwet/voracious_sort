# Voracious sort

![CI](https://github.com/lakwet/voracious_sort/workflows/CI/badge.svg)
![docs.rs](https://docs.rs/voracious_radix_sort/badge.svg)

Radix sorts for Rust: every primitive type (`bool`, `char`, `u8`, `u16`,
`u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`,
`f32`, `f64`) and any struct sorted by a key.

## Version 2.0: a word before you upgrade

Version 2.0 is a complete rewrite of the single-thread sort, and a
**breaking change** (see [RELEASES.md](RELEASES.md)). It is still young: if
you prefer something that has been used for years, version **1.2.2** remains
a good choice and stays available on crates.io. Both are yours to pick.

The multithread sort (`voracious_mt_sort`, peeka sort) has **not been
reworked at all yet**: in 2.0 it is the code of 1.x, unchanged.

**What comes next.** The performance is worked on one family of key types
at a time: each family has its own code path, so improving one cannot slow
down another. Version 2.1 reworked the 16-bit integers (`u16`, `i16`), and
2.1.2 and 2.1.3 bring a new sort for the 32-bit integers (`u32`, `i32`),
2.1.4 one for `char`; 2.1.5 fixes an undefined behaviour in the SIMD code of
small arrays (2.1.3 and 2.1.4); 2.1.6 brings `u64` and `i64`, 2.1.7 reads the
caches right on Apple Silicon and hybrid Intel processors, 2.1.8 brings `f32`;
the other types follow, one small release each, listed in [RELEASES.md](RELEASES.md).

Benchmark results are published family by family as they are reworked, in
`resultsbenchs/`: those of the 16-bit integers for 2.1.2 are in
`resultsbenchs/benchmark_2_1_2/`, those of the 32-bit integers and `bool`
for 2.1.3 in `resultsbenchs/benchmark_2_1_3/`, those of `char` for 2.1.4 in
`resultsbenchs/benchmark_2_1_4/` (summaries below), those of
1.x are there too. You can run
the benchmarks on your own machine (see below): they show how long each sort
takes there.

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
use voracious_radix_sort::RadixSort;

let mut v = vec![5u32, 3, 12, 0, 40];
v.voracious_sort();

// Structs: sorted by a key, stably (equal keys keep their order).
#[derive(Clone, Copy)]
struct Event { time: i64, id: u32 }
let mut events = vec![Event { time: 7, id: 1 }, Event { time: -2, id: 2 }];
events.voracious_sort_by_key(|e| e.time);
// Or unstably (equal keys in any order, sometimes faster):
events.voracious_sort_unstable_by_key(|e| e.time);
```

The `RadixSort` trait works on slices and on `Vec`:

| method | sorts |
|---|---|
| `voracious_sort()` | `bool`, `char`, `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`, `f32`, `f64` |
| `voracious_stable_sort()` | the same (for these types a sort is always stable) |
| `voracious_mt_sort(threads)` | the same, multithread (feature `voracious_multithread`) |
| `voracious_sort_by_key(key)` | any element, by a key of one of the types above, or of a type implementing `SortKey` |
| `voracious_sort_unstable_by_key(key)` | the same, equal keys in any order |

Free functions do the same as the methods, one family of types each:
`devour_sort` (`bool`, `char`, `u8`, `u16`, `u32`, `u64`, `u128`, `usize`,
`i8`, `i16`, `i32`, `i64`, `i128`, `isize`), `ravenous_sort` (`f32`, `f64`),
and `famished_sort_by_key` / `famished_sort_unstable_by_key` (any element by
a key).

Floats are sorted in the order of [`f64::total_cmp`]: negative NaNs first,
then the negative values, -0.0, +0.0, the positive values, positive NaNs.

A key of your own (a date, a composite key...) only needs to be encoded into
an unsigned integer of the same order: implement `SortKey` (see the
[documentation](https://docs.rs/voracious_radix_sort/)).

> **⚠ Sorts by key: no radix sort for very wide keys.** The sorts by key
> pack each key (minus the smallest) with its position into a 128-bit
> integer. **When the key range needs more than 128 − log2(n) bits, the
> slice is sorted by the standard library's `sort_by_key` instead**, at its
> speed: typically `u128` / `i128` keys spread over their whole range
> (UUIDs, hashes). Slices of `u128` / `i128` themselves (`voracious_sort`)
> are not affected.

### Memory

Some paths of the sort use a buffer as large as the array or half of it
(allocated by each call and freed at its end). Small arrays and many large
ones are sorted in place, but which path is taken depends on the data, so
**plan for a buffer as large as the array** to avoid a bad surprise on
memory. A strictly in-place sort (no buffer at all) will be added later.

The sort also uses some stack: up to 256 KiB for `u16` and `i16` arrays of
131 072 keys or more (a table of counters over the whole 16-bit domain,
faster there than on the heap, whose new pages fault at each call), and a
few tens of KiB (buffers and counters) for `u32`, `i32`, `f32` and `char` arrays below
4096 keys. The
default stacks (1 MiB for the main thread on Windows, 2 MiB for the threads
of Rust, rayon or tokio, 8 MiB on Linux and macOS) hold it; a thread
created with a smaller stack may not.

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
- **Peeka sort** (multithread, unchanged in 2.0): an improvement of
  [Regions sort](https://people.csail.mit.edu/jshun/RegionsSort.pdf)
  (Obeya et al., MIT, 2019).

Algorithms and ideas from others:

- **Verge sort** pre-processing ([Morwenn](https://github.com/Morwenn/vergesort)):
  long sorted runs are kept and merged instead of sorted again.
- **American flag sort** (McIlroy, Bostic & McIlroy, 1993) and the swap
  loop of **Ska sort** (Malte Skarupke, 2016): the in-place MSD passes.
- **Powersort** (Munro & Wild, 2018): the order in which the k-way merge
  merges the runs.
- **TimSort** (Tim Peters): galloping in skewed merges.
- **glidesort** (Orson Peters, 2023): gap merges split at the crossover
  point; advancing the left run as `l - t + 1` in branchless merge steps.
- **blazing-radix** (Max Tikhomirov, 2026, MIT license): in the fused LSD,
  all histograms in one read on several lanes, `u32` counters, 11-bit
  digits when they save a pass, digits equal in every key skipped, four keys
  read before being written, the scratch buffer left uninitialized, the
  sample of 16 spread keys; the float detectors (constant arrays,
  integer-valued floats, power-of-two grids, few distinct values); for
  `u8` / `i8`, each key placed at the start of its cell through a small
  stack buffer; for `u16` / `i16` and `u32` / `i32`, at most four values
  proposed by a sample, counted by comparisons and verified before any
  write, and a narrow range counted up to as many values as keys.
- **turbosort**: sorted, reversed and constant arrays found in one scan;
  for `u32` / `i32`, small arrays sorted by networks in SIMD registers, then
  merged.
- **Chao1** (Anne Chao, 1984): estimating the number of distinct values from
  the values seen once and twice in a sample.
- **IPS4o** (Axtmann, Witt, Ferizovic & Sanders, 2017): handling heavy
  duplicate keys apart, as its equality buckets do; the Exponential,
  RootDup, TwoDup and EightDup distributions of the benchmarks.
- **Vectorized bitonic merges** of sorted blocks: AA-sort (Inoue et al.,
  2007), Chhugani et al. (VLDB 2008), and for NEON arXiv 2409.03970.
- **Batcher's odd-even merge networks** (Batcher, 1968), pruned: the sorting
  networks of very small arrays.
- **Boyer-Moore majority vote**: finding a dominant value on a sample.
- **The Rust standard library sorts** (ipnsort and driftsort, Lukas Bergdoll
  and Orson Peters): the fallback where they are faster, and the
  `random_binary` distribution of their benchmark suite
  ([sort-research-rs](https://github.com/Voultapher/sort-research-rs)).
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

The results can be explored online, with nothing to install, in the bench viewer at
**[voracioussort.fr](https://voracioussort.fr/)**: curves per size, heatmaps,
losses, one type across machines.

### Results of 2.1.8: `f32`, and `u64` / `i64` on x86

Cells won / tied / lost by voracious 2.1.8 against the best other sort of each
cell, out of 870 per machine and build for `f32` (58 distributions: the usual
shapes plus float ones: NaN, signed zeros, infinities and subnormals, half
precision converted up, integer-valued floats, grids; 15 sizes, 500 to 30
million keys, cold calls). A cell is a tie when the gap is within 3 % or under
2 ns per sort. The other sorts: `slice::sort_unstable_by(f32::total_cmp)`
(Rust 1.100.1), voracious_radix_sort 1.2.2, glidesort 0.1.2, blazing-radix
0.1.0, turbosort 0.2.2.

| Machine | `f32` generic | `f32` native |
|---|---|---|
| AMD Ryzen 9 3950X | 683 / 133 / 54 | 686 / 126 / 58 |
| Intel Core Ultra 9 185H | 712 / 77 / 81 | 755 / 50 / 65 |
| Intel Core i5-4690K | 663 / 46 / 161 | 752 / 54 / 64 |
| Apple M2 | 647 / 70 / 153 | 653 / 75 / 142 |
| Snapdragon X Elite X1E80100 | 724 / 72 / 74 | 721 / 79 / 70 |

2.1.8 also changes how `u64` / `i64` are distributed on x86 beyond twice the
largest cache; their generic builds, out of 930 cells (62 distributions, 15
sizes; the other sorts as above, rdst 0.20.14 instead of turbosort):

| Machine | `u64` generic | `i64` generic |
|---|---|---|
| AMD Ryzen 9 3950X | 631 / 148 / 151 | 587 / 153 / 175 |
| Intel Core Ultra 9 185H | 569 / 161 / 200 | 587 / 101 / 227 |

The files are in [`resultsbenchs/benchmark_2_1_8/`](resultsbenchs/benchmark_2_1_8/).

### Results of 2.1.4: `char`

Cells won / tied / lost by voracious 2.1.4 against the best other sort of each
cell, out of 480 per machine and build (32 distributions of code points:
text, wide code points, the usual shapes; 15 sizes, 500 to 30 million keys,
cold calls). A cell is a tie when the gap is within 3 % or under 2 ns per
sort. The other sorts: `slice::sort_unstable` (Rust 1.100.0),
voracious_radix_sort 1.2.2, glidesort 0.1.2, blazing-radix 0.1.0, radsort
0.1.1.

| Machine | `char` generic | `char` native |
|---|---|---|
| AMD Ryzen 9 3950X | 446 / 23 / 11 | 446 / 23 / 11 |
| Intel Core i5-4690K | 417 / 18 / 45 | 357 / 47 / 76 |
| Snapdragon X Elite X1E80100 | 427 / 23 / 30 | 423 / 21 / 36 |

The details are in
[Sorting `char`: the benchmark results](articles/sorting_char_benchmark_results.md),
and the files in [`resultsbenchs/benchmark_2_1_4/`](resultsbenchs/benchmark_2_1_4/).

### Results of 2.1.3: 32-bit keys and `bool`

Cells won / tied / lost by voracious 2.1.3 against the best other sort of each
cell (whichever is fastest there), out of 735 per type and machine for `u32`
and `i32` (49 distributions × 15 sizes, 500 to 30 million keys, cold calls),
195 for `bool` (13 distributions × 15 sizes). A cell is a tie when the gap is
within 3 % or under 2 ns per sort.

The other sorts, at the versions measured (newer versions may differ):

| Sort | Version | Types |
|---|---|---|
| `slice::sort_unstable` (std) | Rust 1.100.0 | `u32`, `i32`, `bool` |
| `slice::sort` (std) | Rust 1.100.0 | `bool` |
| voracious_radix_sort | 1.2.2 | `u32`, `i32` |
| blazing-radix | 0.1.0 | `u32`, `i32` |
| turbosort | 0.2.2 | `u32`, `i32` |
| glidesort | 0.1.2 | `u32`, `i32`, `bool` |
| radsort | 0.1.1 | `bool` |

All machines built with rustc 1.100.0 (0ef1bc386 2026-11-09).

| Machine | `u32` generic | `i32` generic | `u32` native | `i32` native |
|---|---|---|---|---|
| AMD Ryzen 9 3950X | 587 / 70 / 78 | 594 / 60 / 81 | 612 / 66 / 57 | 609 / 59 / 67 |
| Intel Core i5-4690K | 450 / 119 / 166 | 451 / 131 / 153 | 447 / 106 / 182 | 493 / 95 / 147 |
| Intel Core Ultra 9 185H | 500 / 86 / 149 | 531 / 79 / 125 | - | - |
| Snapdragon X Elite X1E80100 | 566 / 69 / 100 | 576 / 47 / 112 | 540 / 88 / 107 | 546 / 71 / 118 |

| Machine | `bool` generic | `bool` native |
|---|---|---|
| AMD Ryzen 9 3950X | 195 / 0 / 0 | 195 / 0 / 0 |
| Intel Core i5-4690K | 195 / 0 / 0 | 195 / 0 / 0 |
| Snapdragon X Elite X1E80100 | 195 / 0 / 0 | 195 / 0 / 0 |

Generic: the default build (`x86-64` baseline, or ARMv8 with NEON); native:
`-C target-cpu=native`. The Intel Core Ultra 9 185H ran the generic build of
`u32` and `i32` only. The details (by size, by distribution, where it still
loses) are in
[Sorting 32-bit keys: the benchmark results](articles/sorting_32_bits_keys_benchmark_results.md),
and the files in [`resultsbenchs/benchmark_2_1_3/`](resultsbenchs/benchmark_2_1_3/)
(open them in the [bench viewer](https://voracioussort.fr/)).

### Results of 2.1.2: 16-bit keys

Cells won / tied / lost by voracious 2.1.2 against the best other sort of each
cell (whichever is fastest there), out of 465 per type and machine (31
distributions × 15 sizes, 500 to 30 million keys, cold calls). A cell is a tie
when the gap is within 3 % or under 2 ns per sort.

The other sorts, at the versions measured (newer versions may differ):

| Sort | Version | Types |
|---|---|---|
| `slice::sort_unstable` (std) | Rust 1.100.0 | `u16`, `i16` |
| voracious_radix_sort | 1.2.2 | `u16`, `i16` |
| blazing-radix | 0.1.0 | `u16`, `i16` |
| turbosort | 0.2.2 | `u16` |
| glidesort | 0.1.2 | `i16` |
| radsort | 0.1.1 | `i16` |

All machines built with rustc 1.100.0 (0ef1bc386 2026-11-09).

| Machine | `u16` generic | `i16` generic | `u16` native | `i16` native |
|---|---|---|---|---|
| AMD Ryzen 9 3950X | 392 / 50 / 23 | 362 / 65 / 38 | 386 / 49 / 30 | 357 / 57 / 51 |
| Intel Core i5-4690K | 338 / 46 / 81 | 327 / 65 / 73 | 331 / 48 / 86 | 333 / 68 / 64 |
| Intel Core Ultra 9 185H | 335 / 38 / 92 | 323 / 58 / 84 | 308 / 42 / 115 | 307 / 65 / 93 |
| Snapdragon X Elite X1E80100 | 367 / 49 / 49 | 359 / 42 / 64 | 367 / 57 / 41 | 355 / 51 / 59 |
| Apple M3 Pro (2.1.1) | 352 / 68 / 45 | 340 / 63 / 62 | - | - |

Generic: the default build (`x86-64` baseline, or ARMv8 with NEON); native:
`-C target-cpu=native`. The Apple M3 Pro ran the generic build of 2.1.1,
before the 2.1.2 fixes. The details (by size, by distribution, where it still
loses) are in
[Sorting 16-bit keys: the benchmark results](articles/sorting_16_bits_keys_benchmark_results.md),
and the files in [`resultsbenchs/benchmark_2_1_2/`](resultsbenchs/benchmark_2_1_2/)
(open them in the [bench viewer](https://voracioussort.fr/)).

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
  (binary keys; the exponential, RootDup, TwoDup and EightDup of IPS4o), plus
  the worst cases of our own detectors (a late outlier, a late extra value, a
  random tail). Floats add NaNs, infinities and signed zeros; records add
  sizes from 8 to 128 bytes. Each family and why it is there:
  [The data we sort](articles/generators.md).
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
- **The measure**, to be close to real use: every sort sorts the same arrays,
  made new for each measurement; each sort is called once per array, as a
  program would, and pays for its own memory (no buffer kept from one call
  to the next; freed memory is given back to the system between sorts, so
  that page faults are paid as in an isolated call); small arrays are sorted
  several per measurement so that it lasts long enough; the order of the
  sorts changes at each measurement; one thread, pinned to a fast core;
  every result is checked to be sorted.
- **Cold, for one type** (`make bench-type`): an array is rarely sorted
  again while it still sits in the caches, so each measurement sorts arrays
  of 12 million keys in all, more than the caches hold, each array once, on a
  fresh copy made just before; the time of the copies alone is measured the
  same way and subtracted. The time of one array is that difference divided
  by the number of arrays; the median of 11 measurements is kept.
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

- **The bench viewer** (online at [voracioussort.fr](https://voracioussort.fr/),
  or offline: `bench_viewer/`, open `bench_viewer/index.html` in
  a browser): drop one or more `.csv` files on it. No server, no build, no
  dependency. It draws an overview of every type and size, the curves (time
  per element, duration or ratio per size), a heatmap of the distributions
  and sizes, the detail of one size, the losses, and one type across several
  machines. A ratio within a noise band (± 3 %) or a gap below a floor
  (2 ns per sort) counts as equal; sizes and distributions can be left out.
  See [bench_viewer/README.md](bench_viewer/README.md).
- `python tools/bench_report.py <files or folders>`: summarises any number of
  raw files, from several machines: where voracious loses, by how much,
  against which sort, the geometric mean and median of the ratios per sort,
  size, type and distribution. Options pick the reference column (`--ref`),
  the sorts compared (`--vs`, for an A/B of two variants), types, sizes,
  distributions, a loss threshold, a CSV of the losses (`--help`).
- `python tools/gen_networks.py`: generates the sorting networks of the small
  arrays (`src/v2/engines/small/networks.rs`).

## Articles

How the sort is built, measured and tested, in [`articles/`](articles/)
(the articles and the benchmark results can also be read and explored online
at [voracioussort.fr](https://voracioussort.fr/)):

- [Engineering voracious radix sort for 16-bit keys](articles/engineering_16_bits.md):
  how the u16 / i16 sort was rebuilt for 2.1, what paid and what did not;
- [Sorting 16-bit keys: the benchmark results](articles/sorting_16_bits_keys_benchmark_results.md):
  the official benchmark of 2.1.2 on four machines, won / tied / lost cell
  by cell, and where it still loses;
- [Sorting 32-bit keys: the benchmark results](articles/sorting_32_bits_keys_benchmark_results.md):
  the official benchmark of 2.1.3 (`u32`, `i32`, `bool`) on four machines,
  and where it still loses;
- [Sorting `char`: the benchmark results](articles/sorting_char_benchmark_results.md):
  the official benchmark of 2.1.4 on three machines, and where it still loses;
- [How to benchmark a sort without fooling yourself](articles/how_to_bench.md):
  the traps of measuring a sort, and the tools we built against them;
- [Testing for a correct sort](articles/testing_for_a_correct_sort.md): how
  the library is tested, so that you can trust it with your data;
- [The data we sort: the input generators](articles/generators.md): the
  arrays the tests and the benchmarks use, and why each family is there.

## How we change the code

Each key type or family has its own chain of decisions
(`src/v2/pipelines/devour/` for the integers, `src/v2/pipelines/ravenous/`
for the floats, `src/v2/pipelines/famished/` for the structs), so a change for one cannot move another. A change goes through three steps, with
the tools below, before it is kept.

1. **The decision trace** (`make trace`, `make trace-ab`, `make trace-write`;
   feature `v2_trace`): for every cell (type, size, distribution, with the
   same seeded inputs at each run), the path the sort takes: presorted check,
   detectors, Verge, engines. No timing. Each machine family has a reference
   trace in `traces/` (named after the architecture and the cache sizes the
   rules read); `make trace` lists the cells whose path differs from it. A
   rule under test is written behind a switch (`if new_rule() { new } else {
   old }`, `src/v2/dev/ab.rs`); `make trace-ab` traces every cell with it off
   then on and writes the cells it moves to `traces/moved.txt`. So a change
   shows exactly which cells it touches, and only those need timing.
2. **The sentinel** (`make sentinel`): times the rule off against on, in one
   process, on the moved cells plus a fixed set of control cells (one per
   family of types, size band and shape). The controls give the noise of the
   machine: the change is judged against that noise, in minutes instead of a
   full benchmark.
3. **The tests** (`make test`, and `make test-miri` / `make test-fuzzy` for
   changes to unsafe code), then the switch goes, the winner stays, and the
   reference trace is rewritten (`make trace-write`) when cells moved.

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
- [DFR sort](https://github.com/ramou/dfr)
- [Fast radix sort](https://github.com/AwardOfSky/Fast-Radix-Sort):
  [Relaxing the Counting Requirement for Least Significant Digit Radix Sorts](https://users.encs.concordia.ca/~sthiel/DS/SEA2015_FastRadix.pdf)
- [Powersort](https://www.wild-inter.net/publications/munro-wild-2018) (Munro, Wild)
- [glidesort](https://github.com/orlp/glidesort), [PDQ sort](https://github.com/orlp/pdqsort)

## License

MIT, see the [LICENSE](LICENSE) file.
