# Testing for a correct sort

*Last updated: 13 December 2026. voracious_radix_sort 2.1.9. Written with Claude (Anthropic's AI model), from the project's development notes.*

A sort has one job: give back the same elements, in order. A fast sort that
is wrong once in a million calls is worse than a slow one. This post
explains how voracious is tested so that you can trust it with your data,
and why the tests look the way they do.

The difficulty is specific to a library like this one. voracious is not one
algorithm. For each key type it is a chain of decisions: is the array
already sorted, does it hold few distinct values, a narrow range, one heavy
value, sorted runs; then one of several engines (sorting networks, merges,
LSD and MSD radix sorts, counting sorts), chosen by the size of the array
and by the size of the CPU's caches. A test that sorts a few random arrays
goes through one or two of these paths. Most of the code would never run.

So the tests are built around one question: **does every path run, on every
type, and give exactly the standard library's answer?**

---

## 1. The reference: the standard library

Almost every check compares voracious with the standard library's sort,
which is well tested and simple to trust:

- **Integers and `char`**: the output must be equal, element for element,
  to `sort_unstable()`.
- **Floats**: the output must be equal, **bit for bit**, to the order of
  `total_cmp`. That order is strict about what a comparison with `<` leaves
  vague: negative NaNs first, then -infinity, the negative numbers, -0.0
  before +0.0, the positive numbers, +infinity, positive NaNs last. Comparing
  bits catches a -0.0 and a +0.0 swapped, which a numerical comparison would
  miss. (Floats have bitten before: until 1.2.2, an array holding a NaN made
  version 1 panic.)
- **Structs sorted by a key, stable sort**: the output must equal the
  standard stable `sort_by` on the key. The records carry their original
  index, so any reordering of two records with equal keys fails the test.
- **Structs sorted by a key, unstable sort**: the keys in order, and the
  same multiset of records (both sides are put in one canonical order before
  the comparison).

On large arrays the tests call rayon's parallel versions of these standard
sorts, which give the same answer sooner. The exceptions are the fuzz
targets and the property tests (section 8): they check that the output is
in order and holds exactly the elements of the input.

Comparing with the full expected output, not only checking that the result
is in order, matters: a sort that loses one element and duplicates another
returns an array "in order".

---

## 2. Every shape of data

The test data come from the same generators as the benchmarks: dozens of
distributions per type (31 for 16-bit keys, more for 64-bit ones). Among
them:

- uniform random keys over the whole domain, or over a few bits;
- sorted, reversed, nearly sorted, sorted with a random tail;
- saw teeth (ascending and descending), pipe organ, runs of every length;
- all keys equal, two values, few values (4, 16), Zipf-like frequencies,
  one value holding 90 % of the keys;
- narrow ranges, ranges that wrap around the end of the domain (values near
  0 and near the maximum), values aligned on a power of two (only the high
  byte varies), clusters, bimodal and normal distributions;
- extreme values: `MIN`, `MAX`, 0, and for floats the special values above.

Each shape is there because it sends the chain to a different detector or
engine. A detector that fires on "few values" has to be tested on few
values, and also on data that almost look like few values and are not (a
few values plus random outliers), because that is where a detector gives up
halfway.

---

## 3. Every size that matters

The choice of path depends on the size of the array, so the sizes are
chosen from the code, not at random:

- **every size up to 70**: the sorting networks and the small merges;
- **every fixed threshold of the chains, minus one, itself, plus one**,
  and powers of two up to 8 million: 61 sizes in all. Three examples:
  - 127-130: where the small-array sorts hand over to the detectors, for
    several key types;
  - 1 099-1 101: below 1 100 keys, the 16-bit chain guesses the shape of
    the array from 18 keys; from 1 100 on, from a spread sample of 64;
  - 65 535-65 537: the byte count keeps its counters on 16 bits up to
    65 535 keys; one key more could overflow them;
- **the sizes of the benchmarks**, from 1 000 to 10 million keys (the
  benchmark per type starts at 500, which is among the thresholds above;
  its largest size, 30 million, is left out of the default tests to keep
  them around half an hour).

An off-by-one at a threshold is the classic bug of a hybrid sort: the code
for "up to N keys" receives N + 1, or a buffer sized for N gets N + 1
writes. Testing each threshold on both sides catches it.

### Thresholds that depend on the machine

Some thresholds are not constants. voracious reads the size of the CPU's
caches at run time and derives from it when an array is "beyond the cache"
(different engines, different counter widths, different merge strategies).
On a test machine with a large cache, those paths would only run on arrays
of hundreds of millions of keys, and the paths of a CPU with a different
cache would never run at all.

One test, `test_v2_cache_thresholds`, sorts every key type around the
thresholds derived from the real cache of the machine that runs it, on the
shapes that reach those engines. Other tests **force the cache size**: a
test-only override sets it, for that test alone, to 16 KiB, which brings
the "beyond the cache" paths down to a few thousand keys, or to 12 or
16 MiB, to reach the paths of CPUs with a large cache. Whatever CPU runs
the tests, the paths of the others run too.

---

## 4. Unit tests: each piece on its own

Above, the public functions are tested as a user calls them. Inside, each
piece of the sort is tested alone, next to its code: about twenty test
modules in the library (engines, detectors, merges, run detection, the
repair of nearly sorted arrays, the 128-bit keys, the struct sorts).

They exist because a chain can hide a broken piece. If a detector gives up
too early, the engine behind it still sorts the array correctly, and the
public tests pass. A unit test calls the detector or the engine directly,
on every shape and size it is meant for, and checks it alone:

- each **engine** on random, sorted, reversed, few-valued and narrow
  inputs, in both key orders where signed keys reuse the unsigned code:
  the networks and small merges, the LSD, MSD and counting sorts, DLSD (an
  LSD radix sort whose digit width varies, from version 1) and the
  rollercoaster (an MSD radix sort that switches to LSD on its buckets);
- each **detector** on the inputs it must catch, and on the near misses it
  must reject without writing anything;
- the **repair of nearly sorted arrays**, which puts the few keys out of
  place back where they belong instead of sorting everything;
- the **merges**, including the SIMD block merges, on runs of every length
  ratio, short and long, equal keys across the runs;
- the **struct sorts**: every record-size class and every key type, stable
  and unstable (a matrix of all combinations).

Each new engine, detector or step comes with its unit tests in the same
change, at every size limit of its own code, and each answer is checked:
a detector must leave the array untouched when it says no. For the 8-bit
sort of 2.1.9, for example, the rank sort of tiny arrays is tested at every
length up to 256 keys, and the byte count at each of its limits (65 535 /
65 536 keys, where its counters widen, among them) on sorted, reversed and
equal arrays, and on one key out of place at the very end.

---

## 5. The public API, as you call it

`tests/correctness` calls the library only through its public API, the
way a user does:

- every method of the `RadixSort` trait, on slices and on `Vec`;
- the free functions: `devour_sort` for integers, `char` and `bool`,
  `ravenous_sort` for floats, `famished_sort_by_key` and
  `famished_sort_unstable_by_key` for structs sorted by a key;
- every primitive type: `bool`, `char`, `u8` to `u128`, `i8` to `i128`,
  `usize`, `isize`, `f32`, `f64`;
- edge sizes: empty, one element, two;
- structs sorted by a key of every type;
- a key type defined by the user (a date compared as year, month, day),
  through the `SortKey` trait.

Two parts get less. The multithread sort (`voracious_mt_sort`) is still the
1.x code and has much lighter tests: a few sizes in the public API tests
and the older tests of version 1. The experimental argsort (feature
`argsort`) is outside the test suite: neither `make test` nor the CI
builds it.

`make test` (`cargo test --release --features voracious_multithread`) runs
the whole suite: these public API tests, the unit tests of section 4 and
the doc examples. A plain `cargo test` runs only the public API tests. The
whole suite takes about 30 minutes on a recent laptop (`QUICK=1 make test`
stops at 100 000 keys). The CI runs it on every pull request and every push
to the main branches, on Linux x86-64, Windows x86-64 and macOS ARM, plus a
build with the minimum supported Rust version.

---

## 6. Random tests: what we did not think of

Chosen shapes and sizes test what we thought of. Random testing is the
opposite approach: instead of writing the cases, a program generates
inputs at random, in huge numbers, and checks each result. It finds the
combinations nobody would write by hand. Two kinds run here: our own
seeded random test, the "fuzzy" test below, and the coverage-guided
fuzzing of section 8, which mutates its inputs to reach new branches.

The fuzzy test (`make test-fuzzy`) builds each array by mixing random
choices: the type, the size (mostly small, where the thresholds are,
sometimes up to two million), the number of significant bits, a pool of few
values or not, then sorted runs, reversed parts, a few swaps and constant
blocks pasted over random places. In one case out of three, it also puts a
few edge values of the type at random places: `MIN`, `MAX`, zeros, and for
floats ±0.0, ±infinity and NaN, which random keys almost never reach. Each
array is sorted by the public API and compared with the standard sort,
again and again, for as long as requested (`FUZZ_SECONDS`, one minute by
default; before a release we let it run ten minutes or more). It is not
part of `make test`, so that the default tests keep a fixed length.

Each case is built from one seed. When a case fails, the test prints its
seed, and `FUZZ_SEED=<seed>` replays that exact case alone.

Random tests have paid off. A randomised unit test, which draws new arrays
at every run, without a seed, found a bug in the narrow-range path of
64-bit keys: an array holding both `i64::MIN` and `i64::MAX` has a span of
2^64, which overflowed a 64-bit integer to 0, and the array came back
unsorted. With the fix came a fixed test, not a random one, that always
builds exactly that kind of array. It failed on the old code (proof that it
really catches the bug) and passes on the fixed one. It stays in the suite:
if a later change ever brings the bug back, it fails at once, without
waiting for a lucky random draw. The edge values of the fuzzy test came
after this bug.

---

## 7. Memory safety: Miri

Radix sorts move data through buffers with raw pointers and unchecked
indexing, for speed. Rust cannot check those parts at compile time; they
are marked `unsafe`, and most blocks of the 2.x code state why they are
correct.

Miri, an interpreter for Rust's intermediate code, runs the program and
checks every memory access: reads of uninitialised memory, writes out of
bounds, invalid pointers, aliasing violations. It is far too slow for large
arrays, so `make test-miri` runs small arrays with the cache forced small,
which makes even the engines meant for huge arrays (rollercoaster, LSD
beyond the cache, DLSD, the merges) run on a few thousand keys, on random,
narrow, few-valued, sorted, reversed, saw and constant inputs.

Miri runs in the CI on every push to the main branches, on macOS ARM (for
the NEON code) and on Linux x86-64 with AVX2 enabled, and we run it again
by hand before a release. The x86 run needs that option. voracious picks
its AVX2 code at run time, when the processor has it; Miri reports no CPU
feature unless it is enabled at compile time, so under Miri the AVX2 code
never ran and only the scalar paths were checked.

That is how a bug stayed hidden in 2.1.3 and 2.1.4. In the SIMD sorting
networks of 32-bit keys (`u32`, `i32`, `char`), a pointer was computed past
the end of the array. Nothing was read or written there, but in Rust an
offset out of the allocation is undefined behaviour in itself, a promise
a future compiler could rely on. The first Miri run on ARM, where the
NEON networks share that code, found it, and 2.1.5 fixed it.

---

## 8. The deep checks

On every push to the main branches, a second, longer set of checks runs on
the CI, on Linux x86-64 and Linux ARM64 (one run per branch at a time: a
newer push waits, and the latest one runs next):

- **mutation testing** (`cargo-mutants`): the lines of `src/` changed since
  the last release are altered one at a time (a `<` becomes `<=`, a `+` a
  `-`, a function body is replaced by a default value, a `match` arm is
  deleted; numeric constants are left alone), and the unit tests, at quick
  sizes, must fail on each altered version. A version they do not catch
  points to a missing test. This one only reports: the missed versions are
  listed for us to review;
- **coverage** (`cargo-llvm-cov`, lines and branches), also a report, so
  that a path no test reaches is seen;
- the tests under **AddressSanitizer** (memory errors in compiled code) and
  **cargo-careful** (the standard library's own checks turned on). They
  fail the run on the tests of the 2.x code; on the 1.x code they only
  report;
- **ThreadSanitizer** (data races), a report for now: the multithread sort
  is still the 1.x code on rayon;
- **fuzz targets** (`cargo-fuzz`), one per key type, which mutate byte
  strings to reach new branches, and **property tests** (`proptest`), which
  build arrays at random; both check that the output is the sorted input.
  When a property test fails, proptest shrinks the array to a minimal case.

---

## 9. Every benchmark checks its output

The benchmarks are not tests, but they sort millions of arrays of every
shape on several machines. Every benchmark checks the output of every sort
against the standard library (at least at the first repetition), and a
wrong result is reported in the output file. The measuring program of
16-bit keys (`ab_u16`) also has a check mode that sorts every size from 33
to 1 099 keys, then one size every 997 keys up to 70 000, on nine shapes,
before it measures anything.

These checks have found real bugs. A benchmark saw version 1 panic on
`f64` timestamps at 100 000 keys: a histogram of `f64` keys skipped its
lowest digit, fixed in 1.2.1 (with a similar histogram bug on `u128` keys).
The same checks flag version 1's mix of -0.0 and +0.0, which only a
bit-for-bit comparison notices.

---

## 10. Knowing which path ran

A test that passes says the output was right, not which code produced it.
A decision trace (a development feature) records the path taken by each
cell of a fixed corpus (type, size, distribution), about 8 800 cells per
cache configuration: a path that never appears is a path no test reaches,
and a refactor must move no cell at all. How we use it is told in
[How to benchmark a sort without fooling yourself](01-how_to_bench.md).

---

## 11. On every machine

The same tests run on the machines we develop on, not only on the CI: an
AMD Zen 2 (x86-64), an Intel Haswell (x86-64, small caches) and a
Snapdragon X Elite (ARM); the benchmarks add an Intel Core Ultra (hybrid
cores) and an Apple M2 (16 KiB pages, 128-byte cache lines). Different
cache sizes send the same array down different paths (hundreds of the
trace's cells differ between these machines), and some code is specific to
an architecture. Before each release, the full tests pass on an ARM machine
and an x86 machine, on top of the CI's Linux, Windows and macOS.

---

## What this means for you

- Every type and every single-thread public function is checked against
  the standard library, on dozens of shapes, at every threshold of the
  code and at sizes up to millions of keys. The multithread sort has
  lighter tests, and the experimental argsort is outside the suite.
- The paths that only run on large arrays or small caches are forced to run
  in the tests.
- Random tests, with a replayable seed, look for what we did not think of.
- Miri checks the memory accesses of the `unsafe` code on every push, on
  ARM and on x86-64 with AVX2.
- On every push to the main branches, sanitizers, fuzzing and property
  tests run on x86-64 and ARM, with mutation testing and coverage as
  reports.
- Every release passes the full tests on x86-64 and ARM.

No test suite proves a program correct. Some bugs are out of reach of any
test size: until 2.1.8, `u16` / `i16` arrays of more than `u32::MAX` keys
(8 GiB) were counted with 32-bit counters, and a value present 2^32 times
or more wrapped its counter. No test sorts 8 GiB of keys; reading the code
found it. If you ever find an array that voracious sorts differently from
the standard library, please open an issue with the array (or the code
that builds it): it will become a test.
