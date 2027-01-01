# Contributing

Pull requests are welcome. The CI checks that the code is formatted
(`cargo +nightly fmt`) and that the correctness tests pass on Linux, Windows
and macOS. Line endings are LF only, never CRLF, on every platform
(`.gitattributes` enforces it; on Windows, set your editor to LF).

**You can also help without writing code: run a benchmark on your machine.**
One key type is enough, for example `make bench-type T=u64` (or `T=u32`,
`T=f64`..., or `make bench-16` for the 16-bit integers), and send the two files it writes in `resultsbenchs/<cpu>/`
(`.txt` and `.csv`) to the email address in `Cargo.toml`. Each file records
the characteristics of the machine (CPU, cores, caches, memory, operating
system, compiler, commit), so results from many machines can be compared:
that is how the thresholds of each type get tuned beyond the few machines
we own.

Before a benchmark, put the CPU in its performance mode, so that the clock
does not change during the run: on Linux the `performance` governor (for
example `sudo cpupower frequency-set -g performance`); on Windows the power
mode "Best performance", plugged in; on macOS plugged in, low power mode
off. Close what keeps the machine busy. The report records the power
setting it ran under.

## Tests

```sh
make test         # the correctness tests (what the CI runs)
make test-miri    # memory checks under Miri
make test-fuzzy   # random arrays, for a while
```

- **`make test`** (or `cargo test --release --features multithread_all`):
  every key type on many distributions of the keys (uniform, sorted, reversed,
  sawtooth, runs, few values, Zipf, clusters, timestamps, NaNs...), at every
  size where the sort changes its method and at the benchmark sizes, compared
  with the standard library sort. The duration on a reference machine is
  printed first; `QUICK=1 make test` stops at 100 000 elements.
- **`make test-miri`**: runs the sorts under
  [Miri](https://github.com/rust-lang/miri), an interpreter of Rust that checks
  every memory access of the unsafe code: reads out of bounds, reads of
  uninitialized memory, invalid aliasing, leaks. It is very slow, so it uses
  small arrays, with the cache sizes forced small so that the methods meant
  for large arrays run too. Needs the nightly toolchain.
- **`make test-fuzzy`**: builds random arrays by combining random choices
  (type, size, range of values, duplicates, sorted or reversed parts, special
  float values), sorts them and compares with the standard sort, for
  `FUZZ_SECONDS` seconds (60 by default). A failure prints the seed of its
  case; `FUZZ_SEED=<seed>` replays it.

## How the sort works

Each key type has its own chain of decisions (one chain shared by the
signed and unsigned integers of a size once that size is reworked: `u16`
and `i16` in 2.1, `u32` and `i32` in 2.1.2): very small arrays go to
sorting networks and merges (for `u32` / `i32`, comparison networks in SIMD
registers, AVX2 detected at run time or NEON, up to a few hundred keys); already sorted or reversed arrays are found in
one scan; then the array is read for its shape (nearly sorted, long sorted
runs, few distinct values, narrow ranges, heavy duplicates, clusters...) and
the cheapest method is chosen: a counting sort, an LSD or MSD radix sort, a
merge of the runs found, or a fallback to the standard sort where it is
better. The thresholds follow the cache sizes of the machine, read at run
time.

## How we change the code

Each key type or family has its own chain of decisions
(`src/pipelines/devour/` for the integers, `src/pipelines/ravenous/`
for the floats, `src/pipelines/famished/` for the structs), so a change for one cannot move another. A change goes through the steps below
before it is kept.

1. **The decision trace** (`make trace`, `make trace-ab`, `make trace-write`;
   feature `v2_trace`): for every cell (type, size, distribution, with the
   same seeded inputs at each run), the path the sort takes: presorted check,
   detectors, Verge, engines. No timing. Each machine family has a reference
   trace in `traces/` (named after the architecture and the cache sizes the
   rules read); `make trace` lists the cells whose path differs from it. A
   rule under test is written behind a dev switch (feature `ab`, removed once
   the rule is decided); `make trace-ab` traces every cell with it off
   then on and writes the cells it moves to `traces/moved.txt`. So a change
   shows exactly which cells it touches, and only those need timing.
2. **A short cold measure** of each change (`bench-vora/examples/ab_u16.rs`,
   `ab_u32.rs`): the rule off against on, in one process, on the moved cells
   plus control cells (one per family of types, size band and shape), one
   round, one code placement; the controls give the noise of the machine.
3. **One large measure per batch** of changes that passed step 2: several
   rounds, two code placements, cold and warm, on several machines, against
   the library and the fastest other sorts; it decides what ships. Then the
   switches go, the winners are written into the code, and the reference
   trace is rewritten (`make trace-write`) when cells moved. The full tests
   (`make test`, `make test-miri`, `make test-fuzzy`) run at each release.

## Windows with the GNU toolchain

The test dependencies (`rand` → `getrandom`) need `dlltool` on the
`x86_64-pc-windows-gnu` toolchain (`error calling dlltool`). Either install
the MinGW binutils, use the MSVC toolchain, or make `getrandom` use `RDRAND`:
`RUSTFLAGS='--cfg getrandom_backend="rdrand" -C target-feature=+rdrand'`.
This only concerns building the tests, not crates that depend on this one.
