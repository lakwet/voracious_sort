//! The benchmarks of voracious_radix_sort against the rival sorts
//! (`make bench`, `make bench-type`, `make bench-records`, `make bench-big`):
//! a binary of its own, so that the library has no dependency but rayon.
//! Settings by environment variables: see `bench/bench_cpu.rs`.

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

#[allow(dead_code)] mod bench;

fn main() { bench::bench_cpu::run(); }
