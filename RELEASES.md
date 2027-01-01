# Version **3.0.2** (unreleased)

The sort on one thread again, where 3.0.1 was still slow. Nothing changes in
the API, nor in the order of the results.

- **64-bit keys from 20 000 to about 200 000**: the first time that a program
  writes to new memory, the system has to prepare it, which cost more than
  the sort. The sort now asks a few pages of its buffer whether they are new,
  and takes an engine that needs little memory when they are.
- **Small arrays of 64-bit keys**: those within a narrow range are counted at
  once, from 129 keys.
- **Long runs of the same key** are found from 1000 keys, 2000 before.
- **Arrays in order, in reverse order or all equal**: read with AVX2 on
  x86-64, from 1000 to 3000 keys.
- **32-bit keys on ARM64**: arrays of about 400 to 500 keys no longer go
  through the old networks; on a system with large memory pages (Apple), the
  large arrays take the engine of 3.0.1.
- **Keys of many values, each seen once or so**: counters of one byte more
  often, which take four times less memory.
- On systems where a program may have no clock, nothing asks for the time.

# Version **3.0.1** (2027-01-01)

The sort on one thread, faster, above all on small arrays. Nothing changes in
the API, nor in the order of the results.

- **Small arrays** (up to about 1000 keys of 32 bits; of 64 bits, 256 with
  AVX2 and 168 with NEON) are sorted by comparison networks in SIMD registers,
  merged: AVX2 on x86-64, NEON on ARM64. Arrays of 64-bit keys too, which had
  none before. Those of `u16` and `i16`, from 33 to about 250 keys, by the
  same networks.
- **A new engine for the large arrays**: the keys are cut into buckets that
  fit the cache without being counted first, and without a second array; each
  bucket is then sorted on its way back. It replaces the rollercoaster for
  64-bit keys, and takes the 32-bit integers that do not fit the largest
  cache. It asks for a few MiB beside the slice, 4 to 7 up to 20 million keys:
  more than before for 64-bit keys, far less for 32-bit integers on ARM64.
- **Keys of many values, each seen once or a few times** (identifiers,
  permutations, `char`): counted from one key a value, with counters of one
  byte and no question asked for each value.
- **64-bit keys from 2000 to 200 000**: two digits as wide as the number of
  keys asks for, instead of three narrower ones.
- **Keys of many orders of magnitude**: cut by their magnitude.
- **Permutations and grids in sizes of a power of two**, whose digits wrote to
  places that evict each other from the cache, no longer cost more than
  random keys on large arrays.

# Version **3.0.0** (2027-01-01)

A new multithread sort and a new way to call every sort: options first,
then `sort()`. **Breaking change**: the methods of 1.x and 2.x are removed
(what to call instead is below). The minimum Rust version becomes 1.89.

- **The trait `Voracious`**, implemented for slices (`Vec` and arrays too),
  with three methods: `voracious()`, the sort on the calling thread,
  `voracious_mt()`, the sort on several threads (feature `multithread`), and
  `voracious_arg()`, the order of the elements without moving them (feature
  `argsort`). The first two return a sort to set up, started by `sort()` or
  `sort_by_key(key)`:
  - `voracious()`: `stable()` (equal keys keep their order, for the sorts by
    key), `in_place()` (no buffer);
  - `voracious_mt()`: `threads(n)` (default: one per physical core),
    `with_pool(&pool)` (a rayon pool of yours), `low_memory(true)` (little
    memory beside the slice: under 1 % of a large one).
  - `voracious_arg()`, experimental: `sort()` returns the indices; slices of
    `[u8; 16]` for now.
- **Arrays of arrays**: `sort()` takes slices of arrays of a fixed length of
  `u8`, `u16`, `u32`, `u64`, `usize`, `i32`, `i64`, `isize`, `f32` or `f64`
  (`[u64; 2]`, `[i32; 4]`, `[f64; 3]`...), in dictionary order, each element in
  its type's order. On the calling thread, those of more than 128 bits go to
  the standard library's sort.
- **In development**, said so in the documentation: their results are
  right, their speed and their defaults may change from one release to the
  next.
  - `voracious().in_place()`: for now the standard library's unstable sort,
    slower than the default on most inputs. With `stable()` it does not
    compile: it is not stable.
  - `voracious_mt()` as a whole, and above all `voracious_mt().sort_by_key`:
    right, not yet as fast as it will be.
- **Removed**: the trait `RadixSort` and its methods, and the functions of 2.x
  that did the same.

  | Method or function | Call instead |
  |---|---|
  | `voracious_sort()` | `voracious().sort()` |
  | `voracious_stable_sort()` | `voracious().sort()` |
  | `voracious_sort_by_key(key)` | `voracious().stable().sort_by_key(key)` |
  | `voracious_sort_unstable_by_key(key)` | `voracious().sort_by_key(key)` |
  | `voracious_mt_sort(threads)` | `voracious_mt().threads(threads).low_memory(true).sort()` |
  | `devour_sort(&mut v)`, `ravenous_sort(&mut v)` | `v.voracious().sort()` |
  | `famished_sort_by_key(&mut v, key)` | `v.voracious().stable().sort_by_key(key)` |
  | `famished_sort_unstable_by_key(&mut v, key)` | `v.voracious().sort_by_key(key)` |
  | `voracious_argsort(bytes)` | `v.voracious_arg().sort()`, on a slice of `[u8; 16]` |

  The multithread sort that `voracious_mt_sort` ran worked in place: with
  `low_memory(true)` the new one takes little memory beside the slice (under
  1 % of a large one); without it, it is faster on many slices.
- **Cargo features by use.** `multithread` (`voracious_multithread` still
  works, as another name for it) has `voracious_mt()` for the integers of 32
  and 64 bits, `char`, `f32`, `f64`, the arrays of a fixed length and the
  sorts by key; `multithread_small` adds `bool` and the integers of 8 and 16
  bits, `multithread_128` adds `u128` and `i128`, `multithread_all` both.
- **A new multithread sort.** A radix sort on 8-bit digits whose buckets
  are chains of slots of the slice itself, put back in order at the end;
  the buckets too large for a thread's caches are split again by all the
  threads, the others sorted one per thread. In front of it, the checks of
  the single-thread sorts that pay on several threads: sorted and reversed
  slices, long sorted runs, nearly sorted slices, plateaus, few values,
  dense values counted, keys far apart. It replaces the multithread sort of
  1.x.
  - Types of `sort()`: those of `voracious().sort()`, the arrays of a fixed
    length included.
  - Threads: the calling thread and threads of the rayon pool it is called
    in (or of the pool given); it never starts a thread. The calling
    thread alone sorts the slices of fewer than 65 536 keys of 32 or 64 bits
    (262 144 of `f32` on Intel processors with cores of two kinds), those
    under 1 MiB of other keys, and elements of more than 64 bytes.
  - Memory beside the slice, for the time of the call: with
    `low_memory(true)` 8 to 20 MiB per thread and 0.6 % of the slice (0.5 GB
    for 80 GB of `u64` on 16 threads), and the keys set aside when a few are out
    of place or far from the others (about 1/8 of the slice); by default a share of the slice that
    depends on the number of threads (about 5 % on 8 threads and 9 % on 16 for
    4 to 8 GB of evenly spread keys, more of a smaller slice, less of a larger
    one). Neither mode is a sort in place.
  - Stack: plan for 512 KiB per thread, the pool's included (128 KiB is not
    enough). A thread goes down a bounded number of levels of the keys,
    whatever they are.
  - `sort_by_key(key)`: any element by a key (equal keys keep their order with
    `stable()` only); beside the slice, 8 or
    16 bytes per element and by default a room as large as the slice (with
    `low_memory(true)`, 8 more bytes per element instead). The key function
    is called from several threads.
  - Arrays of a fixed length: by digits, or by comparing where that is faster
    (up to a million arrays of more than 8 or 16 bytes, by processor, and
    those that mostly start alike).
