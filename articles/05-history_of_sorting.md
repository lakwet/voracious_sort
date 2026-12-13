# A short history of sorting, from punched cards to voracious

*Last updated: 13 December 2026. Written with Claude (Anthropic's AI model). Every date below comes from a primary source or a library record we opened; the sources are listed at the end. Where a date is uncertain, the text says so.*

Sorting is one of the oldest problems of computing, and older than computers:
it was mechanised half a century before the first stored-program machine. The
radix sort, the family voracious belongs to, is the oldest of all. This post
follows the main steps, and places voracious among them.

---

## 1. Cards, drawers and digits (1887-1959)

In 1887 Herman Hollerith filed the patent for his "Art of compiling
statistics" (US patent 395,781, granted in 1889): data punched as holes in
cards, read by a machine. For the 1890 United States census, his system told
the operator which drawer each card should go in, about 80 cards a minute.
IBM's history notes that he later added a separate machine that sorted the
cards into as many as 24 categories.

The card sorters that followed did one thing: read **one column** of a card
and drop the card into the bin of the digit found there. The IBM Type 80
(1925) worked this way; sorting on a number of several digits took several
passes, one per column. The operating manual of the IBM 83 sorter (1955)
spells out the method:

> "The normal method of sorting is to sort first on the units column."

then the tens, the hundreds, the thousands. This is an **LSD radix sort**,
least significant digit first, done by hand with a machine: each pass is
stable (the cards keep their order inside a bin), so after the last pass the
whole deck is in order. The same manual advises, for large decks, to first
split the cards by the leftmost columns into groups and then sort each group
in the usual way: a split on the high digits, then LSD inside each group, a
hybrid that radix sorts still use.

```text
pass 1 (units):     bins 0..9 by the last digit, cards stacked back in bin order
pass 2 (tens):      bins 0..9 by the tens digit (order of pass 1 kept in each bin)
pass 3 (hundreds):  ... after the last column, the deck is sorted
```

## 2. The first computers (1945-1954)

In 1945 John von Neumann wrote code for the EDVAC "for sorting and for
meshing" (merging): Donald Knuth, who analysed the manuscript in 1970, calls it
probably the earliest surviving program for a stored-program computer. Sorting
was among the very first things a computer was programmed to do.

In 1951-1952 Betty Holberton devised the first sort-merge generator for the
UNIVAC I: given a description of the files and of the sort, it produced the
program. Grace Hopper said it gave her her first ideas about compilers.

In 1954 Harold H. Seward, at MIT's Digital Computer Laboratory (Project
Whirlwind, report R-232), described sorting on a computer digit by digit,
least significant first. His "floating digital sort" counts the items of each
digit value before a pass, adds the counts into output addresses, and
alternates two tables as input and output. These are the steps of an LSD
radix sort as it is written today: **histogram, prefix sum, scatter, two
buffers**.

## 3. Comparing keys (1959-1964)

At the end of the 1950s the algorithms that compare keys arrive:

- **Shellsort** (Donald Shell, 1959): insertion sort over decreasing gaps.
- **Radix exchange** (Paul Hildebrandt and Harold Isbitz, 1959): an in-place
  binary MSD radix sort, splitting the keys on their bits from the top.
- **Quicksort** (Tony Hoare): devised while he was a student at Moscow State
  University around 1959-1960 (the year varies between sources), published
  in 1961-1962. Pick a pivot, partition, recurse: still the core of most
  library sorts.
- **Heapsort** (J. W. J. Williams, 1964, with Robert Floyd's in-place
  version the same year): sorting in O(n log n) whatever the input.

A sort that only compares keys needs about log2(n!) comparisons, of the order
of n log n, in the worst case. A radix sort does not compare keys: it reads
their digits. On keys of a fixed width it does a fixed number of passes, which
is why it can beat comparison sorts on integers and floats.

## 4. The synthesis and the engineering (1973-2003)

In 1973 Donald Knuth published *Sorting and Searching*, volume 3 of *The Art
of Computer Programming*, the reference synthesis of the field (second
edition, 1998), radix sorting included.

In 1993 Peter McIlroy, Keith Bostic and Douglas McIlroy published
"Engineering Radix Sort": three byte-wise MSD radix sorts, among them the
in-place **American flag sort**, named after Dijkstra's Dutch national flag
problem. They recommended it "for general use".

The late 1990s added the guard rails of modern library sorts: **introsort**
(David Musser, 1997), a quicksort that falls back to heapsort when its
partitions go badly. Game and graphics programmers refined LSD radix sort on
real hardware: Pierre Terdiman's "Radix Sort Revisited" (code dated
1998-2000) builds all the histograms in one read and skips a pass when every
key has the same byte; Michael Herf's "Radix Tricks" (2001) shows how to sort
floats by flipping their bits (the sign bit for positives, every bit for
negatives) and uses 11-bit digits that fit the L1 cache.

In 2002 Tim Peters wrote **Timsort** for Python (shipped in Python 2.3,
2003): a stable merge sort that finds the runs already present in the data.
Real data is rarely random; sorts started to exploit it.

## 5. Caches, vectors and many cores (2015-2024)

The last decade is about the hardware: caches, branch prediction, SIMD
vector units, many cores.

- **pdqsort** (Orson Peters, code from 2015, paper 2021): a pattern-defeating
  quicksort, fast on patterns and on few distinct values, the basis of many
  unstable library sorts.
- **IPS⁴o and IPS²Ra** (Michael Axtmann, Sascha Witt, Daniel Ferizovic, Peter
  Sanders; 2017-2022): in-place parallel sample sort and radix sort,
  engineered for caches and many cores.
