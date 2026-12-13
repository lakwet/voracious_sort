# When engineering meets algorithms

*Last updated: 13 December 2026. Written with Claude (Anthropic's AI model), from the project's development notes.*

There are two ways to make a sort faster. The algorithmic way does less
work: fewer comparisons, fewer passes, a method that fits the shape of the
data. The engineering way does the same work at a lower cost on the
processor: fewer cache misses, fewer mispredicted branches, fewer page
faults, better instructions.

voracious went through both, in that order. Version 1 (2020) was mostly a
work of algorithms. Version 2 (2026) added a great deal of engineering, and
along the way it needed new algorithms too. This post tells what each side
brought, and above all the places where one could not work without the
other.

---

## 1. Version 1: the algorithms

voracious 1 was written in 2020 with one goal: a radix sort for Rust that
sorts every primitive type and beats the standard sorts. Its ideas were
algorithmic:

- **DLSD** (diverting LSD radix sort): an LSD radix sort with a variable
  radix, a simpler variant of the DFR sort of Thiel, Thiel and Butler.
- **Rollercoaster sort**: an MSD radix sort that switches to an LSD radix
  sort once its buckets are small enough.
- **Verge sort pre-processing** (Morwenn's idea): long sorted runs are found,
  kept and merged instead of being sorted again.
- **Peeka sort**, for several threads: an improvement of Regions Sort (Obeya
  et al., 2019).
- A k-way merge of the runs found.

Each of these reduces the work: fewer passes on wide keys, no work on what
is already sorted, small buckets handed to a cheaper method. That was
enough to beat `sort_unstable` on most inputs.

What version 1 did not do was ask what the machine thought of it. Its
thresholds were numbers fixed once for every machine (leaf sizes, digit
widths, size limits), tuned on the machine at hand. Its buffers were allocated
at every call without a thought for page faults. When we started measuring
it cold, cell by cell, on several processors, many of its choices turned out
to be right on one machine and wrong on the next.

## 2. Version 2: the engineering

Version 2 kept the algorithms of version 1 and rebuilt their engines. The
[engineering article](04-engineering_radix_sort.md) goes through the methods
one by one; three examples give the scale of what they bring with the
algorithm unchanged:

- the histogram of the float LSD went from 2.3 to 0.75 ns per key with four
  counter tables, a table layout fixed at compile time and no bounds checks;
- floats holding integer values took 4.7-7.5 ns per key in one byte pass,
  because the write heads of the buckets crowded into a few cache sets;
  with a small staging buffer per bucket, 0.8-1.2;
- passing the key conversions as function pointers, and losing their
  inlining, made the 16-bit counting sort go from 0.36 to 1.2 ns per key.

Same algorithm, same number of operations, two to six times apart. On the
2.1.9 benchmark (22 188 cells on four processors), voracious 2 sorts 2.9
times faster than its own version 1 on the median cell. Most of that gap is
engineering.

## 3. Where they meet

The interesting cases are those where the right algorithm depends on the
machine, so that neither side can decide alone.

**How many passes.** Algorithmically, wider digits are better: 11-bit digits
sort 32-bit keys in 3 passes instead of 4. On the hardware, each pass writes
to 2048 places at once instead of 256, which pays only while those write
streams stay in the cache. On the Ryzen, one pass over 100 million keys
costs 2.8-3.3 ns per key with digits of up to 10 bits, 5.0 with 11 bits.
The number of passes is an algorithmic choice whose answer is written in
the cache sizes, so voracious computes it from the caches the machine
reports.

**MSD or LSD, in or out of place.** An out-of-place MSD radix sort is a fine
algorithm, and warm (memory reused between calls, as in most benchmarks) it
took 0.80-0.89 of the time of our engine at 100 000-1 000 000 keys on the
Ryzen. Cold, in a real program, it was 1.3-2.2 times slower: its new buffer
costs a page fault every 4 KiB. The algorithm was right; the operating
system decided against it.

**Fewer comparisons, more waiting.** A tournament ("loser") tree merges k
runs with fewer comparisons than a tree of 4-way merges. Measured, it took
4.0-4.2 ns per key and per merge level, against 2.2-2.6: each step of the
tree waits on the load the previous one chose, one dependency chain, while
the 4-way merges keep several independent chains busy. The count of
comparisons is the algorithm's measure; the processor counts latencies.

**Moving keys by blocks.** An MSD pass that moves each key to its bucket
does the minimum of work. Beyond the caches on x86, it also touches about a
thousand pages at once and misses the TLB on almost every key. Moving keys
by blocks of 256 instead (the idea of IPS²Ra, an algorithm designed for the
hardware) took the permutation of 100 million keys on the Ryzen from 6.2 to
3.4 ns per key. On the Snapdragon X, where a key-by-key permutation stays
flat from 10 to 200 million keys, it brings nothing, and voracious keeps it
to x86.

**Pages decide the digits.** Apple's processors use 16 KiB pages, four times
the usual size, so each TLB entry covers four times more memory. On the M2,
lifting the 11-bit limit on those pages took f32 at 30 million keys from 29
to 42 cells won against blazing-radix, out of 48. The same change on the
Snapdragon X, with 4 KiB pages, lost.

In each of these cases the algorithm proposes and the machine disposes. A
version 1 decision fixed once for all machines could only be right on some
of them.

## 4. The algorithms that engineering called for

Engineering did not make algorithms useless. It changed which ones matter.

Once the engines were fast, the cost of a sort on many real inputs moved to
its first steps: recognising the shape of the data. Version 2 added many
small algorithms for that, each the answer to an input where the engines
alone lost:

- **few distinct values**: at most four values, proposed by a sample,
  counted by comparing each key with all of them at once, verified before
  any write;
- **narrow ranges**: a counting sort over a window of values, which widens
  the window and resumes when it meets a key outside, instead of starting
  over;
- **a dominant value**: set aside in one pass, the rest sorted;
- **runs already in order**: kept and merged (the Verge idea of version 1,
  extended).

These detectors are algorithms, but their design is ruled by cost. A test
that runs on every input must cost almost nothing when it does not fire: on
the Haswell, the tests of the 32-bit chain cost about 350 ns per sort at
1000 keys, 6 % of the sort, and that budget is fought over. A guess that
turns out wrong must not waste the work done, which is why the window count
resumes rather than restarts, and why a dominant value is confirmed on keys
spread over the whole array before anything is moved: on runs of equal
values, a guess made on the first 16 keys alone made the 16-bit sort up to
three times slower.

The engineering also exposed algorithmic questions that remain open. Our
"timestamps" input (increasing values with a small random jitter, each key
at most about sixteen places from its final position) is still sorted by a
plain LSD, and blazing-radix sorts it 13-45 % faster on some sizes. A method
that uses the bounded displacement of those keys is an algorithm we do not
have yet.

## 5. How the two work together

The method of version 2 joins both sides:

- an idea, algorithmic or not, is written as a copy of the code behind a
  switch;
- its decision trace shows which inputs take a different path;
- it is measured cold, cell by cell, against the fastest other sort, on
  several processors and in two code placements;
- it is kept where it wins, specialised by architecture when the machines
  disagree, and built from facts the machine reports (cache sizes, page size,
  vendor) rather than from numbers tuned on one of them.

Two rules sum up the meeting point. An algorithm is judged by its time on
real machines, not by its count of operations. And an engineering gain is
kept only if it holds as a rule (a cache size, a page size, a property of
the input), not as a constant that happened to fit one laptop.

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

Version 1 had good ideas and lost time it did not know about. Version 2
found that time, and in finding it, needed new ideas. Neither half would
have been enough: engineering without algorithms runs into the memory wall
of a sort that does too much work, and algorithms without engineering win
on paper and lose on the machine.

A sort is an algorithm until you run it. Then it is a conversation with the
hardware, and voracious has learned to listen.