- **32-bit keys on one thread, on x86-64 with AVX2** (`u32`, `i32`, `f32`, and
  the wider keys that 32 bits hold): what the checks leave in disorder is
  sorted by a quicksort that partitions whole SIMD registers, in place,
  instead of a radix sort; the
  radix sort keeps the slices of 2000 to 32 000 keys that 22 bits tell apart.
  Over all shapes from 500 to 10 million keys, 9 to 12 % less time on average;
  on random keys, about a quarter less from 100 000 keys to 10 million.
- **Small slices of 32-bit keys on one thread, on ARM** (`u32`, `i32`, `f32`,
  and `char` from 80 keys): 33 to 128 keys are sorted by networks that work on
  whole NEON registers. From 40 keys on, 53 to 76 % of the time of 2.1.13 on
  a Snapdragon X. The sample that a radix sort of fewer than 4096 keys looks
  at first is sorted the same way.
- **Few values and short ranges on one thread** (32-bit keys): four values at
  most are counted a whole register at a time; a counted range that holds two
  keys per value or fewer is written back without a test per value.
- **Small slices of arrays of a fixed length**: arrays of 4 or 8 bytes are
  sorted as integers from 24 of them on, 40 to 90 % of the time when they were
  compared; those of 9 to 16 bytes are compared up to 256 of them, 50 to 90 %
  of the time. Slower, up to 1.7 times on one processor: `[u32; 4]` of few
  values, 64 of them or about 200.
- **A narrow range with a few keys far outside** (from 4096 keys): the range
  is confirmed on 128 to 1024 more keys before anything moves. A slice whose
  first look misled the check no longer pays for a split that gives nothing.
- **The 1.x code is removed** from the crate (the single-thread sorts of
  1.x were no longer reachable since 2.0; its multithread sort is the one
  replaced here). Version 1.2.2 stays on crates.io.
- **32-bit targets**, the multithread sort: keys of 64 bits far from the
  window of values being counted are no longer taken for one of its values
  (their place was narrowed to 32 bits before it was compared); the square
  of a slice's length is computed in 64 bits.
- Benchmarks: the multithread sort on an Apple M2, one file per key type, in
  `resultsbenchs/benchmark_3_0_0/`, summed up in `BENCHMARKS.md`.
- **Minimum Rust version: 1.89** (it was 1.88).
- Tests: the multithread sort on stacks of 512 KiB and 1 MiB with keys of
  8 to 64 bytes built to make it go as deep as it can, elements of 8 KiB,
  every option of the new API; the 32-bit job of the CI now runs the
  multithread engine with overflow checks.

# Version **2.1.13** (December 22<sup>nd</sup> 2026)

A performance release for the primitive types (all but 128-bit keys), above
all the 64-bit integers and `f64`. No API change. New benchmark results for
every primitive type but `bool` and the 128-bit keys (generic build, cold,
fresh pages): Ryzen 9 3950X, Core Ultra 9 185H, Snapdragon X, Apple M2.

- **`f64` on its raw bits.** The floats go through the 64-bit integer chain
  on their bits read as `i64` (no encoding pass): the non-negative keys are
  already in the float order there, the negative block is reversed after
  (on ARM with 4 KiB pages, from 2^17 keys, the bits under the sign are
  flipped on the negatives instead, before and after the chain). The
  rollercoaster of `f64` takes digits up to 18 bits (the sign and exponent
  gather the keys on a few top values).
- **`f64` float steps, as `f32`.** Right after the order checks: signed
  zeros of both signs set aside below 4096 keys; integer-valued keys and
  power-of-two grids counted; from 2^16 keys, keys of both signs split by
  sign when each side spans at most 16 bits; few values among 150 to 3000
  keys (2048 on ARM; the small sort declines the arrays whose sample repeats
  keys).
- **64-bit keys with constant bits inside** (identifiers such as Snowflake
  ids, bit fields): the digits are placed on the varying bits only, the
  keys read as they are; the highest constant run squeezed out when that
  saves a pass. Keys over many orders of magnitude are sorted by magnitude
  first. Two digits of 9 to 12 bits get their width as a constant in the
  hot loops.
- **64-bit small and mid-size arrays:** a short span counted from the
  stack; few values (at most 4) counted by comparisons, on x86 too (SSE2);
  the separate small sort hands its repeated-key and long-prefix arrays to
  the standard sort where that is faster; the nearly sorted repair only
  when the probes show a clear direction; the sorted head and tail merged
  without an allocation.
- **The decoded finish** (keys up to 64 bits, `f32` and `f64` included):
  an inexact prefix's last pass writes the keys decoded, the finish compares
  them encoded (no decoding pass after it); 128-bit keys keep the decoding
  pass.
- **Merges from fresh pages:** the balanced merge of two runs and the run
  merges of 64-bit keys use the gap merge / k-way merge from 128 KiB of keys
  (half a buffer instead of a whole one).
- **Older Intel cores** (L2 under 512 KiB: Haswell to Comet Lake): 8-bit
  counts by byte loads, 16-bit domain counts by one load per key.
- **Floats ordered across zero** (`f32`, `f64`): read as integers, the raw
  bits of the negatives run backwards, so a series of both signs sorted but
  for a few keys, a pipe organ or saw teeth looked unordered to the integer
  chain. Before the chain, when the first key is negative, the prefix
  ascending in the floats' order is read (it stops at the first break): from
  half the array, its tail is sorted and merged in that order (sorted but
  the last key, a median appended, a pipe organ, a sorted series with a
  random tail). In the float steps, beyond 8192 keys with a negative end, a
  sample of 64 keys tells nearly ordered arrays of both signs apart (a few
  keys swapped, few saw teeth): their negatives are flipped below the sign,
  the chain's repair and runs take them, and the keys are flipped back.
  Negatives only, sorted, are recognised at once. The `f64` official
  benches were run before this change: the decision trace shows none of
  their cells takes another path.
- **8- and 16-bit integers, a sorted series with a short tail** (`u8`,
  `i8`, `u16`, `i16`): up to 16 keys after a sorted prefix (one key
  appended, as a median or the smallest) are sorted and inserted, instead
  of a count of every key.
- **New benchmark distributions of both signs**: for the floats (Front,
  Middle, Almost, Almost desc, Organ, Saw, Asc tail +-, negatives sorted, a
  tight bimodal) and the signed integers (the same, plus Asc / Desc +-, keys
  over the whole domain).
