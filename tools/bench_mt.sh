#!/bin/bash
# The multithread sort against others on 1 and 2 billion random u32 and u64, as many threads as
# cores, three sorts each: tools/bench_mt.sh <file of the results>
# Each result is checked (order and sum of the keys) outside the timer. The array is made in
# place; a sort whose memory does not fit in this machine's is left out.
# SIZES (1G,2G), TYPES (u32,u64); RIVALS=0: without the C++ sorts (tools/rivals_mt.sh).
set -u
out=$1
mkdir -p "$(dirname "$out")" || exit 1
giant=./bench-vora/target/release/examples/garg_giant

case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*)
    ask() { powershell -NoProfile -Command "$1" | tr -d '\r'; }
    cores=$(ask '(Get-CimInstance Win32_Processor).NumberOfCores')
    memory=$(ask '[int]((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)')
    about() {
        ask '(Get-CimInstance Win32_Processor).Name; (Get-CimInstance Win32_OperatingSystem).Caption
            Get-CimInstance Win32_PhysicalMemory | ForEach-Object {
                "memory: $($_.Capacity / 1GB) GiB at $($_.ConfiguredClockSpeed) MT/s" }'
    }
    ;;
Darwin)
    cores=$(sysctl -n hw.physicalcpu)
    memory=$(($(sysctl -n hw.memsize) >> 30))
    about() { sysctl -n machdep.cpu.brand_string; echo "macOS $(sw_vers -productVersion)"; }
    caffeinate -i -w $$ & # no sleep while the bench runs
    ;;
*)
    cores=$(lscpu -p=CORE,SOCKET | grep -v '^#' | sort -u | wc -l)
    memory=$(awk '/^MemTotal/ { print int($2 / 1048576) }' /proc/meminfo)
    about() { lscpu | grep "Model name"; uname -sr; }
    ;;
esac

# measure <type> <size in G> <sort> <its memory over the array's, in tenths> [library]
measure() {
    local bytes=$((${1#u} / 8))
    # 5 GiB for the system and what is open.
    if [ $(($2 * bytes * $4 / 10 + 5)) -gt "$memory" ]; then
        echo "$1 $2G $3 left out: not enough memory" | tee -a "$out"
        return
    fi
    if [ $# = 5 ]; then export SORTS= LIBS="$3=$5"; else export SORTS=$3 LIBS=; fi
    T=$1 N=$2G THREADS=$cores REPS=3 "$giant" 2>> "$out" | tee -a "$out"
    [ "${PIPESTATUS[0]}" = 0 ] || echo "$1 $2G $3 FAILED" | tee -a "$out"
}

if [ "${RIVALS:-1}" = 1 ]; then
    bash tools/rivals_mt.sh || exit 1
else
    rm -rf bench_work/rivals_mt/lib
fi
{ about; echo "$cores cores, $memory GiB; $(rustc --version); $(git rev-parse --short HEAD)"; } | tee "$out"
echo "building ours (a few minutes); close the other applications meanwhile..."
cargo build --release --manifest-path bench-vora/Cargo.toml --example garg_giant \
    --features "ab mt" 2> "$out.build" || { tail -20 "$out.build"; exit 1; }
rm -f "$out.build"

rivals=bench_work/rivals_mt/lib
# What these libraries read: their number of threads, and the libraries they need.
export OMP_NUM_THREADS=$cores PARLAY_NUM_THREADS=$cores PATH="$PATH:/c/Program Files/LLVM/bin"
for size in $(echo "${SIZES:-1G,2G}" | tr -d G | tr , ' '); do
    for type in $(echo "${TYPES:-u32,u64}" | tr , ' '); do
        measure $type "$size" auto 11
        measure $type "$size" low 11
        for library in "$rivals"/*_*.*; do # <sort>_<tenths of memory>.<dll, so or dylib>
            case $library in *.dll | *.so | *.dylib) ;; *) continue ;; esac
            name=$(basename "${library%.*}")
            measure $type "$size" "${name%_*}" "${name##*_}" "$library"
        done
        measure $type "$size" v1 11
        measure $type "$size" rdst 21
        measure $type "$size" rayon 11
    done
done
echo "done: send $out"
