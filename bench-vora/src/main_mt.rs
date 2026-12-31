//! The official benchmark of the multithread sort against the crates that sort on several
//! threads (`make bench-mt`): a binary of its own, whose rival crates are built with their
//! threads. Settings by environment variables: see `bench/bench_mt.rs`.

#[allow(dead_code, unused_imports)]
#[path = "../../src/generators/mod.rs"]
mod generators;

#[allow(dead_code)] mod bench;

fn main() { bench::bench_mt::run(); }
