# The data we sort: the input generators

*Last updated: 13 December 2026. voracious_radix_sort 2.1.9. Written with Claude (Anthropic's AI model), from the project's development notes.*

A sort is only as well tested and as well measured as the arrays it is
given. Uniform random keys are the classic benchmark, and the least
interesting input for voracious: most of its code is there for everything
else. This post explains which arrays the tests and the benchmarks use,
why each family is there, and how they are generated.

All of them live in [`src/generators/`](../src/generators/). The
correctness tests, the decision trace and the benchmarks all draw from
these generators, though not always from the same lists: section 8 says
where they differ.

### A few words first

- **Cell**: one key type, one array size, one distribution (`u32`, 1000
  keys, `Zipf`). Every result table and every trace is a list of cells.
- **Detector**: a cheap test on the input (is it already sorted? does it
  hold few distinct values? a narrow range? one value far more frequent
  than the others?) that, when it fires, sends the array to a sort made
  for that case.
- **Engine**: a sort that does the actual work: an LSD or MSD radix sort,
  a counting sort, a merge of sorted runs.
- **Chain**: for one key type, the detectors in the order they are tried,
  then the choice of an engine by the size of the array and the size of
  the caches.
- **Path**: what the chain did with one array: which detectors gave up,
  which one fired, which engine ran.
- **Decision trace**: the path of every cell, with no timing. A change to
  the chain shows up as the list of cells whose path moved, and only those
  are timed again, old code against new, with a few unchanged cells as a
  control for the noise (the *sentinel bench*).

---

## 1. Why so many

voracious is not one algorithm. For each key type it is a chain of
detectors followed by one of several engines. Each input family is there
for one of four reasons:

- **To reach a path.** A detector for "few distinct values" is only
  exercised by few distinct values. Every detector and engine has at least
  one family that sends the chain to it.
- **To fool a path.** A detector costs time when it fails. The worst case
  is data that look like its case for most of the array and are not: a
  narrow range with one outlier near the end, sixteen values and a
  seventeenth near the end, a sorted array with a random tail. These
  families measure what a detector costs when it gives up late, and test
  that it gives up correctly.
- **To look like real data.** Identifiers, timestamps, aligned addresses,
  sensor values, audio samples, text. A sort tuned only on synthetic
  shapes can be fast on paper and slow on a log file.
- **To compare with others.** The distributions of other sort benchmarks:
  IPS4o (Axtmann et al.) and sort-research-rs, Lukas Bergdoll's benchmark
  suite for ipnsort and driftsort, which also measures glidesort. Our
  numbers can then be read next to theirs.

---

## 2. How many, per type

Each type has its own list, plus one or two lists shared by a family of
types. The counts are those of the code at 2.1.9:

| Types | Own list | Shared lists | Total |
|---|---|---|---|
| `u8`, `i8` | 7 | 20 (narrow) | 27 |
| `u16`, `i16` | 15 | 20 (narrow) | 35 |
| `u32`, `i32` | 26 | 23 (integer) | 49 |
| `u64` | 29 | 23 (integer) + 10 (64-bit) | 62 |
| `i64` | 28 | 23 (integer) + 10 (64-bit) | 61 |
| `u128`, `i128` | 2 | 22 (128-bit) | 24 |
| `f32` | 34 | 14 (float) | 48 |
| `f64` | 39 | 17 (float) | 56 |
| `char` | 5 | 27 (text) | 32 |
| `bool` | 13 | | 13 |

The shared float list gives `f64` three Pareto laws that `f32` already has
in its own list, hence 17 against 14. On `u16` / `i16`, `Binary` appears
in both lists: 35 entries, 34 shapes.

The shared lists were added so that every type of a family is measured on
the same situations; the own lists are older and differ more from type to
type (section 8). Records (structs sorted by a key) take the distributions
of their key type, plus a few of their own (section 6).

**Reading the names.** Most names say what they hold; a few need a key:

- `Normale k` (`Normal k` on 16-bit keys): a normal law whose standard
  deviation is about 2^k (`Normale 20` uses 10^6, `Normale 30` 10^9).
- `Small1`, `Small2`, `Small3` (32-bit keys): 8, 16 and 24 bits of range
  (around 0 on `i32`: ±128, ±64 000, ±2^23). `Small 4` to `Small 7`
  (`u64`): 32, 40, 48 and 56 bits.
- `Asc10pct`: sorted, with its last 10 % of keys random; a final `st`
  (start) puts the random keys first instead; `1pct` and `1pm` stand for
  1 % and 1 per mille.
- `Killer` (`u64`): saw teeth just shorter than the shortest run the run
  detector keeps (n / log2(n) keys, the rule of vergesort), where the
  teeth of `Asc Saw` are just longer.
- `Pipe Organ` on `bool` is false then true: a sorted array. The organ of
  `bool` is `F T F`.

---

## 3. The families

### Random over a range

- **Uniform** over the whole domain (`Unif`), the classic benchmark; on
  floats, over [0, 1).
- **Uniform over a narrower range**: `Unif 10^9` (0 to 10^9 on unsigned
  32-bit and wider keys, about 30 bits used; `+-10^9` on signed keys),
  the `Small` ranges above, `Small` on 16-bit keys (8 bits). A narrow
  range is the case where a radix sort can skip its empty high digits.
- **Range 16** (8- and 16-bit keys): 16 consecutive values from a random
  start.
- **Sensor 3/4** (8- and 16-bit keys): 3/4 of the bits used (12 bits of a
  16-bit key).

### Sorted, or almost

- **Sorted** and **reversed**: `Asc` and `Desc` are 0..n and its reverse;
  `Sorted` and `Sorted desc` (8- and 16-bit keys) are random keys sorted,
  duplicates included.
- **Almost sorted**: a sorted array with log2(n) random swaps (`Almost
  Asc`, `Almost Desc`; sqrt(n) swaps on `i32`), or n / 100 random swaps
  (`Near sorted`).
- **A disturbed end** (64-bit keys): on `u64`, sorted with the first or
  the last 10 % of the keys random (`Asc10pctst`, `Asc10pct` and the two
  descending ones); on `i64`, the last 1 per mille, 1 % or 10 % random,
  ascending or descending.
- **One key out of place**: sorted, except that the last key holds 0 (or
  n / 2), a value that belongs at the front (or in the middle): `Front`,
  `Middle`.
- **Sorted runs**: 8 or 64 independently sorted random sources put end to
  end (`Runs 8`, `Runs 64`), like logs from several machines.
- **Saw teeth** (`Asc Saw`, `Desc Saw`). On 32- and 64-bit keys and on
  floats, a ramp of n / (0.9·log2 n) values repeated, about 0.9·log2(n)
  teeth: 9 teeth of 111 keys at 1000 keys. On 8- and 16-bit keys the
  generator is just i written as a `u8` or `u16`: the teeth come from
  wrapping at 256 or 65 536, so a `u16` array of up to 65 536 keys (a `u8`
  array of up to 256) is a plain sorted or reversed array.
- **Killers** (`Asc Killer`, `Desc Killer`, `u64`): the same ramps with
  about 1.1·log2(n) teeth (see the names above).
- **Pipe organ**: an ascending half, then a descending half (on 32- and
  64-bit keys 0..n/2 and back down, so each value twice).

### Few distinct values

- **All equal** (`Equal`).
- **Two values** (`Binary`): 0 and 1 on 32- and 64-bit keys, two random
  values on 8- and 16-bit keys.
- **16 small values** (`Alt16`): on `u32` / `u64`, 0 to 15 at random; on
  `i32` / `i64` the values do alternate, 0 to 15 at even positions, -15 to
  0 at odd ones.
- **4** or **16** random values (`Few 4`, `Few 16`); on 16-bit keys also
  256 and 4096 random values spread over the domain (`Spread 256`,
  `Spread 4k`).
- **Sqrt**: sqrt(n) random values, each repeated sqrt(n) times, in blocks
  (not shuffled: a staircase of plateaus).
- **Zipf**: frequencies in 1 / rank (the most common value twice as
  frequent as the second, three times as the third...), over min(n, domain)
  random values.
- **FakeZipf**: n / 2 copies of one value, n / 4 of another, and so on,
  shuffled: about log2(n) distinct values with geometric frequencies.
- **Heavy hitters**: 60 % of the keys among 4 values, the rest random
  (`Heavy 4`); **sparse data**: 90 % zeros, 10 % random (`Sparse 90%`).
- **Composite keys**: the high half among 64 values (a tenant, a
  category), the low half random.

A worked example, at 1000 keys. `Sqrt` holds 31 values in 31 blocks of 31
keys, and the last 39 keys repeat the last value. `FakeZipf` holds 8
values, with 500, 250, 125, 62, 31, 15, 7 and 10 copies (the last value
also fills the 7 places the halving leaves over), all shuffled.

### Shapes of real data

- **Identifiers**: a shuffled 0..n (`Int 0..n`); **counters, ages,
  ratings**: 0 to 100 (`Int 0..100`).
- **Timestamps**: a large common prefix (an epoch: 1.7·10^9 seconds on
  32-bit keys, 1.7·10^18 nanoseconds on 64-bit keys), 16 more per key and
  a jitter of up to 255, so that a key can land before its neighbours, as
  events logged slightly out of order.
- **Aligned addresses**: random multiples of 2^16 (`Aligned 2^16`; on 8-
  and 16-bit keys, the low half of the bits zero); **common prefix**: a
  fixed random prefix and 20 random low bits (`Prefix 20b`).
- **Clusters**: keys close to a few random centres, shuffled: n / 200
  centres on 32- and 64-bit keys (each key within 2^10 of its centre) and
  on floats (a relative noise of 10^-5 on `f32`, 10^-9 on `f64`); 16
  centres, each key within 8, on 8- and 16-bit keys. The top bits name the
  cluster.
- **Bimodal**: one key near the bottom, the next near the top, and so on.
  On 32- and 64-bit keys, within 2^20 of 0 and of the maximum, so on
  signed keys the two modes are 0 and the maximum, with no negative key;
  on 8- and 16-bit keys, within 16 of the minimum and of the maximum.
- **Straddle**: 2^(bits/4 + 2) values around 2^(bits/2), for example 1024
  values around 65 536 on 32-bit keys: a narrow range that crosses the
  boundary between the low and the high half of the key.
- **Normal laws** (`Normale 8` to `Normale 63`): |N(0, sd)| on unsigned
  keys, N(0, sd) with both signs on signed and float keys. On `u8` / `i8`,
  `Normale 10` (sd 1024) is far wider than the type and the conversion
  saturates: about 90 % of the keys sit on the two end values (0 and 255,
  or -128 and 127). On 8- and 16-bit keys, `Gaussian` is a normal law
  around the middle of the domain, with a standard deviation of 1/32 of
  it (audio samples, pixels).
- **Depth map** (`u16`): a smooth walk between 500 and 8000 millimetres
  along 640-pixel rows, with patches of invalid pixels (0).

### Worst cases of the detectors

- **Late outlier**: a narrow range, and one wide value at 95 % of the
  array (`Int late out`, `Late outl.`).
- **Late extra value**: 16 distinct values, and a 17th at 95 %
  (`Few16 late`).
- **Random tail**: sorted for 90 %, then random (`Asc rnd tail`, `Sort rnd
  tl`).

Each one makes a detector work through most of the array before it has to
give up and hand over to another path.

The measuring examples (`bench-vora/examples/`, outside the official
benchmark) add inputs built against the detectors that decide from a
sample: arrays that look like a few-values case exactly where the sample
reads, and are random everywhere else.

### Other benchmarks

- **Binary** keys (0 and 1): the `random_d2` pattern of sort-research-rs.
- **Exponential**, inspired by the one of IPS4o: a bit position j drawn
  uniformly over the width of the key (top bit left out), then a value
  uniformly inside [2^j, 2^(j+1)), so that every power-of-two band gets as
  many keys. IPS4o's version caps the exponent at log2(n) and hashes the
  values; ours does neither.
- **RootDup** (i mod sqrt(n)), **TwoDup** ((i^2 + n/2) mod n) and
  **EightDup** ((i^8 + n/2) mod n).

IPS4o's benchmark uses Exponential and the three Dup shapes, taken from
Shun et al. (Exponential) and from Edelkamp & Weiss (the Dup shapes).

### Shapes of one type

Some lists hold shapes that only make sense for their key type:

| Name | What it holds | Stands for | Types |
|---|---|---|---|
| `Range 2^16` to `Range 2^48` | uniform below 2^16, 2^24, 2^40, 2^48 | counters, sizes, offsets stored as 64-bit | `u64`, `i64` |
| `Snowflake` | (ms << 22) \| (worker << 12) \| sequence, 4 ids per ms, shuffled in blocks of 64 | ids arriving nearly in order | `u64`, `i64` |
| `F64 bits` | the bits of positive `f64` values in [0, 1000) | floats sorted as integers | `u64`, `i64` |
| `Mult 8` | multiples of 8 below 2^43 | byte offsets of 8-byte records | `u64`, `i64` |
| `Fields 64` | 12 bits at bit 52, 20 at bit 20, 10 at bit 0, zeros between | packed bit fields | `u64`, `i64` |
| `Pointers` | 16-byte aligned, in a 36-bit range above a fixed base | heap addresses | `u64`, `i64` |
| `Micros` | 36 random bits above a 2025 epoch in microseconds | timestamps | `u64`, `i64` |
| `Unif bits` | random bit patterns, every sign and exponent (NaN patterns made finite) | every bit varies | `f32`, `f64` |
| `Unif +-` | uniform in [-1, 1) | half the keys negative | `f32`, `f64` |
| `Inf subn` | 5 % ±infinity, 5 % subnormals, the rest within ±10^6 | edge values among ordinary ones | `f32`, `f64` |
| `Small 10^9`, `Small 10^6` | uniform within ±10^9, ±10^6, or one sign only (`Small+`, `Small-`) | bounded measures | `f64` |
| `Text bytes` | the bytes of an English sentence (about 30 values, skewed) | text as bytes | 8-, 16-bit |
| `Plateaus` | runs of 1 to 64 equal random values | image rows, run-length data | 8-, 16-bit |
| `Audio 8` | 40 % within 2 of the middle, the rest Laplacian of scale 16 | 8-bit audio (a narrow range on 16-bit keys) | 8-, 16-bit |
| `Audio` | 40 % within 15 of 0, the rest Laplacian of scale 1000 | 16-bit PCM audio | `i16` |
| `DNA ACGT`, `Yes / No`, `Hex digest` | 4 letters; Y or N (70 % Y); 16 hex digits | tiny alphabets | `char` |
| `BMP`, `All planes` | uniform over the Basic Multilingual Plane, over every code point | the whole domain | `char` |
| `Padded 90%` | 90 % spaces, the rest text | padded columns | `char` |
| `Plateaus` | runs of 16 to 256 equal characters | | `char` |
| `Sorted desc`, `Near sorted`, `Runs 8` | text reversed, nearly sorted, in 8 sorted chunks | | `char` |
| `Wide ...` | runs, near sorted, sorted tail, pipe organ, jitter, heavy 4, sparse, over every code point | the order shapes on the full range | `char` |
| `Charset`, `Charset Den`, `Charset VDe` | 62 letters and digits; the same plus one far value (U+0DB4); plus the 11 highest code points | a small alphabet with outliers | `char` |

---

## 4. Floats

Floats take the integer shapes that make sense for them (uniform, sorted,
saw teeth, normal laws, Zipf, few values, sparse, runs, clusters, the
detector worst cases) and add their own:

- **Integers stored as floats**: 0 to 100, a shuffled 0..n; a
  **power-of-two grid** (multiples of 0.25 in [-32, 32)) and a **decimal
  grid** (prices in cents, not exactly representable in binary).
- **Heavy tails**: Pareto laws of shape 0.75, 1, 1.5 and 2 (sizes, prices,
  populations).
- **Timestamps**: Unix seconds (1.7·10^9) with a fraction, 0.01 s more per
  key and up to 0.05 s of jitter. On `f32` the gap between two neighbouring
  floats at 1.7·10^9 is 128 seconds, so an array of up to about ten
  thousand keys holds one or two distinct values, and 10 million keys
  about 800: on `f32` this is a few-values case more than a timestamp one.
- **Values at both ends** (alternately near -10^6 and near +10^6);
  **magnitudes** spread over 20 decades (10^-10 to 10^10, both signs);
  **sensor readings** (20 ± 5 at a 0.01 resolution).
- **Signed zeros**: 90 % of -0.0 and +0.0, 10 % random.
- **Missing values**: 5 % of NaNs of both signs (`NaN 5%`).
- **Half precision converted up**: `f16` and `bf16` values stored as
  `f32` / `f64` (`F16 up`, `BF16 up`): few mantissa bits.
- **Sorted across zero**: both signs, in the float order, ascending or
  descending (`Asc +-`, `Desc +-`). No float generator crossed zero sorted
  before 2.1.9, which hid a weakness: the presorted checks read the raw
  bits as signed integers, which reverses the order of the negatives, so
  they recognised neither order. Once the shape existed, the fix took
  `f32` at 1000 keys from 4.5 to 0.18 ns per key.

The correctness tests also use the special values: NaNs of both signs,
infinities, signed zeros. The expected order is that of `total_cmp`,
compared bit for bit (see [Testing for a correct sort](02-testing_for_a_correct_sort.md)).

---

## 5. Text, flags and 128-bit keys

- **`char`**: uniform over the code points, all equal, small charsets, and
  real text: English-like ASCII (letters weighted by frequency, spaces and
  punctuation), French-like text (about 4 % accented letters), Cyrillic,
  CJK (3000 ideographs with Zipf-like frequencies), emoji, a web page
  (85 % ASCII, 10 % accented Latin, 3 % CJK, 2 % emoji), the digits and
  separators of a CSV file, sorted text, ASCII with one emoji late; and
  the shapes of the table above.
- **`bool`**: random, alternating, all true, all false, sorted (`Pipe
  Organ`) and reversed (`Pipe Rev`), 1 % or 99 % true, 16 true at random
  positions, nearly sorted, a random tail, runs of 1 to 1000 equal values,
  false then true then false (`F T F`).
- **`u128` / `i128`**: UUIDs (v4 random, v7 time-ordered, v7 sorted),
  nanosecond timestamps, values on 32 or 64 bits, fixed-point numbers,
  composite keys, IPv6 addresses, and the common shapes (clusters,
  bimodal, sorted, runs, few values, heavy hitters, sparse, Zipf).

---

## 6. Records

Structs sorted by a key are generated from the keys: the key generators of
the type (its own list and its shared narrow, integer, text or 128-bit
list, but neither the float extras nor the 64-bit shapes), then each key
wrapped in a record of 8 to 128 bytes, the key first or last. The first
word of the payload is the record's original index, so a stable sort that
swaps two equal keys is caught. A record holding a `String` (not `Copy`)
and a composite key from two fields are there too.

The correctness tests of the records add a set of their own, built for
stability: many equal keys in every shape the sort treats apart. Keys at
the limit of the few-keys counting and just above it, ascending keys in
runs of 8 equal ones, descending keys that are not strictly descending
(they must not be reversed: equal keys would change order), teeth and pipe
organs with duplicates, sorted runs with many ties between them, one key
holding 60 % of the records. They are not benchmarked.

---

## 7. How they are generated

- **Seeded per cell.** In the decision trace and the sentinel bench, each
  cell draws from a seed computed from its name, in a one-thread pool: the
  same keys at every run, on every machine. Without that, about 2 % of the
  cells changed path from one run to the next, because some inputs sit on
  a decision boundary. The correctness tests and the benchmarks use fresh
  random inputs, to see more of them.
- **In parallel, then copied.** The generators fill large arrays on all
  cores. The first write from another core then has to fetch each cache
  line, which would make the first pass of the sort look slow; the
  benchmarks sort a copy made by the measuring thread (see
  [How to benchmark a sort](01-how_to_bench.md)).
- **Fresh arrays, in two ways.** The *cold* measure, the default of `make
  bench-type`, generates the arrays of a cell once (12 million keys in
  all, so 12 000 arrays at 1000 keys); each repetition then sorts each of
  them once, on a fresh copy made just before the sort, outside the timer.
  The *warm* measure draws a new batch of arrays for each repetition, and
  each sort sorts its own copy of the batch, one array after the other.
  Either way every sort sees the same arrays, and far too many keys for a
  branch predictor to learn them.
- **Every size.** The same distribution changes nature with the size:
  Sqrt has 31 values at 1000 keys and 3162 at 10 million; on 16-bit keys,
  uniform data are mostly distinct at 1000 keys and mostly duplicates at a
  million. The correctness tests run each distribution at every length
  from 0 to 70, around each threshold of the chains and at the benchmark
  sizes; the benchmark of one type goes from 500 keys (32 on 8-bit keys)
  to 30 million.

---

## 8. Limits

- **The lists are not the same for all types.** The shared lists bring the
  types of a family close, but the own lists are older. `u32` and `i32`
  now have the same 26 names, with different details (the almost sorted
  arrays of `i32` take sqrt(n) swaps, not log2(n)). `u64` has `Small 4` to
  `Small 7`, the Killers and the 10 % disturbed arrays at either end;
  `i64` has none of these, but has the 1 per mille, 1 % and 10 % disturbed
  arrays (last keys only) and more normal laws. A few entries of the older
  lists are switched off in the code.
- **Not every list reaches every tool.** The ten 64-bit shapes are in the
  official `u64` / `i64` benchmark and in the correctness tests, but not in
  the cells of the decision trace. The shared float shapes are in the
  benchmark and in the trace, but the correctness tests of `f32` / `f64`
  use the own lists only (the benchmark still checks that every result is
  sorted). Records skip both, as said above. A list of 128-bit keys built
  from the 64-bit shapes is written but not used yet.
- **Some generators do not do what their name says.** `Normale 10` on
  `u8` / `i8` is mostly two values; `Timestamps` on `f32` is a few-values
  case; `Audio 8` on 16-bit keys is a narrow range; `Alt16` does not
  alternate on unsigned keys. On `i32`, `Timestamps` passes `i32::MAX`
  after about 28 million keys and wraps: at 30 and 100 million keys it is
  an ascending ramp that restarts once from the negative end.
- **Synthetic data.** These shapes are our best guess at real data. If
  your data have a shape that is not here, and voracious is slow on it,
  please open an issue: it will become a generator.

---

## 9. Next

The generators were written type by type, as each sort was reworked. The
next step is a single description of every family, generated for every
type, so that a new shape is added once for all of them.
