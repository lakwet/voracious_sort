# Benchmarks

The results can be explored online, with nothing to install, in the
**[bench viewer](https://voracioussort.fr/viewer.html)**: curves per size,
heatmaps, losses, one type across machines.

## Running them

```sh
make bench                  # every key type, 1 000 to 10 000 000 elements
make bench-type T=u64       # one key type (u8 ... i128, f32, f64, char), 50 to 30 000 000, cold
make bench-16               # u16 and i16, generic then native build (4 runs)
make bench-records          # structs sorted by key (T=u64: keys of one type)
make bench-big              # 30 million elements and more, as far as the RAM allows
make bench-big-type T=u64
make bench-mt               # several threads, 50 000 to 10 billion keys, as far as the RAM allows (a day)
make bench-mt T=u32         # one key type: u32 u64 f32 f64 i32 i64 char arrays
make bench-mt-low           # large arrays with little memory beside them: the time, and the memory held
NATIVE=1 make bench         # any of them, compiled for this CPU (see below)
```

**Your results are welcome.** If you run a benchmark on your machine, please
send us the files it writes: see [CONTRIBUTING.md](CONTRIBUTING.md).

The benchmarks live in their own crate, `bench-vora/` (not published), with
the rival sorts as its dependencies: the library itself depends on nothing but
`rayon` (optional), and `make test` and the CI do not build them. By hand:
`cargo run --release --manifest-path bench-vora/Cargo.toml --bin bench_cpu`
(with the `BENCH_*` variables the `make` targets set).

## How they are built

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
- **The sizes**: 1 000 to 10 000 000 elements for `make bench`, 50 to
  30 000 000 for one type (`make bench-type`, `make bench-16`), with a power
  of two among them, 1 048 576 (a common size, at which the writes of a radix
  pass may evict each other from the cache), 500 to 10 000 000 for the
  records, and from 30 million up to what the memory holds for the large
  benchmarks (the array, its copy and a buffer within half the RAM; a size
  that does not fit is written as skipped).
- **Small arrays count too**: since 3.0.1, from 50 keys. They were long left
  aside here, below a few hundred keys the sort being mostly no longer a radix
  sort; but programs sort far more small arrays than large ones. Arrays of
  less than 32 keys go through the same networks, but nothing is optimised
  for them in particular. Two things to keep in mind when reading these
  sizes: reading the clock takes some tens of ns per sort, the same for every
  sort, so that the ratios look smaller than they are; and a ratio of 2 is a
  gap of some tens or hundreds of ns, which shows in a program that sorts
  small arrays all day long, not in one that sorts a few. By key type:
  - integers up to 64 bits, `char` and floats, with AVX2 or NEON: sorting
    networks in the vector registers, up to 128 keys of 32 bits and 64 keys of
    64 bits (112 and 56 on ARM64); integers and `char`: then such blocks
    merged two by two, up to about 1 000 keys of 32 bits and 170 to 260 keys
    of 64 bits;
  - the same types without AVX2 or NEON, and 128-bit integers: networks or
    small blocks merged, up to 64 elements, then the standard library's
    `sort_unstable`, up to 64 to 700 elements according to the type;
  - `u8` / `i8`: one counting pass (256 counters) right after the merge;
    `u16` / `i16`: a short byte LSD with its buffer on the stack; `bool`: one
    counting pass and two fills;
  - records: their own path at every size, except large records sorted
    unstably, which take the standard library's quicksort below 32 768.
- **The sorts**: voracious, the standard library sort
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

## What you get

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

## Tooling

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

## Results of 3.0.2, one thread

50 to 30 million keys, cold, against the best other crate of each cell; the other
types are added as they are measured. Cells won / tied / lost:

| Processor | `u32` | `u64` | `f32` | `f64` |
|---|---|---|---|---|
| Ryzen 9 3950X | 857 / 38 / 36 (4 % lost) | 889 / 111 / 178 (15 % lost) | 1021 / 31 / 31 (3 % lost) | 1235 / 15 / 42 (3 % lost) |
| Apple M2 | 724 / 110 / 97 (10 % lost) | 934 / 118 / 126 (11 % lost) | 938 / 60 / 85 (8 % lost) | 1249 / 10 / 33 (3 % lost) |
| Snapdragon X | 745 / 89 / 97 (10 % lost) | 894 / 113 / 171 (15 % lost) | 964 / 46 / 73 (7 % lost) | 1227 / 25 / 40 (3 % lost) |
| Core Ultra 9 185H | 752 / 51 / 128 (14 % lost) | 783 / 140 / 255 (22 % lost) | 996 / 23 / 64 (6 % lost) | 1206 / 21 / 65 (5 % lost) |

Mostly lost: arrays of 50 to 1 000 keys of 64 bits nearly in order, or with many
repeats, and `u64` of 10 000 to 200 000 keys on the Core Ultra 9 (24 to 31 % of the
cells of each size). Of the floats: numbers on both sides of zero, nearly in order,
and arrays in order or all equal (x86-64). The files are in
[`resultsbenchs/benchmark_3_0_2/`](resultsbenchs/benchmark_3_0_2/). The memory of
the Ryzen runs at 2133 MT/s, its default.

## Results of 3.0.1, one thread

`u32`, `u64` and `f32` on an Apple M2 and a Core Ultra 9 185H, `f64` on the latter.
50 to 30 million keys, cold.
Against the best other crate of each cell (tessera-order among them, which the
results of 2.1.13 below did not have):

| Type, processor | Won | Tied | Lost |
|---|---|---|---|
| `u32`, Apple M2 | 693 | 128 | 110 (12 %) |
| `u32`, Core Ultra 9 185H | 729 | 54 | 148 (16 %) |
| `u64`, Apple M2 | 920 | 118 | 140 (12 %) |
| `u64`, Core Ultra 9 185H | 752 | 144 | 282 (24 %) |
| `f32`, Apple M2 | 940 | 57 | 86 (8 %) |
| `f32`, Core Ultra 9 185H | 993 | 24 | 66 (6 %) |
| `f64`, Core Ultra 9 185H | 1161 | 34 | 97 (8 %) |

Mostly lost: arrays already in order (x86-64), permutations of 0..n, some shapes
of 200 to 1 000 keys, and `u64` of 10 000 to 200 000 keys on the Core Ultra 9
(27 to 34 % of the cells of each size). The files are in
[`resultsbenchs/benchmark_3_0_1/`](resultsbenchs/benchmark_3_0_1/).

## Results of 3.0.0, several threads

**In short:** on an Apple M2 (8 cores), on the median cell, `voracious_mt()` sorts
integers, floats and `char` **4.7 times faster than rayon's
`par_sort_unstable`**, 4.0 times faster than rdst, 2.6 times faster than
tessera-order and 3.2 times faster than the multithread sort of voracious 1.2.2.
On arrays of a fixed length it is not there yet: about level with the best of
the others, and behind on those of 96 and 128 bits.

One processor for now: those of the others are added here as they are measured.
The sort on one thread has not been measured again: its results are those of
2.1.13, below.

Each cell is one distribution of the keys at one size. **The counts are cells
won / tied / lost** against the fastest of rayon 1.12.0, rdst 0.20.14 and
tessera-order 0.2.0 (voracious 1.2.2 is measured too but left out of the
counts), a tie within 3 % or under 2 ns per sort.

- Sizes: 50 000 to 2 billion keys, as far as the 24 GiB of the machine allow.
- Each crate as it is called by a user, in one pool of 8 threads; voracious
  takes fewer of them on small arrays, by itself.
- Fresh copies, no buffer kept from one sort to the next, 7 measurements (fewer
  from 5 million keys on, one for the largest sizes), the median kept. Each
  result is checked: its order and the sum of its keys.
- A sort that does not take a type has no column there: rdst on `char`,
  tessera-order and voracious 1.2.2 on the arrays of more than 128 bits.
- voracious 1.2.2 has no time on the zeros of both signs in `f32` and `f64`: its
  result does not pass the check there.

| | Distributions | All sizes | 50 000 - 500 000 | 1 - 30 million | 50 million and more |
|---|---|---|---|---|---|
| `u32` | 49 | **732/19/41**<br>92 / 2 / 5 % | 218/7/20<br>89 / 3 / 8 % | 227/7/11<br>93 / 3 / 4 % | 287/5/10<br>95 / 2 / 3 % |
| `i32` | 59 | **1060/19/33**<br>95 / 2 / 3 % | 317/8/20<br>92 / 2 / 6 % | 330/6/9<br>96 / 2 / 3 % | 413/5/4<br>98 / 1 / 1 % |
| `u64` | 62 | **834/19/15**<br>96 / 2 / 2 % | 294/9/7<br>95 / 3 / 2 % | 298/8/4<br>96 / 3 / 1 % | 242/2/4<br>98 / 1 / 2 % |
| `i64` | 71 | **1095/22/17**<br>97 / 2 / 1 % | 379/13/13<br>94 / 3 / 3 % | 396/7/2<br>98 / 2 / 0 % | 320/2/2<br>99 / 1 / 1 % |
| `f32` | 57 | **1232/17/39**<br>96 / 1 / 3 % | 387/5/8<br>97 / 1 / 2 % | 385/3/12<br>96 / 1 / 3 % | 460/9/19<br>94 / 2 / 4 % |
| `f64` | 68 | **1284/16/16**<br>98 / 1 / 1 % | 460/2/8<br>98 / 0 / 2 % | 456/7/7<br>97 / 1 / 1 % | 368/7/1<br>98 / 2 / 0 % |
| `char` | 32 | **352/6/26**<br>92 / 2 / 7 % | 140/4/16<br>88 / 2 / 10 % | 149/1/10<br>93 / 1 / 6 % | 63/1/0<br>98 / 2 / 0 % |

Arrays of a fixed length:

| | Distributions | All sizes | 50 000 - 500 000 | 1 - 30 million | 50 million and more |
|---|---|---|---|---|---|
| `[u32; 2]` | 17 | **157/11/36**<br>77 / 5 / 18 % | 67/8/10<br>79 / 9 / 12 % | 64/3/18<br>75 / 4 / 21 % | 26/0/8<br>76 / 0 / 24 % |
| `[i32; 2]` | 17 | **170/12/22**<br>83 / 6 / 11 % | 75/4/6<br>88 / 5 / 7 % | 68/4/13<br>80 / 5 / 15 % | 27/4/3<br>79 / 12 / 9 % |
| `[f32; 2]` | 17 | **123/11/70**<br>60 / 5 / 34 % | 63/3/19<br>74 / 4 / 22 % | 45/4/36<br>53 / 5 / 42 % | 15/4/15<br>44 / 12 / 44 % |
| `[u32; 3]` | 17 | **58/3/143**<br>28 / 1 / 70 % | 19/2/64<br>22 / 2 / 75 % | 29/1/55<br>34 / 1 / 65 % | 10/0/24<br>29 / 0 / 71 % |
| `[f32; 3]` | 17 | **84/3/117**<br>41 / 1 / 57 % | 35/1/49<br>41 / 1 / 58 % | 36/2/47<br>42 / 2 / 55 % | 13/0/21<br>38 / 0 / 62 % |
| `[u64; 2]` | 17 | **85/10/109**<br>42 / 5 / 53 % | 26/5/54<br>31 / 6 / 64 % | 40/3/42<br>47 / 4 / 49 % | 19/2/13<br>56 / 6 / 38 % |
| `[i64; 2]` | 17 | **83/10/111**<br>41 / 5 / 54 % | 27/4/54<br>32 / 5 / 64 % | 39/3/43<br>46 / 4 / 51 % | 17/3/14<br>50 / 9 / 41 % |
| `[f64; 2]` | 17 | **156/9/39**<br>76 / 4 / 19 % | 51/4/30<br>60 / 5 / 35 % | 74/4/7<br>87 / 5 / 8 % | 31/1/2<br>91 / 3 / 6 % |
| `[u32; 4]` | 17 | **67/25/112**<br>33 / 12 / 55 % | 21/9/55<br>25 / 11 / 65 % | 34/10/41<br>40 / 12 / 48 % | 12/6/16<br>35 / 18 / 47 % |
| `[i32; 4]` | 17 | **68/20/116**<br>33 / 10 / 57 % | 19/10/56<br>22 / 12 / 66 % | 33/9/43<br>39 / 11 / 51 % | 16/1/17<br>47 / 3 / 50 % |
| `[u16; 8]` | 17 | **110/25/69**<br>54 / 12 / 34 % | 33/14/38<br>39 / 16 / 45 % | 53/8/24<br>62 / 9 / 28 % | 24/3/7<br>71 / 9 / 21 % |
| `[u8; 16]` | 17 | **46/2/156**<br>23 / 1 / 76 % | 18/1/66<br>21 / 1 / 78 % | 19/1/65<br>22 / 1 / 76 % | 9/0/25<br>26 / 0 / 74 % |
| `[u64; 3]` | 17 | **96/92/16**<br>47 / 45 / 8 % | 16/66/3<br>19 / 78 / 4 % | 52/24/9<br>61 / 28 / 11 % | 28/2/4<br>82 / 6 / 12 % |
| `[f64; 3]` | 17 | **109/86/9**<br>53 / 42 / 4 % | 21/63/1<br>25 / 74 / 1 % | 57/21/7<br>67 / 25 / 8 % | 31/2/1<br>91 / 6 / 3 % |
| `[i64; 4]` | 17 | **97/91/16**<br>48 / 45 / 8 % | 17/66/2<br>20 / 78 / 2 % | 55/21/9<br>65 / 25 / 11 % | 25/4/5<br>74 / 12 / 15 % |
| `[f64; 4]` | 17 | **98/92/14**<br>48 / 45 / 7 % | 19/66/0<br>22 / 78 / 0 % | 53/21/11<br>62 / 25 / 13 % | 26/5/3<br>76 / 15 / 9 % |
| `[u8; 32]` | 17 | **86/83/35**<br>42 / 41 / 17 % | 20/61/4<br>24 / 72 / 5 % | 46/20/19<br>54 / 24 / 22 % | 20/2/12<br>59 / 6 / 35 % |

Where it still loses:

- the arrays of 96 and 128 bits (`[u32; 3]`, `[u8; 16]`, `[u64; 2]`...): 53 % of
  their cells, three times out of four to tessera-order;
- the arrays of 64 bits: 21 % of their cells, mostly to tessera-order too;
- the other keys: 3 % of the cells, near 500 000 keys above all (sensor readings
  in `f32`, every value of a range once, tight clusters, `char` nearly sorted).

**With little memory**, `low_memory(true)`: the median of 8 distributions, one
billion keys; the memory is what the sort holds beside the slice at its highest.
To run it: `make bench-mt-low`.

| | `u64`, time per key | `u64`, memory | `u32`, time per key | `u32`, memory |
|---|---|---|---|---|
| voracious, `low_memory(true)` | 1.93 ns | 135 MiB | 1.00 ns | 105 MiB |
| voracious, default | 1.80 ns | 627 MiB | 0.96 ns | 347 MiB |
| tessera-order | 2.58 ns | 340 MiB | 1.21 ns | 126 MiB |
| voracious 1.2.2 | 2.82 ns | 6 MiB | 1.54 ns | 2 MiB |
| rdst, its low memory tuner | 3.73 ns | 2 MiB | 1.65 ns | 2 MiB |
| rayon | 6.87 ns | none | 5.93 ns | none |

The files are in [`resultsbenchs/benchmark_3_0_0/`](resultsbenchs/benchmark_3_0_0/),
one per key type; the bench viewer reads them.

## Results of 2.1.13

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
  `char`), rdst 0.20.14 (`u64`); voracious 1.2.2 is measured too but left out of the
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
