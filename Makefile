# `make` alone lists the targets.

FEATURES = --features "multithread_all"
# The benchmarks also build the rival sorts (feature `bench`, off for `make test`).
# The benchmarks and the A/B examples live in bench-vora/ (own crate, the rival
# sorts as its dependencies; the library depends on rayon only).
BENCH_VORA = --manifest-path bench-vora/Cargo.toml

# ---------------------------------------------------------------------------
# Tests

# Duration measured on the reference machine (Surface Pro 11, Snapdragon X
# Elite X1E80100, 12 cores, 16 GB, Windows 11).
test: ## correctness tests (public API in tests/, unit tests, doc examples); QUICK=1: up to 100k
	@echo "Correctness tests: about 30 min on a Surface Pro 11 (Snapdragon X Elite X1E80100, 12 cores, 16 GB),"
	@echo "plus about 10 min to compile the first time."
	@echo "Slower machines take longer; QUICK=1 make test: sizes up to 100k only."
	@cargo test --release $(FEATURES)

test-miri: ## memory checks under Miri (nightly): small arrays, small cache forced
	@rustup component add miri rust-src --toolchain nightly
	@cargo +nightly miri test --lib $(FEATURES) miri_

# Under Miri, AVX2 is detected only when enabled at compile time: without
# this run the x86 SIMD paths are never checked.
test-miri-avx2: ## test-miri on x86-64 with AVX2 enabled (interpreted on any host)
	@rustup component add miri rust-src --toolchain nightly
	@RUSTFLAGS="-C target-feature=+avx2" cargo +nightly miri test --target x86_64-unknown-linux-gnu --lib $(FEATURES) miri_

test-miri-be: ## test-miri on s390x, a big-endian target (interpreted on any host)
	@rustup component add miri rust-src --toolchain nightly
	@cargo +nightly miri test --target s390x-unknown-linux-gnu --lib $(FEATURES) miri_

kani: ## Kani model-checker proofs (src/kani.rs; Linux / macOS, `cargo install --locked kani-verifier && cargo kani setup`; ~6 min)
	@cargo kani --lib --features kani_proofs

test-scalar: ## correctness tests with the x86 SIMD never detected (the scalar paths of targets without AVX2)
	@RUSTFLAGS="--cfg voracious_scalar" cargo test --release $(FEATURES)

test-docs: ## the examples of docs/ (en, fr) compiled and run
	@RUSTFLAGS="--cfg voracious_docs" RUSTDOCFLAGS="--cfg voracious_docs" cargo test --doc --features "multithread_all argsort"

test-small-stack: ## correctness tests with every test thread on a 1 MiB stack (RUST_MIN_STACK; the main thread of Windows)
	@cargo test --release $(FEATURES) --lib --tests --no-run
	@RUST_MIN_STACK=1048576 cargo test --release $(FEATURES) --lib --tests

# The end-to-end tests two at a time: run all together, their large arrays
# exhaust the 4 GiB address space of a 32-bit process (an allocation of
# 80 MB failed on the first run).
I686 = RUSTFLAGS="-C overflow-checks=on" cargo test --release --target i686-unknown-linux-gnu $(FEATURES)
test-i686: ## correctness tests on 32-bit x86 with overflow checks (Linux: gcc-multilib, rustup target add i686-unknown-linux-gnu)
	@$(I686) --lib
	@$(I686) --test correctness -- --test-threads=2
	@$(I686) --test fuzzy
	@$(I686) --doc
	@$(I686) --test fuzzy -- --ignored

test-fuzzy: ## random arrays against the standard sort for FUZZ_SECONDS (60); FUZZ_SEED=<seed> replays a case
	@cargo test --release $(FEATURES) --test fuzzy -- --ignored --nocapture

# ---------------------------------------------------------------------------
# Code

build: ## build the library (release)
	@cargo build --release $(FEATURES)

check: ## compile everything (library, tests, benchmarks) without running it
	@cargo check --tests --features multithread_all
	@cargo check $(BENCH_VORA) --features ab --bins --examples

lint: ## clippy on the library, the tests and the trace
	@rustup component add clippy
	@cargo clippy --lib --tests --features "multithread_all v2_trace"
	@cargo clippy $(BENCH_VORA) --features ab --bins --examples