- **CI:** ThreadSanitizer on ARM64 runs (no address space randomisation),
  reports inside rayon's work-stealing deque suppressed.
- **Credits:** the credits of ideas reviewed: standard techniques no longer
  credited, earlier origins credited (galloping, SIMD sorting networks, the
  benchmark distributions), README "Credits" and "References" updated.
- The benchmark results of 2.1.13 are the new reference:
  `resultsbenchs/benchmark_2_1_13/`, summed up in the README.

# Version **2.1.12** (December 16<sup>th</sup> 2026)

A release of tests and of work on the detectors (the steps that recognise
an unusual input before the radix sort): wider test coverage, one detector
made robust, the detectors' samples read and judged once, and two fixes
for very large arrays. No API change.

- Fix, 32-bit targets: sorting by key 2^30 or more records of one byte
  made of two long sorted runs (for example two sorted halves of 1.1
  billion bytes) recursed without end (a stack overflow): a product of the
  run's length wrapped.
- Fix, arrays of more than 2^32 keys: the positions of the detectors'
  sample were computed with a product that passed 2^64 (in a build with
  overflow checks: a panic; else the sample was read in the first 2^32
  keys only, the result staying right).
- **Tests.** The whole test suite now also runs on a 32-bit x86 target with
  overflow checks (`make test-i686`, a CI job; with two minutes of random
  arrays against the standard sort), and on stacks of 1 MiB
  (`make test-small-stack`, a CI job). No overflow was found in the
  library; three were found and fixed in the tests' own generators. The
  mutation run of 2.1.11 is treated: every surviving change of the code is
  now caught by a unit test, or explained as a choice between two correct
  paths; one unused form of the reversal check was removed.
- **Heavy values, the rest of the keys.** When a few values hold a large
  share of the keys they are set aside and the other keys sorted. When the
  values held less than a quarter of the keys (a sample that
  over-represents them), the other keys are now sorted by the radix path
  with this step off, one level deep, instead of the standard sort (3
  times the time of a random array before).
- **The detectors' sample.** The integer and `char` sorts read 64 keys
  spread over the array. Two steps need them in order (a dense range with
  outliers, heavy values): the sample is now sorted only when one of them
  can still accept it, which two exact tests on the unsorted keys answer
  (they refuse only what the step would refuse, so no array changes path).
  Arrays where no detector fires are 1 to 6 % faster from 4096 to 30 000
  keys (`u32`, `i32`, `f32`, `char`, `u64`, `i64`, `f64`; Ryzen 9 3950X and
  Snapdragon X).
- **Few distinct values, one rule for every type.** The sample that decides
  whether the keys hold few values (at most 256, then counted) follows one
  rule for integers, floats and records sorted by key: it stops when half
  of it is distinct, when its first 64 keys are, or when the values seen
  once foresee more than 256 values. The 64-bit integers, `f64` and the
  records had no such foresight: on a few heavy values among distinct keys
  they counted, then gave up; they now refuse on the sample (0.62 to 0.97
  of the time from 1000 to 100 000 keys on a Snapdragon X). The 32-bit
  sorts keep the paths they had.
- **Records of at most 8 bytes with few keys.** The count is tried before
  the heavy-values step, as the larger records do: faster on few-valued
  keys in the stable sort, and in the unstable sort below
  65 536 records (up to 2.2 times). One key holding two thirds of the
  records is left to the heavy-values step (in place).
- Short `u32` / `i32` arrays (97 to 600 keys): their one pass over the keys
  no longer counts the descents (sorted and reversed arrays are found
  before it): up to 9 % faster at 600 keys on x86-64.
- The benchmark results of 2.1.9 stay the reference: the next series comes
  with a later release.

# Version **2.1.11** (December 15<sup>th</sup> 2026)

A fix release: a wrong result and out-of-bounds writes in 2.1.9 and 2.1.10
on short 32-bit arrays, undefined behaviour in the merges since 2.0.0, stack
overflows on inputs built against the sample tests (upgrading is
recommended), then the work done since 2.1.10 on large 32-bit arrays. No API
change.

- **Fix, `u32` / `i32` / `f32` arrays of 97 to 600 keys (2.1.9 and
  2.1.10).** A key 2^31 or more above the first key of the array (for
  example `[5, 3, ..., 3_000_000_000]`) was taken for a key below it, and
  the bounds of the keys computed from the first one left it out:
  - from 513 to 600 keys, on every target, the sort could lose that key
    (wrong result);
  - on targets without the SIMD sorting networks (x86-64 without AVX2,
    32-bit x86, WebAssembly, RISC-V, s390x, ...), from 97 keys: the same
    wrong result, and from 97 to 400 keys the short radix sort could write
    outside its tables (undefined behaviour reachable from safe code).

  The bounds now hold every key (proved for arrays of any length with the
  Kani model checker), and the short radix sort masks its indices, so that
  no bound can send a write out of its tables. Tests: the far key at 97 to
  600 keys for the three types, also under Miri on s390x.
- Fix, 32-bit targets: the window count of `u64` / `i64` keys could take a
  key 2^32 or more past the window for a key inside it (a wrong result).
- Fix: a stable sort of records called from the key function of an
  unstable sort of records took the unstable steps (equal keys could be
  reordered).
- **Fix, sorts of records by key (undefined behaviour, 2.0.0 to 2.1.10).**
  The merges of sorted runs work from both ends of each run at once. Near
  the middle, a step could call the key function on a record the other end
  had already moved: harmless for a key function that only reads, but one
  that changes the record through a `Cell` or a `RefCell` (safe code, the
  key itself unchanged) changed a stale copy, for example freed a `String`
  the moved record still owned (use after free, double free). The merges
  now go in rounds of half the shortest remaining run, so that the two ends
  never meet. Tests: records holding a `String` rebuilt by the key
  function, in every merge, also under Miri.
- **Fix, merges of `u32` / `i32` / `f32` / `u64` / `i64` / `f64` (undefined
  behaviour, 2.0.0 to 2.1.10).** The vector merges of 1 024 keys and more
  (for example an array made of two sorted runs) wrote through pointers a
  later borrow of the output had invalidated (Rust's aliasing rules,
  reported by Miri; no wrong result was seen). The 16-bit streamed writes
  had the same mistake. One pointer now serves every write. Test: the four
  streams of a merge under Miri.
- **Fix, stack overflow (2.1.4 to 2.1.10).** When a value held many of the
  positions a sample reads, it was set aside and the rest sorted again
  from the start of the sort; an input with a new such value at each level
  recursed once per value: a stack overflow on a 1 MiB stack from 30 000
  `u32` keys (8 192 keys for the dominant value of 32-bit keys, since
  2.1.8), and quadratic time. The rest is now sorted again only when the
  value took at least a quarter of the array (each level then shrinks it by
  a quarter), else by the standard unstable sort. Tests: these inputs on a
  1 MiB stack.
- Fix, time: the counts of few distinct values (integers, `f64`, 128-bit
  keys, records by key) look keys up in a hash table; keys built so that
  their hashes fall in one slot made every lookup walk past all the others
  (2^20 records with 4 096 such keys: 3.3 s instead of 11 ms). The counts
  now give up past a budget of probes, nothing written, and the radix sort
  takes over.
