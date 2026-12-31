# Guarantees

What you can rely on, whatever the data. Nothing here is needed to sort.

## Stability

A sort is stable when elements that compare equal keep their input order.

| Sort | Stable |
|---|---|
| `voracious().sort()`, `voracious_mt().sort()` | yes: equal elements are identical bit for bit, no order between them can be seen |
| `voracious().stable().sort_by_key(key)`, `voracious_mt().stable().sort_by_key(key)` | **yes, guaranteed** |
| `voracious().sort_by_key(key)`, `voracious_mt().sort_by_key(key)`: without `stable()`;  `voracious().in_place().sort_by_key(key)` | **no** |
| `voracious_arg().sort()` (experimental) | not guaranteed yet |

## Order of floats

Floats are put in the order of
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp):
negative NaNs first, then the negative values, -0.0, +0.0, the positive
values, positive NaNs. Every value comes back with its bits untouched (NaN
payloads, the sign of zero).

## Memory and stack

Some paths use a buffer as large as the array or half of it, allocated and
freed by each call: plan for a buffer as large as the array. Small arrays
and many large ones are sorted in place. `voracious().in_place()` sorts
with no buffer at all (in development: slower for now). Arrays of a fixed length
of up to 16 bytes, but of 4, 8 or 16 (`[u8; 3]`, `[f32; 3]`...), take more: 8 or
16 bytes beside each one.

Some paths use the stack: up to about 260 KiB for `u16` / `i16` arrays of
65 536 keys or more, at most about 50 KiB for 32-bit keys, 60 KiB for 64-bit
integers and 80 KiB for `f64`, at any size; about
14 KiB per key byte for the unstable sort by key of records of 64 bytes or
more (about 300 KiB with 128-bit keys, 120 KiB with 64-bit keys). The default
stacks (1 MiB for the main thread on Windows, 2 MiB for the threads of Rust,
rayon or tokio, 8 MiB on Linux and macOS) hold it; a thread created with a
smaller stack may not.

The multithread sort ([`voracious_mt()`](03-multithread.md)) uses more
stack, on the calling thread and on the pool's: plan for 512 KiB per thread
(tested on keys of 8 to 64 bytes built to make it go as deep as it can;
128 KiB is not enough).

## Memory of the multithread sort

**In short.** Beside the slice, the sort takes:

- in low memory mode (`low_memory(true)`): 8 to 20 MiB per thread, 30 at most, and
  0.6 % of the slice, the list of its parts. Some of the keys may be set aside
  too: of nearly sorted keys, those out of place (up to 1/8 of the slice or so,
  1/4 at worst); of keys of few possible values, which are counted, those far
  from the others (up to 1/32); of keys that come many times in a row, the list
  of these runs (up to 1/8 for `u32`); of a group of keys already in a few
  sorted runs, up to half of it;
- by default: more, a share of the slice that depends on the number of threads:
  about 5 % on 8 threads and 9 % on 16 for slices of 4 to 8 GB of evenly
  spread keys, a larger share of smaller slices, a smaller one of larger slices.

Example: 4 GB of `u32` (a billion keys) on 16 threads of a Ryzen 9 3950X. Low
memory: 140 MB more. Default: 370 MB more, and a sort 1.7 times as fast. Up to
400 MB or so, both modes take the same memory. On 80 GB of `u64` (ten billion
keys) the low memory mode takes 0.5 GB more, the default 1.8 GB and 8 % less
time. In detail:

[`voracious_mt()`](03-multithread.md) first splits the keys into groups
of neighbouring values, 256 to 4096 of them: as many as it takes for a group
to fit in the caches of a core (about 2 MB on the processors measured). It
allocates, beside the slice and for the time of the call, two things per
thread:

- **slots**: one per group, of 4 to 16 KiB: 1 to 4 MiB per thread with 256
  groups, 32 MiB with 4096 (64 MiB where a page of memory is 16 KiB, as on
  Apple Silicon);
- **one buffer**, as large as the largest group that the thread sorts apart.

A thread that then cuts a large group again, alone, takes 4 MiB of slots at
least, and 16 MiB for a group of 16 MiB or more.

The low memory mode keeps 256 groups whatever the slice, and caps the buffer:

