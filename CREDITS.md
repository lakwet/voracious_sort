# Credits

Voracious stands on the work of many people. Every idea below was
rewritten in our own code (no code was copied) and is credited again where
it is used in the source.

Algorithms of voracious itself (1.x, reworked in 2.0). Many parts of the
1.x code were heavily modified to be integrated into 2.0 (the engines, the
run detection, the merges, the codecs of the keys):

- **DLSD**, diverting LSD radix sort: a simpler variant of
  [DFR sort](https://github.com/ramou/dfr) (Stuart Thiel, Concordia
  University), with a different diversion and a variable radix.
- **Rollercoaster sort**: an MSD radix sort that switches to an LSD radix
  sort on its buckets.
- **Peeka sort** (the multithread sort of 1.x to 2.1, replaced in 3.0): an
  improvement of
  [Regions sort](https://people.csail.mit.edu/jshun/RegionsSort.pdf)
  (Obeya et al., MIT, 2019).

Algorithms and ideas from others:

- **Slice-scrambled LSD** (Liu, Arman & Loguinov, IEEE BigData 2025): the
  passes of the multithread sort of 3.0, whose buckets are chains of slots
  of the array itself, put back in order at the end; and its splitter,
  whose write pointers tell a full buffer by their alignment.
- **Verge sort** pre-processing ([Morwenn](https://github.com/Morwenn/vergesort)):
  long sorted runs are kept and merged instead of sorted again.
- **American flag sort** (McIlroy, Bostic & McIlroy, 1993) and the swap
  loop of **Ska sort** (Malte Skarupke, 2016): the in-place MSD passes.
- **Powersort** (Munro & Wild, 2018): the order in which the k-way merge
  merges the runs.
- **Galloping** in skewed merges: exponential search (Bentley & Yao,
  1976), used in merges by Peter McIlroy (SODA 1993).
- **glidesort** (Orson Peters, 2023): gap merges split at the crossover
  point.
- **blazing-radix** (Max Tikhomirov, 2026, MIT license): the float detectors
  for integer-valued floats and power-of-two grids.
- **Chao1** (Anne Chao, 1984): estimating the number of distinct values from
  the values seen once and twice in a sample.
- **IPS4o / IPS²Ra** (Axtmann, Witt, Ferizovic & Sanders, 2017 / 2022):
  the in-place distribution by blocks of the large MSD passes.
- **Sorting networks in SIMD registers** (Chhugani et al., VLDB 2008):
  networks on the register columns, a transpose, then bitonic merges, for
  small `u32` / `i32` arrays.
- **The quicksort in SIMD registers** (Bramas, 2017; vqsort, Blacher et al.,
  2022; x86-simd-sort, Intel, 2022): the partition of whole registers around
  a pivot, for the 32-bit keys and the groups of the multithread sort.
- **F5** (Arman & Loguinov, ICDE 2026): the split of the large arrays that
  counts nothing first; 64-bit integers compared as floats in the networks,
  networks of any height, and the merge of two sorted halves by sliding.
- **tessera-order** (Liao, 2026): one digit as wide as the bucket, then a
  repair between neighbours, in the large arrays.
- **Blocks used again as soon as they are read**, put back once (Clausecker
  & Schintke, 2026): the memory of the large arrays' split.
- **Regions sort** (Obeya, Kahssay, Fan & Shun, SPAA 2019): the exchanges
  between the regions of the array, by which the multithread sort of 3.0
  splits the small arrays in place.
- **Equality buckets** (super scalar sample sort, Sanders & Winkel, ESA 2004):
  the frequent keys of the multithread sort apart from the others.
- **Vectorized bitonic merges** of sorted blocks: AA-sort (Inoue et al.,
  2007), Chhugani et al. (VLDB 2008), and for NEON arXiv 2409.03970.
- **Batcher's odd-even merge networks** (Batcher, 1968), pruned: the sorting
  networks of very small arrays.
- **Boyer-Moore majority vote**: finding a dominant value on a sample.
- **The Rust standard library sorts** (ipnsort and driftsort, Lukas Bergdoll
  and Orson Peters): the fallback where they are faster, and the
  `random_binary` distribution of their benchmark suite
  ([sort-research-rs](https://github.com/Voultapher/sort-research-rs)).
- **Benchmark distributions**: Exponential (Shun et al., PBBS, SPAA 2012);
  RootDup, TwoDup and EightDup (Edelkamp & Weiß, BlockQuicksort, ESA 2016),
  as used in the benchmarks of IPS4o.
- **Fast radix sort** ([AwardOfSky](https://github.com/AwardOfSky/Fast-Radix-Sort))
  and **Ska sort**: kept from 1.x as references.

The other crates in the benchmarks (glidesort, blazing-radix, rdst,
radsort, turbosort, tessera-order) are compared as they are published, untouched.

## References

- [What is radixsort](https://axelle.me/2020/11/08/what-is-radixsort/)
- [Voracious sort](https://axelle.me/2020/11/21/voracious-sort/)
- [DLSD sort](https://axelle.me/2022/04/19/diverting-lsd-sort/)
- [Rollercoaster sort](https://axelle.me/2022/04/19/rollercoaster-sort-the-best-of-the-two-worlds/)
- [Ska sort](https://probablydance.com/2016/12/27/i-wrote-a-faster-sorting-algorithm/)
- [Verge sort](https://github.com/Morwenn/vergesort)
- [Regions sort](https://github.com/omarobeya/parallel-inplace-radixsort):
  [Theoretically-Efficient and Practical Parallel In-Place Radix Sorting](https://people.csail.mit.edu/jshun/RegionsSort.pdf)
- Slice-scrambled LSD radix sort (Liu, Arman, Loguinov, IEEE BigData 2025)
- [DFR sort](https://github.com/ramou/dfr) (Stuart Thiel)
- [Fast radix sort](https://github.com/AwardOfSky/Fast-Radix-Sort):
  [Relaxing the Counting Requirement for Least Significant Digit Radix Sorts](https://users.encs.concordia.ca/~sthiel/DS/SEA2015_FastRadix.pdf)
- [Powersort](https://www.wild-inter.net/publications/munro-wild-2018) (Munro, Wild)
- [glidesort](https://github.com/orlp/glidesort), [PDQ sort](https://github.com/orlp/pdqsort)
- [IPS4o](https://arxiv.org/abs/1705.02257), [IPS²Ra](https://arxiv.org/abs/2009.13569)
  (Axtmann, Witt, Ferizovic, Sanders)
- [Efficient implementation of sorting on multi-core SIMD CPU architecture](https://www.vldb.org/pvldb/vol1/1454171.pdf)
  (Chhugani et al., VLDB 2008)