- **vqsort** (Jan Wassenberg, Mark Blacher, Joachim Giesen, Peter Sanders;
  2022): a vectorised quicksort in Google's Highway library, the same code on
  seven instruction sets.
- **glidesort** (Orson Peters, 2023): a stable hybrid of quicksort and merge
  sort.
- **driftsort and ipnsort** (Lukas Bergdoll with Orson Peters): Rust's
  standard `slice::sort` and `slice::sort_unstable` since Rust 1.81 (September
  2024).

## 6. voracious

voracious_radix_sort started in 2020: its first release on crates.io (0.1.0)
is dated 16 March 2020, version 1.0.0 was committed on 22 March 2020 and
published on 9 September 2020. Its 1.x engines already combined ideas from
this history: LSD passes, an MSD pass on the high digits before LSD inside
each bucket (the card sorters' advice for large decks, in software), and
detection of data already in order.

Version 2 (2026) rebuilt it around what the last decade taught about
hardware. One engine and one chain of detectors per family of key types, each
measured cell by cell against the fastest other sort on five processors.
Engineering methods for real machines (described in
[Engineering for radix sort](04-engineering_radix_sort.md)). And the same
idea as the 1955 manual, read again: look at the data first, then choose how
to sort it.

From a card sorter reading one column at a time to a sort that counts a
million keys in a few milliseconds, the radix sort has kept its shape:
count, place, repeat. What changed is everything around it.

---

## Sources

- Hollerith, US patent 395,781: https://patents.google.com/patent/US395781A/en
- IBM, the punched card tabulator: https://www.ibm.com/history/punched-card-tabulator
- US Census Bureau, the Hollerith machine: https://www.census.gov/about/history/bureau-history/census-innovations/technology/hollerith-machine.html
- Computer History Museum, IBM Type 80 sorter: https://www.computerhistory.org/revolution/punched-cards/2/8/70
- IBM 83 Sorter, Manual of Operation (Form 222-6639-5): https://ibm1401.computerhistory.org/pictures/IBM_83_Sorter_Manual_of_Operation_222_6639_5.pdf
- D. E. Knuth, "Von Neumann's First Computer Program", ACM Computing Surveys 2(4), 1970: https://doi.org/10.1145/356580.356581
- IEEE Computer Society, Frances Elizabeth Holberton: https://history.computer.org/pioneers/holberton.html
- H. H. Seward, "Information Sorting in the Application of Electronic Digital Computers to Business Operations", MIT Project Whirlwind report R-232, 1954: https://ftp.mirrorservice.org/sites/www.bitsavers.org/pdf/mit/whirlwind/R-series/R-232_Information_Sorting_in_the_Application_of_Electronic_Digital_Computers_to_Business_Operations_May54.pdf
- D. L. Shell, "A high-speed sorting procedure", CACM 2(7), 1959: https://doi.org/10.1145/368370.368387
- P. Hildebrandt, H. Isbitz, "Radix Exchange", JACM 6(2), 1959: https://doi.org/10.1145/320964.320972
- C. A. R. Hoare, "Algorithm 64: Quicksort", CACM 4(7), 1961: https://doi.org/10.1145/366622.366644 ; "Quicksort", The Computer Journal 5(1), 1962: https://doi.org/10.1093/comjnl/5.1.10 ; oral history (Computer History Museum): https://archive.computerhistory.org/resources/access/text/2013/05/102658017-05-01-acc.pdf
- J. W. J. Williams, "Algorithm 232: Heapsort", CACM 7(6), 1964: https://doi.org/10.1145/512274.3734138 ; R. W. Floyd, "Algorithm 245: Treesort 3", CACM 7(12), 1964: https://doi.org/10.1145/355588.365103
- D. E. Knuth, The Art of Computer Programming, Vol. 3: https://www-cs-faculty.stanford.edu/~knuth/taocp.html
- P. M. McIlroy, K. Bostic, M. D. McIlroy, "Engineering Radix Sort", Computing Systems 6(1), 1993: https://static.usenix.org/publications/compsystems/1993/win_mcilroy.pdf
- D. R. Musser, "Introspective Sorting and Selection Algorithms", Software: Practice and Experience 27(8), 1997: https://doi.org/10.1002/(sici)1097-024x(199708)27:8<983::aid-spe117>3.0.co;2-%23
- P. Terdiman, "Radix Sort Revisited" (source code): https://sources.debian.org/src/ode/2%3A0.16-3/OPCODE/Ice/IceRevisitedRadix.cpp
- M. Herf, "Radix Tricks", 2001: https://stereopsis.com/radix.html
- T. Peters, listsort.txt (Timsort): https://raw.githubusercontent.com/python/cpython/main/Objects/listsort.txt ; Python 2.3: https://docs.python.org/3/whatsnew/2.3.html
- O. Peters, pdqsort: https://github.com/orlp/pdqsort ; paper: https://doi.org/10.48550/arXiv.2106.05123
- M. Axtmann, S. Witt, D. Ferizovic, P. Sanders, IPS⁴o (ESA 2017): https://doi.org/10.4230/LIPIcs.ESA.2017.9 ; ACM TOPC 2022: https://doi.org/10.1145/3505286 ; IPS²Ra: https://github.com/ips4o/ips2ra
- J. Wassenberg et al., vqsort, Software: Practice and Experience 52(12), 2022: https://doi.org/10.1002/spe.3142
- O. Peters, glidesort: https://github.com/orlp/glidesort
- Rust PR #124032 (driftsort, ipnsort): https://github.com/rust-lang/rust/pull/124032 ; Rust 1.81.0: https://blog.rust-lang.org/2024/09/05/Rust-1.81.0/
- voracious_radix_sort on crates.io: https://crates.io/api/v1/crates/voracious_radix_sort/versions
