# Engineering for radix sort

*Last updated: 13 December 2026. voracious_radix_sort 2.1.10 in progress. Written with Claude (Anthropic's AI model), from the project's development journal.*

A radix sort is a simple algorithm: count the keys by digit, compute where
each digit's keys start, copy every key to its place, repeat for the next
digit. On paper it is linear. On a real processor, almost all of its time
goes to things the algorithm does not talk about: how the counters wait on
each other, which cache the tables live in, how many write streams the copy
opens, whether the memory is new, which instructions the compiler emitted.

This post lists the engineering methods voracious uses to make a radix sort
fast on real machines, one by one: what each one is, why it pays, and
examples from our own measurements, the ideas that failed included. It does
not cover the algorithms (which engine for which input); it covers how an
engine is built and run.

Our machines: an AMD Ryzen 9 3950X (Zen 2), an Intel Core Ultra 9 185H, an
old Intel Core i5-4690K (Haswell, used as a test machine), a Snapdragon X
Elite laptop (ARM) and an Apple M2. A method is kept only when it holds on
several of them. Times are in nanoseconds per key unless said otherwise;
"cells" are the (distribution, size) pairs of our benchmark grid.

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

Every method below attacks one of these steps: fewer or cheaper passes,
cheaper counting, cheaper scattering, less memory touched, less work before
the sort even starts.

---

## 2. Passes: fewer, and what a pass really costs

Each pass reads and writes the whole array; outside the caches, a pass costs
what the memory allows, whatever the code does. The first lever is to make
fewer of them; the second is to know what one costs.

**Skip the digits that do not vary.** All the histograms are counted in one
read of the keys. A digit whose histogram has a single non-empty bucket
moves nothing: its pass is skipped. Keys between 0 and 100 000 never use
their top byte: three passes instead of four.

**Sort only the bits that vary.** The minimum and maximum of the keys give
their span. Keys between 1 000 000 and 1 065 535 vary on 16 bits only:
subtracting the minimum turns them into 16-bit keys, two passes.

```text
keys - min:   0x0000F3A1  0x00000012  0x0000A0C4 ...
                    ^^^^ the only bits that vary: 2 passes of 8 bits
```

**Wider digits, while their write streams fit.** With 11-bit digits, 32-bit
keys need 3 passes instead of 4, at the price of 2048 counters and 2048 write
streams instead of 256. It pays only while those streams stay in the cache.

*Example.* Our 32-bit LSD once allowed 11-bit digits up to 4 million keys,
and was slowest at 3 million keys (4.75 ns per key, against 3.03 at 600 000
and 3.84 at 10 million): past about 786 000 keys the 2048 streams left the
cache. Tying the limit to the cache size: uniform keys at 3 million 4.40 →
3.92, clustered keys 5.11 → 4.18 (Snapdragon X).

**The same rule lands at a different size on each machine.** The limit is
written as a fraction of the L3 (keys and buffer within an eighth of it), so
it reaches about 262 000 keys on the Ryzen and 65 000 on the Haswell, with a
smaller L3. Written as one number tuned on one machine, it would be wrong on
the other.

**What one pass costs, by digit width.** One pass over 100 million 64-bit
keys on the Ryzen: 2.8-3.3 ns per key for digits of 7 to 10 bits, 5.0 for 11
bits, 5.8 for 12 bits (a plain copy: 0.65). Beyond 10 bits the price of a pass
doubles: saving a pass with wider digits can cost more than it saves once the
data has left the caches.

**Count the write streams, not the passes.** Out of cache, a pass costs by
the number of buckets it actually writes to. On 1 million keys with 8
distinct values, our LSD makes 3 passes, two of them with only 16 occupied
buckets: cheap. A "packed bits" variant with 2 passes over 256 full buckets
was slower.

---

## 3. Counting without waiting on yourself

The histogram is a loop of `count[digit] += 1`. When two keys in a row have
the same digit, the second increment has to wait until the first one is
written back: a dependency through memory, a few cycles each time. On
inputs with few values (or one value repeated in long runs), the whole loop
crawls at the speed of that dependency.

*Example.* A counting sort with one counter table, on 8-bit keys all equal:
2.67 ns per key, six times slower than on random keys.

**Several counter tables ("lanes").** Key `i` goes to table `i % 4`; the
tables are summed at the end. Four increments of the same value are now
independent.

```text
keys:    7  7  7  7  7  7  7  7
table:   0  1  2  3  0  1  2  3     four chains instead of one
sum:     count[7] = t0[7] + t1[7] + t2[7] + t3[7]
```

*Example.* The histogram of our float LSD went from 2.3 ns per key (35 % of
the sort) to 0.75 with four lanes, a layout fixed at compile time and no
bounds checks: three causes, not one.

**Lanes cost cache.** Four tables are four times the memory. With 46 000
counters (a 184 KB table, more than the 96 KB L1 of the Snapdragon X), one
lane costs 0.50 ns per key and four lanes 0.60-0.66. From 8192 counters on,
one lane: Normal-distributed keys at 100 000 keys 0.95 → 0.79, at 3 million
0.84 → 0.65.

**The best lane count depends on the core.** Under 4096 keys, one lane was
faster on the Ryzen on 46-49 of 49 cells (up to 1.34x), and 1.3-1.8x slower
on the Snapdragon X: one lane on x86, more on ARM.

**Narrow counters, many lanes, vectorised.** Booleans are counted in 32
lanes of 8-bit counters, emptied every 255 rounds before they overflow: the
compiler turns the loop into vector adds. 1.43-1.80x faster than before,
about 0.04 ns per key from 100 000 keys, close to the memory bandwidth.

**Prefix sums as independent chains.** Summing four tables of 256 counters
one after the other is 1024 dependent additions. Interleaving them gives four
independent chains. On the Snapdragon X, the LSD became faster by 2-7 % at
300 to 2000 keys (70-110 ns per sort); on the Haswell it never won, on the
Ryzen it changed nothing. Kept on ARM only: the same idea, opposite results
on cores of different widths.

**The width of the counters.** A table of 16-bit counters is half the size of
a 32-bit one, but each increment is a 16-bit read-modify-write, and the
processors disagree on what that costs.

*Examples.*
- On the Haswell (256 KiB of L2), 16-bit counters made a counting sort 10-38 %
  faster (uniform keys at 10 million 1.85 → 1.36); on the Ryzen (512 KiB of
  L2) they made it 10-22 % slower. Rule: 16-bit counters only on Intel, and
  only when the 32-bit table would not fit half the L2.
- 2.1.10: the 8-bit counting sort used 16-bit counters up to 65 535 keys, and
  lost to blazing-radix by 4-33 % from 5 000 to 65 000 keys on the Ryzen,
  where 16-bit read-modify-writes are the bottleneck. With 32-bit counters on
  AMD cores, cells lost over the whole measure went from 482 to 11 (u8) and
  619 to 26 (i8) of 1488. On the Haswell and the Snapdragon X, 32-bit
  counters were slower on 28 of 31 cells at 500-1000 keys: they keep 16-bit
  counters.

**Counters that cannot overflow.** 32-bit lanes overflow silently after 4.29
billion occurrences of one value. The lanes are emptied into 64-bit totals
every 2^30 keys: 0-3 % of cost, even in the test build that empties them
every 4096 keys to exercise the path.

---

## 4. Branches: predictable, absent, or put back by the compiler

A mispredicted branch costs 15-20 cycles; a sort that tests each key against
something unpredictable pays it on half of them.

**Branch-free code.** A condition becomes arithmetic: a comparison gives 0
or 1, added to an index; a selection picks one of two values without a
jump. Setting a dominant value aside (one value holding most keys) compacts
the other keys in one pass:

```rust
let mut r = 0;
for j in 0..n {
    let x = arr[j];
    arr[r] = x;              // always written
    r += (x != v) as usize;  // advances only for the other keys
}
```

*Examples.*
- A small counting sort with one unpredictable branch per counter (counts of
  0, 1 or 2 at random): 7.1 → 2.74 ns per key once branch-free with four
  tables. At small sizes, an unpredictable branch per key costs more than
  everything else.
- Splitting floats by their sign with a branch: 3.35 ns per key at 1 million
  keys; branch-free: 1.10.
- Branch-free positions on the top digit only: that pass 1.29 → 0.67 ns per
  key. Applied to every pass: 5-40 % slower. It pays where buckets are few
  and unbalanced, not everywhere.

**The compiler may put the branch back.** LLVM turns some branch-free code
back into branches, differently on each architecture: on x86 it turns a mask
into a jump but honours `select_unpredictable` (a conditional move); on
64-bit ARM it is the other way round. The branch-free merge we wrote was
4-19 % slower than expected until the assembly showed the jumps; an empty
`asm!` barrier on the comparison forced the flag-to-mask form, and the
two-ended merge went from 3.5-3.7 to 1.75 ns per key.

**Sometimes the branch is right.** On predictable data (a merge of long
runs), a branch costs nothing and a branch-free loop is a chain of loads,
compares and increments. A merge kept a real branch for those inputs: floats
in ascending saw teeth at 10 000-50 000 keys 6.1-6.3 → 2.7-3.0 ns per key;
the branch-free merge on "pipe organ" data (up then down) had been 1.2 → 2.0.

**Mispredictions are not always the cost.** On a 200 000-key input where
memory dominates, removing them (51 million → 2.4 million) took the time from
5.09 to 4.97 ns per key only.

---

## 5. Independent chains: merges

A merge loop is a chain: the next comparison waits for the load the previous
one chose. Processors run several chains at once; one chain leaves them idle.

**Two chains.** Merging from both ends at once (the smallest keys from the
front, the largest from the back) gives two independent chains: pipe organ
u32 at 10 000-1 000 000 keys 1.1-1.2 → 0.74-0.92 ns per key.

**Indices in registers.** A 4-way merge with its four positions in registers:
2.1 ns per key for two merge levels; the same with the positions in an
array: 6.4.

**Four interleaved streams.** A vector merge of four streams cut at equal
ranks (NEON): 1.00 → 0.43 ns per key from 10 000 to 10 million keys.

*Rejected.* A loser tree (fewer comparisons, the classic k-way merge): 4.0-4.2
ns per record per level against 2.2-2.6 for two levels of 4-way merges: one
chain waits on each load, and fewer comparisons do not pay when latency is
the limit. A merge path split into four chains on pipe organ data: 0.98-1.06,
nothing gained, because that merge is bound by loads and stores per key, not
by latency.

---

## 6. Caches: sizes read on the machine, from the right core

**Tables sized from the caches.** Every table size or threshold that depends
on a cache is computed from the cache sizes the system reports at run time,
never a constant tuned on one machine. But first check that a constant is a
cache size at all: the leaf size of our float sort looked like one, and
turned out to be a number of passes (f64 at 4 million keys: 4.89 ns per key
at the right leaf, 5.94 at the one derived from the cache).

**One cache per decision.** A loss on the Core Ultra at 10 million keys came
from a threshold read on the L2 (2 MiB) where the decision depended on the
L3: with the right cache, uniform u32 keys 9.1 → 5.8 ns per key, keys with a
fixed 20-bit prefix 10.3 → 4.1.

**Hybrid processors report their smallest cores.** The Apple M2 has a 16 MiB
L2 for its performance cores and 4 MiB for its efficiency cores; the system
lists the small one first. A Zen 5 laptop (Ryzen AI 9 HX 370) reported the
8 MB L3 of its compact cores instead of 16 MB; the Core Ultra's L1 read 32
KiB instead of 48. We now read the caches of the fastest core class. On the
M2: u32 at 1 million keys, cells won / tied / lost 37/3/13 → 43/7/3.

**The cache line is read, not assumed.** Apple's cores have 128-byte lines,
x86 and the Snapdragon 64; the staging buffers follow the size the system
reports.

**A table larger than the cache can still win.** Counting 16-bit-wide
character keys directly needs 4.4 MB of counters: 7.0 ns per key at 600 000
keys (the radix sort: 2.1), but twice as fast at 10 million (1.8 against
3.6). Rule: count directly when the counters fit half the L2, or when there
are at least four keys per counter. u32 saw teeth at 3-10 million keys:
4.2-5.7 → 0.7-1.2 ns per key.

---

## 7. 4 KiB aliasing: staging and mixed indices

Addresses that differ by a multiple of 4096 bytes map to the same cache sets,
and the processor may think a load depends on an earlier store to another
address. When the write heads of the scatter's buckets fall at such
distances, the scatter stalls.

*Example.* Floats holding integer values: one byte pass took 4.5-7.4 ns per
key instead of 0.45. The bucket heads fell on 9 of the 64 possible line
positions, up to 46 buckets on one.

**Staging buffers.** The scatter writes each key into a small buffer per
bucket (one cache line); a full buffer is copied to the output at once. The
output sees whole-line writes, and the 4 KiB coincidences no longer matter:
4.5-7.4 → 0.8-1.2 ns per key.

```text
key -> buffer[digit] (16 keys = 64 bytes, in L1)
       buffer full -> one 64-byte copy to out[start[digit]..]
```

**Only where they pay.** Staging is an extra copy: in cache it costs more
than it saves, and 2048 staging buffers of 64 bytes (128 KB) do not fit an
L1: they evict each other (+54 %). It is used out of cache, with 8-bit
digits, when the bucket heads are crowded.

**Counting tables alias too.** 16-bit keys that are all multiples of 256 use
256 counters exactly 1 KB apart, all in the same cache sets: 4.3 ns per key.
Counting `k ^ (k >> 8)` instead of `k` (a bijection: the order is recovered
when the table is read) spreads them: 0.30-0.38. It is used only when 16
spread keys share their low byte, as it costs 3-6 % otherwise.

---

## 8. Beyond the caches: TLB, pages, write streams

The TLB holds the page translations; each page the scatter writes to needs
one. Past the caches, the number of pages written at once matters as much as
the number of bytes.

**Fewer write streams.** An in-place MSD pass over 100 million keys on the
Snapdragon X: 1.44 ns per key with about 100 buckets, 1.53 with 400, 1.82 with
1600, 2.94 with 7300. Its number of buckets is capped at 1024. On the Ryzen,
an 18-bit MSD digit meant a 4 MB histogram and a cache miss per key: capped
at 12 bits, the sort took 0.58 of the time at 10 million keys.

**Permute by blocks.** Beyond four times the largest cache on x86, the keys
are moved by blocks of 64 (the idea of IPS²Ra) instead of one by one: the
permutation of 100 million keys on the Ryzen 6.2 → 3.8 ns per key, second
level TLB misses about 15 million → 4.7 million. Near the cache it loses
(10 million keys 7.5 → 8.8), hence the threshold. On the Snapdragon X it
changes nothing: a key-by-key permutation stays flat at 1.41-1.43 ns per key
from 10 to 200 million keys, there is no TLB wall to remove.

**Large pages change the limits.** With 16 KiB pages (Apple), each TLB entry
covers four times more memory, and 11-bit digits pay far longer. Lifting the
11-bit limit when pages are 16 KiB or more: f32 at 30 million keys on the M2,
cells won / tied / lost 29/3/16 → 42/2/4. On the Snapdragon X (4 KiB pages)
the same change lost at 5-10 million keys. The page size decides, not "ARM".

---

## 9. Non-temporal stores and write-combining

A non-temporal store writes to memory without first reading the line into
the cache: it saves the read and does not evict useful data, but it is slow
if the data is read again soon.

*Example.* The 16-bit counting sort writes its output with non-temporal
stores (AVX2 `stream` + `sfence` on x86, `stnp` on ARM) only above twice the
last cache:

| machine | 1M keys | 10M keys | 30M keys |
|---|---|---|---|
| Ryzen | +7 to +25 % (slower) | about 0 | −5 to −9 % |
| Haswell | | −10 to −13 % | −6 to −15 % |
| Snapdragon X | | | −3 to −10 % |

*Rejected.* Software write-combining buffers in the float LSD on the
Snapdragon X: 13-76 % slower, memory was not its bottleneck. An LSD writing
through cache-line buffers with non-temporal stores on ARM: 1.6x slower, the
non-temporal stores won back 2-4 %. The wall of a scatter out of cache is
the TLB and the partial lines, not the bandwidth: a uniform scatter of 10
million keys costs about 0.75 ns per key when `memcpy` costs 0.16.

---

## 10. Memory: the stack, new pages, what to reserve

In real programs a sort is called once on its data, not a thousand times in
a loop with a buffer kept warm. voracious is measured that way ("cold"
calls: new arrays, new buffers each time), and that makes allocation
visible.

**The fixed cost of a call.** Fitting time = fixed + slope × n on small
arrays, our first LSD cost about 900 ns + 3.5 ns per key, blazing-radix
about 200 ns + 2.3. The fixed part was small heap vectors per call and tests
made key by key. On the stack, with constant digits checked in one read: f32
at 256 keys 7.41 → 4.57 ns per key.

**Small tables on the stack.** The 65 536 counters of the 16-bit counting
sort were a new heap table at every call: 64 page faults of 4 KiB each. On
the stack: 0.67 of the time at 200 000 keys on the Ryzen, 0.88 at 1 million.
With 16 KiB pages (16 faults) nothing changed. The stack has limits too
(1 MB on a Windows main thread): large tables stay on the heap.

**Page faults have a price per machine.** About 1.3 µs per 4 KiB page on the
Ryzen: a new buffer of n/2 64-bit keys costs about 1.3 ns per key at 10
million keys. An out-of-place MSD that wins warm (0.80-0.89 of the time at
100 000-1 000 000 keys on the Ryzen) loses 1.3-2.2x cold, on the faults of
its new buffer alone.

**Fault the buffer before using it.** Page faults interleaved with a merge
cost twice as much as touching the pages first (7.0 against 3.0 + 1.4 ns per
key). After a refactor, LLVM removed our "useless" write of the buffer (its
bytes were never read): one volatile write per page keeps it.

**Reserve only what will be touched.** A buffer reserved for n/2 keys paid
faults even when the plan used little of it; reserving only the short run
the plan merges turned a losing case (ascending with a random tail) into
0.92-0.96 of the time.

**Do not clear what will be overwritten.** A buffer that the scatter fills
completely needs no zeroing: `MaybeUninit` leaves it as it is.

**No buffer kept between calls.** Keeping a buffer from one call to the next
would win benchmarks and lose real programs (memory held for nothing,
another thread's cache polluted). voracious does not, and its benchmarks do
not let it.

---

## 11. Writing the output: fixed blocks

A counting sort ends by writing each value as many times as it was counted.
With many short runs, a length-dependent loop per value (or a call to
`memset`) costs more than the stores.

**Fixed-width stores, overwritten afterwards.** Each run is written with
blocks of fixed width (one or a few vector stores), even if the run is
shorter; the next run, written later and further on, overwrites the extra
copies. Only the last runs, near the end of the array, are written exactly.

```text
value 3, count 5:   3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3      (16 written)
value 4, count 7:             4 4 4 4 4 4 4 4 4 4 ...    (starts at 5: overwrites)
result:             3 3 3 3 3 4 4 4 4 4 4 4 ...
```

*Example.* The 16-bit counting sort with blocks of 32: uniform keys at 1
million 0.67 → 0.58 ns per key. Choosing 16 or 32 for each value is an
unpredictable branch (counts around 15) and lost the gain; choosing once per
call, from 256 spread counters: 0.69 → 0.55 (blazing-radix: 0.56).

**Skip the empty counters by blocks.** 43 % of the writing loop was the test
"is this counter empty?". Testing 16 counters at once: 15-20 % faster for
16-bit keys at 200 000 keys on the Ryzen, no loss in six code placements.

---

## 12. Reading: wide loads, a transformation applied once

**Read several keys at once.** The 16-bit counting sort reads 4 keys with
one 64-bit load and extracts them with shifts. Found by reading a rival:
blazing-radix's i16 sort was 13 % faster than its own u16 one, because the
sign flip made LLVM load four keys at once, and Zen 2 does two loads per
cycle. With wide loads: 10-20 % faster on the Ryzen from 200 000 keys, 3-13 %
on the Snapdragon X.

**The machines disagree.** For 8-bit keys, reading bytes one by one beat
64-bit words on the Haswell (25-28 of 30 cells at 1000-100 000 keys) and lost
on the Ryzen (22-27 of 30, 1.2-1.4x slower). Words are kept: the Haswell does
not decide alone.

**Apply the transformation once, not per key.** Signed 8-bit keys are
counted in the order of `key ^ 0x80` (the sign flipped). Rather than flipping
each key, count the raw bytes and read the table starting from its middle:
the negative values' counters come first.

```text
raw counts:   [0 .. 127 | 128 .. 255]
read order:   [128 .. 255 | 0 .. 127]   = -128 .. -1, then 0 .. 127
```

*Example (2.1.10).* On the Haswell, i8 became faster on 1147 of 1488 cells,
slower on 17; cells lost against the best rival went from 999 to 764.

---

## 13. SIMD: one instruction, several keys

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

*Examples.* A network for 9 keys pruned from a Batcher network: 28
comparators instead of 63, checked on every 0/1 input (the 0-1 principle).
Our first vector networks, with merges of variable length, were 2x slower
than turbosort; with merges of constant size in registers, faster warm (128
uniform keys: 1.10 against 1.36). Called at the end of our decision chain,
they won 0 of 49 cells cold; called first, 40 of 49: the cold code crossed
before them ate the gain. On the Haswell, with one shuffle port, an 8x8
transpose of 24 shuffles stays slower than turbosort.

**Compare a key with several values at once.** To count an input of at most
4 distinct values, each key is compared with the 4 values in one
instruction; the counts are sums of the comparison masks: 1.6-6.1x faster on
those inputs.

**Explicit vectors where the compiler stops.** A rank sort of 64 8-bit keys
left to the compiler turned `||` and `&&` into branches; written with NEON
and SSE2 intrinsics: 2.14 ns per key, against 4.09 for our counting sort and
3.41 for blazing-radix.

**Instruction sets have holes.** SSE2 has no unsigned 32-bit comparison and
no 64-bit equality: the x86 scan compares signed values, and the "all keys
equal" test ORs the XORs of blocks of 1024 keys. The minimum and maximum of
64-bit keys compiled to a chain of conditional moves (about 40 % of a sort's
body on x86); an AVX2 version chosen at run time: 30-40 cells of 49 faster on
the Ryzen. 64-bit ARM vectorises the plain loop by itself.

**The same instruction set, different cores.** Computing digits with AVX2 was
faster on the Haswell (29-32 cells won) and slower on the Ryzen (28-31
lost): Zen 2 splits 256-bit operations into two 128-bit halves, and going
back to scalar code costs. A vector merge of 64-bit keys lost to the scalar
one (0.97 against 0.74 ns per key): about 7 vector operations per key, and
NEON holds only two 64-bit lanes.

**Detected at run time.** A generic build of a Rust crate cannot assume AVX2
on x86: the code checks the processor once and takes the AVX2 path when it
can, the scalar one otherwise. NEON is always there on 64-bit ARM.

---

## 14. The compiler

**One version of the code per case.** Generic constants (`const` generics in
Rust) and generic closures produce one copy of a loop per case (digit width,
lanes, sign): no test inside the loop, and no indirect call. When the key
codecs were passed as function pointers and the compiler stopped inlining
them, the 16-bit counting sort went from 0.36 to 1.2 ns per key.

**Inlining on purpose.** Small hot helpers are inlined, rare cold paths are
kept out of the hot loop, so that it stays small. Unrelated code once moved a
4-way merge round from 2.1 to 17.5 ns; taking the counting block of the LSD
out into its own non-inlined function made the LSD 1.3-1.4x slower. Hot loops
stay in one body.

**No bounds checks in hot loops.** Tables of a power of two indexed by a
masked value need no bounds check: u32 ascending saw teeth at 10 million keys
0.65 → 0.46 ns per key, u64 1 million keys 0.78 → 0.61.

**Read the assembly.** It is the only way to know what was measured:
- a multiplication by a power of two, meant to avoid a variable shift, was
  folded back into that shift by LLVM;
- copies of `[v; 16]` became one call to `memset` per value: 8-bit keys at
  500 keys took 1.69 ns per key, 0.93 once the copies were written as
  multiplications (`v × 0x0101…`);
- returning two tables from an `if` copied them (two `memcpy` of 1 KB).

**`target-cpu=native` can be slower.** On the Snapdragon X, LLVM's
scheduling model for its core made the two-ended merge 3.5-4x slower (0.51 →
1.94 ns per key); the same instructions with the generic model: 0.51. On the
Core Ultra, a native build emitted 186 vector gathers in the counting loops
(0 for a Haswell build): 69 cells over 10 % slower than the generic build
(0.38 → 0.79 at 10 000 keys). A volatile read in that loop, only when the
build targets those processors, stops the gathers: 52-54 of 124 cells faster,
up to 2x. Our reference build is generic.

**Store-to-load forwarding.** Reading with one vector load a buffer just
written byte by byte, one byte off, waits for the stores: 11 ns of fixed cost
in a 64-key sort, gone once the shift was done in registers.

**Code placement.** The same instructions placed differently run at
different speeds: on the Haswell, a 57-byte loop spanning 2 or 3 windows of
32 bytes of the micro-op cache ran at 0.59 or 0.76 ns per key
(`dsb2mite_switches.penalty_cycles` 0.8 million against 29.6 million). On
the Ryzen, aligning loops on 16 or 32 bytes moved 26 of 93 cells by more than
5 %. Run-time A/B switches inside hot functions made it worse (forced reloads
from the stack): removing 47 of them, the Haswell's unstable cells went from
39 to 7 of 155. Every change is therefore measured in two code placements.

---

## 15. Instructions and systems that differ

**Variable shifts.** A shift by a variable amount (`shr r, cl`) costs 3
micro-ops on Intel cores without BMI2 code, 1 with BMI2's `shrx`, and 1 on
AMD cores either way. Our radix engines shift digits by run-time amounts: on
the Haswell, 18-27 % of their hot-loop samples were on those shifts. A copy
of those engines compiled with BMI2 runs on Intel processors that have it: on
the Haswell the 64-bit DLSD won 26-37 cells per size and lost 0-1. On the
Ryzen it gains nothing and moves code: the plain engines stay there. With
BMI2 the Haswell's loops also stopped depending on their placement (10.0
billion → 0.86 billion micro-ops from the legacy decoders).

**`memmove` on Windows x86.** Overlapping copies of less than 64 bytes are
slow in the Windows x86 C runtime: our reversal of descending runs with one
key out of place took 2.13-2.18 ns per key on Windows x86, 0.48-0.49 on Linux
x86. Our own copy for those blocks: 5000 keys 2.04 → 0.42 ns per key.

**Pinning.** On Windows, CPU sets are a preference: a benchmark thread moved
from core 10 to 12 to 18 during a run. Pinning uses a thread affinity mask,
on a performance core.

---

## 16. A robust default, then specialisations

blazing-radix was tuned on one machine and holds up well on all of ours: it
has few settings that depend on the machine. Every threshold tuned on one
processor is a chance to fall wrong on another. voracious follows two rules:

1. **A default that holds everywhere**, built from facts that last: the
   cache sizes, the page size, the counter width, the number of passes,
   properties measured on the input itself (its span, its distinct values).
2. **Specialisations where the environment is known for sure** (the
   architecture, the vendor, the SIMD detected, the cache sizes, the page
   size), each behind one gate and cheap to take back: the default path stays
   in the code and stays measured.

*Example.* The 32-bit counters of section 3 are taken on AMD processors only,
read once from the processor's vendor string; Intel and ARM keep 16-bit
counters, where they are faster. If a future Zen core prefers 16-bit
counters, removing the gate is enough.

---

## 17. Guesses that cost nothing when they are wrong

Before sorting, voracious looks for structure: already sorted, a few
distinct values, a narrow range, a dominant value. These detectors look at a
sample. A wrong guess must not waste the work done (our "no risky bet"
rule), and the sample must not be fooled by a shape it cannot see.

**Build the adversary.** For each guess, build the input that defeats it,
and measure the safeguard on it.

*Example (measured for 2.1.10).* The short sort of 16-bit keys looked at its
first 16 keys. On data made of runs of equal values (image rows, run-length
data), those 16 keys are one run: the sort concluded "one dominant value",
set it aside, asked again on the rest, and again, run after run: 2-3x slower
than the standard library's sort. The safeguard: before setting a value
aside, confirm it on 18 keys spread over the whole array (at least 5 of
them). At 1000 keys: 7.9 → 2.5 ns per key on the Snapdragon X.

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
first. A sample read at scattered positions is not free either: 64 scattered
reads cost 270 ns at 5000 keys cold, when no prefetcher follows them.

*Example (measured for 2.1.10).* Sawtooth inputs (runs of rising values in a
narrow range) first tried the repair of nearly sorted arrays, which failed,
then counted the range. Testing the narrow range first, on the same shared
sample and only when 16 spread keys already show a narrow span: 13-20 %
faster at 1000 keys, nothing slower elsewhere.

---

## 18. Measuring the engineering

None of the methods above is kept on faith. Each one goes through the same
steps: a copy of the code behind a switch, the decision trace (which inputs
take a different path), a short cold measure of the moved cells against
controls, and, for a batch of changes, one large measure on several
machines, two code placements, cold and warm. The traps we met on the way:

- arrays filled by other threads: their cache lines sit in another core's
  cache, the first pass is slow for a reason unrelated to the sort;
- the branch predictor learns an input repeated identically: a merge
  measured at 1.07 ns per key was really 4;
- the first column of a run was about 7 % faster at 10 million keys on the
  Ryzen, whatever the code;
- the allocator reused freed pages for one sort and not another: 0 page
  faults for a rival in our benchmark, 9766 when called alone;
- machines drift by 20-30 % within an hour: only comparisons made in the same
  process count.

How we measure is told in
[How to benchmark a sort without fooling yourself](01-how_to_bench.md).

---

## 19. Ideas that failed, and why

| Idea | Result | Why |
|---|---|---|
| loser tree for the k-way merge | 4.0-4.2 against 2.2-2.6 ns per record per level | one dependency chain; fewer comparisons do not pay when latency is the limit |
| branch-free merge everywhere | pipe organ 1.2 → 2.0 ns per key | predictable data: the branch was free |
| software write-combining (ARM) | 13-76 % slower | memory was not the bottleneck |
| an `asm!` increment to stop the gathers | 22-23 cells lost on the Ryzen | the compiler assumes the asm touches all memory and serialises the loop |
| a multiplication instead of a variable shift | same instructions | LLVM folded it back |
| one shared work buffer per call; reserving n up front | neutral; +50 % | each page's first touch is paid once either way |
| 16-bit counters everywhere | Haswell faster, Ryzen up to 2.66x slower | the cost of 16-bit read-modify-writes differs |
| "4 equal keys → += 4" without a gate | 40-196 % slower | one unpredictable branch per block |
| out-of-place MSD | 0.80-0.89 warm, 1.3-2.2x slower cold | the page faults of a new buffer |
| rewriting the LSD one key at a time, "like blazing-radix" | 1.2 against 0.35 ns per key per pass | the gap was in the generated code (and blazing-radix works by blocks of 4) |

Not tried yet: software prefetching. An in-place MSD pass with about 1000
write streams is beyond what the hardware prefetchers follow, so it may pay
there.
