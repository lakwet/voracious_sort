# Engineering for radix sort

*Last updated: 13 December 2026. voracious_radix_sort 2.1.10 in progress. Written with Claude (Anthropic's AI model), from the project's development journal.*

A radix sort is a simple algorithm: count the keys by digit, compute where
each digit's keys start, copy every key to its place, repeat for the next
digit. On paper it is linear. On a real processor, almost all of its time
goes to things the algorithm does not talk about: how the counters wait on
each other, which cache the tables live in, how many write streams the copy
opens, whether the memory is new, which instructions the compiler emitted.

This post lists the engineering methods voracious uses to make a radix sort
fast on real machines, one by one: what each one is, why it pays, and an
example from our own measurements. It does not cover the algorithms (which
engine for which input); it covers how an engine is built.

Our machines: an AMD Ryzen 9 3950X (Zen 2), an Intel Core Ultra 9 185H, an
old Intel Core i5-4690K (Haswell, used as a test machine), a Snapdragon X
Elite laptop (ARM) and an Apple M2. A method is kept only when it holds on
several of them.

---

## 1. The radix sort in one picture

An LSD (least significant digit first) radix sort of 32-bit keys with 8-bit
digits makes four passes. Each pass reads every key once to count it, and
once more to copy it to its place in a second buffer:

```text
keys:      0x1A2B3C4D  0x0F00AA01  0x1A2B3C02 ...
                   ^^          ^^          ^^     digit of pass 1 (low byte)

1. histogram   count[d] += 1 for each key's digit d       (256 counters)
2. prefix sum  start[d] = count[0] + ... + count[d-1]
3. scatter     out[start[d]++] = key                      (256 write streams)
4. swap buffers, next digit (pass 2: bits 8-15, ...)
```

Every method below attacks one of these steps: fewer passes, cheaper
counting, cheaper scattering, less memory touched, less work before the
sort even starts.

---

## 2. Fewer passes over the keys

Each pass reads and writes the whole array; outside the caches, a pass costs
what the memory bandwidth allows, whatever the code does. The first lever is
to make fewer of them.

**Skip the digits that do not vary.** All the histograms are counted in one
read of the keys. A digit whose histogram has a single non-empty bucket
moves nothing: its pass is skipped.

*Example.* Keys between 0 and 100 000 never use their top byte: the LSD
makes three passes instead of four.

**Wider digits when they save a pass.** With 11-bit digits, 32-bit keys need
3 passes instead of 4, at the price of 2048 counters instead of 256 and 2048
write streams. It pays while the tables and the streams stay in the cache;
the limit is read from the machine's caches, not tuned by hand.

*Example.* On the Ryzen, 11-bit digits pay up to about 262 000 keys (its L3
holds the streams); on the Haswell, up to 65 000-98 000 keys (a smaller L3).
The threshold is a formula of the L3 size, so each machine gets its own.

**Sort only the bits that vary.** The minimum and maximum of the keys give
their span. Keys between 1 000 000 and 1 065 535 vary on 16 bits only:
subtracting the minimum turns them into 16-bit keys, two passes.

```text
keys - min:   0x0000F3A1  0x00000012  0x0000A0C4 ...
                    ^^^^ the only bits that vary: 2 passes of 8 bits
```

---

## 3. Counting without waiting on yourself

The histogram is a loop of `count[digit] += 1`. When two keys in a row have
the same digit, the second increment has to wait until the first one is
written back: a dependency through memory, a few cycles each time. On
inputs with few values (or one value repeated in long runs), the whole loop
crawls at the speed of that dependency.

**Several counter tables ("lanes").** Key `i` goes to table `i % 4`; the
tables are summed at the end. Four increments of the same value are now
independent.

```text
keys:    7  7  7  7  7  7  7  7
table:   0  1  2  3  0  1  2  3     four chains instead of one
sum:     count[7] = t0[7] + t1[7] + t2[7] + t3[7]
```

*Example.* The window counting sort of narrow ranges uses 4 lanes. Removing
them on inputs whose keys do not repeat nearby (one table instead of four,
less to clear and sum) looked like a saving; measured, that version was
slower than the four-lane one on 22 of 55 cells on the Surface: even spread
keys gain from the independent chains.

**The width of the counters.** A table of 16-bit counters is half the size
of a 32-bit one, but each increment is a 16-bit read-modify-write. On AMD's
Zen 2 that is the bottleneck.

*Example (measured for 2.1.10).* The 8-bit counting sort used 16-bit counters up to 65 535
keys. On the Ryzen 9 3950X it lost to blazing-radix on 76-115 of 124 cells
per size from 5 000 to 65 535 keys. With 32-bit counters: 0-3 per size; over
the whole measure, cells lost went from 482 to 11 (u8) and 619 to 26 (i8)
of 1488. On Intel and ARM, 32-bit counters were slower at 500-1000 keys:
they are used on AMD cores only (section 12).

---

## 4. Branches: predictable or absent

A mispredicted branch costs 15-20 cycles; a sort that tests each key against
something unpredictable pays it on half of them.

**Branch-free code.** A condition becomes arithmetic: a comparison gives 0
or 1, added to an index; a selection picks one of two values without a
jump.

*Example.* Setting a dominant value aside (one value holding most keys,
like 90 % zeros) compacts the other keys in one pass:

```rust
let mut r = 0;
for j in 0..n {
    let x = arr[j];
    arr[r] = x;              // always written
    r += (x != v) as usize;  // advances only for the other keys
}
```

No branch on `x != v`: the loop costs the same whatever the proportion of
`v`.

**One loop shape per call.** Instead of testing a property inside the loop,
test it once and run a loop specialised for the answer (a generic constant,
see section 10).

---

## 5. Memory: caches

**Tables sized from the caches.** Every table size or threshold that depends
on a cache is computed from the cache sizes the system reports at run time
(`cache::budget`), never a constant tuned on one machine. A table that fits
in L1 on one CPU may spill to L2 on another.

*Example.* The Apple M2 reports a 16 MiB L2 for its performance cores and 4
MiB for its efficiency cores. Reading the wrong one (the smallest, as the
system lists it first) made every cache-sized decision on that machine too
small; the fix reads the caches of the fastest cores.

**4 KiB aliasing.** Addresses that differ by a multiple of 4096 bytes map to
the same cache sets, and the processor may think a load depends on an
earlier store to another address. When the heads of the scatter's buckets
happen to sit at such distances, the scatter stalls.

**Staging buffers.** The scatter writes each key into a small buffer per
bucket (one cache line); a full buffer is copied to the output at once.
The output sees whole-line writes, the buffers stay in L1, and the 4 KiB
coincidences between bucket heads no longer matter.

```text
key -> buffer[digit] (16 keys = 64 bytes, in L1)
       buffer full -> one 64-byte copy to out[start[digit]..]
```

**The cache line is read, not assumed.** Apple's cores have 128-byte lines,
x86 and the Snapdragon 64; the staging buffers follow the line size the
system reports.

---

## 6. Memory: allocation, the stack, new pages

In real programs a sort is called once on its data, not a thousand times in
a loop with a buffer kept warm. voracious is measured that way ("cold"
calls: new arrays, new buffers each time), and that makes allocation
visible.

**Small tables on the stack.** A heap allocation costs a call into the
allocator and, for a large buffer, page faults on first touch. A table of a
few KiB on the stack costs nothing to create.

*Example (measured for 2.1.10).* The counting sort of narrow ranges allocated its table
on the heap at every call (about 4 KiB at 1000 keys). On the stack: cells
lost against blazing-radix on the narrow-range shapes went from 18 to 12
(u32) and 22 to 14 (i32) on the Surface, 19 to 14 and 22 to 17 on the Ryzen,
with no cell slower anywhere.

**Do not clear what will be overwritten.** A buffer that the scatter fills
completely needs no zeroing: `MaybeUninit` leaves it as it is.

**Page faults.** The first write to each 4 KiB page of new memory costs a
trip into the kernel (16 KiB pages on Apple, four times fewer faults). On
large arrays a new output buffer can cost as much as a pass; the counting
table of 16-bit keys on the stack instead of new memory was up to 1.5x
faster at 200 000-1 000 000 keys.

**No buffer kept between calls.** Keeping a buffer from one call to the next
would win benchmarks and lose real programs (memory held for nothing,
another thread's cache polluted). voracious does not, and its benchmarks do
not let it.

---

## 7. Writing the output: fixed blocks

A counting sort ends by writing each value as many times as it was counted.
With many short runs, a length-dependent loop per value (or a call to
`memset`) costs more than the stores.

**Fixed-width stores, overwritten afterwards.** Each run is written with
blocks of 16 copies (one or a few vector stores), even if the run is
shorter; the next run, written later and further on, overwrites the extra
copies. Only the last runs, near the end of the array, are written exactly.

```text
value 3, count 5:   3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3      (16 written)
value 4, count 7:             4 4 4 4 4 4 4 4 4 4 ...    (starts at 5: overwrites)
result:             3 3 3 3 3 4 4 4 4 4 4 4 ...
```

*Example.* For 8-bit keys, writing the runs this way instead of a `memset`
per value took 500-key arrays from 1.69 to 1.01 ns per key on the Surface.

---

## 8. Reading less, reading wide

**Read several keys at once.** For 8-bit keys, one 64-bit load brings 8 keys;
shifts extract them.

**Read before you write.** The scatter loads several keys, computes their
destinations, then stores them: the load latencies overlap instead of
following one another.

**Apply the transformation once, not per key.** Signed 8-bit keys are
counted in the order of `key ^ 0x80` (the sign flipped). Rather than flipping
each key, count the raw bytes and read the table starting from its middle:
the negative values' counters come first.

```text
raw counts:   [0 .. 127 | 128 .. 255]
read order:   [128 .. 255 | 0 .. 127]   = -128 .. -1, then 0 .. 127
```

*Example (measured for 2.1.10).* On the Haswell, i8 became faster on 1147 of 1488 cells,
slower on 17; cells lost against the best rival went from 999 to 764.

---

## 9. SIMD: one instruction, several keys

A vector register holds 4 (SSE2, NEON) to 8 (AVX2) 32-bit keys; one
instruction works on all of them.

**Sorting networks.** Small arrays are sorted by a fixed sequence of
compare-exchange steps (min and max of two registers), with no branch at
all, then merged.

```text
lane:   a b c d          min/max between pairs of lanes, in a fixed order:
step 1: (a,b) (c,d)      every step is one vector min and one vector max
step 2: (a,c) (b,d)
step 3: (b,c)            4 keys sorted in 3 steps, the same steps for any input
```

**Compare a key with several values at once.** To count an input of at most
4 distinct values, each key is compared with the 4 values in one
instruction; the counts are sums of the comparison masks.

**Detected at run time.** A generic build of a Rust crate cannot assume AVX2
on x86: the code checks the processor once and takes the AVX2 path when
it can, the scalar one otherwise. NEON is always there on 64-bit ARM.

---

## 10. The compiler

**One version of the code per case.** Generic constants (`const` generics in
Rust) produce one copy of a loop per value of a parameter (the digit width,
the number of lanes, whether a sign is flipped): no test inside the loop.

**Inlining on purpose.** Small hot helpers are inlined (`#[inline(always)]`),
rare cold paths are kept out of the hot loop (`#[inline(never)]`), so the
loop stays small enough for the processor's micro-op cache.

**No bounds checks in hot loops.** Indices proven in range (`as_chunks`,
masks, `get_unchecked` with the proof in a comment) remove a compare and a
branch per access.

**Read the assembly.** A variant that "should" be faster sometimes compiles
to the very same instructions: LLVM folds a multiplication by a power of two
into a shift. Count the instructions before believing a measure.

---

## 11. Instructions that differ between processors of one family

Two x86 processors run the same code at different speeds when one
instruction costs differently.

*Example.* Shifting by a variable amount (`shr r, cl`) costs 3 micro-ops on
Intel cores without BMI2 code, 1 with BMI2's `shrx`, and 1 on AMD cores
either way. The radix engines shift digits by run-time amounts, so on Intel
they had 18-27 % of their hot-loop samples on those shifts. voracious now
compiles a BMI2 copy of those engines and calls it on Intel processors that
have BMI2: lost cells at 1000 keys on the i5-4690K went from 36 to 20 (u32);
on AMD, where nothing is gained, the plain code stays.

---

## 12. A robust default, then specialisations

blazing-radix was tuned on one machine and holds up well on all of ours: it
has few settings that depend on the machine. Every threshold tuned on one
processor is a chance to fall wrong on another. voracious follows two rules:

1. **A default that holds everywhere**, built from facts that last: the
   cache sizes, the counter width, the number of passes, properties measured
   on the input itself (its span, its distinct values).
2. **Specialisations where the environment is known for sure** (the
   architecture, the vendor, the SIMD detected, the cache sizes), each
   behind one gate and cheap to take back: the default path stays in the
   code and stays measured.

*Example.* The 32-bit counters of section 3 are taken on AMD processors only,
read once from the processor's vendor string; Intel and ARM keep 16-bit
counters, where they are faster. If a future Zen core prefers 16-bit
counters, removing the gate is enough.

---

## 13. Guesses that cost nothing when they are wrong

Before sorting, voracious looks for structure: already sorted, a few
distinct values, a narrow range, a dominant value. These detectors look at a
sample. A wrong guess must not waste the work done (our "no risky bet"
rule), and the sample must not be fooled by a shape it cannot see.

**Build the adversary.** For each guess, build the input that defeats it,
and measure the safeguard on it.

*Example (measured for 2.1.10).* The short sort of 16-bit keys looked at its first 16
keys. On data made of runs of equal values (image rows, run-length data),
those 16 keys are one run: the sort concluded "one dominant value", set it
aside, asked again on the rest, and again, run after run. At 1000 keys it
was 2-3x slower than the standard library's sort. The safeguard: before
setting a value aside, confirm it on 18 keys spread over the whole array
(at least 5 of them, a third of the keys). At 1000 keys: 7.9 down to 2.5 ns
per key on the Surface.

```text
first 16 keys:   7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7   -> "7 is dominant"?
18 spread keys:  7 . . 3 . . 9 . . 1 . . 4 . . 8   -> 7 appears once: no
```

**Keep the work.** When a guess is checked on every key and fails, the pass
already made should serve the fallback: a window counting sort that meets a
key outside its window widens the window and resumes, it does not start
again.

**Detectors share what they read.** Each detector added during development
tends to take its own sample and its own minimum and maximum. Measured as a
whole, these repeated reads cost more than any single test: the detectors
share one sample, and the cheap tests that settle the most inputs come
first.

*Example (measured for 2.1.10).* Sawtooth inputs (runs of rising values in a narrow
range) first tried the repair of nearly sorted arrays, which failed, then
counted the range. Testing the narrow range first, on the same shared sample
and only when 16 spread keys already show a narrow span: 13-20 % faster at
1000 keys, nothing slower elsewhere.

---

## 14. Measuring the engineering

None of the methods above is kept on faith. Each one goes through the same
steps: a copy of the code behind a switch, the decision trace (which inputs
take a different path), a short cold measure of the moved cells against
controls, and, for a batch of changes, one large measure on several
machines, two code placements, cold and warm. How we measure, and how the
measures lied to us before we learned, is told in
[How to benchmark a sort without fooling yourself](01-how_to_bench.md).
