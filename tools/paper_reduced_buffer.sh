#!/bin/bash
# Measurement campaign of the reduced-buffer paper (bench-vora/examples/reduced_buffer.rs).
#
# 8 builds: LLVM auto-vectorisation on / off x loop alignment 16 / 32 bytes x
# codegen units 1 / 16 (code placement moves timings by 5-35 %: a result counts
# only if it holds in every build). Each build runs, cold (FRESH=1: new pages
# for every buffer) and warm (one buffer reused):
#   - plain kernels: char (21 bits, u16 buffer), u16 (u8 buffer), u32n (24-bit
#     range, u16 buffer), u64n (40-bit range, 4 passes, u32 buffers), u32p / u64p
#     (full range, 8-bit digits, intermediates packed on 3 / 7 bytes), u32_4x8
#     (control: nothing shrinks);
#   - tuned kernels (4 counter lanes, unrolled by 4): chart, u16t, u32nt;
#   - char with the buffer placed by the allocator (ALIAS=0) to show 4 KiB
#     aliasing, and the first-digit sweep LB 8..13 (cold).
# Sizes on and off the powers of two (16 384 to 16 777 216).
#
# Usage: tools/paper_reduced_buffer.sh OUTDIR [CARGO] [RUNPREFIX] [EXE_SUFFIX]
#   OUTDIR:    where the result files go (created)
#   CARGO:     cargo command (default: cargo)
#   RUNPREFIX: command prefix to pin the program (Linux: "taskset -c 2")
#   EXE_SUFFIX: ".exe" on Windows
# PIN=<cpu> in the environment pins the thread on Windows (cpu 0: a P-core on
# the Core Ultra). RB_FN_ALIGN=1 on Windows on ARM (function alignment instead
# of loop alignment, which LLVM rejects there). Run on an idle machine,
# plugged in, best-performance mode.
set -u
O=$1; CARGO=${2:-cargo}; P=${3:-}; X=${4:-}
REPS=${REPS:-11}; TOTAL=${TOTAL:-16000000}
# RB_PHASE=build: the 8 builds only; run: the runs only (built before; on a
# machine short of memory, build first with nothing else running).
PHASE=${RB_PHASE:-all}
mkdir -p "$O"; rm -f "$O/campaign.done"
{
  echo "date: $(date)"
  echo "rustc: $(rustc -V)"
  uname -a 2>/dev/null
} > "$O/info.txt"
for vec in vec novec; do
  for pl in 16:1 32:1 16:16 32:16; do
    a=${pl%%:*}; u=${pl##*:}
    name=$vec-align$a-cgu$u
    T=target/paper-rb-$name
    if [ -n "${RB_FN_ALIGN:-}" ]; then
      # Windows on ARM: LLVM fails on -align-loops there (SEH unwind info);
      # the placement moves by function alignment instead (16: default,
      # 32 -> 64 bytes).
      fa=""; [ $a = 32 ] && fa="-C llvm-args=-align-all-functions=6"
      flags="${EXTRA_RUSTFLAGS:-} $fa"
    else
      flags="${EXTRA_RUSTFLAGS:-} -C llvm-args=-align-loops=$a"
    fi
    [ $vec = novec ] && flags="$flags -C llvm-args=-vectorize-loops=false -C llvm-args=-vectorize-slp=false"
    if [ "$PHASE" != run ] && ! CARGO_TARGET_DIR=$T CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$u \
        RUSTFLAGS="$flags" $CARGO build -q --release --manifest-path bench-vora/Cargo.toml --example reduced_buffer \
        > "$O/build-$name.log" 2>&1; then
      echo "build failed: $name" > "$O/campaign.done"; exit 1
    fi
    [ "$PHASE" = build ] && continue
    B=$T/release/examples/reduced_buffer$X
    {
      echo "# BUILD=$name RUSTFLAGS=$flags CGU=$u"
      for k in char u16 u32n u64n u32_4x8 u32p u64p u16t u32nt; do
        FRESH=1 KIND=$k MODE=cold REPS=$REPS TOTAL=$TOTAL $P $B
        FRESH= KIND=$k MODE=warm REPS=$REPS TOTAL=$TOTAL $P $B
      done
      FRESH=1 TUNED=1 KIND=char MODE=cold REPS=$REPS TOTAL=$TOTAL $P $B | sed 's/# KIND=char/# KIND=chart/'
      FRESH= TUNED=1 KIND=char MODE=warm REPS=$REPS TOTAL=$TOTAL $P $B | sed 's/# KIND=char/# KIND=chart/'
      FRESH=1 ALIAS=0 KIND=char MODE=cold REPS=$REPS TOTAL=$TOTAL $P $B | sed 's/# KIND=char/# KIND=char_raw/'
      FRESH= ALIAS=0 KIND=char MODE=warm REPS=$REPS TOTAL=$TOTAL $P $B | sed 's/# KIND=char/# KIND=char_raw/'
      for lb in 8 9 10 11 12 13; do
        FRESH=1 LB=$lb KIND=char MODE=cold SIZES=65536,1000000,16777216 REPS=$REPS TOTAL=$TOTAL $P $B \
          | sed "s/# KIND=char/# KIND=char_lb$lb/"
      done
    } > "$O/$name.txt" 2>&1
    echo "done $name $(date +%H:%M)" >> "$O/progress.txt"
  done
done
[ "$PHASE" = build ] && { echo "builds done"; exit 0; }
echo ok > "$O/campaign.done"
echo "Results in $O (send the whole folder)."