fmt: ## format the code (nightly rustfmt, as the CI checks it)
	@rustup component add rustfmt --toolchain nightly
	@cargo +nightly fmt --all

doc: ## build the documentation and open it
	@cargo doc --no-deps --open $(FEATURES)

clean: ## remove the build files
	@cargo clean

# ---------------------------------------------------------------------------
# Benchmarks (bench-vora/src/bench/bench_cpu.rs): voracious 2.0 against 1.x, std
# and the best rivals of each type. Two files per run in
# resultsbenchs/<cpu>/: a report to read (.txt, also printed) and the
# raw data (.csv, for tools/bench_report.py).

ifeq ($(OS),Windows_NT)
# Avoid the dlltool dependency of getrandom on the x86 windows-gnu
# toolchain (not on Windows on ARM's aarch64 msvc one: no rdrand there).
ifneq ($(findstring x86_64-pc-windows-gnu,$(shell rustc -vV)),)
BENCH_RUSTFLAGS ?= --cfg getrandom_backend="rdrand" -C target-feature=+rdrand
endif
endif
# NATIVE=1: every sort compiled for this CPU (-C target-cpu=native); by
# default the generic build a user of the crate gets.
ifeq ($(NATIVE),1)
BENCH_RUSTFLAGS += -C target-cpu=native
endif

BENCH_RUN = cargo run --release $(BENCH_VORA) --bin bench_cpu
BENCH_SIZES_ALL = 1000,10000,30000,50000,100000,200000,600000,1000000,3000000,10000000
BENCH_SIZES_RECORDS = 500,1000,5000,10000,20000,50000,80000,100000,200000,500000,1000000,2000000,5000000,10000000
# Key types: small arrays, sorted in registers; up to 30M as well (beyond the last cache level of every
# machine); and a power of two, 2^20, where the places that a radix pass writes to may evict each other.
BENCH_SIZES_TYPE = 50,100,200,$(BENCH_SIZES_RECORDS),30000000,1048576
# 8-bit keys: the tiny arrays too (Axelle, 2026-12-12: byte arrays are often
# short; the rank sort serves 32-64 keys).
BENCH_SIZES_TINY = 32,48,64,
# Large arrays: as far as the memory allows (an array, its copy and a buffer
# within half the RAM, BENCH_MEM_MB), one measurement each.
BENCH_SIZES_BIG = 30000000,100000000,300000000,1000000000,2000000000,5000000000,10000000000
BENCH_TYPES_BIG = u32,u64,i64,f32,f64,u128
# Large arrays of the by-type benchmarks: more arrays than 3 measurements give.
BENCH_MIN_SORTS_TYPE = 2000000:8,5000000:5,10000000:5

bench: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench: export BENCH_NAME = bench
bench: export BENCH_PARTS = int,float,wide
bench: export BENCH_SORTS = best
bench: export BENCH_SIZES = $(BENCH_SIZES_ALL)
bench: ## every key type, 1k to 10M keys (several hours)
	@$(BENCH_RUN)

bench-type: export RUSTFLAGS = $(BENCH_RUSTFLAGS) $(PLACE_FLAGS)
bench-type: export BENCH_NAME = bench-type-$(T)$(if $(filter 1,$(NATIVE)),-native)$(PLACE_NAME)
bench-type: export BENCH_FILE = bench-$(CPU_SLUG)-$(T)-$(BUILD_KIND)$(PLACE_NAME)-$(BENCH_STAMP)
bench-type: export BENCH_PARTS = int,float,wide
bench-type: export BENCH_TYPES = $(T)
bench-type: export BENCH_SORTS = best
bench-type: export BENCH_SIZES = $(if $(filter u8 i8,$(T)),$(BENCH_SIZES_TINY))$(BENCH_SIZES_TYPE)
bench-type: export BENCH_MIN_ARRAYS = 1
bench-type: export BENCH_MIN_SORTS = $(BENCH_MIN_SORTS_TYPE)
bench-type: export BENCH_COLD = 1
bench-type: export FRESH = 1
bench-type: export BENCH_REPS = 11
bench-type: ## one key type, 50 to 30M keys, cold, fresh pages (median of 11): make bench-type T=u32 (u8 ... i128, f32, f64, char)
	@test -n "$(T)" || (echo "usage: make bench-type T=u32" && exit 1)
	@$(BENCH_RUN)

