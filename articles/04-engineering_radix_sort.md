# Engineering for radix sort

*Last updated: 13 December 2026. voracious_radix_sort 2.1.10 in progress. Written with Claude (Anthropic's AI model), from the project's development notes.*

A radix sort is a simple algorithm: count the keys by digit, compute where
each digit's keys start, copy every key to its place, repeat for the next
digit. On paper it is linear. On a real processor, most of its time goes to
things the algorithm does not mention: counters waiting on each other, tables
that fall out of a cache, the number of places the copy writes to at once,
freshly allocated memory, the instructions the compiler chose.

This post goes through the engineering methods voracious uses on real
machines: how its engines are built, and how the cheap tests it runs before
sorting are organised. For each method: what it is, why it pays, and
examples from our measurements, failures included.

Our machines: an AMD Ryzen 9 3950X (Zen 2), an Intel Core Ultra 9 185H, an
old Intel Core i5-4690K (Haswell, used as a test machine), a Snapdragon X
Elite laptop (ARM) and an Apple M2. Every method is measured on several of
them, and specialised by architecture when they disagree.

A few words used throughout:

- times are in nanoseconds per key unless said otherwise; a "ratio" is the
  new time divided by the old one;
- a "cell" is one pair (input distribution, array size) of our benchmark grid;
  "won / tied / lost" counts cells against the fastest other sort for that
  cell, a tie being within 3 % or under 2 ns per sort;
- "cold" means each sort is called on fresh arrays with freshly allocated
  memory, as in a real program; "warm" means the same memory is reused, as in
  most benchmarks.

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

The methods below each attack one of these steps.

---

## 2. Passes: fewer, and what one really costs

Each pass reads and writes the whole array. Once the data has left the
caches, a pass costs what the memory system allows, so the first lever is to
make fewer passes, and the second is to know what each one costs.

**Skip the digits that do not vary.** All the histograms are counted in one
read of the keys. A digit whose histogram has a single non-empty bucket
moves nothing, and its pass is skipped: keys between 0 and 100 000 never use
their top byte, so three passes instead of four.

**Sort only the bits that vary.** The minimum and maximum of the keys give
their span. Keys between 1 000 000 and 1 065 535 vary on 16 bits only:
subtracting the minimum turns them into 16-bit keys, two passes.

```text
keys - min:   0x0000F3A1  0x00000012  0x0000A0C4 ...
                    ^^^^ the only bits that vary: 2 passes of 8 bits
```

**Wider digits, while their write streams fit.** With 11-bit digits, 32-bit
keys need 3 passes instead of 4, at the price of 2048 counters and 2048
write streams instead of 256. That pays only while the streams stay in the
cache.

*Example.* Our 32-bit LSD once allowed 11-bit digits up to 4 million keys,
and was at its slowest at 3 million keys (4.75 ns per key, against 3.03 at
600 000 and 3.84 at 10 million): past about 786 000 keys the 2048 streams no
longer fit half of the Snapdragon X's L2. With the limit computed from the
cache: uniform keys at 3 million 4.40 → 3.92, clustered keys 5.11 → 4.18.

The limit is now the larger of two cache bounds, one on the L2 and one on
the L3 (keys and buffer within an eighth of it). The same formula lands at
about 262 000 keys on the Ryzen and about 98 000 on the Haswell, whose L3 is
smaller. It is not perfect everywhere: on the Core Ultra the L3 bound goes a
little too far (timestamps at 200 000-300 000 keys, 1.15-1.23x slower), which
we still have to fix.

**What one pass costs, by digit width.** One pass over 100 million 64-bit
keys on the Ryzen: 2.8-3.3 ns per key for digits of 7 to 10 bits, 5.0 for 11
bits, 5.8 for 12 bits (a plain copy: 0.65). Beyond 10 bits a pass costs
one and a half to two times more, so a pass saved with wider digits can cost
more than it saves once the data has left the caches.

**Count the write streams, not the passes.** Out of cache, the cost of a
pass depends on how many buckets it actually writes to. On one of our inputs
of 1 million keys, two of the three LSD passes write to only 16 buckets
each, because the keys vary on few bits there: those passes are cheap. A
variant that packed the varying bits into 2 passes over 256 full buckets was
slower.

---

## 3. Counting without waiting on yourself

The histogram is a loop of `count[digit] += 1`. When two keys in a row have
the same digit, the second increment waits until the first one is written
back: a dependency through memory, a few cycles each time. On inputs with
few values, or long runs of one value, the loop runs at the speed of that
dependency.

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
the sort) to 0.75 with four lanes, a table layout fixed at compile time and
no bounds checks. Three causes, not one.

