# How to benchmark a sort without fooling yourself

*Last updated: 13 December 2026. voracious_radix_sort 2.1.9. Written with Claude (Anthropic's AI model), from the project's development notes.*

This post collects every way our benchmarks lied to us while we rebuilt the
sorts of voracious, how we found out, and the tool or rule each problem
left behind. Results come in separate posts.

The short version: a sort is a short, branchy, memory-bound piece of code,
and almost everything around it moves its time by more than the change you
want to measure: the order in which the variants run, where the compiler
puts a loop, what the allocator kept from the previous run, whether the
build targets your CPU, even whether a run you stopped has really stopped.

### A few words used below

- A **cell** is one distribution of the keys at one array size, for one key
  type. The result of a benchmark is a grid of cells.
- A **chain** is what a voracious sort does with an input: a few cheap
  tests, the **detectors** (already sorted? few distinct values? a narrow
  range?), send it to one of several **engines**, the sorting algorithms
  proper (LSD radix sort, counting sort, merges...). Each key type has its
  own chain.
- **The official benchmark** (`make bench-type`) is the one whose numbers we
  publish; it runs for a release.
- **The work benches** are small measuring programs
  (`bench-vora/examples/ab_u32.rs`, `ab_u16.rs`, `ab_i16.rs`) used during
  development. They build in seconds and measure the same way, with the
  differences given below.

---

## 1. Decide what you are measuring

### Real life, not the bench

A library sort is called once in a while by a program that does other
things in between. It is rarely called four thousand times in a row on
arrays of the same size. So we measure what such a call costs:

- **No buffer kept between calls.** Every sort allocates what it needs, at
  every call, and pays for it, page faults included. Keeping a buffer
  around would make our numbers better and our users' programs no faster.
- **Cold calls.** Each array is sorted once, on a fresh copy made just
  before the call, from a set of arrays too large for the caches; every
  large buffer the sort allocates comes on new pages (details in
  section 5).
- **The build users get.** Release mode, without `-C target-cpu=native`
  (section 6).

### Many shapes, many sizes, and every cell on its own

A sort that wins on uniform random keys can lose badly on sorted arrays,
runs, saw teeth, few distinct values, or one heavy value. The published
benchmark has 34 distributions for 16-bit keys (27 for 8-bit keys, up to 59
for `f64`), at 15 sizes from 500 to 30 million keys (plus 32 to 64 keys for
8-bit keys).

**We read the grid cell by cell.** A geometric mean over the distributions
hides exactly what matters. In one early summary the mean said "1.7 to 3.1
times faster" while the median was 1.03 to 2.3: a few huge wins carried the
mean over real losses. Our summaries now count, per size, the cells won,
tied and lost against the best other sort of each cell, and list the lost
cells with their ratio.

### Absolute time matters too

A ratio of 2 on an array that is already sorted can mean 3 ns against
1.5 ns per call. Each sort is timed on its own, and the clock has a cost
(some tens of nanoseconds per sort) and a finite resolution: a difference
of a nanosecond or two per sort is below what it can tell apart. Our bench
viewer therefore counts a gap under 2 ns per sort as a tie, on top of the
±3 % noise band.

---

## 2. Know your machines

### Several machines, on purpose

Our published results come from four processors. A fifth, older machine is
used for tests only.

| | CPU | Released | OS | L2 | Last cache |
|---|---|---|---|---|---|
| Ryzen | AMD Ryzen 9 3950X (Zen 2) | 2019 | Ubuntu 26.04 | 512 KiB per core | 16 MiB per group of four cores (CCX) |
| Core Ultra | Intel Core Ultra 9 185H (hybrid: performance, efficiency and low-power cores) | 2023 | Windows 11 | 2 MiB per performance core | 24 MiB |
| M2 | Apple M2 (performance and efficiency cores) | 2022 | macOS 14 | 16 MiB (performance cores), 4 MiB (efficiency cores) | system-level cache, not reported by macOS |
| Snapdragon X | Snapdragon X Elite (ARM; one core design, in two clock classes of 8 and 4 cores as Windows reports them) | 2024 | Windows 11 | 12 MiB per cluster of four cores | 6 MB system-level cache, not reported by Windows |
| Haswell (tests only, not in the published results) | Intel Core i5-4690K | 2014 | Ubuntu 18.04 | 256 KiB | 6 MiB |

The Core Ultra is a work laptop under Windows. It cannot run benchmarks
during the day, so it gets the long runs at night and at weekends. It is
also the machine that taught us to pin threads (below), and one of those
that showed that some decisions follow the CPU family rather than the cache
sizes: beyond the largest cache, the two Intel machines prefer one engine
where the AMD and ARM machines prefer another, whatever their caches.

Many decisions of a radix sort depend on the cache sizes (when to count the
whole domain, how wide the counters are, when the buffer leaves the cache).
When the Haswell machine joined, in November 2026, the decision trace
(section 7) showed that 340 of the 7 816 cells it then covered took a
different path on it than on the Ryzen, and 1 859 than on the Snapdragon X.
When the machines disagree, we choose per architecture at compile time, or
by CPU vendor at run time (the BMI2 variants of some loops run on Intel
cores only; the next version gives the 8-bit counting sort 32-bit counters
on AMD cores), and never let one machine decide for all.

### One measurement at a time per machine

Two benchmarks on the same machine share the memory bus even when they run
on different cores. Once we ran small experiments on the Ryzen while a long
benchmark was running on another group of cores, and perturbed its large
cases. The rule since then: one computation at a time per machine,
compiling included. Different machines can work in parallel.

Stopping a run means stopping the script that loops over the runs, not
only the program measuring at that moment. Once, on the Snapdragon X, a
long run we believed stopped went on for an hour, under two short
measurements that we then took for noisy: cells that no change touched
jumped by about 1 ns per key at random (an array already sorted, 1 million
keys: 0.14 → 1.14 ns per key; the plain copy of an array: 0.19 → 1.19).
Before a new run, we now check that nothing of ours is left on the machine.

The laptop adds a second reason. When the library's test binary still held
the benchmarks and the rival sorts, compiling it took about 7.5 GB for one
`rustc`. Twice, a compile next to something else ran the 16 GB Surface
laptop (our Snapdragon X) out of memory. On it we compile alone, then run.

### Quiet machines

- Linux machines run with the `performance` governor, inside `screen`, so
  that a dropped SSH session does not kill a ten-hour run.
- CPUs with several classes of cores need pinning. The official benchmark
  pins its thread to the fastest class of cores on Windows. On the
  Snapdragon X, a core of the slower clock class made every sort 12-15 %
  slower, all by the same factor; Windows kept an unpinned busy thread on
  the fast cores anyway. On the Core Ultra, the efficiency cores are
  another microarchitecture with a shared L2, and the gap could be uneven
  between sorts: its runs are pinned to a performance core, and a short
  pinned run checked that the first, unpinned one had stayed on
  performance cores.
- Native toolchain only. An x86 toolchain emulated on an ARM laptop slows
  everything, and not evenly: a memory-bound radix sort suffers less than a
  comparison sort. Check it at every run: the default toolchain of our ARM
  laptop is the x86 one, and an official benchmark nearly ran emulated.
- A laptop that someone also uses (our MacBook Air) keeps its idle
  applications in memory and sometimes on the processor. Before a run we
  fill and release most of the memory, which pushes them out, wait until
  they are idle, then sort for a few seconds without measuring, so that
  the system gives the fast cores and the memory to the benchmark.

---

## 3. Compare two versions in one process

### Never compare runs from different times

The machine is not a constant: temperature, other processes, the state of
the allocator. Two measurements taken an hour apart differ by more than
most of our changes. The old and the new code always run in the same
process, on the same arrays, interleaved.

### The order of the variants

With a fixed order, the first column of our bench ran about 7 % faster at
10 million keys on the Ryzen, whatever code it held. We checked by swapping
the old and new versions: the advantage followed the position. An earlier
conclusion ("a code placement effect") turned out to be this bias. The work
benches now draw the order of the variants at random at every repetition;
the official benchmark rotates it (each sort moves one place at every
repetition).

### What we time

- Each sort is timed on its own, array by array. The fresh copy of its
  input is made just before the call, outside the timer. We used to time
  the copies apart and subtract them; on sorts as fast as a copy (an array
  already sorted) the difference came out at 0.00 or below, so nothing is
  subtracted any more. The clock's own cost stays in every time, the same
  for every sort (section 5).
- In the official benchmark, each measurement sorts many arrays (12
  million keys in total), repeated 11 times, and the median is kept. Most
  disturbances (an interrupt, another process, a cache emptied by someone
  else) only slow a repetition down; the median ignores them as long as
  they hit fewer than half of the repetitions, where a mean would be
  pulled up by them. Not all of them: section 5 tells of an allocator that
  made a sort faster.
- Each column's sort is resolved before the timed loops, not looked up by
  name inside the timer. A trial column of a work bench that found its
  sort by name, and set its switch, inside the timer lost sorted cells at
  500 and 1 000 keys by 3 to 11 % (about 7 ns per sort) on the Ryzen and on
  the Haswell machine, on paths its change did not even touch. That cost is
  above our 2 ns tie floor, and it changes whenever the list of names
  changes: two versions of the tool do not time the same work.
- The outputs are checked, but not everywhere the same way. The official
  benchmark checks that each sort's output is in order: on the first array
  of each cell in cold mode, before the timing (on the whole first
  repetition in warm mode). That catches a sort that does not sort, not one
  that loses a key. The work benches, run with `CHECK=1`, compare every
  sort's output with the standard library's sort, key for key, before
  measuring. The correctness tests (section 7) do the rest. In the official
  benchmark, a wrong result is written in the output file.
- If a sort panics (crashes) on one array, the bench records that cell as
  failed for that sort and goes on with the other cells and the other sorts.
  A full bench takes hours: one crash should not end it and leave a file
  half empty the next morning, with the other sorts' measurements lost
  too.

### Noise: measure it, do not guess it

An A/A run (the same sort twice, as two variants) tells how much two
identical columns differ. On our machines one cell can move by up to 25 %
at 10 000 keys while the geometric mean stays within 0.3 %. Our tie rule:
a gap within 3 % or under 2 ns per sort is a tie, in the bench viewer, in
our summaries and in the articles.

---

## 4. Where the code lands

### Same logic, different address

The simplest way to try a new version of a function is to write it in the
test file and compare it with the old one, which lives in the library. Our
first A/Bs did that, and found large differences that had nothing to do
with our changes:

- the same logic, compiled once in the test file and once in the library,
  differed by 10 to 40 %;
- two strictly identical copies of a function, both in the test file,
  differed by up to 60 % on the Ryzen.

The compiler puts each copy at a different address and optimises it a
little differently in its context (inlining, loop alignment), and a hot
loop can become much slower or faster just because of where it lands.

So the two versions being compared are compiled in the same conditions,
both in the library, in the same binary. A trial is written in the library
itself, behind a development switch: compiled only with the feature `ab`
(never for users), its value read once at run time, so the same binary runs
with the switch off and on. When the trial is decided, the switch goes:
kept, the new code is written in plainly; rejected, it is deleted. We used
to keep a second instance of a whole chain for this (`ab_copy.rs`); it is
gone, and a copy of a path is made only when a trial needs one.

### Up to 29 % without changing a line

On the Haswell machine, one distribution at 1 million keys ran 29 % slower
in the official benchmark than in a work bench. Same sorting code, same
generator, same decisions. `perf` showed the same instructions and the same
cache misses, but 20 % more cycles, and about 37 times more
`dsb2mite_switches.penalty_cycles` (29.6 million against 0.8 million): the
hot counting loop (57 bytes) fell across two or three 32-byte windows
depending on its address, and in the bad case the micro-op cache of
Haswell stopped serving it.

*Code placement* is where the compiler and the linker put each function
and each loop in memory. The CPU does not fetch instructions one by one: it
fetches them in aligned blocks (16, 32 or 64 bytes), keeps them in small
caches and predicts branches by their address. The same loop can fit in
one block or straddle two, share its predictor entries with another branch
or not, depending on where it lands. And the address of a loop moves
whenever anything before it in the binary changes size: another function
edited, a function added or removed, another compiler version, other
compiler options.

Forcing `-C llvm-args=-align-loops=32` gave the good time back, on that
build. On another build it was the 32-byte alignment that was slow. There
is no alignment that is always right.

The Ryzen does it too: the same source compiled with loops aligned on 16,
then 32 bytes, moved 26 of 93 cells by more than 5 %. This is known in the
literature: Mytkowicz et al., *Producing Wrong Data Without Doing Anything
Obviously Wrong!* (ASPLOS 2009); Curtsinger and Berger, *STABILIZER*
(ASPLOS 2013), for whom a binary is one sample among the possible layouts;
Intel's JCC erratum for the 32-byte boundaries.

### Two placements, more when it is close

`make abench-align` builds the same work bench several times with
different placements: loops aligned on 16, 32 or 64 bytes, with one or
sixteen code generation units (six builds by default). We calibrated it
with a copy identical to the library: over two placements, five cells
"won" by 3-5 % and twenty disagreed by up to ±12 %; over six placements, a
single false win of 5 %.

Six builds for every measurement turned out too slow to live with, so we
accept a trade-off. The batch measurement (section 7) uses two placements:
loops aligned on 16 and 32 bytes on x86, one and sixteen code generation
units on ARM (`-align-loops` breaks LLVM when it builds for Windows on
ARM64). A change counts only where it wins in both; a gap within 3 % or
under 2 ns is a tie; and that batch measurement re-checks every change that
passed its smoke test. As the calibration showed, two placements can still
let a false win of 3-5 % through, so when a decision rests on such cells we
measure again over more placements.

For the official benchmark, `make bench-type-placed` runs the whole bench
over the six placements and `tools/bench_placements.py` reports a range per
cell and counts only what holds in every placement.

### Switches inside the code make it worse

To try variants quickly we had put run-time switches in the 16-bit chain:
47 of them, each read at every call. They made the hot functions heavier
(a register reloaded from the stack inside a loop) and the timing much more
sensitive to placement. Removing them brought the unstable cells of the
Haswell machine (cells whose time moves by more than 5 % from one placement
to another, with the same code) from 39 to 7 out of 155.

So the shipped code has no switch: trial switches are compiled for
development only, and live only while their trial is in progress. Two
lessons:

- Keep a switch outside the hot loop, and remember that a variant with
  switches still pays them. A trial column that read six to ten atomics per
  call looked slower than the library at 100 keys for no other reason. At
  very small sizes, compare against a third sort that neither version
  touches.
- Write the final version without switches and measure that, before
  deciding. When a trial's switches become constants, the compiler may
  build the code differently. In the 8-bit sort on the Snapdragon X, the
  written version sorted 500 keys at 1.69 ns per key (warm), against 1.01
  for the same code behind switches. Two code-generation changes did it: a
  fill closure called from two places was no longer inlined (about 300 ns
  per sort), and copies of 16 and 64 bytes had become calls to `memset`,
  one per value. The first measurement of the written version caught it.

---

## 5. Warm caches, cold caches, and what the allocator remembers

### A predictor that learns the input

A micro-benchmark that sorts the same array again and again lets the branch
predictor learn the sequence of branches. One of our merges measured
1.07 ns per element at 10 000 elements this way; it was 4 ns on fresh
inputs. Always rotate between many different arrays.

### The generator's core

Our generators fill large arrays in parallel, on other cores. The first
write from the measuring thread then has to fetch each cache line from
another core, and the first pass of a sort looks slow up to about a million
keys. The work benches were not affected, because they sort a copy made by
the measuring thread; our first per-step profiles were.

### Cold calls

Sorting thousands of arrays of the same size in a row, from data that sits
in the caches, keeps the sort's data, tables and branch history hot. A
program that sorts once in a while does not get that.

Our first cold experiment went to the extreme: before each timed call, a
sweep over 24 MiB with random branches emptied the caches and scrambled
the predictor. The cold cost it showed per call was about zero for the
standard library's in-place sort, and 0.5 to 2.5 µs for the radix sorts at
500 to 10 000 keys (their buffer, and the code and branches of their
preparation), enough to change the ranking at the smallest sizes. That is
a worst case. The cold mode we kept, in the official benchmark and the
work benches, is closer to a program that has just produced its data:

- The arrays of a cell are generated once: enough of them for 12 million
  keys in all, more than any of our caches holds.
- Each sort, in turn, sorts every array of the cell once, in a row, each on
  a fresh copy made just before its call and outside the timer. The input
  is in the cache as if just written, the sort's code stays warm from one
  array to the next, and no array is sorted twice by the same sort in a
  measurement.
- Every buffer of 128 KiB or more that the sort allocates comes on new
  pages from the system (below), so the sort pays its page faults.
- From 1 million keys, the copies go into buffers kept between
  repetitions: a fresh allocation of tens of megabytes would measure the
  system's page faults more than the sort, and such arrays are out of the
  cache anyway.

Each call is timed on its own, so the clock's cost, some tens of
nanoseconds per sort, stays in every time. It is the same for every sort,
but it pulls the ratios toward 1 where a sort takes only a few hundred
nanoseconds, at 500 keys.

### What the allocator keeps

On the Ryzen, one rival sort took 37 ms on a 10-million-key case in our CPU
bench, and 55 ms when called alone. The clock was not at fault: called
alone, the sort made 9 766 page faults (its fresh buffer of 40 MB), and
**zero** in the bench. After the earlier sizes, glibc's heap kept enough
already-touched free memory to serve the buffer without asking the system.
Every sort that allocates a large fresh buffer was favoured, by an amount
that depended on what ran before it.

- On Linux, the bench now calls `malloc_trim(0)` before each measurement:
  each sort pays its page faults, as in an isolated call. About 1.3 µs per
  4 KiB page on the Ryzen, so a fresh buffer of n/2 64-bit keys costs about
  1.3 ns per key at 10 million keys.
- On Windows, large allocations go through `VirtualAlloc` and are paid at
  every call: the bench already measured isolated calls.

The trim was not enough. While tuning the 32-bit sort, its cold times on
the Ryzen jumped at 300 000 keys and came back down at a million: 200 000
and a million u32 sorted with no page faults, 300 000 to 900 000 paid them,
and the threshold moved with what had run before. Two things were at work:

- glibc serves a large request with a fresh `mmap` and returns it to the
  system on free, but its threshold for "large" is dynamic: each freed
  `mmap` raises it to that size. From then on, buffers up to that size come
  from the heap, and the heap reuses the pages freed by the previous call.
  A cold measurement sorts many arrays in a row (12 million keys in all),
  and the trim runs once before it, not between two arrays.
- Windows has the same kind of threshold: its heap asks `VirtualAlloc` for
  a block of its own only above a certain size (about half a megabyte to a
  megabyte, depending on the heap), and keeps smaller blocks for the next
  call.

So the bench now replaces the allocator (`FRESH=1`, the default of
`make bench-type`, also used by the work benches): every allocation of
128 KiB or more gets new pages from the system (`mmap` or `VirtualAlloc`)
and gives them back on free, whatever ran before. 128 KiB is glibc's
starting threshold, so this is what a sort called once in a fresh program
gets. Every size now pays its page faults, and the jump is gone.

This also makes the bench fairer to in-place sorts. A sort that needs no
buffer never had page faults to pay; one with a buffer paid them at some
sizes and not at others. Now the buffer's cost is always counted, the same
way at every size: it is part of what an out-of-place sort costs.

### Give every rival what it would take itself

glidesort, a stable hybrid of quicksort and merge sort, lets the caller
pass a `Vec` to use as its work buffer, and uses all of that `Vec`'s free
capacity. Called on its own, it allocates a buffer of n elements while the
data takes less than 1 MiB, and n/2 for larger inputs (n/8 for the very
largest, beyond a few GiB). The testbed of our merges passed it our own
working `Vec`, whose capacity was n: on large inputs it ran with a buffer
twice its usual size. For a merge sort, a larger buffer changes the
algorithm (fewer passes, simpler merges), so we were not measuring that
sort as its users call it. The effect was small, a few percent in its
favour.

A buffer given by the bench is also a buffer whose allocation is not timed:
in an isolated call, its page faults alone cost about 1.3 ns per key at 10
million keys (see above). So the official benchmark gives no buffer to
anyone: every sort, ours included, is called through its plain entry point
(`glidesort::sort(a)`, `blazing_radix::radix_sort(a)`, ...) and allocates
what it needs inside the timed call. A fair bench calls every sort the way
its users call it.

---

## 6. Native or generic

`-C target-cpu=native` compiles for the exact CPU of the machine. Users of
a crate almost never do that. We found out the hard way that it matters:

- On the Snapdragon X, the native build (LLVM's `oryon-1` model) made our
  two-ended merge (a merge that fills its output from both ends at once)
  3.2 to 3.8 times slower: 0.45 → 1.43 ns per key on 64-bit integers,
  0.51 → 1.94 on two teeth of `f64`. With the same instruction set given
  alone (`+v8.7a`) there was no slowdown, so the cause was LLVM's
  scheduling model for that CPU, not the instructions. Many "regressions"
  against the old version in an early full bench came from that.
- A remote script had slipped `native` into every build for a day of
  16-bit work. Some gains on large arrays measured that way disappeared in
  the generic build on the Haswell machine.

The rule: work and decide on the generic build. `make bench-16` runs the
generic build, then the native one, as a second opinion.

---

## 7. A fast loop for every change

A slow measurement changes what you dare to try. At first every change of
a rule was judged on a full bench, about 24 hours, at night; if it showed a
cell moved by mistake, the fix waited for the next night: one or two tries
a day. And the test binary of the library (the whole library and every test
and benchmark of every type) took 6 to 10 minutes to compile at each
change. A few tools cut that loop down.

### Measure in seconds

- **The work benches** (`ab_u32.rs` for every key type, `ab_u16.rs` and
  `ab_i16.rs` for the 16-bit chains, feature `ab`) hold the sorts, their
  engines alone and the rivals. They compile in 20 to 40 seconds and take
  the sorts to compare by name, so one run measures several variants. A
  round went from about 12 minutes to 2 or 3.
- **A profiling mode** in the same programs (`PROF=...`) sorts one
  distribution at one size for a few seconds, warm, so that `perf` sees
  only that. It is not a benchmark: it answers "where is the time" and
  "which of these two is faster" in seconds.

### Know what moved, without a clock

Most changes to a chain do not change an engine. They change which engine
or detector a given input gets. That can be checked without timing
anything.

- **Decision trace** (feature `v2_trace`, `make trace`; the work benches
  have the same trace): every decision point notes a word (`presorted`,
  `few`, `range`, `lsd`, ...). The trace runs every type, size and
  distribution of a fixed corpus (up to 8 762 cells in the current
  reference traces) and compares the words with a reference file per CPU
  (`traces/`). A refactor must move 0 cells; a trial, traced with its
  switch off then on, moves exactly the cells it is meant to, and they are
  listed.
- **Seeded generators.** Without a seed per cell, about 2 % of the cells
  changed path from one run to the next: some inputs sit on a decision
  boundary. That is worth knowing about the rule, and it would have made
  the trace useless.

### Time only what moved: the smoke test

The smoke test answers one question, "does the new rule speed up or slow
down the cells it changes?", in minutes.

- The new code is written behind a development switch (section 4),
  removed before the commit.
- The trace, run with the switch off then on, lists the cells whose path
  changes. Every other cell takes exactly the same path as before: the rule
  cannot change its time, so there is no need to measure it.
- Only the moved cells are timed, with the switch off and on alternated in
  the same binary: say 40 cells instead of thousands. Cold, one round, one
  code placement, five repetitions.
- A few control cells, which the rule does not touch (one random, one
  presorted, one with few values, in the same family and size band), are
  timed the same way. They should give the same time off and on; the
  difference seen there is the noise of the machine that day (about ±2 %
  on the Ryzen, up to ±14 % on the Snapdragon X). A moved cell counts as
  won or lost only beyond that noise.

The first version of this tool, `make sentinel`, is still in the Makefile.
It times the same off / on pairs, but warm, inside the library's test
binary (minutes to build), and with `-C target-cpu=native`, against our
own rule of deciding on the generic build (section 6). The smoke test now
runs in the work benches instead.

### Read summaries, not raw files

A benchmark file has thousands of lines. Small scripts count won / tied /
lost per size, list the lost cells, or print the grid of one sort against
another.

### Two levels of measurement

Measuring every change on several rounds, two code placements, warm and
cold, and several machines took most of our time: a week of measurements
for a handful of changes. Two levels are enough.

- **A smoke test per change** (above): light, but cold. It answers "does
  it work or not"; it decides nothing for a release.
- **One batch measurement for several changes**: when several changes
  passed their smoke tests, they are measured together (written into the
  library, or all their switches on) against the current version and the
  best rival of each cell: several rounds, two code placements (section 4),
  warm and cold, on the machines that decide. That run decides what ships;
  only the cells it shows lost are investigated one change at a time. The
  official benchmark of a release can play that role.

### The whole loop

For one change, in order:

| Step | Tool | Time |
|---|---|---|
| Iterate on the idea | work bench, profiling mode | 2-3 min per round |
| Check the output | work bench with `CHECK=1`, on ARM and on x86 | a build of 20-40 s, then the check |
| See which cells it moves | decision trace, switch off then on | 12-22 min for `make trace` |
| Smoke test of the moved cells | work bench, cold, one round, one placement | 5-30 min |
| Commit | `make lint` (clippy), the trace (only the trial's cells moved), `CHECK=1` | |

Then, for a batch of changes, the batch measurement. The full correctness
tests (`make test`, about 30 minutes on the Snapdragon X, plus the first
build) run at releases, with the official benchmark.

---

## 8. Reading the results

- **Per cell, against the best other sort of that cell.** Not against our
  previous version only, not against one chosen rival, and not as a mean.
- **Won / tied / lost with an explicit threshold** (3 % per cell, the
  absolute floor of 2 ns per sort).
- **Lost cells listed**, with their size and ratio, and kept in the
  published results, small ones included. A loss of 7.5 ns on an array of
  500 keys (`u32`, all keys equal, on the Ryzen in 2.1.9: 1.13 times
  blazing-radix's time) is a loss; saying so in absolute terms is more
  useful than hiding it.
- **The scale of small arrays.** Below a few thousand keys, even a ratio of
  2 is a gap of a few microseconds, sometimes only nanoseconds. A single
  interrupt, a context switch, a page fault or a burst of cache misses
  elsewhere in the program costs as much or more, so in real use the gap is
  lost in noise of another order of magnitude. Such cells are counted, but
  read with their absolute time next to the ratio.
- **Ratios and times.** The bench files give the time per key of each sort,
  not only ratios, so anyone can check the absolute cost.

The bench viewer (`website/viewer.html`, a static page) loads a bench CSV and
shows time against size per sort, a grid of ratios, bars per
distribution, and the summary tables, with the noise band and the absolute
floor applied.

---

## Appendix: the commands

| Command | What it does |
|---|---|
| `make bench-type T=u16` | The official benchmark of one type: cold, new pages for every large buffer, 12 M keys per measurement, median of 11, generic build; std, voracious 1.x and the two or three fastest rivals of the type (`BENCH_SORTS=best`) |
| `make bench-16` | u16 and i16, generic then native |
| `make bench-type-placed` + `tools/bench_placements.py` | The official benchmark over six code placements, a range per cell |
| `make abench-align` + `tools/ab_align.py` | A work bench over several code placements (six by default) |
| `bench-vora/examples/ab_u32.rs`, `ab_u16.rs`, `ab_i16.rs` (feature `ab`) | The work benches: variants by name, cold mode, `CHECK=1`, CSV for the viewer, profiling mode, decision trace per cell |
| `make trace`, `make trace-write` | Decision trace against the reference of this CPU; rewrite the reference |
| `make lint`, `make test` | Clippy at every work commit; the full correctness tests at releases |
| `website/viewer.html` | The bench viewer, with the noise rules applied |
| `FRESH=1` | New pages from the system for every buffer of 128 KiB or more |
| `malloc_trim` before each measurement (Linux) | Freed memory given back to the system |
| Thread pinning (Windows) | The fastest class of cores |

---

## What we would tell ourselves at the start

1. Decide what a "call" is in real life, and measure that.
2. Run old and new in the same process, interleaved, in random order, with
   the output checked.
3. Measure the noise (A/A) before believing a difference.
4. Expect the code placement to move hot loops by tens of percent; measure
   over several placements before keeping a change.
5. Build what users build.
6. Make a round of measurement cheap, or you will stop doing it.
7. Read every cell, and publish the losses.
