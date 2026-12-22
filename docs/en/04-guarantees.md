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
| `voracious_sort`, `voracious_stable_sort`, `voracious_mt_sort` | yes: equal elements are identical bit for bit, no order between them can be seen |
| `voracious_sort_by_key` | **yes, guaranteed** |
| `voracious_sort_unstable_by_key` | **no** |
| `voracious_argsort` (experimental) | not guaranteed yet |

## Memory and stack

Some paths use a buffer as large as the array or half of it, allocated and
freed by each call: plan for a buffer as large as the array. Small arrays
and many large ones are sorted in place. A strictly in-place sort is
planned.

Some paths use the stack: up to about 260 KiB for `u16` / `i16` arrays of
65 536 keys or more, at most about 50 KiB for 32-bit keys, 60 KiB for 64-bit
integers and 80 KiB for `f64`, at any size; about
14 KiB per key byte for the unstable sort by key of records of 64 bytes or
more (about 300 KiB with 128-bit keys, 120 KiB with 64-bit keys). The default
stacks (1 MiB for the main thread on Windows, 2 MiB for the threads of Rust,
rayon or tokio, 8 MiB on Linux and macOS) hold it; a thread created with a
smaller stack may not.

## Platforms

Pure Rust. The SIMD paths (NEON on ARM, AVX2 and BMI2 on x86) are chosen at
run time: a generic build runs everywhere and uses what the processor has.
Tested on x86-64 (Linux, Windows) and ARM64 (Windows, macOS).

## Minimum Rust version

Rust 1.88.