# The multithread sort against the crates that sort on several threads (bench-vora/src/bench/
# bench_mt.rs: types, sizes, shapes, rivals), generic build. Every type up to 30 million keys
# first, then all of them further: stopped early, the run leaves whole tables. Started again with
# the same stamp, it goes on where it was: make bench-mt BENCH_STAMP=202612311030.
# A file per type; `u32x2`: the arrays `[u32; 2]`.
BENCH_MT_TYPES = u32 u64 f32 f64 i32 i64 char u32x2 i32x2 f32x2 u64x2 i64x2 f64x2 u32x3 f32x3 u32x4 \
  i32x4 u8x16 u16x8 u64x3 f64x3 i64x4 f64x4 u8x32
BENCH_MT_UP_TO = 30000000 200000000 1000000000 10000000000
bench-mt: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench-mt: export FRESH = 1
bench-mt: ## the multithread sort, 50k to 10G keys as the RAM allows (a day): make bench-mt [T=u32]
	@cargo build --release $(BENCH_VORA) --bin bench_mt --features mt
	@for most in $(BENCH_MT_UP_TO); do for t in $(if $(T),$(T),$(BENCH_MT_TYPES)); do \
	  BENCH_MAX=$$most BENCH_TYPES=$$t BENCH_NAME=bench-mt-$$t \
	  BENCH_FILE=bench-$(CPU_SLUG)-mt-$$t-generic-$(BENCH_STAMP) \
	  cargo run --release $(BENCH_VORA) --bin bench_mt --features mt \
	  || echo "bench-mt $$t up to $$most: stopped"; done; done

# Large arrays with little memory beside them: the time, and the memory held. As bench-mt: goes
# on where it was with the same stamp.
BENCH_LOW_TYPES = u64 u32 f64 f32 u64x2 f64x2 u128
BENCH_LOW_UP_TO = 100000000 1000000000 10000000000
bench-mt-low: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench-mt-low: export FRESH = 1
bench-mt-low: export BENCH_LOW = 1
bench-mt-low: ## large arrays in low memory, their time and their memory: make bench-mt-low [T=u64]
	@cargo build --release $(BENCH_VORA) --bin bench_mt --features mt
	@for most in $(BENCH_LOW_UP_TO); do for t in $(if $(T),$(T),$(BENCH_LOW_TYPES)); do \
	  BENCH_MAX=$$most BENCH_TYPES=$$t BENCH_NAME=bench-mt-low-$$t \
	  BENCH_FILE=bench-$(CPU_SLUG)-mt-low-$$t-generic-$(BENCH_STAMP) \
	  cargo run --release $(BENCH_VORA) --bin bench_mt --features mt \
	  || echo "bench-mt-low $$t up to $$most: stopped"; done; done

