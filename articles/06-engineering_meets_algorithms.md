# When engineering meets algorithms

*Last updated: 13 December 2026. voracious_radix_sort 2.1.10 in progress. Written with Claude (Anthropic's AI model), from the project's development notes.*

There are two ways to make a sort faster. The algorithmic way does less
work: fewer comparisons, fewer passes, a method that fits the shape of the
data. The engineering way does the same work at a lower cost on the
processor: fewer cache misses, fewer mispredicted branches, fewer page
faults, better instructions.

voracious went through both. Version 1 (2020) focused on algorithms.
Version 2 (2026) added a great deal of engineering, and along the way it
needed new algorithms too. This post tells what each side brought, and
above all the places where one could not work without the other.

The words and machines are those of the
[engineering article](04-engineering_radix_sort.md): a "cell" is one pair
(input distribution, array size) of our benchmark grid; "cold" means each
sort is called on fresh arrays with freshly allocated memory, as in a real
program, and "warm" that memory is reused; the machines are an AMD Ryzen 9
3950X, an Intel Core Ultra 9 185H, an Apple M2, a Snapdragon X Elite laptop
(ARM) and an old Intel Core i5-4690K (Haswell) used for tests.

---

## 1. Version 1: the algorithms

Development of voracious began at the end of 2019; version 0.1.0 shipped in
March 2020 and 1.0.0 in September 2020. Its goal: a radix sort for Rust
that sorts every primitive type and beats the standard sorts. Its main ideas
were algorithmic:

- an in-place **MSD radix sort** derived from Malte Skarupke's ska sort;
- **DLSD** (diverting LSD radix sort): an LSD radix sort with a variable
  radix, a simpler variant of the DFR sort of Thiel, Thiel and Butler;
- **Rollercoaster sort**: an MSD radix sort that switches to an LSD radix
  sort once its buckets are small enough;
- **Verge sort pre-processing** (Morwenn's idea): long sorted runs are
  found, kept and merged instead of being sorted again;
- **Peeka sort**, for several threads: a variant of Regions Sort (Obeya et
  al., 2019).

Version 1 was not blind to the hardware. It had loops unrolled by hand,
unchecked indexing in hot loops, dedicated sorts per type, all the
histograms counted in one read, and constant digits skipped. Its thresholds
were tuned by hand on one machine, a Ryzen 9 3950X, and its documentation
said so: the profile was valid for the computer it was measured on.

What changed between the two versions is how much of that tuning could be
done, and checked, on many machines at once.

## 2. Version 2: the engineering

Version 2 kept the single-thread algorithms of version 1 and rebuilt their
engines (the multithread Peeka sort is still the 1.x code). Three examples
from version 2's development, on the Snapdragon X, show what engineering
alone can change with the algorithm untouched:

- the histogram of the float LSD went from 2.3 to 0.75 ns per key with four
  counter tables, a table layout fixed at compile time and no bounds checks;
- floats holding integer values took 4.7-7.5 ns per key in one byte pass,
  because the write heads of the buckets crowded into a few cache sets;
  with a small staging buffer per bucket, 0.8-1.2;
- passing the key conversions as function pointers, and losing their
  inlining, made the 16-bit counting sort go from 0.36 to 1.2 ns per key.

Same algorithm, three to six times apart.

On the 2.1.9 benchmark (22 188 cells on four processors), version 2 sorts
2.9 times faster than version 1 (1.2.2, essentially the 2020 single-thread
code) on the median cell. That gap has two parts. On uniform keys, where no
test for structure fires, version 2 is about 1.2 to 2.5 times faster
depending on the key type: that part is mostly engineering. The largest
gaps, ten to eighty times on some shapes (nearly sorted keys, few distinct
values, timestamps), come from new algorithms: the tests that recognise
those shapes and the methods that use them.

## 3. Where they meet

The interesting cases are those where the right algorithm depends on the
machine, or on how the sort is called, so that neither side can decide
alone.

**How many passes.** The DLSD's premise is algorithmic: fewer, wider passes
(three passes of 9 to 11 bits for 32-bit keys instead of four of 8 bits).
On the Snapdragon X, one out-of-place pass over 100 million keys costs 2.10
ns per key with 8-bit digits, 3.27 with 10 bits and 3.43 with 11 bits: three
wide passes (7-10 ns per key in all) do not beat four narrow ones (about 8)
once the data has left the caches. Inside the caches they do. The number of
passes is an algorithmic choice whose answer is written in the cache sizes,
so voracious computes it from the caches the machine reports.

**Fewer comparisons, more waiting.** A tournament ("loser") tree merges
several runs with fewer comparisons than a tree of 4-way merges. Our
forward-only 4-way loser tree took 4.0-4.2 ns per record (8 to 32 bytes) and
per merge level, against 2.2-2.6 for our 4-way merges run from both ends at
once. Each step of the tree waits on the load the previous one chose, one
dependency chain, while the merges keep two to four chains busy. The count
of comparisons is the algorithm's measure; the processor counts latencies.

**In place or out of place.** An out-of-place MSD radix sort is a sound
algorithm, and warm it took 0.80-0.89 of the time of our engine at
100 000-1 000 000 keys on the Ryzen. Cold, it was 1.08-1.59 times slower
there (and up to 2.2 times on ARM): its new buffer costs a page fault every
4 KiB, and its keys must be copied back. How the sort is called decided
against it.

**Moving keys by blocks.** An MSD pass that moves each key to its bucket
does the minimum of work. Beyond twice the largest cache on x86, it writes to
about a thousand pages at once and misses the first-level TLB on almost
every key. Moving keys by blocks of 256 instead (the idea of IPS²Ra, an
algorithm designed for the hardware) took the permutation of 100 million
uniform keys on the Ryzen from 6.2 to 3.4 ns per key. On keys that are
already grouped (long runs, timestamps) the blocks cost more than they save,
so the first digit's histogram decides which form to use. On the Snapdragon
X, where a key-by-key permutation stays flat from 10 to 200 million keys,
the blocks bring nothing and voracious keeps them to x86.

**Pages decide the digits.** Apple's processors use 16 KiB pages, four times
the usual size, so each TLB entry covers four times more memory and wide
digits pay much longer. On the M2, lifting the limit on 11-bit digits on
those pages (and turning off the float MSD pass there) took f32 at 30
million keys from 29 to 42 cells won against blazing-radix, out of 48, in a
first cold measurement. On the Snapdragon X, with 4 KiB pages, a wider limit
won at 1-2 million keys and lost at 5-10 million.

**Where a test sits.** Our vector sorting networks for small arrays, called
at the end of the chain of tests, won 0 of 49 cells cold; called first, 40
of 49. The order of the tests is an algorithmic choice; the cold code they
run before the sort decided it.

Thresholds tuned on one machine could only be right on some of these
questions. A rule written from what the machine reports (its caches, its
page size, its vendor) can be right on all of them.

## 4. The algorithms that engineering called for

Engineering did not make algorithms useless. Once the engines were fast, the
cost of a sort on many real inputs moved elsewhere, and new algorithms were
needed there.

**A smaller buffer.** Page faults made every out-of-place buffer expensive
in a cold call. Axelle's answer is an algorithm: the **reduced-buffer LSD**
(in the library since 2.1.6). After the first pass, the buffer keeps only
the high digit of each key on 16 bits; the bucket a key sits in tells its
low digit, and the second pass rebuilds the key. Half the memory, half the
page faults, for the same sort.

**Recognising the shape of the data.** On many real inputs, the cost of a
sort moved to its first steps: finding out what the data looks like.
Version 2 added small algorithms for that, several of them ideas from
others, rewritten in our code:

- **few distinct values**: at most four values, proposed by a sample,
  counted by comparing each key with all of them at once and verified before
  any write (an idea of blazing-radix);
- **narrow ranges**: a counting sort over a window of values (also counted
  that way by blazing-radix), which widens its window and resumes when it
  meets a key outside, instead of starting over;
- **a dominant value**: found by a majority vote (Boyer-Moore) on a sample,
  set aside in one pass, the rest sorted, as IPS⁴o handles heavy duplicates;
- **runs already in order**: kept and merged (the Verge idea of version 1,
  extended).

These detectors are algorithms, but their design is ruled by cost. A test
that runs on every input must cost almost nothing when it does not fire: on
the Haswell, the tests of the 32-bit chain cost about 350 ns per sort at
1000 keys, 6 % of the sort, and that budget is fought over. A guess that
turns out wrong must not waste the work done, which is why the window count
resumes rather than restarts, and why, in 2.1.10 (being measured), a
dominant value is confirmed on keys spread over the whole array before
anything is moved: on runs of equal values, a guess made on the first 16
keys alone left the 16-bit sort 1.6-2.9 times slower than the standard
library at 300-1000 keys on the Snapdragon X.

**Timestamps.** Our "timestamps" input (increasing values with a small random
jitter, each key at most about sixteen places from its final position) shows
both sides at once. For floats, voracious repairs such nearly sorted arrays
in place by insertion, a classic algorithm for bounded displacement, and
wins. For 32-bit integers it uses a plain LSD radix sort, and takes 13-45 %
longer than blazing-radix at some sizes on the Ryzen and the M2: blazing-radix
uses three 11-bit passes there, a choice of digit width. The integer case is
being worked on for 2.1.10.

## 5. How the two work together

The method of version 2 joins both sides:

- an idea, algorithmic or not, is written as a copy of the code behind a
  switch;
- the decision trace (which inputs take a different path) shows what it can
  change;
- it is measured cold, cell by cell, against the fastest other sort, on
  several processors and in two code placements (the same code at different
  addresses, since alignment alone moves some cells by 5-35 %);
- it is kept where it wins, specialised by architecture when the machines
  disagree, and built from facts the machine reports (cache sizes, page
  size, vendor) rather than from numbers tuned on one of them; the tuned
  numbers that remain are being rewritten that way.

## 6. A word on who did the engineering

Version 2 was written by Axelle, the author of voracious, together with
Claude, Anthropic's AI model, which also drafted these articles. In her
words, the AI is very strong at engineering, and that is why the library
could take so many engineering improvements in a few weeks.

In practice, the work split along the lines of this article. Axelle set the
direction: the architecture of the decision chains, the rules every change
must follow (no risky bets, rules drawn from machine facts and not from one
benchmark, a robust default before any specialisation), many of the ideas,
and every decision on what to keep. Claude did most of the engineering
legwork: writing each idea in several variants, reading the assembly and the
performance counters to find where the time went, running and summarising
the measurements on five machines, often through the night, and keeping
track of what each one taught. The AI also made mistakes; the cell-by-cell
measurements and independent reviews are what caught them.

That split is another meeting of the two sides: engineering at a pace and
breadth one person could not sustain alone, steered by someone who knows
where the sort should go.

## 7. What we learned

Version 1 chose good algorithms and tuned them on the machine at hand.
Version 2 measured them on every machine it could, found where the time
really went, and in doing so needed new algorithms: a smaller buffer, cheap
tests for the shape of the data, methods that keep their work when a guess
fails. Neither half would have been enough. Engineering alone runs into the
memory wall of a sort that does too much work; algorithms alone are judged
by counts the processor does not use.

A sort is an algorithm until you run it. After that, the hardware has its
say.
