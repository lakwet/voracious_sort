# Sorting `char`: the benchmark results

*Last updated: 2 December 2026. voracious_radix_sort 2.1.4. Written with Claude (Anthropic's AI model), from the project's development journal.*

This post gives the official benchmark of the `char` sort of 2.1.4 against
the standard library and the best other Rust crates, on three machines, and
an honest list of where it still loses. The `char` sort reuses the 32-bit
chain ([Sorting 32-bit keys: the benchmark
results](sorting_32_bits_keys_benchmark_results.md)), adapted to the 21 bits
of a Unicode code point.

---

## 1. What was measured

**The machines.**

| Name here | CPU | Caches (L1d / L2 / L3) | OS |
|---|---|---|---|
| Ryzen | AMD Ryzen 9 3950X (Zen 2, 2019) | 32 KiB / 512 KiB / 16 MiB | Linux |
| Haswell | Intel Core i5-4690K (2014) | 32 KiB / 256 KiB / 6 MiB | Linux |
| Snapdragon | Qualcomm Snapdragon X Elite X1E80100 (laptop, ARM, 2024) | 96 KiB / 12 MiB / - | Windows |

**The sorts.** voracious 2.1.4 (`voracious_sort`; the result files were
written by the release candidate and still read "2.1.3" in their header: the
code measured is the code released), `sort_unstable` (std, Rust 1.100.0),
voracious 1.2.2, glidesort 0.1.2, blazing-radix 0.1.0 (which sorts code
points) and radsort 0.1.1.

**The inputs.** 32 distributions (see [The data we sort](generators.md)):
text (English-like ASCII, French-like Latin, Cyrillic, CJK, emoji, a web
page, CSV digits, hex digests, DNA, yes / no answers, small charsets, sorted
text, ASCII with one emoji late), code points over the whole range (uniform,
all planes, the Basic Multilingual Plane), and the usual shapes on wide code
points (`Wide ...`: sorted with a random tail, pipe organ, runs, jitter,
nearly sorted, heavy hitters, sparse), plus `Equal`, `Plateaus`, `Runs 8`,
`Near sorted`, `Sorted desc` and `Padded 90%`. 15 sizes from 500 to 30
million keys: 480 cells per machine and build.

**The method** (see [How to benchmark a sort](how_to_bench.md)): cold calls,
every sort on the same arrays, the median of 11 repetitions, fresh pages for
every buffer of 128 KiB or more (as in a program that sorts once). Two
builds: generic (`x86-64` baseline, or ARMv8 with NEON), the one a crate
user gets by default, and native (`-C target-cpu=native`).

**How a cell is counted.** A sort wins a cell when it is faster by more than
3 % and by more than 2 ns per sort; within 3 %, or within 2 ns, the cell is a
tie. We count won / tied / lost cells, size by size, never averages over
distributions.

---

## 2. The headline

Against the **best** rival of each cell, cells won / tied / lost out of 480:

| Machine | generic | native |
|---|---|---|
| Ryzen | 446 / 23 / **11** | 446 / 23 / **11** |
| Haswell | 417 / 18 / **45** | 357 / 47 / **76** |
| Snapdragon | 427 / 23 / **30** | 423 / 21 / **36** |

Over the 2 880 cells, voracious is the fastest on **2 516 (87 %)**, ties on
155 (5 %) and loses 209 (7 %).

Against each rival alone, cells lost out of 480 (generic / native):

| Rival | Ryzen | Haswell | Snapdragon |
|---|---|---|---|
| `sort_unstable` | 1 / 1 | 3 / 1 | 3 / 3 |
| voracious 1.2.2 | 1 / 2 | 5 / 4 | 6 / 6 |
| glidesort | 1 / 1 | 4 / 4 | 0 / 0 |
| blazing-radix | 9 / 8 | 24 / 53 | 24 / 29 |
| radsort | 0 / 0 | 38 / 27 | 0 / 0 |

blazing-radix is the rival that matters (116 of the 209 cells lost), then
radsort on the Haswell only (62 cells, wide code points from 1 000 to
10 000 keys).

---

## 3. Size by size

Cells lost against the best rival by size band (64 cells at 500 and 1 000
keys, 224 from 5 000 to 200 000, 192 from 500 000 to 30 million), small /
middle / large:

| Machine | generic | native |
|---|---|---|
| Ryzen | 3 / 3 / 5 | 2 / 4 / 5 |
| Haswell | 13 / 19 / 13 | 13 / 37 / 26 |
| Snapdragon | 8 / 10 / 12 | 9 / 12 / 15 |

Uniform code points (`Unif`), ns per key:

| Size | Machine | voracious generic | blazing-radix generic | radsort | voracious native | blazing-radix native | voracious 1.2.2 | `sort_unstable` |
|---|---|---|---|---|---|---|---|---|
| 500 | Ryzen | 2.81 | 6.91 | 4.22 | 2.84 | 7.95 | 7.38 | 7.37 |
| | Haswell | 3.62 | 5.67 | 4.65 | 3.45 | 5.15 | 9.69 | 9.68 |
| | Snapdragon | 2.52 | 4.28 | 3.12 | 2.44 | 4.07 | 5.41 | 5.40 |
| 10 000 | Ryzen | 2.80 | 2.99 | 4.53 | 2.62 | 3.11 | 4.72 | 9.66 |
| | Haswell | 6.19 | 6.49 | 4.48 | 5.39 | 5.50 | 7.49 | 12.88 |
| | Snapdragon | 1.62 | 2.15 | 2.22 | 1.60 | 2.13 | 2.90 | 6.91 |
| 1 000 000 | Ryzen | 3.61 | 4.61 | 7.41 | 3.34 | 5.28 | 5.34 | 13.20 |
| | Haswell | 6.20 | 9.39 | 7.35 | 6.35 | 8.64 | 9.07 | 17.70 |
| | Snapdragon | 1.84 | 3.30 | 3.14 | 1.83 | 3.33 | 3.44 | 9.32 |
| 30 000 000 | Ryzen | 1.75 | 6.52 | 8.37 | 1.62 | 7.09 | 7.86 | 14.39 |
| | Haswell | 8.05 | 13.23 | 7.73 | 7.76 | 12.37 | 12.41 | 18.54 |
| | Snapdragon | 0.87 | 4.49 | 3.51 | 0.90 | 4.54 | 3.27 | 9.37 |

(radsort, voracious 1.2.2 and `sort_unstable`: generic build.)

Text, generic build, ns per key (voracious / blazing-radix):

| Size | Machine | ASCII text | CJK text | Emoji |
|---|---|---|---|---|
| 10 000 | Ryzen | 0.56 / 0.61 | 3.25 / 4.13 | 1.00 / 4.03 |
| | Haswell | 0.76 / 1.06 | 5.20 / 3.87 | 1.46 / 3.78 |
| | Snapdragon | 0.42 / 0.42 | 2.05 / 2.53 | 0.74 / 1.84 |
| 1 000 000 | Ryzen | 0.44 / 0.54 | 0.78 / 6.02 | 0.52 / 5.75 |
| | Haswell | 0.76 / 1.07 | 1.19 / 5.85 | 1.02 / 5.83 |
| | Snapdragon | 0.35 / 0.39 | 0.62 / 3.49 | 0.35 / 2.73 |
| 30 000 000 | Ryzen | 0.83 / 0.90 | 1.05 / 6.32 | 0.81 / 6.06 |
| | Haswell | 0.98 / 1.30 | 1.32 / 5.88 | 1.28 / 5.87 |
| | Snapdragon | 0.38 / 0.41 | 0.57 / 3.68 | 0.39 / 2.96 |

---

## 4. Where voracious wins

By distribution, over the 90 cells each one has (15 sizes, 6 machine and
build pairs). The margin is the best rival's time divided by voracious's, on
the cells won: the median, then the widest.

| Distribution | Won / tied / lost | Margin: median | widest |
|---|---|---|---|
| `Charset VDe` | 90 / 0 / 0 | 4.1x | 5.4x |
| `Near sorted` | 90 / 0 / 0 | 1.7x | 3.4x |
| `Cyrillic` | 89 / 1 / 0 | 2.6x | 7.6x |
| `Wide pipe organ` | 89 / 1 / 0 | 3.3x | 10.8x |
| `Emoji` | 88 / 0 / 2 | 5.7x | 12.7x |
| `Mixed web` | 88 / 1 / 1 | 2.3x | 5.4x |
| `Late emoji` | 87 / 2 / 1 | 5.6x | 7.8x |
| `ASCII text` | 85 / 4 / 1 | 1.17x | 2.9x |
| `Latin text` | 79 / 7 / 4 | 1.17x | 2.5x |
| `CJK text` | 78 / 1 / 11 | 1.4x | 4.1x |
| `Unif` | 72 / 7 / 11 | 1.5x | 4.4x |

What lies behind the widest margins:

- **Text is counted, not sorted.** A sample that fits one block of 256 code
  points is counted on the low byte, the keys outside the block set aside;
  past 8 of them, a wider table keeps the counts. Text whose code points
  span a narrow range (CJK, emoji) is counted in a table of that range.
- **One value dominating wide keys** is extracted at once; heavy values
  among others go first, the rest is sorted alone.
- **The half buffer.** The LSD radix sort of wide code points keeps in its
  buffer only the high bits of each key, on 16 bits: the low digit is told
  by the bucket the key lies in (idea of Axelle Piot). Half the pages of a
  32-bit buffer, 0.63 to 0.82 of the time from 1 to 4 million keys.
- **The order is checked first**, as in the 32-bit chain: a sorted prefix
  with a descending tail is reversed and merged (`Wide pipe organ`).
- **Large arrays.** At 30 million uniform code points, 0.87 to 1.75 ns per
  key against 4.5 to 6.5 for blazing-radix on the Ryzen and the Snapdragon.

---

## 5. Where it is a tie

155 cells (5 %) are within 3 % or 2 ns of the best rival, 5 to 16 at each
size. The distribution with the most ties is `Equal` (30 cells): one read of
the array for every sort.

---

## 6. Where voracious still loses

**Constant and nearly constant inputs.** `Equal` (27 cells lost),
`Plateaus` (18) and `Yes / No` (9) are the distributions lost most, from 1
to 10 million keys on the Snapdragon (`Equal` 1.25 to 1.42 times slower than
blazing-radix) and at 10 to 30 million keys on the x86 machines (`Plateaus`,
`Yes / No`: 1.15 to 1.48). These arrays take 0.06 to 1.6 ns per key.

**Small arrays.** At 500 keys, `Yes / No`, `Wide heavy 4`, `Plateaus`,
`Padded 90%` on the Snapdragon (up to 1.5 times slower than blazing-radix,
the std sort or voracious 1.2.2) and `Wide sparse` on the x86 machines (1.34
to 1.40, to the std sort): a sort takes under two microseconds there.

**Wide code points on the Haswell.** radsort beats us from 1 000 to 10 000
keys on uniform and wide code points (1.34 to 1.65), and at 10 to 30 million
keys on `Wide rnd runs` (1.78 to 2.06). The Haswell is our lowest priority:
a 2014 core with a small L2.

**Sorted text on the Snapdragon.** A few cells of sorted text (80 000 to
1 million keys) lose to blazing-radix, the worst 2.92 times at 80 000 keys
(native): 0.076 against 0.026 ns per key, 6 microseconds against 2. One read
of the array decides it; the variance of cold calls of a few microseconds is
of the same order.

---

## 7. Check it yourself

The result files are in
[`resultsbenchs/benchmark_2_1_4/`](../resultsbenchs/benchmark_2_1_4/), one
folder per CPU, one file per build:
`bench-<cpu>-char-<generic|native>-<YYYYMMDDHHMM>.csv` (and the `.txt`
report). Open them in the bench viewer
([voracioussort.fr](https://voracioussort.fr/), or offline
[`bench_viewer/index.html`](../bench_viewer/index.html); no install: drop
a `.csv` on the page) to see every cell.

To run the same benchmark on your machine: `make bench-type T=char` (and
`NATIVE=1` for the native build). Results from other CPUs are welcome: send
us the files it writes.
