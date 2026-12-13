# A short history of sorting, from punched cards to voracious

*Last updated: 13 December 2026. Written with Claude (Anthropic's AI model). The dates come from primary sources, publisher records or the project's own history, listed at the end; where a date is uncertain or rests on a secondary source, the text says so.*

Sorting was mechanised half a century before the first stored-program
computer, and the method the machines used then is still the one inside
every radix sort, voracious included. This post follows the main steps of
that story, with a stress on radix sorting, and places voracious at the end
of it.

---

## 1. Cards, drawers and digits (1887-1959)

In 1887 Herman Hollerith filed the patent for his "Art of compiling
statistics" (US patent 395,781, granted in 1889): data punched as holes in
cards and read by a machine. For the 1890 United States census, his
tabulator showed the operator which drawer of a sorting box each card should
go in; an experienced clerk processed about 80 cards a minute. IBM's history
notes that he later added a separate machine that sorted the cards into as
many as 24 categories.

The card sorters that followed read **one column** of a card and dropped the
card into the bin of the digit punched there. The IBM Type 80 (1925) worked
this way; sorting on a number of several digits took one pass per column.
Which column first? According to Knuth's history of sorting, the first
printed description of starting from the units column is by L. J. Comrie in
1930, and it appears in the earliest surviving IBM sorter manual (1936). The
manual of the IBM 83 sorter (the machine dates from 1955; the copy we read is
the December 1959 edition) states it plainly:

> "The normal method of sorting is to sort first on the units column …"

then the tens, the hundreds, the thousands. This is an **LSD radix sort**,
least significant digit first, run by an operator who feeds the deck through
the machine once per column. Each pass keeps the order of the cards inside a
bin, so after the last column the whole deck is in order.

```text
pass 1 (units):     bins 0..9 by the last digit, cards stacked back in bin order
pass 2 (tens):      bins 0..9 by the tens digit (order of pass 1 kept in each bin)
pass 3 (hundreds):  ... after the last column, the deck is sorted
```

The same manual describes "block sorting": first split the deck by its
leftmost columns, then sort each block units first. Its reason was practical
(the next machine can start on the first block, or several sorters can share
the work), not speed. The shape, high digits first and then low digits inside
each group, is the one many radix sorts use today for other reasons: caches.

## 2. The first computers (1945-1954)

In 1945 John von Neumann wrote code for the EDVAC "for sorting and for
meshing" (merging). Donald Knuth, who analysed the manuscript in 1970, calls
it probably the earliest surviving program for a stored-program computer.

In 1951-1952 Betty Holberton devised the first sort-merge generator for the
UNIVAC I: given a description of the files and of the sort, it produced the
program. Grace Hopper said it gave her her first ideas about compilers.

In 1954 Harold H. Seward, in his master's thesis at MIT's Digital Computer
Laboratory (Project Whirlwind report R-232), described sorting on a computer
digit by digit, least significant first. His "floating digital sort" counts
the items of each digit value before a pass, adds the counts into output
addresses, and alternates two tables as input and output. This is the origin
of **counting sort** ("distribution counting", which Knuth credits to Seward)
and the radix sort as it is written today: histogram, prefix sum, scatter, two
buffers. The card sorters placed; Seward counted first.

## 3. New algorithms in memory (1959-1964)

Around 1960 the main in-memory methods appeared within a few years:

- **Radix exchange** (Paul Hildebrandt and Harold Isbitz, 1959): the first
  in-memory MSD radix sort, splitting the keys in place on their bits from the
  top. It compares no keys.
- **Shellsort** (Donald Shell, 1959): insertion sort over decreasing gaps.
- **Quicksort** (Tony Hoare): devised while he was a visiting graduate student
  at Moscow State University around 1959-1960 (sources differ on the year),
  published in 1961-1962. Pick a pivot, partition, recurse: it is still the
  core of most unstable library sorts.
- **Heapsort** (J. W. J. Williams, 1964, with Robert Floyd's in-place version
  the same year): O(n log n) whatever the input.

A sort that only compares keys needs about log2(n!) comparisons in the worst
case, of the order of n log n. A radix sort reads digits instead: on keys of
a fixed width it does a fixed number of passes, which is how it beats
comparison sorts on integers and floats. The price is real: the passes grow
with the width of the keys, it needs a second buffer, and it must know how
to read each type of key.

## 4. Synthesis, then engineering (1973-2003)

In 1973 Donald Knuth published *Sorting and Searching*, volume 3 of *The Art
of Computer Programming* (second edition, 1998), the reference synthesis of
the field, radix sorting included.

In 1993 Peter McIlroy, Keith Bostic and Douglas McIlroy published
"Engineering Radix Sort": three ways to sort strings byte by byte from the
left, among them the in-place **American flag sort**, named by analogy with
Dijkstra's Dutch national flag problem. They recommended it "for general
use".

The late 1990s added the guard rails of modern library sorts: **introsort**
(David Musser, 1997), a quicksort that falls back to heapsort when its
partitions go badly. Radix sort met the memory hierarchy: Naila Rahman and
Rajeev Raman studied how to adapt it to caches and TLBs (2001). Game and
graphics programmers tuned it for real hardware: Pierre Terdiman's "Radix
Sort Revisited" (1998-2000) builds all the histograms in one read, skips a
pass when every key has the same byte, and sorts IEEE floats, negative ones
included; Michael Herf's "Radix Tricks" (2001), building on it, flips the
bits of floats (the sign bit for positive values, every bit for negative
ones) and uses 11-bit digits whose histograms fit in the L1 cache.

In 2002 Tim Peters wrote **Timsort** for Python (shipped in Python 2.3,
2003): a stable merge sort that finds the runs already present in the data.
Adaptive sorting was older (Peter McIlroy's "optimistic sorting", 1993, which
Timsort credits); Timsort brought it into a mainstream library.

## 5. Vectors, GPUs and many cores (1991-2024)

Radix sort suits machines that do the same thing to many keys at once.
Marco Zagha and Guy Blelloch sorted with it on vector supercomputers (1991).
On graphics processors it became the standard sort: Nadathur Satish, Mark
Harris and Michael Garland (2009), Duane Merrill and Andrew Grimshaw (2011),
then Onesweep (Andy Adinets and Duane Merrill, 2022), an LSD radix sort for
GPUs.

On multi-core processors, Jan Wassenberg and Peter Sanders engineered a
radix sort around software write-combining (2011); Stuart Thiel, Larry Thiel
and Greg Butler relaxed how much an LSD radix sort has to count (2015).
In-place parallel radix sorts followed: PARADIS (Minsik Cho and colleagues,
2015), Regions Sort (Omar Obeya, Endrias Kahssay, Edward Fan and Julian Shun,
2019), and IPS²Ra (Michael Axtmann, Sascha Witt, Daniel Ferizovic and Peter
Sanders, 2020-2022), the radix sibling of their sample sort IPS⁴o (2017).
Malte Skarupke's **ska sort** (2016) brought a fast in-place MSD radix sort
to C++.

The comparison sorts kept improving too:

- **pdqsort** (Orson Peters, code from 2015, paper 2021): a quicksort that
  defeats patterns and handles few distinct values well, the basis of many
  unstable library sorts.
- **vqsort** (Jan Wassenberg, Mark Blacher, Joachim Giesen, Peter Sanders;
  2022): a vectorised quicksort, the same code on seven instruction sets.
- **glidesort** (Orson Peters, 2023): a stable hybrid of quicksort and merge
  sort.
- **driftsort and ipnsort** (Lukas Bergdoll with Orson Peters): Rust's
  standard `slice::sort` and `slice::sort_unstable` since Rust 1.81
  (September 2024).

## 6. voracious

voracious_radix_sort started in 2020: its first release on crates.io (0.1.0)
is dated 16 March 2020; version 1.0.0 was written by 22 March 2020 and
published on 9 September 2020. Its 1.x README credited the work it built on:
ska sort, Morwenn's Verge sort heuristic for presorted runs, Regions Sort, the
DFR radix sort of Thiel, Thiel and Butler, and pdqsort. Its engines combined
LSD passes, an MSD pass on the high digits before LSD inside each bucket (the
block-sorting shape of section 1), and the detection of runs already in
order.

Version 2 (2026) rebuilt it around what these last decades taught about
hardware: an engine and a set of cheap tests (sorted, reversed, few values,
narrow range) for each family of key types, each tuned by measuring every
pair of distribution and array size against the fastest other Rust sort
(blazing-radix, the standard library, glidesort, radsort, turbosort) on four
processors, with the results
[published](https://github.com/lakwet/voracious_sort#benchmarks). The methods
are described in [Engineering for radix sort](04-engineering_radix_sort.md).
Its limits are those of any radix sort: fixed-width keys, an extra buffer, and
code for each type of key.

From a card sorter reading one column at a time to a sort that counts a
million keys in a few milliseconds, the radix sort has kept its shape:
count, place, repeat. What changed is everything around it.

---

## Sources

- Hollerith, US patent 395,781: https://patents.google.com/patent/US395781A/en
- IBM, the punched card tabulator: https://www.ibm.com/history/punched-card-tabulator
- US Census Bureau, the Hollerith machine: https://www.census.gov/about/history/bureau-history/census-innovations/technology/hollerith-machine.html
- Computer History Museum, IBM Type 80 sorter: https://www.computerhistory.org/revolution/punched-cards/2/8/70
- IBM 83 Sorter, Manual of Operation (Form 222-6639-5, December 1959 edition): https://ibm1401.computerhistory.org/pictures/IBM_83_Sorter_Manual_of_Operation_222_6639_5.pdf
- D. E. Knuth, history of sorting in *The Art of Computer Programming*, Vol. 3, section 5.5 (Comrie 1930, the 1936 IBM manual, Seward); transcription: https://www.ed-thelen.org/comp-hist/Knuth-Sort.html
- D. E. Knuth, "Von Neumann's First Computer Program", ACM Computing Surveys 2(4), 1970: https://doi.org/10.1145/356580.356581
- IEEE Computer Society, Frances Elizabeth Holberton: https://history.computer.org/pioneers/holberton.html
- H. H. Seward, "Information Sorting in the Application of Electronic Digital Computers to Business Operations", MIT Project Whirlwind report R-232, 1954: https://ftp.mirrorservice.org/sites/www.bitsavers.org/pdf/mit/whirlwind/R-series/R-232_Information_Sorting_in_the_Application_of_Electronic_Digital_Computers_to_Business_Operations_May54.pdf
- P. Hildebrandt, H. Isbitz, "Radix Exchange", JACM 6(2), 1959: https://doi.org/10.1145/320964.320972
- D. L. Shell, "A high-speed sorting procedure", CACM 2(7), 1959: https://doi.org/10.1145/368370.368387
- C. A. R. Hoare, "Algorithm 64: Quicksort", CACM 4(7), 1961: https://doi.org/10.1145/366622.366644 ; "Quicksort", The Computer Journal 5(1), 1962: https://doi.org/10.1093/comjnl/5.1.10 ; oral history (Computer History Museum): https://archive.computerhistory.org/resources/access/text/2013/05/102658017-05-01-acc.pdf
- J. W. J. Williams, "Algorithm 232: Heapsort", CACM 7(6), 1964: https://doi.org/10.1145/512274.3734138 ; R. W. Floyd, "Algorithm 245: Treesort 3", CACM 7(12), 1964: https://doi.org/10.1145/355588.365103
- D. E. Knuth, The Art of Computer Programming, Vol. 3 (1973; 2nd ed. 1998): https://www-cs-faculty.stanford.edu/~knuth/taocp.html ; first edition record: https://openlibrary.org/search.json?title=sorting+and+searching&author=knuth
- P. M. McIlroy, K. Bostic, M. D. McIlroy, "Engineering Radix Sort", Computing Systems 6(1), 1993: https://static.usenix.org/publications/compsystems/1993/win_mcilroy.pdf
- D. R. Musser, "Introspective Sorting and Selection Algorithms", Software: Practice and Experience 27(8), 1997: https://doi.org/10.1002/(sici)1097-024x(199708)27:8<983::aid-spe117>3.0.co;2-%23
- N. Rahman, R. Raman, "Adapting Radix Sort to the Memory Hierarchy", ACM Journal of Experimental Algorithmics, 2001: https://doi.org/10.1145/945394.945401
- P. Terdiman, "Radix Sort Revisited": https://www.codercorner.com/RadixSortRevisited.htm
- M. Herf, "Radix Tricks", 2001: https://stereopsis.com/radix.html
- T. Peters, "Sorting", python-dev, 20 July 2002: https://mail.python.org/pipermail/python-dev/2002-July/026837.html ; Python 2.3: https://docs.python.org/3/whatsnew/2.3.html
- M. Zagha, G. E. Blelloch, "Radix sort for vector multiprocessors", Supercomputing '91: https://doi.org/10.1145/125826.126164
- N. Satish, M. Harris, M. Garland, "Designing efficient sorting algorithms for manycore GPUs", IPDPS 2009: https://doi.org/10.1109/ipdps.2009.5161005
- D. Merrill, A. Grimshaw, "High Performance and Scalable Radix Sorting", Parallel Processing Letters, 2011: https://doi.org/10.1142/s0129626411000187
- A. Adinets, D. Merrill, "Onesweep: A Faster Least Significant Digit Radix Sort for GPUs", 2022: https://arxiv.org/abs/2206.01784
- J. Wassenberg, P. Sanders, "Engineering a Multi-core Radix Sort", Euro-Par 2011: https://doi.org/10.1007/978-3-642-23397-5_16
- S. Thiel, L. Thiel, G. Butler, "Relaxing the Counting Requirement for Least Significant Digit Radix Sorts", SEA 2015: https://users.encs.concordia.ca/~sthiel/DS/SEA2015_FastRadix.pdf
- M. Cho et al., "PARADIS: An Efficient Parallel Algorithm for In-place Radix Sort", VLDB 2015: https://doi.org/10.14778/2824032.2824050
- O. Obeya, E. Kahssay, E. Fan, J. Shun, "Theoretically-Efficient and Practical Parallel In-Place Radix Sorting", SPAA 2019: https://doi.org/10.1145/3323165.3323198
- M. Axtmann, S. Witt, D. Ferizovic, P. Sanders, IPS⁴o (ESA 2017): https://doi.org/10.4230/LIPIcs.ESA.2017.9 ; ACM TOPC 2022: https://doi.org/10.1145/3505286 ; IPS²Ra: https://github.com/ips4o/ips2ra
- M. Skarupke, "I Wrote a Faster Sorting Algorithm" (ska sort), 2016: https://probablydance.com/2016/12/27/i-wrote-a-faster-sorting-algorithm/
- Morwenn, vergesort: https://github.com/Morwenn/vergesort
- O. Peters, pdqsort: https://github.com/orlp/pdqsort ; paper: https://doi.org/10.48550/arXiv.2106.05123
- J. Wassenberg et al., vqsort, Software: Practice and Experience 52(12), 2022: https://doi.org/10.1002/spe.3142
- O. Peters, glidesort: https://github.com/orlp/glidesort
- Rust PR #124032 (driftsort, ipnsort): https://github.com/rust-lang/rust/pull/124032 ; Rust 1.81.0: https://blog.rust-lang.org/2024/09/05/Rust-1.81.0/
- voracious_radix_sort on crates.io: https://crates.io/api/v1/crates/voracious_radix_sort/versions