| Mode | Groups | Buffer of a thread | Memory beside the slice, about |
|---|---|---|---|
| `low_memory(false)` (default) | 256 to 4096 | one group | threads × (slots + slice / groups) |
| `low_memory(true)` | 256 | 4 MiB at most | threads × 8 to 20 MiB, 30 at most, + 0.6 % of the slice |

On an Intel processor, the 32-bit keys keep 256 groups by default too: more of
them gain nothing there.

Examples of the calculation, 16 threads, evenly spread keys, on a processor
whose cores have 4 MiB of the largest cache each (Ryzen 9 3950X):

- 100 million `u32` (400 MB): 256 groups of 1.5 MiB. Both modes take
  16 × (4 + 1.5) = 88 MiB.
- A billion `u32` (4 GB): 2048 groups of 1.9 MiB, slots of 8 KiB. Default:
  16 × (16 + 1.9) = 286 MiB, and the smaller buffers of the split.

Measured (Ryzen 9 3950X, 16 threads, peak allocated beside the slice, as a
share of the slice; on 8 threads, about half of it):

| Slice | Keys | Default | Low memory |
|---|---|---|---|
| 100 million `u32` (400 MB) | evenly spread | 26 % | 26 % |
| 300 million `u32` (1.2 GB) | evenly spread | 15 % | 7 % |
| a billion `u32` (4 GB) | evenly spread | 9 % (370 MB) | 4 % (140 MB) |
| two billion `u32` (8 GB) | evenly spread | 9 % (700 MB) | 4 % (280 MB) |
| 300 million `u64` (2.4 GB) | evenly spread | 15 % | 6 % |
| a billion `u64` (8 GB) | evenly spread | 9 % (700 MB) | 4 % (280 MB) |
| 67 million `u64` (0.5 GB) | 32 values of the high byte | 52 % (280 MB) | 52 % (280 MB) |

On keys gathered around a few values (a tenant or a category in the high
bits), the groups are uneven: by default, in a slice under about 1 GiB, the
memory beside it can near its size; in larger slices the default mode sorts
the groups over twice an even one where they are, as the low memory mode
does for all of them, and takes no more than on evenly spread keys.

Small slices of `u32`, `i32` and `f32`, on an x86-64 processor with AVX2:
by default, up to 2 MiB of keys, each thread sorts a piece of the slice and
the pieces are merged through buffers of twice the size of the
slice in all. The low memory mode sorts them where they are.

Which to choose:

- **Default** when speed comes first. From a few hundred million keys it is
  the faster of the two: the low memory mode takes 1.3 to 1.4 times as long
  in the median, up to 2.1 times on `f64` in a bell (Ryzen 9 3950X, 16
  threads, 268 million and a billion keys; keys already in order, or with few
  different values: the same time).
- **`low_memory(true)`** when the memory must be known in advance (a
  server, many sorts at once, slices of several GiB), or when the keys are
  gathered around few values in slices under 1 GiB: there it is also the
  faster (20 to 35 % measured on keys of two fields). Under about 250 MiB
  of keys, both modes are the same sort (but for the small slices above).

The single-thread sorts are described above
([Memory and stack](#memory-and-stack)).

## Rules for the key

The key function (a field, a cast, a computation) is called several times per
element: keep it cheap, return the same key for the same element every time,
and do not panic. If you break these rules the order is not guaranteed, but
memory safety always is: a panic leaves the slice with all its elements in
some order, or aborts the process if it struck while elements were being
moved; keys that change give an unspecified order, a panic, or a process that
aborts with a message. Never undefined behaviour.

## Very wide keys

The sorts by key pack each key (minus the smallest) with its position into
128 bits. When the range of the keys needs more than 128 − log2(n) bits
(typically random `u128` / `i128`: UUIDs, hashes), the slice is sorted by the
standard library's `sort_by_key` instead, at its speed. Slices of `u128` /
`i128` themselves (`voracious().sort()`) are not affected.

## Platforms

Pure Rust. The SIMD paths (NEON on ARM, AVX2 and BMI2 on x86) are chosen at
run time: a generic build runs everywhere and uses what the processor has.
Tested on x86-64 (Linux, Windows) and ARM64 (Windows, macOS).

## Minimum Rust version

Rust 1.89.
