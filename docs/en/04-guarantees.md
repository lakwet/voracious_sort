# Guarantees

## Order of floats

Floats are put in the order of
[`f64::total_cmp`](https://doc.rust-lang.org/std/primitive.f64.html#method.total_cmp):
negative NaNs first, then the negative values, -0.0, +0.0, the positive
values, positive NaNs. Every value comes back with its bits untouched (NaN
payloads, the sign of zero).

## Stability

A sort is stable when elements that compare equal keep their input order.

| Sort | Stable |
|---|---|
| `voracious().sort()`, `voracious_mt().sort()` (and the older `voracious_sort`, `voracious_stable_sort`, `voracious_mt_sort`) | yes: equal elements are identical bit for bit, no order between them can be seen |
| `voracious().stable().sort_by_key(key)`, `voracious_mt().sort_by_key(key)` (and the older `voracious_sort_by_key`) | **yes, guaranteed** |
| `voracious().sort_by_key(key)` without `stable()`, `voracious().in_place().sort_by_key(key)` (and the older `voracious_sort_unstable_by_key`) | **no** |
| `voracious_argsort` (experimental) | not guaranteed yet |

## Memory and stack

Some paths use a buffer as large as the array or half of it, allocated and
freed by each call: plan for a buffer as large as the array. Small arrays
and many large ones are sorted in place. `voracious().in_place()` sorts
with no buffer at all (in development: slower for now).

Some paths use the stack: up to about 260 KiB for `u16` / `i16` arrays of
65 536 keys or more, at most about 50 KiB for 32-bit keys, 60 KiB for 64-bit
integers and 80 KiB for `f64`, at any size; about
14 KiB per key byte for the unstable sort by key of records of 64 bytes or
more (about 300 KiB with 128-bit keys, 120 KiB with 64-bit keys). The default
stacks (1 MiB for the main thread on Windows, 2 MiB for the threads of Rust,
rayon or tokio, 8 MiB on Linux and macOS) hold it; a thread created with a
smaller stack may not.

The multithread sort ([`voracious_mt`](02-sorts.md#voracious_mt)) uses more
stack, on the calling thread and on the pool's: plan for 512 KiB per thread
(tested on keys of 8 to 64 bytes built to make it go as deep as it can;
128 KiB is not enough).

## Memory of the multithread sort

**In short.** Beside the slice, the sort takes:

- in low memory mode (`low_memory(true)`): a fixed amount, about 8 MiB per
  thread, whatever the slice (but for keys of few possible values, which are
  counted: up to 1/64 of the keys is then set aside);
- by default: the same, plus a share of the slice that depends on the number
  of threads: threads / 256 on evenly spread keys (3 % on 8 threads, 6 % on
  16).

Example: 4 GB of `u32` (a billion keys) on 16 threads. Low memory: 90 MB
more, measured. Default: 350 MB more, and a sort 2 to 15 % faster depending
on the keys. Under about 1 GB of evenly spread keys, both modes take the
same memory. In detail:

[`voracious_mt`](02-sorts.md#voracious_mt) allocates, beside the slice and
for the time of the call, two things per thread:

- **slots**: 257 of them, of 4 KiB (16 KiB from about 100 million keys):
  1 to 4 MiB per thread;
- **one buffer**, as large as the largest group of keys that the thread
  sorts apart. On evenly spread keys a group is a 256th of the slice.

What differs between the two modes is the buffer:

| Mode | Buffer of a thread | Memory beside the slice, about |
|---|---|---|
| `low_memory(false)` (default) | the group: slice / 256 on evenly spread keys | threads × (4 MiB + slice / 256) |
| `low_memory(true)` | 4 MiB at most | threads × 8 MiB at most |

Examples of the calculation, 16 threads:

- 100 million `u32` (400 MB): a group is 400 MB / 256 = 1.5 MiB, under the
  cap: both modes take 16 × (4 + 1.5) = 88 MiB.
- A billion `u32` (4 GB): a group is 15 MiB. Default: 16 × (4 + 15) =
  304 MiB. Low memory: 16 × 8 = 128 MiB at most.

Measured (Core Ultra 9 185H, 16 threads, peak allocated beside the slice,
as a share of the slice):

| Slice | Keys | Default | Low memory |
|---|---|---|---|
| 100 million `u32` (400 MB) | evenly spread | 26 % | 26 % |
| 300 million `u32` (1.2 GB) | evenly spread | 13 % | 7 % |
| a billion `u32` (4 GB) | evenly spread | 9 % (350 MB) | 2 % (90 MB) |
| 300 million `u64` (2.4 GB) | evenly spread | 10 % | 4 % |
| 100 million `u32` (400 MB) | two fields, 64 values of the first | 94 % | 18 % |
| 300 million `u32` (1.2 GB) | two fields, 64 values of the first | 7 % | 7 % |
| a billion `u32` (4 GB) | two fields, 64 values of the first | 2 % | 2 % |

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

- **Default** when speed comes first. On evenly spread keys it is the
  faster of the two from a few hundred million keys: the low memory mode
  was measured 6 to 19 % slower from 300 million to a billion keys.
- **`low_memory(true)`** when the memory must be known in advance (a
  server, many sorts at once, slices of several GiB), or when the keys are
  gathered around few values in slices under 1 GiB: there it is also the
  faster (20 to 35 % measured on keys of two fields). Under about 250 MiB
  of keys, both modes are the same sort (but for the small slices above).

The single-thread sorts are described above
([Memory and stack](#memory-and-stack)).

## Platforms

Pure Rust. The SIMD paths (NEON on ARM, AVX2 and BMI2 on x86) are chosen at
run time: a generic build runs everywhere and uses what the processor has.
Tested on x86-64 (Linux, Windows) and ARM64 (Windows, macOS).

## Minimum Rust version

Rust 1.89.
