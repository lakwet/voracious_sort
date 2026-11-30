# Sorting 32-bit keys: the benchmark results

*Last updated: 30 November 2026. voracious_radix_sort 2.1.3. Written with Claude (Anthropic's AI model), from the project's development journal.*

This post gives the official benchmark of the `u32` / `i32` sort of 2.1.3
against the standard library and the best other Rust crates, on four
machines, with the `bool` sort, and an honest list of where it still loses.
How the 32-bit chain is built follows the method of the 16-bit one
([Engineering voracious radix sort for 16-bit keys](engineering_16_bits.md)).

---

## 1. What was measured

**The machines.**

| Name here | CPU | Caches (L1d / L2 / L3) | OS |
|---|---|---|---|
| Ryzen | AMD Ryzen 9 3950X (Zen 2, 2019) | 32 KiB / 512 KiB / 16 MiB | Linux |
| Haswell | Intel Core i5-4690K (2014) | 32 KiB / 256 KiB / 6 MiB | Linux |
| Core Ultra | Intel Core Ultra 9 185H (laptop, 2023) | 32 KiB / 2 MiB / 24 MiB | Windows |
| Snapdragon | Qualcomm Snapdragon X Elite X1E80100 (laptop, ARM, 2024) | 96 KiB / 12 MiB / - | Windows |

The Core Ultra ran the generic build only.

**The sorts.** voracious 2.1.3 (`voracious_sort`; the result files were
written by the release candidate and still read "2.1.2" in their header:
the code measured is the code released), and the standard library and the
fastest crates on 32-bit keys in an earlier full benchmark:

| Type | Rivals |
|---|---|
| `u32`, `i32` | `sort_unstable` (std), voracious 1.2.2, glidesort 0.1.2, blazing-radix 0.1.0, turbosort 0.2.2 |
| `bool` | `sort_unstable` and `sort` (std), glidesort 0.1.2, radsort 0.1.1 (voracious 1.2.2 runs the same `bool` sort) |

**The inputs.** 49 distributions per 32-bit type (uniform, few values,
sorted and nearly sorted, saw teeth, normal laws of several widths,
clusters, composite keys, timestamps, bit fields, sparse data, the worst
cases of our own detectors...; see [The data we sort](generators.md)) and
13 for `bool`, at 15 sizes from 500 to 30 million keys: 735 cells per
32-bit type and machine (195 for `bool`).

**The method** (see [How to benchmark a sort](how_to_bench.md)): cold calls,
every sort on the same arrays, the median of 11 repetitions, fresh pages for
every buffer of 128 KiB or more (as in a program that sorts once). Two
builds: generic (`x86-64` baseline, or ARMv8 with NEON), the one a crate
user gets by default; and native (`-C target-cpu=native`: AVX2 and BMI2 on
the x86 machines).

**How a cell is counted.** A sort wins a cell when it is faster by more than
3 % and by more than 2 ns per sort; within 3 %, or within 2 ns, the cell is a
tie (the noise of a run, and the bench viewer's rule). We count won / tied /
lost cells, size by size, never averages over distributions.

---

## 2. The headline

Against the **best** rival of each cell, cells won / tied / lost out of 735:

| Machine | `u32` generic | `i32` generic | `u32` native | `i32` native |
|---|---|---|---|---|
| Ryzen | 587 / 70 / **78** | 594 / 60 / **81** | 612 / 66 / **57** | 609 / 59 / **67** |
| Haswell | 450 / 119 / **166** | 451 / 131 / **153** | 447 / 106 / **182** | 493 / 95 / **147** |
| Core Ultra | 500 / 86 / **149** | 531 / 79 / **125** | - | - |
| Snapdragon | 566 / 69 / **100** | 576 / 47 / **112** | 540 / 88 / **107** | 546 / 71 / **118** |

Over the 10 290 cells, voracious is the fastest on **7 502 (73 %)**, ties
on 1 146 (11 %) and loses 1 642 (16 %). The Ryzen is its best machine (80 %
to 83 % of the cells won, 8 % to 11 % lost); the Haswell, a 2014 core with a
small L2, its worst (61 % to 67 % won).

Against each rival alone, cells lost out of 735 (`u32` / `i32`):

| Rival | Build | Ryzen | Haswell | Core Ultra | Snapdragon |
|---|---|---|---|---|---|
| `sort_unstable` | generic | 4 / 4 | 4 / 5 | 5 / 4 | 5 / 5 |
| | native | 4 / 4 | 8 / 6 | - | 5 / 5 |
| voracious 1.2.2 | generic | 8 / 4 | 10 / 4 | 17 / 7 | 12 / 3 |
| | native | 10 / 5 | 5 / 6 | - | 12 / 4 |
| glidesort | generic | 8 / 7 | 14 / 15 | 7 / 6 | 5 / 5 |
| | native | 6 / 5 | 13 / 20 | - | 5 / 5 |
| blazing-radix | generic | 61 / 69 | 97 / 85 | 114 / 105 | 75 / 96 |
| | native | 39 / 54 | 115 / 96 | - | 87 / 103 |
| turbosort | generic | 1 / 1 | 86 / 70 | 41 / 32 | 19 / 21 |
| | native | 2 / 4 | 63 / 43 | - | 29 / 31 |

blazing-radix is the rival that matters (1 132 of the 1 642 cells lost),
then turbosort on the Intel machines (289 cells, most of them sorted inputs).

---

## 3. Size by size

Cells lost against the best rival by size band (98 cells from 500 to 1 000
keys, 343 from 5 000 to 200 000, 294 from 500 000 to 30 million), small /
middle / large:

| Machine | `u32` generic | `u32` native | `i32` generic | `i32` native |
|---|---|---|---|---|
| Ryzen | 22 / 26 / 30 | 20 / 17 / 20 | 25 / 27 / 29 | 22 / 28 / 17 |
| Haswell | 34 / 99 / 33 | 55 / 75 / 52 | 44 / 82 / 27 | 29 / 68 / 50 |
| Core Ultra | 30 / 70 / 49 | - | 33 / 53 / 39 | - |
| Snapdragon | 29 / 39 / 32 | 28 / 46 / 33 | 24 / 46 / 42 | 27 / 50 / 41 |

The small arrays lose a quarter to a third of their cells everywhere: at 500
and 1 000 keys a sort takes a few microseconds, and blazing-radix and
turbosort have very little to prepare. The middle sizes are the weak band
of the two Intel machines.

What a plain case looks like, uniform `u32` keys, ns per key:

| Size | Machine | voracious generic | blazing-radix generic | turbosort generic | voracious native | blazing-radix native | voracious 1.2.2 | `sort_unstable` |
|---|---|---|---|---|---|---|---|---|
| 500 | Ryzen | 2.91 | 3.72 | 3.08 | 2.85 | 3.57 | 7.91 | 7.94 |
| | Haswell | 3.63 | 5.42 | 3.60 | 3.72 | 5.39 | 9.69 | 9.68 |
| | Core Ultra | 2.70 | 3.55 | 2.49 | - | - | 7.45 | 7.72 |
| | Snapdragon | 2.56 | 2.85 | 5.46 | 2.55 | 2.76 | 5.87 | 5.72 |
| 10 000 | Ryzen | 3.11 | 3.42 | 5.56 | 2.79 | 3.53 | 4.44 | 11.28 |
| | Haswell | 6.29 | 7.53 | 6.00 | 5.68 | 7.93 | 7.53 | 12.88 |
| | Core Ultra | 3.29 | 3.79 | 3.89 | - | - | 4.01 | 9.94 |
| | Snapdragon | 1.84 | 2.09 | 2.73 | 1.81 | 2.00 | 2.74 | 6.94 |
| 1 000 000 | Ryzen | 5.62 | 5.24 | 8.23 | 6.23 | 5.85 | 7.85 | 14.89 |
| | Haswell | 9.74 | 11.51 | 9.76 | 10.02 | 11.38 | 12.89 | 17.70 |
| | Core Ultra | 5.94 | 6.30 | 5.91 | - | - | 7.26 | 14.24 |
| | Snapdragon | 4.05 | 5.33 | 4.36 | 3.49 | 3.99 | 4.71 | 9.32 |
| 30 000 000 | Ryzen | 6.75 | 10.47 | 11.42 | 7.69 | 10.78 | 9.61 | 17.86 |
| | Haswell | 10.14 | 18.35 | 12.44 | 33.43 | 37.36 | 13.73 | 21.36 |
| | Core Ultra | 6.41 | 7.92 | 9.17 | - | - | 7.71 | 17.70 |
| | Snapdragon | 3.74 | 5.30 | 5.92 | 3.59 | 5.43 | 4.62 | 11.22 |

(voracious 1.2.2 and `sort_unstable`: generic build. The native Haswell run
at 30 million keys is 3 times slower for both radix sorts than the generic
one: a fault of that run on that machine, not of a build.)

On random keys voracious leads at most sizes; at a million keys
blazing-radix is 7 % faster on the Ryzen. At 30 million keys voracious
takes 19 % to 45 % less time than blazing-radix. A comparison sort is 2 to 4
times slower from 10 000 keys.

---

## 4. Where voracious wins

By distribution, over the 210 cells each one has (15 sizes, 7 machine and
build pairs, `u32` and `i32`; `Unif 10^9` is `u32` only and `+-10^9` `i32`
only, 105 cells each). The margin is the best rival's time divided by
voracious's, on the cells won: the median of those cells, then the widest.

| Distribution | Won / tied / lost | Margin: median | widest |
|---|---|---|---|
| **Nearly sorted** | | | |
| `Almost Asc` | 206 / 2 / 2 | 10.6x | 47.8x |
| `Almost Desc` | 209 / 0 / 1 | 9.1x | 32.3x |
| `Asc Saw` / `Desc Saw` | 192 / 0 / 18, 190 / 0 / 20 | 4.4x, 4.1x | 8.6x |
| `Asc rnd tail` (sorted, a random tail) | 192 / 12 / 6 | 1.25x | 1.9x |
| **Few values and heavy duplicates** | | | |
| `Few 16`, `Few16 late` | 204 / 5 / 1, 205 / 4 / 1 | 2.6x, 2.7x | 4.2x |
| `Sqrt` (i mod sqrt(n)) | 203 / 5 / 2 | 10.9x | 55x |
| `FakeZipf` | 190 / 5 / 15 | 1.7x | 2.4x |
| `Heavy 4` | 186 / 11 / 13 | 1.4x | 2.0x |
| `Sparse 90%` | 180 / 2 / 28 | 1.5x | 2.1x |
| `Few 4` | 168 / 9 / 33 | 1.2x | 2.1x |
| **Narrow ranges and outliers** | | | |
| `Straddle` | 205 / 3 / 2 | 7.7x | 51x |
| `Int late out` | 197 / 5 / 8 | 2.9x | 4.1x |
| `Normale 8` (normal law, standard deviation 2^8) | 194 / 5 / 11 | 4.3x | 10.6x |
| `Normale 16` | 190 / 12 / 8 | 1.6x | 7.7x |
| `Int 0..n` | 187 / 6 / 17 | 1.5x | 3.3x |
| **Random-looking keys** | | | |
| `Zipf` | 162 / 29 / 19 | 1.2x | 1.5x |
| `Timestamps` | 157 / 14 / 39 | 1.2x | 2.4x |
| `Unif` | 130 / 49 / 31 | 1.1x | 1.4x |

What lies behind the widest margins:

- **The order is checked before sorting.** Nearly sorted inputs are
  repaired or merged (`Almost Asc`: a median margin of 10.6x); a sorted
  array with a few keys appended gets them inserted in place.
- **The chain counts instead of sorting.** Few values, narrow ranges and one
  dominant value are counted and written back value by value: no scatter,
  no buffer.
- **The diverting LSD sizes its passes to the keys.** Its prefix covers the
  bits that vary; varying bits in a few pieces are packed into the digits;
  17 to 22 varying bits take two exact digits; two far packs are cut apart.
- **Large arrays.** At 30 million uniform keys, 19 % to 45 % less time than
  blazing-radix.
- **Against voracious 1.2.2**, 2.1.3 loses 3 to 17 cells per type, machine
  and build out of 735.

---

## 5. Where it is a tie

1 146 cells (11 %) are within 3 % or 2 ns of the best rival: 56 to 101 at
each size, the most at 500 keys (101) and from 500 000 to 5 million keys
(84 to 99). The distributions with the most ties are sorted and constant
inputs (`Desc` 93, `Asc` 77) and random keys (`Normale 30` 60, `Unif` 49):
there every radix sort makes the same passes, or reads the array once and
stops.

---

## 6. Where voracious still loses

**Sorted and constant inputs.** `Equal` (115 cells lost), `Asc` (95) and
`Desc` (73) are the distributions lost most. These cells take 0.01 to 0.3 ns
per key for every sort: one read of the array, a few microseconds at most.
Some rival times read 0.000 ns per key in the files (the resolution of the
files): those cells are counted lost all the same. The gap is largest on the
Core Ultra (`Front` at 80 000 keys: 0.15 against 0.04 ns per key with
blazing-radix; `Asc` 2 to 3 times behind turbosort from 5 000 keys) and in
the native builds of the Haswell and the Snapdragon (`Equal`). We count them
as lost; the work to close them is on the plan of the next release.

**Clusters, composite and bimodal keys.** `Clusters` (94 cells lost, almost
all to blazing-radix, from 500 to 200 000 keys), `Composite` (69, up to
50 000 keys) and `Bimodal` (65, every size): the median loss is 10 % to 21 %,
one cell in ten 33 % to 57 % or more.

**Pipe organ, small ranges, binary data.** `Pipe Organ` (73, two thirds to
glidesort, which merges its two runs), `Int 0..100` (72) and `Binary` (71),
spread over every size: a median loss of 9 % to 17 %, one cell in ten 30 % to
47 % or more.

**The Haswell.** With a 256 KiB L2, the older Intel core loses 147 to 182
cells per type and build, most in the middle sizes (68 to 99 cells from 5 000
to 200 000 keys). Some choices are made for it at run time (the large arrays
of narrow range stay with the plain LSD there), but most of the chain is
tuned on the newer machines.

**Small arrays.** At 500 and 1 000 keys a quarter to a third of the cells
are lost, against blazing-radix and turbosort. A sort there takes 1 to 5
microseconds; the gap is tens to hundreds of nanoseconds.

---

## 7. `bool`

The `bool` sort counts the `true` values and the descents in one vectorised
pass, leaves a sorted array untouched, and otherwise writes the array back in
two fills. It wins every cell against every rival, on every machine and build
(195 / 195 each): the median cell is 20 to 52 times faster than
`sort_unstable`, the closest 3.2 times. voracious 1.2.2 runs the same code;
the two are a tie on most cells, and the cells either way show the noise of
the run on arrays that take a few microseconds.

---

## 8. Check it yourself

The result files are in
[`resultsbenchs/benchmark_2_1_3/`](../resultsbenchs/benchmark_2_1_3/), one
folder per CPU, one file per type and build:
`bench-<cpu>-<type>-<generic|native>-<YYYYMMDDHHMM>.csv` (and the `.txt`
report). Open them in the bench viewer
([voracioussort.fr](https://voracioussort.fr/), or offline
[`bench_viewer/index.html`](../bench_viewer/index.html); no install: drop
a `.csv` on the page) to see every cell.

To run the same benchmark on your machine: `make bench-type T=u32` (and
`i32`, `bool`), or `make bench-night32` for all of them plus `char` (several
hours; see the README). Results from other CPUs are welcome: send us the
files it writes.