- Fix, multithreaded sort (`voracious_mt_sort`): floats come out in the
  order the documentation gives (-0.0
  before +0.0; they were left mixed); `u16` arrays are sorted once (a
  stray pass ran before the sort); on 32-bit targets, the block count no
  longer overflows (a panic in debug builds from a few thousand keys).
- Robustness, from a review of the whole sort:
  - sorts by key: records of size 0 return at once; with a key function
    that returns other keys on each call, the in-place sort of large
    records ends by insertion instead of recursing until the stack
    overflows;
  - internal size conditions that were checked in debug builds only are
    checked in every build (once per call), or written as the contract of
    an `unsafe` function that each caller meets;
  - 32-bit targets: the sample positions and the run and density tests of
    the sorts of records are computed without overflow (a panic in debug
    builds from 68 million records); the Linux cache sizes are read with a
    checked product; the Windows core masks at the pointer's width;
  - 32-bit Linux: the page size is read with the right C signature
    (`sysconf` returns a `long`); big-endian ARM: the non-temporal stores
    of `u16` / `i16` are used on little-endian only.
- Large `u32` / `i32` arrays (measured during development, not in a new
  benchmark series):
  - on ARM, arrays of one value are found by the test of `char` (5 000 to
    500 000 keys: 0.61-0.77 of the time on a Snapdragon X Elite);
  - the radix passes count by blocks the digits that come in runs
    (timestamps: 0.77-0.93 of the time on a Ryzen 9 3950X);
  - the top digit's branch-free pass only where the plain pass would
    mispredict (clusters 5 000 to 100 000 keys: 0.91-0.96);
  - from 8 192 keys, the layout of the radix passes covers the whole key
    when that takes no more passes (clusters 10 000 keys: 0.80 on the
    Snapdragon X Elite; composite keys 10 000 to 20 000: 0.88-0.90 on the
    Ryzen).