**Lanes cost cache.** Four tables take four times the memory. With 46 000
counters (a 184 KB table, more than the 96 KB L1 of the Snapdragon X), one
lane costs 0.50 ns per key and four lanes 0.60-0.66. From 8192 counters on,
voracious uses one lane: normally distributed keys at 100 000 keys 0.95 →
0.79, at 3 million 0.84 → 0.65.

**The best lane count depends on the core.** Under 4096 keys, one lane (as
blazing-radix does) was faster on the Ryzen on 46-49 of 49 cells, up to
1.34x, and 1.3-1.8x slower on the Snapdragon X. x86 uses one lane there, ARM
more.

**Narrow counters, many lanes, vectorised.** Booleans are counted in 32
lanes of 8-bit counters, emptied every 255 rounds before they overflow. The
compiler turns that loop into vector adds: 1.43-1.80x faster than before,
about 0.04 ns per key from 100 000 keys, close to the memory bandwidth.

**Prefix sums as independent chains.** Summing four tables of 256 counters
one after the other is 1024 dependent additions; interleaving the tables
(another idea from blazing-radix) gives four independent chains. On the
Snapdragon X the LSD became 2-7 % faster at 300 to 2000 keys (70-110 ns per
sort); on the Ryzen it changed nothing and on the Haswell it never won. It
is kept on ARM only.

**The width of the counters.** A table of 16-bit counters is half the size
of a 32-bit one, but each increment becomes a 16-bit read-modify-write, and
processors disagree on what that costs.

- The 16-bit counting sort (65 536 counters) uses 16-bit counters when the
  32-bit table would not fit half the L2, that is on L2 caches under 512 KiB
  (Haswell to Comet Lake): 10-38 % faster on the Haswell (uniform keys at 10
  million 1.85 → 1.36), while on the Ryzen (512 KiB of L2) they were 10-22 %
  slower.
- The 8-bit counting sort (256 counters) used 16-bit counters up to 65 535
  keys, and lost to blazing-radix by 4-33 % from 5 000 to 65 000 keys on the
  Ryzen, where 16-bit read-modify-writes are the bottleneck. In 2.1.10 it
  uses 32-bit counters on AMD cores: cells lost over the whole measure went
  from 482 to 11 (u8) and 619 to 26 (i8) of 1488. On the Haswell and the
  Snapdragon X, 32-bit counters were slower on 28 of 31 cells at 500-1000
  keys, so they keep 16-bit ones.

**Counters that cannot overflow.** 32-bit lanes would overflow silently after
4.29 billion occurrences of one value. They are emptied into 64-bit totals
every 2^30 keys, for 0-3 % of cost, even in the test build that empties them
every 4096 keys to exercise that path.

---

## 4. Branches: predictable, absent, or put back by the compiler

A mispredicted branch costs 15-20 cycles. A sort that tests each key against
something unpredictable pays it on about half of them.

**Branch-free code.** A condition becomes arithmetic: a comparison gives 0
or 1, added to an index, or a selection picks one of two values without a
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
- Splitting floats by their sign with a branch: 3.35 ns per key at 1 million
  keys; branch-free: 1.10.
- Branch-free positions on the top digit only: that pass went from 1.29 to
  0.67 ns per key. Applied to every pass it was 5-40 % slower: it pays where
  buckets are few and unbalanced.

**The compiler may put the branch back.** LLVM turns some branch-free code
back into branches, and not the same way on every architecture: on x86 it
turns a mask into a jump but keeps `select_unpredictable` as a conditional
move; on 64-bit ARM it is the other way round. Our first branch-free merge
was 4-19 % slower than the branchy one, and the assembly showed why: the
jumps were back. An empty `asm!` barrier on the comparison forces the
"compare, set a flag, build a mask" form (`cset` and a mask on ARM).