# The bench of one type over several code placements of the same source
# (PLACEMENTS="align:units ...", as abench-align): one build and one file
# per placement (bench-<cpu>-<T>-<generic|native>-place-<align>-<units>-...); the
# placement alone moves some cells by 5-35 %, tools/bench_placements.py
# gives each cell's range and counts only what holds in every placement.
bench-type-placed: ## bench-type over PLACEMENTS (6 builds by default): make bench-type-placed T=u16 [NATIVE=1]
	@test -n "$(T)" || (echo "usage: make bench-type-placed T=u16" && exit 1)
	@for p in $(PLACEMENTS); do a=$${p%%:*}; u=$${p##*:}; 	  CARGO_TARGET_DIR=target/place-$$a-$$u CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$$u 	  $(MAKE) --no-print-directory bench-type T=$(T) NATIVE=$(NATIVE) 	    PLACE_FLAGS="-C llvm-args=-align-loops=$$a" PLACE_NAME="-place-$$a-$$u" || exit 1; 	done

# Simulated u16 bench (bench-vora/examples/ab_u16.rs, cold, median of 11): a few minutes
# instead of the test binary's build; v2 against std, turbosort and blazing,
# written to bench_work/<host>/abench-cold-u16-<host>-<UTC date>.csv for
# the bench viewer. Not the official bench (published numbers: bench-type).
ABENCH_SIZES = 500,1000,5000,10000,20000,50000,80000,100000,200000,500000,1000000,2000000,5000000,10000000,30000000
ABENCH_HOST := $(shell hostname)
ifeq ($(OS),Windows_NT)
ABENCH_CPU := $(shell powershell -NoProfile -Command "(Get-CimInstance Win32_Processor).Name")
else ifeq ($(shell uname),Darwin)
ABENCH_CPU := $(shell sysctl -n machdep.cpu.brand_string)
else
ABENCH_CPU := $(shell grep -m1 'model name' /proc/cpuinfo | cut -d: -f2 | sed 's/^ //')
endif

# Bench file names: bench-<cpu>-<type>-<generic|native>-<YYYYMMDDHHMM>
# (local time), <cpu> the processor's name in lower case, words joined by
# dashes (intel-core-ultra-9-185h), in resultsbenchs/<cpu>/.
CPU_SLUG := $(shell echo "$(ABENCH_CPU)" | sed -e 's/[(][A-Za-z]*[)]//g' -e 's/ CPU//; s/ Processor//; s/@.*//' | tr 'A-Z' 'a-z' | sed -e 's/[^a-z0-9]\{1,\}/-/g' -e 's/^-//; s/-$$//')
BUILD_KIND = $(if $(filter 1,$(NATIVE)),native,generic)
BENCH_STAMP := $(shell date +%Y%m%d%H%M)

abench-u16: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
abench-u16: ## simulated u16 bench, cold, a few minutes (for the bench viewer)
	@mkdir -p bench_work/$(ABENCH_HOST)
	COLD=1 TOTAL=12000000 REPS=11 CPU="$(ABENCH_CPU) (ab_u16 example, cold)" 	  CSV=bench_work/$(ABENCH_HOST)/abench-cold-u16-$(ABENCH_HOST)-$$(date -u +%Y-%m-%d-%H%M).csv 	  SORTS="v2,std,turbosort" DOM_SIZES=$(ABENCH_SIZES) 	  cargo run --release --example ab_u16 $(BENCH_VORA) --features ab

# The 16-bit family (u16 and i16): the full bench of each type (bench-type,
# cold), generic build then native build (-C target-cpu=native), each in its
# own files (bench-<cpu>-u16-generic-..., bench-<cpu>-u16-native-...); two builds of
# the test binary (several minutes each).
bench-16: ## u16 and i16, generic then native: 4 bench-type runs (long; one file each)
	@$(MAKE) --no-print-directory bench-type T=u16 NATIVE=0
	@$(MAKE) --no-print-directory bench-type T=i16 NATIVE=0
	@$(MAKE) --no-print-directory bench-type T=u16 NATIVE=1
	@$(MAKE) --no-print-directory bench-type T=i16 NATIVE=1

# A borrowed machine for one hour at most: u16 and i16 up to 10M keys (no
# 30M), median of 7, one build (generic, or native with the -native target);
# ~30-40 min with the build on an Apple M3 Pro.
BENCH16_SHORT = BENCH_SIZES=$(BENCH_SIZES_RECORDS) BENCH_REPS=7 PLACE_NAME=-short
bench-16-short: ## u16 and i16 up to 10M, median of 7, generic build (< 1 h; borrowed machines)
	@$(MAKE) --no-print-directory bench-type T=u16 NATIVE=0 $(BENCH16_SHORT)
	@$(MAKE) --no-print-directory bench-type T=i16 NATIVE=0 $(BENCH16_SHORT)
	@echo "done: send the bench-type-u16-short-* and bench-type-i16-short-* files (.csv and .txt)"

bench-16-short-native: ## bench-16-short with -C target-cpu=native (< 1 h; borrowed machines)
	@$(MAKE) --no-print-directory bench-type T=u16 NATIVE=1 $(BENCH16_SHORT)
	@$(MAKE) --no-print-directory bench-type T=i16 NATIVE=1 $(BENCH16_SHORT)
	@echo "done: send the bench-type-u16-native-short-* and bench-type-i16-native-short-* files (.csv and .txt)"

# Simulated i16 bench (bench-vora/examples/ab_i16.rs, cold, median of 11): the generic
# chain against std, turbosort and blazing, written to
# bench_work/<host>/abench-cold-i16-<host>-<UTC date>.csv for the viewer.
abench-i16: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
abench-i16: ## simulated i16 bench, cold, ~15 min (for the bench viewer)
	@mkdir -p bench_work/$(ABENCH_HOST)
	CHECK=1 COLD=1 TOTAL=12000000 REPS=11 CPU="$(ABENCH_CPU) (ab_i16 example, cold)" 	  CSV=bench_work/$(ABENCH_HOST)/abench-cold-i16-$(ABENCH_HOST)-$$(date -u +%Y-%m-%d-%H%M).csv 	  SORTS=gen,std,turbo DOM_SIZES=$(ABENCH_SIZES) cargo run --release --example ab_i16 $(BENCH_VORA) --features ab

# A/B of our own variants over several code placements of the same source
# (loops aligned on 16, 32 or 64 bytes, 1 or 16 codegen units): the
# placement alone moves some cells by 5-35 % (Haswell's uop cache, Zen 2),
# so a variant counts only where it wins in every placement
# (tools/ab_align.py). EX=ab_u16 or ab_i16; SORTS (the library against an A/B
# copy of its chain, regenerated for the trial: none is kept once a trial is
# decided) and DOM_SIZES as for the example; PLACEMENTS="align:units ...". Cold, median of 11 each.
EX ?= ab_u16
PLACEMENTS ?= 16:16 32:16 64:16 16:1 32:1 64:1
abench-align: ## A/B over 6 code placements (EX, SORTS=v2,<copy or variant>, DOM_SIZES): wins must hold in all
	@mkdir -p bench_work/$(ABENCH_HOST)
	@for p in $(PLACEMENTS); do a=$${p%%:*}; u=$${p##*:}; 	  CARGO_TARGET_DIR=target/place-$$a-$$u CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$$u 	  RUSTFLAGS="$(BENCH_RUSTFLAGS) -C llvm-args=-align-loops=$$a" 	    cargo build -q --release --example $(EX) $(BENCH_VORA) --features ab || exit 1; 	  COLD=1 TOTAL=12000000 REPS=11 ./target/place-$$a-$$u/release/examples/$(EX) 	    > bench_work/$(ABENCH_HOST)/abench-place-$$a-$$u.txt || exit 1; 	done
	python3 tools/ab_align.py $(foreach p,$(PLACEMENTS),bench_work/$(ABENCH_HOST)/abench-place-$(subst :,-,$(p)).txt)

ABENCH32_SIZES ?= 500,1000,5000,10000,20000,50000,100000,200000,500000,1000000
abench-32: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
abench-32: ## cold A/B (fresh pages for every buffer) of the 32-bit chain against std, blazing, turbosort, glidesort (u32, i32; viewer CSV in bench_work/<host>/; NATIVE=1)
	@mkdir -p bench_work/$(ABENCH_HOST)
	cargo build -q --release --example ab_u32 $(BENCH_VORA) --features ab
	@d=$$(date +%Y%m%d%H%M); for t in u32 i32; do 	  FRESH=1 COLD=1 TOTAL=12000000 REPS=7 T=$$t CPU="$(ABENCH_CPU) (ab_u32 example, cold, fresh pages$(if $(filter 1,$(NATIVE)), native))" 	  CSV=bench_work/$(ABENCH_HOST)/abench-$(CPU_SLUG)-$$t-$(BUILD_KIND)-$$d.csv 	  DOM_SIZES=$(ABENCH32_SIZES) SORTS=v2,std,blz,turbo,glide 	  ./bench-vora/target/release/examples/ab_u32 > bench_work/$(ABENCH_HOST)/abench-cold-$$t.txt || exit 1; done

# The A/B examples pinned to one core on Windows (AFFINITY, a mask: 1 = the
# first logical CPU, a P-core on the Core Ultra): the thread moving between
# P- and E-cores made identical code vary 0.4-2x there.
AFFINITY ?= 1
ifeq ($(OS),Windows_NT)
AB_U32 = cmd //c "start /wait /b /affinity $(AFFINITY) bench-vora\\target\\release\\examples\\ab_u32.exe"
else
AB_U32 = ./bench-vora/target/release/examples/ab_u32
endif

abench-oracle: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
abench-oracle: ## cold oracle of the 32-bit engines: the chain, the LSD, the DLSD and the rollercoaster alone, against blazing, turbosort, glidesort (u32, i32; NATIVE=1)
	@mkdir -p bench_work/$(ABENCH_HOST)
	cargo build -q --release --example ab_u32 $(BENCH_VORA) --features ab
	@d=$$(date +%Y%m%d%H%M); for t in u32 i32; do 	  CHECK=1 FRESH=1 COLD=1 TOTAL=8000000 REPS=7 T=$$t CPU="$(ABENCH_CPU) (ab_u32 oracle, cold, fresh pages$(if $(filter 1,$(NATIVE)), native))" 	  CSV=bench_work/$(ABENCH_HOST)/oracle-$(CPU_SLUG)-$$t-$(BUILD_KIND)-$$d.csv 	  DOM_SIZES=1000,5000,20000,100000,200000,1000000 SORTS=v2,lsd,dlsd,roller,blz,turbo,glide 	  $(AB_U32) > bench_work/$(ABENCH_HOST)/oracle-$$t-$(BUILD_KIND).txt || exit 1; done

# Measurements of the reduced-buffer paper (bench-vora/examples/reduced_buffer.rs, idea of
# Axelle Piot): 8 builds (LLVM auto-vectorisation on / off x 4 code placements),
# cold and warm, plain and tuned kernels, 4 KiB aliasing managed and raw, sizes
# on and off the powers of two (tools/paper_reduced_buffer.sh). Several hours:
# idle machine, plugged in, best-performance mode. Results in
# bench_work/paper-reduced-buffer/<cpu>-<date>/: send the whole folder.
PAPER_RB_DIR = bench_work/paper-reduced-buffer/$(CPU_SLUG)-$(BENCH_STAMP)
paper-reduced-buffer: ## reduced-buffer paper measurements (8 builds, several hours; send bench_work/paper-reduced-buffer/<cpu>-<date>/)
ifeq ($(OS),Windows_NT)
	PIN=$(PIN_CPU) EXTRA_RUSTFLAGS='$(BENCH_RUSTFLAGS)' bash tools/paper_reduced_buffer.sh $(PAPER_RB_DIR) cargo "" .exe
else ifeq ($(shell uname),Darwin)
	bash tools/paper_reduced_buffer.sh $(PAPER_RB_DIR) cargo
else
	bash tools/paper_reduced_buffer.sh $(PAPER_RB_DIR) cargo "taskset -c 2"
endif
# Windows: the logical cpu the paper runs are pinned to (0: a P-core on the Core Ultra).
PIN_CPU ?= 0

gros-intel-oracle: ## the Core Ultra: abench-oracle generic then native (~1 h 30)
	@$(MAKE) --no-print-directory abench-oracle
	@$(MAKE) --no-print-directory abench-oracle NATIVE=1
	@echo "done: send bench_work/$(ABENCH_HOST)/oracle-*.csv"

gros-intel: ## the Core Ultra's night (~7 h): bench-16 (u16, i16, generic then native), then abench-32 generic and native
	@$(MAKE) --no-print-directory bench-16
	@$(MAKE) --no-print-directory abench-32
	@$(MAKE) --no-print-directory abench-32 NATIVE=1
	@echo "done: send resultsbenchs/$(CPU_SLUG)/bench-*.csv and .txt, bench_work/$(ABENCH_HOST)/abench-*.csv"

bench-night32: ## u32, i32, char, bool: 4 bench-type runs, generic build (one file each; ~4-6 h)
	@$(MAKE) --no-print-directory bench-type T=u32 NATIVE=0
	@$(MAKE) --no-print-directory bench-type T=i32 NATIVE=0
	@$(MAKE) --no-print-directory bench-type T=char NATIVE=0
	@$(MAKE) --no-print-directory bench-type T=bool NATIVE=0
	@echo "done: send resultsbenchs/$(CPU_SLUG)/bench-*-u32-*, -i32-*, -char-*, -bool-* (.csv and .txt)"

bench-records: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench-records: export BENCH_NAME = bench-records$(if $(T),-$(T))
bench-records: export BENCH_PARTS = records
bench-records: export BENCH_TYPES = $(T)
bench-records: export BENCH_SORTS = best
bench-records: export BENCH_SIZES = $(BENCH_SIZES_RECORDS)
bench-records: export BENCH_MIN_ARRAYS = 1
bench-records: export BENCH_MIN_SORTS = $(BENCH_MIN_SORTS_TYPE)
bench-records: ## structs sorted by key, 500 to 10M (T=u64: keys of one type)
	@$(BENCH_RUN)

bench-big: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench-big: export BENCH_NAME = bench-big
bench-big: export BENCH_PARTS = int,float,wide
bench-big: export BENCH_TYPES = $(BENCH_TYPES_BIG)
bench-big: export BENCH_SORTS = best
bench-big: export BENCH_SIZES = $(BENCH_SIZES_BIG)
bench-big: export BENCH_MAX = 10000000000
bench-big: export BENCH_MIN_ARRAYS = 1
bench-big: export BENCH_REPS = 1
bench-big: ## main key types, 30M keys up to what the RAM holds (hours)
	@$(BENCH_RUN)

bench-big-type: export RUSTFLAGS = $(BENCH_RUSTFLAGS)
bench-big-type: export BENCH_NAME = bench-big-type-$(T)
bench-big-type: export BENCH_PARTS = int,float,wide
bench-big-type: export BENCH_TYPES = $(T)
bench-big-type: export BENCH_SORTS = best
bench-big-type: export BENCH_SIZES = $(BENCH_SIZES_BIG)
bench-big-type: export BENCH_MAX = 10000000000
bench-big-type: export BENCH_MIN_ARRAYS = 1
bench-big-type: export BENCH_REPS = 1
bench-big-type: ## one key type, 30M keys up to what the RAM holds: make bench-big-type T=u64
	@test -n "$(T)" || (echo "usage: make bench-big-type T=u64" && exit 1)
	@$(BENCH_RUN)

# ---------------------------------------------------------------------------
# Development: a change goes trace-ab (which cells it moves) -> sentinel
# (time those cells and controls) -> tests -> trace-write (see CONTRIBUTING.md).

TRACE_RUN = cargo test --release --lib --features "multithread_all v2_trace" tests::tools::trace -- --ignored --nocapture --test-threads=1

trace: ## decision trace against the reference of this CPU (no timing; TRACE_MAX=10M: faster)
	@$(TRACE_RUN)

trace-ab: export TRACE_AB = 1
trace-ab: ## cells moved by the rule under test (src/dev/ab.rs), listed in traces/moved.txt
	@$(TRACE_RUN)

trace-write: export TRACE_WRITE = 1
trace-write: ## write the reference trace of this CPU (new machine, or after cells moved)
	@$(TRACE_RUN)
	@git status --short --untracked-files=all traces

sentinel: export RUSTFLAGS = $(BENCH_RUSTFLAGS) -C target-cpu=native
sentinel: ## rule under test off / on, on the moved cells and controls (minutes)
	@cargo test --release --lib $(FEATURES) tests::tools::sentinel -- --ignored --nocapture --test-threads=1

reach: ## instructions per cell, REACH_OLD (default dev) against the working tree (no timing; Linux x86-64 / ARM64 only: Ryzen, Haswell)
	@bash tools/reach/reach.sh

help:
	@grep -E '^[a-zA-Z_-]+:.*?## .*$$' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "\033[36m%-16s\033[0m %s\n", $$1, $$2}'

.DEFAULT_GOAL := help
.PHONY: test test-scalar test-i686 test-small-stack test-miri test-miri-avx2 test-miri-be test-fuzzy kani build check lint fmt doc clean bench bench-type bench-records bench-big bench-big-type trace trace-ab trace-write sentinel reach help