- Tests and checks:
  - the paths of processors without AVX2 and of targets without SIMD
    networks are tested in the continuous integration (tests and Miri):
    `--cfg voracious_scalar` makes every x86 SIMD detection read false
    (`make test-scalar`); no test machine took these paths before, and
    the bug above was there;
  - the random tests aim at what random keys miss: a narrow range with
    keys half the domain away, sizes next to the limits of the code, every
    integer type on the same small arrays (they find the bug above in
    seconds on 2.1.10);
  - adversarial inputs, for the tests only (never the benchmarks), one
    family per detector: keys that fit a sample, a probe or the first key
    everywhere except where they look (far keys, ranges wrapping the end of
    the domain, aligned keys plus one, keys the big arrays' sample never
    reads), values planted at the sample positions level by level or
    holding a quarter of the rest at every level, shapes one key breaks
    (also at a vector block's edge and on the probes), few values reaching
    the limit late, colliding hashes, runs nested for Verge, nested
    outliers for the DLSD prefix, code points, sizes next to the limits of
    the code; used by the unit tests (also with a small cache), the
    end-to-end tests (every key type, records, the multithreaded sort, the
    argsort, on a small stack where the sort recurses) and the random
    tests;
  - Kani proofs: the bounds of short arrays (any length), the digit
    layout of the radix passes (32 and 64 bits), the reduced-buffer LSD;
    Miri on a big-endian target (s390x);
  - tests of the SIMD sorting networks of 32-bit keys called directly; the
    benchmarks check each result against the standard sort (whole records
    too); the deep checks run mutation testing at each release.
- The benchmark results of 2.1.9 stay the reference: the next series comes
  with a later release.

# Version **2.1.10** (December 14<sup>th</sup> 2026)

A fix release: one wrong result in 2.1.8 and 2.1.9, the sorts by key made
sound whatever the key function does, then the work done since 2.1.9 on
8-bit integers and small arrays. No API change.

- **Fix, `f32` (2.1.8 and 2.1.9 sorted some arrays in a wrong order).** When
  one value held a large share of an `f32` array, the other keys were sorted
  apart, and the float steps run on that part (integer-valued keys, signed
  zeros, the split by sign) left it in the order of floats while the rest of
  the sort expected the order of the raw bits: a frequent negative value was
  placed before every other key (for example 20 000 keys, 60 % of -3.0 and
  integers from -1000 to 1000). The float steps now run on the whole array
  only. Tests: the frequent value of both signs beside each float step.
- **Sorts by key (`voracious_sort_by_key`, `voracious_sort_unstable_by_key`):
  sound with any key function.** The key function is called several times
  per element; one that returned another key for the same element (a
  counter, a random draw) could make the sort write outside its buffer, and
  one that panicked while elements were being moved could drop some of them
  twice. Now: if it panics, the panic propagates and the slice holds all its
  elements, unless elements were being moved, in which case the process
  aborts; if it returns different keys, the order is unspecified, or the
  sort panics with the slice holding its elements, or the process aborts
  with a message. Never undefined behaviour. Documented on
  both functions.
- Big-endian targets: `u16` / `i16` arrays from 131 072 keys were counted
  with each key's bytes swapped (wrong result); fixed.
- Hard checks instead of debug ones on the size limits of the SIMD sorting
  networks and of the 8-bit rank sort; the L3 size reported by the system is
  used only when it is plausible (1 MiB to 2 GiB).
- `u8` / `i8`: on AMD processors the byte count uses 32-bit counters at
  every size (16-bit read-modify-writes are slow on Zen 2: Ryzen 9 3950X,
  5 000 to 65 000 keys, 4-33 % faster); `i8` applies its sign by reading the
  table from its middle instead of flipping each key.
- Small arrays: `u16` / `i16` confirm a dominant value on keys spread over
  the whole array before setting it aside (runs of equal values: up to 3
  times faster at 300-1000 keys), and the x86 short sort sets a dominant
  value aside too; `u32` / `i32` try a narrow range before the repair of
  nearly sorted arrays (sawtooth inputs at 1000 keys: 0.76-0.85 of the
  time); the counting sort of narrow ranges keeps its first table on the
  stack.
- Tests: the random test covers `char`, `bool`, full-width `i128` / `u128`
  and small records; the randomised unit tests print their seed; a CI job
  runs the tests with overflow checks and debug assertions; the shared
  float distributions are listed once (they were measured twice in the
  `f32` / `f64` benchmark files of 2.1.8 and 2.1.9); a first proof with the
  Kani model checker (the fixed-block writes of the counting sorts).
- The benchmark results of 2.1.9 stay the reference: the next series comes
  with 2.1.11 or 2.1.12 (some benchmark distributions were corrected:
  `u8` / `i8` Normale 5, `i32` and `f32` Timestamps).

# Version **2.1.9** (December 12<sup>th</sup> 2026)

8-bit keys reworked, small 32-bit arrays, large arrays on Apple Silicon,
BMI2 on Intel x86. No API change.

- `u8` / `i8`:
  - arrays of 32 to 64 keys (32 without AVX2 on x86) are sorted by rank:
    each key's place counted by vector compares, 16 keys at a time, then
    each key written at its place (sorted and reversed arrays checked
    first, on the keys);
  - the byte count fills its output with fixed stores (one 16-byte store
    per value below 4096 keys, blocks of 64 from it, only the values
    present), tests all-equal arrays by large blocks and checks the order
    by blocks from 4096 keys;
  - few values: when a sample of the first cache lines holds at most four
    values, the keys are counted by vector compares against them (two
    values: about half the time); keys outside those values are counted
    one by one, and the rest of the array goes back to the tables when
    they are frequent, without losing the counts made.
- `u32` / `i32`, arrays of 300 to 600 keys: keys within a narrow span go to
  the SIMD sorting networks; on ARM the full scan is skipped when a few
  probes already show it cannot help; a low bound below zero is clamped
  instead of dropping the count paths (small integers, alternations:
  0.55-0.72 of the time); one dominant value is set aside in one pass and
  the other keys sorted, instead of a comparison sort.
- 32-bit keys on machines with 16 KiB pages (Apple Silicon): the LSD keeps
  11-bit digits at every size, three passes instead of four bytes beyond
  about 17 million keys (M2, `f32` at 30 million keys whose bits all vary:
  0.61-0.72 of the time); `f32` no longer takes the rollercoaster there.
- ARM: the LSD computes the prefix sums of all its digit tables in one
  sweep (32-bit keys; 300-2000 keys: 0.93-0.98 of the time).
- x86-64 generic builds on Intel processors: the 32-bit LSDs, the 32-bit
  stack DLSD, the 64-bit DLSD and the small sort of 64-bit keys run a
  second copy compiled with BMI2 when the processor has it (variable
  shifts in one instruction). Not on AMD processors, where both forms
  cost the same.
- `f32`: arrays sorted or reversed across zero are recognised at once
  (1k keys: 4.5 to 0.2 ns per key).
- The cache line size is read from the system (128 bytes on Apple
  Silicon) instead of assumed to be 64 bytes.
- Inside: detectors and engines gathered by role, constants derived from
  the machine or documented, identical code written once.

# Version **2.1.8** (December 9<sup>th</sup> 2026)

`f32` reworked on four machines. No API change; floats keep the order of
`f32::total_cmp`.

- `f32` keys are sorted through their raw bits by the 32-bit chain (the
  `i32` one, with a float profile), then the block of negative keys is
  reversed; the encoding pass of the former chain is gone. After the order
  checks the chain takes the float steps:
  - signed zeros set aside below 4096 keys when the sample holds several;
  - keys that are all integers (and, on ARM up to 2^17 keys, grids such as
    multiples of 0.25) sorted as `i32`;
  - from 2^16 keys, each sign sorted on its own when that narrows the span
    of its keys.
- Signed keys of few exponents (both signs, a span of at most 24 exponents,
  many distinct keys) take the byte LSD, with its buffer on the stack up to
  1024 keys: small arrays from 257 keys, large arrays at every size on x86
  and from 2^16 keys (or with NaN) on ARM.
- Nearly sorted `f32` arrays are repaired without holes: a key a little
  out of place is inserted where it belongs (at most 16 places back)
  instead of being set aside, which moved every later run once more
  (timestamps stored as `f32`: 0.36-0.77 of the time from 10k to 3M keys
  on the Snapdragon X). Far outliers are set aside as before.
- ARM: the rollercoaster (in-place MSD, then LSD leaves) from 2^21 keys;
  the all-equal check reads blocks of 64 keys.
- x86, `u64` / `i64`: the rollercoaster distributes its keys by blocks
  from two times the largest cache instead of four (Core i5-4690K: arrays
  of 2-3 million keys).
- Inside: the 32-bit chain takes a profile per key type (constants and
  small functions compiled in), so `f32` shares the integers' code without
  changing their decisions.
- Fix: `u16` / `i16` arrays of more than `u32::MAX` keys (8 GiB) were
  counted with 32-bit counters, and a value present 2^32 times or more
  wrapped its counter (wrong output). They now take one exact count with
  64-bit counters; smaller arrays are unchanged.

# Version **2.1.7** (December 7<sup>th</sup> 2026)

Cache sizes read right on Apple Silicon and on hybrid Intel processors;
faster near-sorted arrays on Windows x86. No API change.

- Apple Silicon: the cache sizes are those of the performance cores
  (`hw.perflevel0`: on the M2, 16 MiB of L2 and 128 KiB of L1 data, where
  the efficiency cores' 4 MiB and 64 KiB were read before). Every key type
  sized its tables and thresholds from the smaller caches.
- Pages of 16 KiB or more (Apple): the LSD of 32-bit keys keeps 11-bit
  digits up to 16 times further (each page covers four times the bytes, so
  the 2048 write streams stay within reach of the TLB), and keys whose span
  fits 24 bits beyond 262 144 keys take the diverting LSD with two exact
  12-bit digits (22 bits elsewhere). The rules follow the page size read at
  run time; 4 KiB pages are unchanged.
- Windows on hybrid processors (Intel Core Ultra and later): the cache
  sizes are those of the fastest cores (highest efficiency class), not the
  smallest found (Core Ultra 185H: 48 KiB of L1 data, 32 before).
- Windows x86: the near-sorted repair moves long blocks shifted by a few
  elements with its own loop (the system copy is several times slower when
  source and destination are less than 64 bytes apart): Core Ultra 185H,
  almost sorted `u32` arrays of 100k keys in 0.41-0.45 of the time, `u64`
  / `i64` 10k-1M in 0.55-0.93. Other systems unchanged.
- Benchmarks and A/B tools moved to their own crate (`bench-vora/`, not
  published): the library's only optional dependency is `rayon`. Each sort
  is timed on its own (the fresh copy made just before it, outside the
  timer) instead of subtracting a copy timed apart, which read 0.00 on
  sorts as fast as a copy; the bench thread is pinned with a hard affinity
  on Windows.

# Version **2.1.6** (December 6<sup>th</sup> 2026)

`u64` and `i64` reworked on four machines, and their first benchmark; a
reduced buffer for `u32` / `i32`. No API change.

- `u64` and `i64` have one decision chain:
  - small arrays (from 97 keys) have their own sort after the order checks:
    the diverting LSD on the stack, two byte digits on a constant mask, a
    span below n counted, at most 4 values counted, without the detectors
    of larger arrays; ordered shapes with a global trend take the repair
    path;
  - up to 8192 keys a light chain (4 values, a range, a dominant value, few
    values, dense keys on the spread sample); it reads every key once when
    the sample proposes it (a span below n, or at most 16 varying bits,
    sorted exactly by two byte windows on ARM); a sorted half at either
    end, either way, goes to the repair path;
  - keys with a global trend under local noise (timestamps with jitter)
    and keys whose span fits 32 bits from 2^22 keys are narrowed in place
    and sorted by the 32-bit chain;
  - the diverting LSD places its digits on the bits that vary when a run of
    8 or more constant bits lies inside them (bit fields), takes two byte
    digits when its layout allows it, and sorts its prefix sample by a
    sorting network; its min / max pass uses AVX2 on x86 (checked at run
    time);
  - the rollercoaster (in-place MSD, then LSD leaves) from 2^18 keys
    (327 680 on ARM), its MSD digit at most 12 bits (an 18-bit digit missed
    the cache on every key of the permutation); beyond 4 times the largest
    cache, on x86, its keys are distributed by blocks of 256 (whole blocks
    moved, buckets counted while classifying: 3 times fewer page walks).
- Order checks: a constant array is found by the OR of the XORs with the
  first key per block (64 bits); a descending array is reversed and checked
  in one pass in SIMD (NEON, AVX2 detected at run time), for 64-bit keys
  and for 32-bit keys from 1 024 keys; `char` takes the 32-bit rule, 16-bit
  keys use it on x86 with AVX2 from 1 024 keys in the short sort. Only
  arrays sorted in reverse are affected: the published benchmarks of `char`,
  `u16` and `i16` are still those of 2.1.4 and earlier (descending inputs
  are faster now: 0.36 to 0.81 of the time on x86).
- `u32` / `i32`:
  - the reduced-buffer LSD (idea of Axelle Piot): from 50 000 to 65 535
    keys whose span fits 17 to 22 bits (and at least twice the number of
    keys), the buffer keeps only the high digit on 16 bits; the bucket
    tells the low digit and the second pass rebuilds the key. Not on older
    Intel cores (L2 of 256 KiB);
  - 1 to 4 heavy values extracted inline, as `char` does.
- Experimental: `voracious_argsort` (the indices that sort 16-byte keys,
  GUID / UUID columns) behind the feature `argsort`; not part of the stable
  API yet, its options (descending order, nulls, limit, stability) are
  still being designed.
- The benchmark of `u64` / `i64` (and of `u32` / `i32`) on four machines is
  in `resultsbenchs/benchmark_2_1_6/`.

# Version **2.1.5** (December 6<sup>th</sup> 2026)

A fix release. No API change.

- Fix: undefined behaviour in the SIMD sorting networks of small arrays of
  `u32`, `i32` and `char` (up to 512 keys), present since 2.1.3, on ARM and
  on x86 with AVX2. The address of a padding register past the end of the
  keys was computed with a pointer offset that Rust only allows inside the
  array; nothing was read or written there, and no wrong result was ever
  observed, but a future compiler could have relied on that promise. The
  offset is now computed without it.
- Miri now runs on every push to master, on ARM (the NEON networks) and on
  x86-64 with AVX2 enabled (without it, Miri sees no AVX2 and checks only
  the scalar paths: this is how the bug stayed hidden).

# Version **2.1.4** (December 2<sup>nd</sup> 2026)

`char` tuned on three machines, and its first benchmark. No API change.

- `char` has its own decision chain: the 32-bit one adapted to the 21 bits
  of a code point, without the steps that code points never reach.
- Text is counted rather than sorted:
  - code points within one block of 256 values are counted on their low
    byte; the few keys outside the block are set aside and, past 8 of
    them, a wider table keeps the counts (no work lost when the sample
    missed them);
  - a narrow range is counted before the repair of nearly sorted data,
    while the table fits the L2 (or one value dominates);
  - arrays of two values (yes / no) are counted with 32-bit counters per
    block of 65 536 keys; on ARM, keys in runs of equal values are counted
    8 at a time.
- Short arrays (up to 600 keys) count their keys up to 2n values (text holds
  the newline, so the bounds start at 0), on 4 lanes when neighbours repeat;
  from 601 keys, 1 to 4 heavy values are extracted before the rest is
  sorted, and one value dominating wide keys is extracted at once.
- Order checks: a constant array is found by one vectorised scan (16
  accumulators on ARM, long blocks on x86 from 4 million keys); on x86 a
  sorted array by one scan from 1 000 keys; after a long sorted prefix, the
  tail is scanned first and a descending tail reversed at once.
- The LSD radix sort of wide code points uses a half buffer (idea of Axelle
  Piot): after the first pass the bucket tells the low bits of each key, so
  the buffer keeps only the high bits, on 16 bits; the next pass rebuilds
  the key. Half the pages of a 32-bit buffer: 0.63 to 0.82 of the time from
  1 to 4 million keys. It runs up to 2^20 keys, and beyond while it fits
  twice the largest cache; its first digit takes 12 bits from 786 432 keys,
  9 bits below where the L2 holds 512 KiB. On x86 the LSD replaces the
  diverting LSD from 16 384 to 262 143 keys.
- The benchmark of `char` on three machines (generic and native builds) is
  in `resultsbenchs/benchmark_2_1_4/`.

# Version **2.1.3** (November 30<sup>th</sup> 2026)

`u32` and `i32` tuned on four machines, and their first benchmark, with the
one of `bool`. No API change.

- The beginning of the `u32` / `i32` chain answers the order questions at
  once: a sorted array with a few keys appended (8 at most) gets them
  inserted in place; an array sorted in reverse is found by one scan (below
  262 144 keys); on ARM a constant array is found by one vectorised scan;
  from 129 keys (257 on x86) 8 probes catch arrays of at most 4 values or
  one dominant value before the comparison networks.
- The diverting LSD of `u32` / `i32`, on its sorted sample (always on x86,
  from 4096 keys on ARM, where it pays):
  - two narrow packs far apart (bimodal data) are cut at the widest gap and
    sorted apart, each on its own narrow range;
  - composite keys (a few groups of uniform values) go to the plain LSD from
    16 384 keys;
  - keys whose varying bits form a few pieces get digits made of those bits
    only, when that saves a pass;
  - 17 to 22 varying bits are sorted in two balanced exact digits.
- Beyond 262 144 keys, keys within a range of 22 bits go to the diverting
  LSD (two exact digits) instead of the plain LSD, except on older Intel
  cores, where it does not pay.
- x86 only: the 11-bit digits of the plain LSD are used while keys and
  buffer fit an eighth of the last cache level (they stopped at half the L2);
  the merges of sorted runs use AVX2, eight keys per step, when the CPU has
  it; long sorted runs are kept from n / 128 keys, and sorted runs are
  looked for from 4096 keys.
- `bool` keeps its sort (one vectorised pass counts the `true` values and
  whether the array is already sorted, then two fills); it is now
  benchmarked as the v2 sort.
- The benchmark of `u32`, `i32` and `bool` on four machines (generic and
  native builds) is in `resultsbenchs/benchmark_2_1_3/`.

# Version **2.1.2** (November 28<sup>th</sup> 2026)

A new sort for `u32` and `i32`, and two fixes for `u16` and `i16`.

- `u32` and `i32` have a new decision chain, built as the 16-bit one was
  (engines alone, then each question measured in front of the winner):
  - up to 512 keys on x86 (80 to 256 on ARM), comparison networks in SIMD
    registers (AVX2, detected at run time; NEON), the range of the keys
    checked in the registers and a narrow one counted instead;
  - up to 600 keys, a short sort with few questions: one pass gives the
    descents and the bounds of the keys (sorted, reversed, narrow ranges
    counted on the stack), 8 probes catch arrays of at most 4 values or one
    dominant value;
  - up to 8192 keys, a light chain: only the cheap questions (range, few
    values, a dominant value, dense range), then the engine;
  - the diverting LSD keeps its buffer on the stack below 4096 keys, and
    sends to the plain LSD the keys whose order shows only from afar
    (timestamps with jitter) and composite keys (a few groups of uniform
    values) from 65 536 keys.
  On our machines the new sort wins more inputs than 2.1 at every size,
  most of all below 20 000 keys; the benchmark of `u32` / `i32` comes with
  a later release.

- From 131 072 keys the 16-bit sort counts the whole domain in a table of
  256 KiB. That table was allocated at each call, and an allocation of that
  size gets new pages from the system: a page fault for every 4 KiB of it,
  a large part of the time from 200 000 to 1 million keys. The table is now
  on the stack (the sort needs 256 KiB of stack for these arrays). In a
  program that sorts once, 200 000 to 1 million keys are now up to 2 times
  faster on our machines (the median input 1.5 times at 200 000 keys,
  1.15 times at 1 million).
- Built with `-C target-cpu=native` (or for `alderlake`, `meteorlake` and
  other CPUs with AVX-VNNI or AVX-512), the compiler turned the counting
  loops of the 16-bit sort into vector gathers, which are slow on these
  CPUs: narrow ranges, values at both ends of the domain and aligned values
  were up to 2 times slower than in the generic build. The counters are now
  read in a way the compiler cannot gather on these CPUs; on a Core Ultra 9
  185H the affected inputs are up to 2 times faster. The generic build and
  other CPUs run the same code as before.

# Version **2.1.1** (November 25<sup>th</sup> 2026)

A lighter build, nothing else changes.

- The code of the 1.x sorts, which only the multithread sort still uses, is
  now compiled only with the feature `voracious_multithread`. Without it the
  crate builds about 45 % faster (release build of the library: 44 s to
  25 s on our machine) and its compiled library is a third smaller. Programs
  that use the crate run the same code as with 2.1.0.

# Version **2.1.0** (November 24<sup>th</sup> 2026)

The 16-bit integers (`u16`, `i16`) reworked, and the code split into three
sorts. No breaking change: the 2.0 API is unchanged.

### What changes for users

- New free functions `famished_sort_by_key` (stable) and
  `famished_sort_unstable_by_key`: structs sorted by a key, the same sorts as
  the trait methods `voracious_sort_by_key` and
  `voracious_sort_unstable_by_key`.
- `u16` and `i16` are faster, from a few hundred keys to tens of millions
  (benchmark results to follow in `resultsbenchs/`).

### Inside

- Three sorts, one folder each: `devour` (integers, `bool`, `char`),
  `ravenous` (floats), `famished` (structs by key).
- One chain of decisions for each size of integer, signed and unsigned
  together (the sign bit flipped wherever the order matters): `u16` and
  `i16` share one code, so a fix for one is a fix for the other. The other
  sizes follow in the next releases.
- 16 bits, by size: up to 5504 keys a short sort (one order scan, cheap
  questions on 18 keys or on a sample, then a two-pass LSD on a stack
  buffer); up to 65 536 keys a light chain (the same questions, then the
  near-sorted repair, runs and Verge); beyond, the full chain. The
  questions that mostly fail (few values, one heavy value, random keys)
  are answered without a branch per key, so they cost almost nothing when
  they fail;
- 16 bits: a short preparation below a few thousand keys (dominant value,
  narrow window of 256 values, few distinct values estimated on a sample);
  the counting of the whole domain reading four keys per load; LSD counters
  of 16 or 32 bits and the choice between a 256-value window and the domain
  count following the size of the L2 cache, read at run time; faster run
  merges (pipe organ, mostly descending sawtooth arrays).
- The sorts of structs by key: one code for records up to 8 bytes and one
  for larger records (before: one file per key type and record size).
- Benchmarks: `make bench-type` now measures cold (each array sorted once,
  on a fresh copy, the arrays together larger than the caches; median of 11
  measurements); `make bench-16` runs `u16` and `i16`, generic build then
  native build.

# Version **2.0.0** (November 21<sup>st</sup> 2026)

**Breaking change.** The single-thread sort is rewritten; the public API is
smaller and simpler. Version 1.2.2 stays available for those who prefer it.

### What changes for users

- `RadixSort` is now one trait without type parameters, implemented for
  slices (and `Vec` through `Deref`):
  - `voracious_sort()` and `voracious_stable_sort()` sort `bool`, `char`,
    `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`,
    `i128`, `isize`, `f32` and `f64`;
  - `voracious_mt_sort(thread_n)` (feature `voracious_multithread`): the
    multithread sort of 1.x (peeka sort), **not reworked yet**;
  - `voracious_sort_by_key(key)` (stable) and
    `voracious_sort_unstable_by_key(key)` sort any element by a key.
- **`Radixable` and `RadixKey` are removed.** Structs no longer implement a
  trait to be sorted: call `voracious_sort_by_key(|x| x.key)` instead. A key
  type of your own implements `SortKey` (its encoding into an unsigned
  integer of the same order).
- **The 1.x sorting functions are no longer public**: `american_flag_sort`,
  `counting_sort`, `dlsd_radixsort`, `lsd_radixsort`, `lsd_stable_radixsort`,
  `msd_radixsort`, `msd_stable_radixsort`, `peeka_sort`,
  `rollercoaster_sort`, `ska_sort`, `awardofthesky_sort`, `voracious_sort`,
  `boolean_sort`, `insertion_sort`, `cs_u16`, `lsd_f32`, `lsd_u32`, and the
  `Dispatcher` trait. Use the trait methods.
- New free functions: `devour_sort` (`bool`, `char`, `u8`, `u16`, `u32`, `u64`, `u128`, `usize`, `i8`, `i16`, `i32`, `i64`, `i128`, `isize`) and
  `ravenous_sort` (`f32`, `f64`), the same sorts as `voracious_sort`.
- Floats are sorted in [`f64::total_cmp`] order (NaNs of both signs, -0.0
  before +0.0), bit for bit.
- Minimum Rust version: 1.88.

### Migration

```rust
// 1.x
impl Radixable<u64> for Event { type Key = u64; fn key(&self) -> u64 { self.time } }
events.voracious_sort();
// 2.0
events.voracious_sort_by_key(|e| e.time);
```

### Inside

- One chain of decisions per key type: sorting networks and merges for
  small arrays, detection of sorted, reversed and nearly sorted arrays, of
  narrow ranges, few values, heavy duplicates, plateaus and clusters, Verge
  runs merged by a k-way merge (powersort order, half-size buffer), LSD /
  DLSD / MSD radix sorts and the rollercoaster, thresholds derived from the
  cache sizes read at run time.
- A new sort for records by key (key and index packed when they fit).
- New tests: the public API on every type and many distributions at every
  threshold, Miri (`make test-miri`), fuzzy tests (`make test-fuzzy`); CI on
  Linux, Windows and macOS.
- New benchmarks (`make bench`, `make bench-type`, `make bench-records`,
  `make bench-big`): duration, time per element and ratio to v2 of every
  sort; no results published with this release.

# Version **1.2.2** (November 2026)

### Bug fix:

- Sorting `f32` / `f64` arrays (or structs with a float key) that contain NaN
panicked, from about ten elements on (the comparison parts of the sorts, such
as the small-array fallbacks and the run detection, cannot compare a NaN).
NaNs are now set aside before sorting: negative NaNs first, positive NaNs
last (each group in the order of its bits), the other values sorted between
them. This applies to the trait methods (`voracious_sort`,
`voracious_stable_sort`, `voracious_mt_sort`) and to the public sorts
(`american_flag_sort`, `counting_sort`, `dlsd_radixsort`, `lsd_radixsort`,
`lsd_stable_radixsort`, `msd_radixsort`, `msd_stable_radixsort`,
`peeka_sort`, `rollercoaster_sort`, `ska_sort`, `thiel_radixsort`,
`voracious_sort`).

### Performance:

- Float sorts read the array once more before sorting, to find NaNs; an
already sorted float array is now returned at once. Integer types are not
affected. **The performance of this release has not been measured**: small
regressions are possible on float arrays. Version 2.0 will replace these
sorts.

# Version **1.2.1** (November 15<sup>th</sup> 2026)

### Bug fix:

- `voracious_sort` and `voracious_stable_sort` could panic on `f64` arrays
(index out of bounds in `copy_by_histogram`), depending on the data, for
example timestamps of 20 000 to 200 000 elements. The dedicated `f64`
histogram did not count the lowest digit in its 4-level loop, so the LSD radix
sort used wrong bucket heads when it sorted exactly four levels.
- `lsd_radixsort` (and the sorts that call it with these levels) could panic
on `u128` keys spanning 113 to 120 bits: the generic 15-level histogram did not
count the highest digit of the last 1 to 3 elements. The trait methods were not
affected.
- `voracious_stable_sort` called on a `Vec` ran the unstable sort. It now runs
the stable sort, as on a slice (thanks to Yikai-Liao, PR #24).
- Stable sorts were not stable on descending runs: the preprocessing reversed
them with their groups of equal keys. Each group now keeps its original order
(thanks to Yikai-Liao, PR #24).
- The crate did not build on 32-bit targets (for example
`wasm32-unknown-unknown`): missing feature guards and imports (thanks to
Ferdinand Schober, PR #21).

### Dependency:

- Use Rayon 1.12.0 instead of 1.7.0.
- Tests and generators: use rand 0.10.3 instead of 0.7.3 and rand_distr 0.6.0
instead of 0.3.0.

### Misc:

- Readme: how to run the tests, and how to build them on Windows with the GNU
toolchain.
- Tests: the "almost descending" generators of u32 and u64 gave almost
ascending arrays; new tests of stability, of the histograms of every type at
every level, and of the u128 LSD at every key width.

# Version **1.2.0** (March 18<sup>th</sup> 2023)

### Dependency:

- Use Rayon 1.7.0 instead of 1.5.3.

### Bug fix:

- Peeka sort did not scale correctly because of constants. Now it uses dynanmic
values for blocks size for the parallele algorithm. It now scale for arrays whose
size is bigger than 1_000_000_000.
- Dispatcher trait was bugged for the stable sort. If using stable sort and custom
structs, the stable sort called the unstable rust sort as fallback. It now calls
the stable rust sort for the fallback.

### Misc:

- Add disclaimer about memory consumption in the Readme.
- Add disclaimer about array size in the Readme.
- Add human readable benchmark results.

# Version **1.1.1** (August 20<sup>th</sup> 2022)

### Dependency:

- Use Rayon 1.5.3 instead of 1.5.0.

### Misc:

- Update Readme.
- Add Github workflows.

# Version **1.1.0** (November 7<sup>th</sup> 2020)

### Features:

Now you can choose only the single thread version, without having `rayon` as
dependency. Or the full version, including the multithread version, and with
`rayon` as a dependency so the compilation time is longer.

You just  have to add (or not) the features flag "`voracious_multithread`". See
the doc.

Since the compilation time was longer for the multithread version, and not
everyone need it, it is now possible to skip it.

Moreover it means the data you sort do not need anymore to by `Send + Sync` if
you use the single thread version.

### Improvement:

- Update the fallback constant in the Peeka sort. It is a bit faster now.
Instead of "fallbacking" when the chunk is smaller than 20_000 elements, it now
fallbacks when the chunk is smaller than 128_000 elements.

### Bugs fixes:

- Fix the bug with the vergesort pre-processing heuristic. This improves
performances for few distributions.

### Other:

- Bump rayon version to 1.5.0.
- Fix typo in doc.
- Update doc.
- Add more benchmark results.
- Add more distributions.

# Version **1.0.0** (September 9<sup>th</sup> 2020)

### New single thread sort:

- Rollercoaster sort (MSD radix sort).
- LSD stable sort (LSD radix sort).

### New multi thread sort:

- Peeka sort (MSD radix sort). An improvement of the MIT's researchers Regions sort.

### New dedicated single thread sorts:

- LSD u32 sort (LSD radix sort for u32).
- Counting sort for u16.

### New dependency:

- Rayon 1.4.0

### Improvements:

- DSLD sort fallback.
- Use Rollercoaster sort for `f32`, `f64`, `i32` and `i64`, which significantly improve performance.

### Bugs fixes:

- Fix the case where a vector (or slice) has only zeros.
- Fix "left shift" for MSD radix sort (American flag sort, MSD sort, MSD stable sort, Ska sort, Voracious sort).
- Fix stable sort in trait.

### Other:

- Add support for **isize** and **usize** types.
- Add multithreading to generate random vectors for tests.
- Use Rayon multi thread sort to check if an array is well sorted in tests.
- Add Pareto distribution for f32 and f64 random vectors for tests.
- Add more pattern for vectors for tests.
- Add tests for dedicated sorts.
- Add tests for new sorts.
- Add missing tests for helpers functions.
- Replace a lot of unsafe code by using `chunks_exact` method.
- Remove useless trait constraints.
- Update documentation and [README.md](https://github.com/lakwet/voracious_sort/blob/master/README.md).
- Add [RELEASES.md](https://github.com/lakwet/voracious_sort/blob/master/RELEASES.md).
- Add [PROFILING.md](https://github.com/lakwet/voracious_sort/blob/master/PROFILING.md).
- Replace obsolete benchmark by new benchmark.

### Profiling:

- Start the profiling for `bool`, `char`, `f32`, `f64`, `u8` on a Ryzen 9 3950x.
- See more in [PROFILING.md](https://github.com/lakwet/voracious_sort/blob/master/PROFILING.md).

# Version **0.1.0** (March 16<sup>th</sup> 2020)

Initial release.

### Traits:

- Dispatcher trait: Which sort is used and how for a given type.
- RadixKey trait: Usefull methods for each type.
- Radixable trait: Main trait, where all the logic is to make sorts generic.
- RadixSort trait: Add sort methods for vector and slice.

### Generic single thread sorts:

- American flag sort (MSD radix sort).
- Boolean sort (other).
- Insertion sort (comparative sort).
- Counting sort (radix sort)
- DLSD sort - Diverting LSD sort - (LSD radix sort).
- LSD sort (radix sort).
- MSD sort (MSD radix sort).
- MSD stable sort (MSD radix sort).
- Ska sort (MSD radix sort).
- Thiel sort (LSD radix sort).
- Voracious sort (MSD radix sort).

### Dedicated single thread sorts: (it works only on one type)

- LSD f32 sort (LSD radix sort for f32).

### Benchmarks:

- First benchmark (in result folder).