**Sometimes the branch is right.** On predictable data, such as a merge of
long runs, a branch costs nothing, while the branch-free loop is a chain of
loads, compares and increments. Our merge keeps a real branch for those
inputs: floats in ascending sawtooth inputs at 10 000-50 000 keys 6.1-6.3 →
2.7-3.0 ns per key. The branch-free merge on "pipe organ" data (ascending
then descending) had gone from 1.2 to 2.0.

**Mispredictions are not always the cost.** On a 200 000-key input where
memory dominates, removing almost all of them (51 million → 2.4 million)
took the time from 5.09 to 4.97 ns per key only.

---

## 5. Independent chains: merges

A merge loop is a chain: the next comparison waits for the load the previous
one chose. A processor can run several chains at once; with only one, most of
it waits.

**Two chains.** Merging from both ends at once (the smallest keys from the
front, the largest from the back, as blazing-radix and Rust's driftsort do)
gives two independent chains: pipe organ u32 at 10 000-1 000 000 keys
1.1-1.2 → 0.74-0.92 ns per key. With the `asm!` barrier of section 4, the
core of that merge went from 3.5-3.7 to 1.75 ns per key.

**Indices in registers.** A 4-way merge with its four positions in registers
costs 2.1 ns per key for two merge levels; the same merge with the positions
in an array, 6.4.

**Four interleaved streams.** A vector merge of four streams cut at equal
ranks (NEON): 1.00 → 0.43 ns per key from 10 000 to 10 million keys.

---

## 6. Caches: sizes read on the machine, from the right core

**Tables sized from the caches.** Every table size or threshold that depends
on a cache is computed from the cache sizes the system reports at run time,
never from a constant tuned on one machine. Before deriving a constant from a
cache, check that it really is a cache size: the leaf size of our float sort
looked like one and turned out to be a number of passes (f64 at 4 million
keys: 4.89 ns per key at the right leaf size, 5.94 at the one derived from
the cache).

**One cache per decision.** Each decision has to be read on the cache it
depends on. On the Core Ultra, a loss at 10 million keys came from
thresholds read on the 2 MiB L2 that depended on the L3; a probe that told
the sort its L2 was 12 MiB showed what was at stake (uniform u32 keys 9.1 →
5.8 ns per key) but made other cells worse. The fix reads the L3 for the
engines whose working set lives there.

**Hybrid processors report their smallest cores.** The Apple M2 has 16 MiB
of L2 for its performance cores and 4 MiB for its efficiency cores, and the
system lists the small one first. The Core Ultra's L1 read 32 KiB instead of
48. voracious now reads the caches of the fastest core class. On the M2, u32
at 1 million keys against the best rival: won / tied / lost 37/3/13 →
43/7/3.

**The cache line is read, not assumed.** Apple's cores have 128-byte lines,
x86 and the Snapdragon 64. The staging buffers of section 7 follow the size
the system reports.

**A table larger than the cache can still win.** Counting Unicode `char`
keys directly needs one counter per possible value, 0x110000 of them (4.4
MB): 7.0 ns per key at 600 000 keys, where the radix sort takes 2.1, but
twice as fast at 10 million (1.8 against 3.6). The rule: count directly when
the counters fit half the L2 and there are at least four keys per counter.
u32 sawtooth inputs at 3-10 million keys: 4.2-5.7 → 0.7-1.2 ns per key.

---

## 7. Power-of-two strides: staging and mixed indices

Addresses that are a multiple of 4096 bytes apart land in the same sets of
the L1 cache, which only has a few ways per set. When the write heads of
many buckets fall at such distances, they evict each other at every write.
(On Intel, the same addresses also confuse the check that a load does not
depend on an earlier store, another stall.)

*Example.* Floats holding integer values: one byte pass took 4.7-7.5 ns per
key instead of 0.45. The bucket heads fell on 9 of the 64 possible line
positions, up to 46 buckets on one of them.

**Staging buffers.** The scatter writes each key into a small buffer per
bucket, one cache line long; a full buffer is copied to the output in one
go. The output only sees whole-line writes, and the coincidences between
bucket heads no longer matter: 4.7-7.5 → 0.8-1.2 ns per key.

```text
key -> buffer[digit] (16 keys = 64 bytes, in L1)
       buffer full -> one 64-byte copy to out[start[digit]..]
```

Staging is one more copy. In cache it costs more than it saves, so it is
used out of cache, with 8-bit digits (2048 buffers of 64 bytes would not fit
an L1), when the bucket heads are crowded.

**Counting tables suffer too.** 16-bit keys that are all multiples of 256
use 256 counters exactly 1 KB apart, which crowd into a handful of cache
sets: 4.3 ns per key. Counting `k ^ (k >> 8)` instead of `k` (a bijection,
so the order is recovered when the table is read) spreads them out:
0.30-0.38. It is used only when 16 spread keys share their low byte, since
it costs 3-6 % otherwise.

---

## 8. Beyond the caches: TLB, pages, write streams

The TLB holds the translations of recently used pages; each page the scatter
writes to needs one. Past the caches, the number of pages written at once
matters as much as the number of bytes.

**Fewer write streams.** An in-place MSD pass over 100 million keys on the
Snapdragon X: 1.44 ns per key with about 100 buckets, 1.53 with 400, 1.82
with 1600, 2.94 with 7300. Its number of buckets is capped at 1024. On the
Ryzen, an 18-bit MSD digit meant a 4 MB histogram and a cache miss per key;
capped at 12 bits, the sort took 0.58 of the time at 10 million keys.

**Move keys by blocks.** Beyond twice the largest cache on x86, the MSD pass
moves keys by blocks of 256 instead of one by one (the idea of IPS²Ra), and
counts its buckets on the way: on the Ryzen, the permutation of 100 million
uniform keys went from 6.2 to 3.4 ns per key with three times fewer page
walks; cold, at 10 million keys, 9-10 cells faster and none slower. On the
Snapdragon X it changes nothing (0.96-1.03): there, a key-by-key permutation
stays flat at 1.41-1.43 ns per key from 10 to 200 million keys. x86 only.

**The page size moves the limits.** Apple's processors use 16 KiB base
pages, so each TLB entry covers four times more memory, and 11-bit digits
pay much longer. On the M2, lifting the 11-bit limit on 16 KiB pages (and
turning off the float MSD pass there) took f32 at 30 million keys from 29/3/16
to 42/2/4 won / tied / lost against blazing-radix, in a first cold
measurement. On the Snapdragon X (4 KiB pages) lifting the limit lost at 5-10
million keys. What decides is the page size, not the instruction set.

---

## 9. Non-temporal stores and write-combining

A non-temporal store writes to memory without first loading the line into
the cache (on ARM, `stnp` is only a hint to do so). It saves that read and
keeps useful data in the cache, but it is slow if the data is read again
soon.

*Example.* The 16-bit counting sort writes its output with non-temporal
stores (AVX2 `stream` and `sfence` on x86, `stnp` on ARM) only above twice
the last-level cache:

| machine | 1M keys | 10M keys | 30M keys |
|---|---|---|---|
| Ryzen | +7 to +25 % (slower) | about 0 | −5 to −9 % |
| Haswell | | −10 to −13 % | −6 to −15 % |
| Snapdragon X | | | −3 to −10 % |

Two attempts failed on the Snapdragon X: software write-combining buffers in
the float LSD (13-76 % slower: memory was not that sort's bottleneck), and an
LSD writing through cache-line buffers with non-temporal stores (1.6x
slower). There, a uniform scatter of 10 million keys costs about 0.75 ns per
key, whereas `memcpy` costs 0.16: the cost is probably in the scattered
writes themselves (many streams, partial lines), not in the bandwidth.

---

## 10. Memory: the stack, new pages, what to reserve

voracious is measured cold, because that is how a sort is called in a real
program, and cold calls make allocation visible.

**The fixed cost of a call.** Fitted as fixed cost + slope × n on small
arrays, our first LSD cost about 900 ns + 3.5 ns per key, blazing-radix
about 200 ns + 2.3. Our fixed part came from small heap vectors created at
each call and from tests made key by key. With the tables on the stack and
the constant digits checked in one read: f32 at 256 keys 7.41 → 4.57 ns per
key.

**Small tables on the stack.** The 65 536 counters of the 16-bit counting
sort were a new heap table at each call: 64 page faults of 4 KiB. On the
stack: 0.67 of the time at 200 000 keys on the Ryzen, 0.88 at 1 million.
With 16 KiB pages (16 faults) nothing changed. The stack has a limit too
(1 MB for a Windows main thread), so large tables stay on the heap.

**Page faults have a price per machine.** About 1.3 µs per 4 KiB page on the
Ryzen: a new buffer of n/2 64-bit keys costs about 1.3 ns per key at 10
million keys. An out-of-place MSD that wins warm (0.80-0.89 of the time at
100 000-1 000 000 keys on the Ryzen) loses 1.3-2.2x cold, on the faults of
its new buffer alone.

**Fault the buffer in before using it.** Page faults taken in the middle of
a merge cost 1.6 times more than touching the pages first (7.0 against 3.0 +
1.4 ns per key). After a refactor, LLVM removed that first write as useless
(its bytes were never read); one volatile write per page keeps it.

**Reserve only what will be touched.** A buffer reserved for n/2 keys paid
faults even when the merge plan used little of it. Reserving only the run
the plan merges turned a losing case (ascending keys with a random tail)
into 0.92-0.96 of the time.

**Do not clear what will be overwritten.** A buffer the scatter fills
completely needs no zeroing: `MaybeUninit` leaves it as it is.

**No buffer kept between calls.** Keeping a buffer from one call to the next
would win benchmarks and lose real programs (memory held for nothing,
another thread's cache polluted). voracious does not, and its benchmarks do
not let it.

---

## 11. Writing the output: fixed blocks

A counting sort ends by writing each value as many times as it was counted.
With many short runs, a loop whose length depends on each count, or a call
to `memset` per value, costs more than the stores themselves.

**Fixed-width stores, overwritten afterwards.** Each run is written with
blocks of fixed width (one or a few vector stores), even when the run is
shorter; the next run starts where it should and overwrites the extra
copies. Only the last runs, near the end of the array, are written exactly.

```text
value 3, count 5:   3 3 3 3 3 3 3 3 3 3 3 3 3 3 3 3      (16 written)
value 4, count 7:             4 4 4 4 4 4 4 4 4 4 ...    (starts at 5: overwrites)
result:             3 3 3 3 3 4 4 4 4 4 4 4 ...
```

*Example.* The 16-bit counting sort with blocks of 32 keys (as blazing-radix
does): uniform keys at 1 million 0.67 → 0.58 ns per key. Choosing 16 or 32
for each value is an unpredictable branch (counts around 15) and lost the
gain; choosing once per call, from 256 spread counters: 0.69 → 0.55
(blazing-radix: 0.56).

**Skip the empty counters by blocks.** 43 % of the writing loop was the test
"is this counter empty?". Testing 16 counters at once made the 16-bit sort
15-20 % faster at 200 000 keys on the Ryzen on inputs with few distinct
values (3-5 % at 1 million), with no loss in six code placements.

---

## 12. Reading: wide loads, a transformation applied once

**Read several keys at once.** The 16-bit counting sort reads 4 keys with
one 64-bit load and extracts them with shifts. We found this by reading a
rival: on the Ryzen, with 1 million uniform keys, blazing-radix's i16 sort
was 13 % faster than its own u16 one, because the sign flip led LLVM to load
four keys at once, and Zen 2 does two loads per cycle. With wide loads: 10-20 %
faster on the Ryzen from 200 000 keys, 3-13 % on the Snapdragon X.

**The machines disagree.** For 8-bit keys, reading bytes one by one beat
64-bit words on the Haswell (25-28 of 30 cells at 1000-100 000 keys) and lost
on the Ryzen (22-27 of 30, 1.2-1.4x slower). Words are kept: the Haswell
does not decide alone.

**Apply a transformation once, not per key.** Signed 8-bit keys are counted
in the order of `key ^ 0x80` (the sign bit flipped). Rather than flipping
each key, voracious counts the raw bytes and reads the table starting from
its middle, so the negative values come first.

```text
raw counts:   [0 .. 127 | 128 .. 255]
read order:   [128 .. 255 | 0 .. 127]   = -128 .. -1, then 0 .. 127
```

*Example (2.1.10).* On the Haswell, i8 became faster on 1147 of 1488 cells
and slower on 17; cells lost against the best rival went from 999 to 764.

---

## 13. SIMD: one instruction, several keys

A vector register holds 4 (SSE2, NEON) to 8 (AVX2) 32-bit keys, and one
instruction works on all of them.

**Sorting networks.** Small arrays are sorted by a fixed sequence of
compare-exchange steps, without any branch, then merged. Each step is one
vector min and one vector max between registers, plus shuffles to bring the
right keys face to face:

```text
            a  b  c  d       (each letter: a key, or a register of keys)
step 1:     (a,b)  (c,d)     min / max of each pair
step 2:     (a,c)  (b,d)
step 3:     (b,c)            4 keys sorted in 3 steps, the same for any input
```

*Examples.* A network for 9 keys pruned from a Batcher network has 28
comparators instead of 63, checked on every 0/1 input (the 0-1 principle).
Our first vector networks, with merges of variable length, were 2x slower
than turbosort's; with merges of constant size kept in registers they became
faster warm (128 uniform keys: 1.10 against 1.36). Where they are called
mattered as much: at the end of our chain of tests they won 0 of 49 cells
cold, called first they won 40 of 49. The cold code run before them ate the
gain.

**Compare a key with several values at once.** To count an input of at most
4 distinct values, each key is compared with the 4 values in one
instruction, and the counts are sums of the comparison masks (an idea we
took from blazing-radix): 1.6-6.1x faster on those inputs.

**Explicit vectors where the compiler stops.** A rank sort of 64 8-bit keys
left to the compiler turned `||` and `&&` into branches. Written with NEON
and SSE2 intrinsics: 2.14 ns per key, against 4.09 for our counting sort and
3.41 for blazing-radix.

**Instruction sets have holes.** SSE2 has no unsigned 32-bit comparison and
no 64-bit equality: the x86 scan compares signed values, and the "all keys
equal" test ORs the XORs of blocks of 1024 keys. The minimum and maximum of
64-bit keys compiled to a chain of conditional moves (about 40 % of the body
of one sort on x86); an AVX2 version chosen at run time made 30-40 of 49
cells faster on the Ryzen. 64-bit ARM vectorises the plain loop by itself.

**The same instruction set on different cores.** Computing digits with AVX2
won 29-32 cells on the Haswell and lost 28-31 on the Ryzen, probably on the
shuffles and the moves from vector back to scalar registers. A vector merge
of 64-bit keys lost to the scalar one on the Ryzen (0.97 against 0.74 ns per
key): AVX2 holds only four 64-bit keys and has no unsigned 64-bit min / max
(that came with AVX-512).

**Detected at run time.** A generic build of a Rust crate cannot assume AVX2
on x86: the code checks the processor once and takes the AVX2 path when it
can, the scalar one otherwise. NEON is always there on 64-bit ARM.

---

## 14. The compiler

**One version of the code per case.** Generic constants (`const` generics in
Rust) and generic closures produce one copy of a loop per case (digit width,
number of lanes, sign), with no test inside the loop and no indirect call.
When the key conversions were passed as function pointers and the compiler
stopped inlining them, the 16-bit counting sort went from 0.36 to 1.2 ns per
key.

**Inlining on purpose.** Small hot helpers are inlined and rare paths kept
out of line, so that hot loops stay small. Unrelated code once moved a 4-way
merge round from 2.1 to 17.5 ns; taking the counting block of the LSD out
into its own function made the LSD 1.3-1.4x slower. Hot loops stay in one
body.

**No bounds checks in hot loops.** A table whose size is a power of two,
indexed by a masked value, needs no bounds check: u32 ascending sawtooth
inputs at 10 million keys 0.65 → 0.46 ns per key, u64 at 1 million keys
0.78 → 0.61.

**Read the assembly.** It is the only way to know what was measured:
- a multiplication by a power of two, meant to avoid a variable shift, was
  folded back into that very shift by LLVM;
- copies of `[v; 16]` became one call to `memset` per value: 8-bit keys at
  500 keys took 1.69 ns per key, and 0.93 once the copies were written as a
  multiplication (`v × 0x0101…`);
- returning two tables from an `if` copied them (two `memcpy` of 1 KB).

**`target-cpu=native` can be slower.** On the Snapdragon X, LLVM's scheduling
model for its core made the two-ended merge 3.5-4x slower (0.51 → 1.94 ns
per key); the same instructions with the generic model ran at 0.51. On the
Core Ultra, a native build emitted 186 vector gathers in the counting loops
(none for a Haswell build), and 69 cells were over 10 % slower than with the
generic build (0.38 → 0.79 at 10 000 keys). A volatile read in that loop,
only when the build targets those processors, stops the gathers: 52-54 of
124 cells faster, up to 2x. Our reference build is generic.

**Store-to-load forwarding.** Reading with one vector load, one byte off, a
buffer just written byte by byte makes the load wait for every store: 11 ns
of fixed cost in a 64-key sort, gone once the shift was done in registers.

**Code placement.** The same instructions placed at different addresses run
at different speeds. On the Haswell, a 57-byte loop spanning 2 or 3 of the
micro-op cache's 32-byte windows ran at 0.59 or 0.76 ns per key
(`dsb2mite_switches.penalty_cycles`: 0.8 million against 29.6 million). On
the Ryzen, aligning loops on 16 or 32 bytes moved 26 of 93 cells by more than
5 %. Run-time switches for our experiments, left inside hot functions, made
it worse (they forced reloads from the stack): removing 47 of them brought
the Haswell's unstable cells from 39 to 7 of 155. Every change is now
measured in two code placements.

---

## 15. Instructions and systems that differ

**Variable shifts.** On Intel cores from Sandy Bridge to Skylake (our
Haswell included), a shift by a variable amount (`shr r, cl`) costs 3
micro-ops, while BMI2's `shrx` costs 1; on AMD cores both cost 1. Our radix
engines shift digits by amounts known only at run time, and on the Haswell
18-27 % of their hot-loop samples were on those shifts. voracious compiles a
BMI2 copy of those engines and runs it on Intel processors that have BMI2:
on the Haswell the 64-bit engine won 26-37 cells per size and lost 0-1, and
its loops stopped depending on their placement. On the Ryzen the copy gains
nothing and moves code, so the plain engines stay there.

**`memmove` on Windows x86.** The Windows x86 C runtime is slow at copying
long blocks whose source and destination are less than 64 bytes apart. Our
repair of nearly sorted arrays does exactly that (shifting a long block by
one key): 2.13-2.18 ns per key on Windows x86, 0.48-0.49 on Linux. With our
own copy for blocks of 4 KiB or more: 2.04 → about 0.86 ns per key at 5000
keys.

**Pinning.** On Windows, CPU sets are only a preference: a benchmark thread
moved from core 10 to 12 to 18 during one run. Our benchmarks pin with a
thread affinity mask, on a performance core.

---

## 16. A robust default, then specialisations

blazing-radix has few thresholds that depend on the machine, and it holds up
well on all of ours. Every threshold tuned on one processor is a chance to
be wrong on another, so voracious follows two rules:

1. **A default that holds everywhere**, built from facts that last: cache
   sizes, page size, counter width, number of passes, and properties
   measured on the input itself (its span, its distinct values).
2. **Specialisations where the environment is known for sure** (architecture,
   vendor, SIMD detected, cache and page sizes), each behind one gate and
   cheap to revert. The default path stays in the code and stays measured.

*Example.* The 32-bit counters of the 8-bit sort (section 3) are used on AMD
processors only, read once from the processor's vendor string. If a future
Zen core prefers 16-bit counters, removing the gate is enough.

---

## 17. Guesses that cost nothing when they are wrong

Before sorting, voracious runs cheap tests for structure: already sorted, a
few distinct values, a narrow range, one dominant value. Most of them look at
a sample. A wrong guess must not waste the work already done, and the sample
must not be fooled by a shape it cannot see.

**Build the adversary.** For each guess, build the input that defeats it,
and measure the safeguard on that input.

*Example (2.1.10, being measured).* Our sort of short 16-bit arrays looked at
its first 16 keys. On data made of runs of equal values (image rows,
run-length data), those 16 keys are one run: the sort concluded "one
dominant value", set it aside, asked again on the rest, and again, run after
run, ending 1.6-2.9x slower than the standard library at 300-1000 keys. The
safeguard confirms the value on 18 keys spread over the whole array (at
least 5 of them) before setting it aside: at 1000 keys on the Snapdragon X,
7.9 → 2.5 ns per key.

```text
first 16 keys:   7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7   -> "7 is dominant"?
18 spread keys:  7 . . 3 . . 9 . . 1 . . 4 . . 8   -> 7 appears once: no
```

**Keep the work.** When a guess fails while the pass is already under way,
that pass should serve what comes next: the counting sort of narrow ranges,
when it meets a key outside its window, widens the window and resumes rather
than starting again.

**Tests share what they read.** Each test added during development tends to
take its own sample and compute its own minimum and maximum. Measured as a
whole, these repeated reads cost more than any single test. The tests share
one sample, and the cheap ones that settle the most inputs go first. A sample
is not free either: 64 reads at scattered positions cost 270 ns at 5000 keys
cold, with no prefetcher to follow them.

*Example (2.1.10, being measured).* Sawtooth inputs in a narrow range first
tried the repair of nearly sorted arrays, which failed, then counted the
range. Testing the narrow range first, on the shared sample and only when 16
spread keys already show a narrow span: 13-20 % faster at 1000 keys on these
inputs in a first x86 measurement, nothing slower elsewhere.

---

## 18. Measuring the engineering

None of these methods is kept on faith. Each goes through the same steps: a
copy of the code behind a switch, the decision trace (which inputs take a
different path), a short cold measurement of the cells that move, next to
control cells, and, for a batch of changes, one large measurement on several
machines, in two code placements, cold and warm. The traps we met on the
way:

- arrays filled by other threads leave their cache lines in another core's
  cache, and the first pass is slow for reasons unrelated to the sort;
- the branch predictor learns an input repeated identically: a merge
  measured at 1.07 ns per key really took 4;
- the first column of a run was about 7 % faster at 10 million keys on the
  Ryzen, whatever the code;
- the allocator reused freed pages for one sort and not for another: 0 page
  faults for a rival inside our benchmark, 9766 when it was called alone;
- machines drift by 20-30 % within an hour, so only comparisons made in the
  same process count.

How we measure is told in
[How to benchmark a sort without fooling yourself](01-how_to_bench.md).

---

## 19. Other ideas that failed

| Idea | Result | Why |
|---|---|---|
| a 4-way tournament (loser) tree instead of two levels of 4-way merges | 4.0-4.2 against 2.2-2.6 ns per key per merge level | one dependency chain; fewer comparisons do not help when latency is the limit |
| a merge path split into four chains, on pipe organ data | ratio 0.98-1.06 | that merge is limited by loads and stores, not by latency |
| an `asm!` increment to stop the gathers of section 14 | 22-23 cells lost on the Ryzen | the compiler assumes the asm touches all memory and serialises the loop |
| one shared work buffer per call; reserving n keys up front | neutral; +50 % | the first touch of each page is paid once either way |
| "4 equal keys in a row → += 4", without a gate | 40-196 % slower | one unpredictable branch per block of keys |
| rewriting the LSD one key at a time, "like blazing-radix" | 1.2 against 0.35 ns per key per pass | the gap was in the generated code, and blazing-radix works by blocks of 4 keys |

Not tried yet: software prefetching. An in-place MSD pass with about 1000
write streams is beyond what hardware prefetchers follow, so it may pay
there.
