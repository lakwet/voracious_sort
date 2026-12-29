#!/bin/bash
# The C++ multithread sorts that `make bench-mt` measures, as libraries in bench_work/rivals_mt/:
# their sources are taken from their authors' repositories, at a fixed commit, and compiled
# here for this CPU, behind the C interface of bench-vora/rivals_mt/. Nothing is installed but
# LLVM on Windows, once the person agrees.
# Needs git and clang (macOS: Apple's command line tools; Windows: LLVM; else g++ does too).
set -u
root=$PWD/bench_work/rivals_mt src=$PWD/bench_work/rivals_mt/src lib=$PWD/bench_work/rivals_mt/lib
bridge=$PWD/bench-vora/rivals_mt
mkdir -p "$src" "$lib"

# Windows: LLVM installed if the person agrees (its licence and Windows' own question are theirs).
install_llvm() {
    echo "The C++ sorts need the LLVM compiler, which is not on this machine."
    read -r -p "Install it now with winget (about 3 GB)? [y/N] " answer
    [ "$answer" = y ] || { echo "then: make bench-mt RIVALS=0 (without these sorts)"; exit 1; }
    winget install --exact --id LLVM.LLVM || exit 1
    hash -r
}

ending=so flags="-fPIC -pthread" atomic=-latomic openmp=-fopenmp
case "$(uname -s)" in
MINGW* | MSYS* | CYGWIN*)
    PATH="/c/Program Files/LLVM/bin:$PATH"
    # IPS4o has its multithread sort when this is defined, as -pthread does elsewhere.
    ending=dll flags=-D_REENTRANT atomic=
    command -v clang++ > /dev/null || install_llvm
    ;;
Darwin) ending=dylib atomic= openmp= ;;
esac
cxx=${CXX:-$(command -v clang++ || command -v g++)}
if [ -z "$cxx" ]; then
    echo "No C++ compiler found; without the C++ sorts: make bench-mt RIVALS=0"
    exit 1
fi
x86=$("$cxx" -dumpmachine | grep -c '^x86_64')
[ "$x86" = 1 ] && flags="$flags -mcx16"
# An error of recent clangs on IPS2Ra's sources.
"$cxx" --version | grep -q clang && flags="$flags -Wno-missing-template-arg-list-after-template-kw"

# source_of <folder> <repository> <commit or tag>
source_of() {
    [ -d "$src/$1" ] && return
    echo "taking $2"
    { git init -q "$src/$1.part" && git -C "$src/$1.part" fetch -q --depth 1 "$2" "$3" &&
        git -C "$src/$1.part" -c core.autocrlf=false checkout -q FETCH_HEAD &&
        mv "$src/$1.part" "$src/$1"; } || { rm -rf "$src/$1.part"; echo "not taken: $2"; exit 1; }
}

# build <name_memory, in tenths of the array> <arguments of the compiler>
build() {
    local out="$lib/$1.$ending" log="$root/$1.log"
    [ -f "$out" ] && return
    echo "building ${1%_*}"
    shift
    # shellcheck disable=SC2086
    "$cxx" -O3 -DNDEBUG -shared -march=native -std=c++20 $flags -I"$bridge/shim" "$@" $atomic \
        -o "$out" > "$log" 2>&1 || { rm -f "$out"; echo "  left out, does not build here: $log"; }
}

source_of ips4o https://github.com/ips4o/ips4o.git 1ceaeda624fb098b0be499a26412af1654cdc8e6
source_of ips2ra https://github.com/ips4o/ips2ra.git dc3ddd51b9abaeb5bf97e8f41a4340c9d83929d6
source_of DovetailSort https://github.com/ucrparlay/DovetailSort.git \
    f4630a264679143dfc909cd9612ffa39b27bb76e
source_of highway https://github.com/google/highway.git 1.4.0
[ "$x86" = 0 ] ||
    source_of x86-simd-sort https://github.com/numpy/x86-simd-sort.git v8.0

# IPS4o whose base case is vqsort (the vqsort paper's hybrid): a copy, one call changed.
if [ ! -d "$src/ips4o_vq" ]; then
    cp -r "$src/ips4o" "$src/ips4o_vq"
    base="$src/ips4o_vq/include/ips4o/base_case.hpp"
    call='detail::insertionSort(std::move(begin), std::move(end), std::forward<Comp>(comp));'
    vq='(void)comp; hwy::VQSort(\&*begin, static_cast<size_t>(end - begin), hwy::SortAscending());'
    grep -qF "$call" "$base" || { echo "ips4o: base case not found"; exit 1; }
    { echo '#include "hwy/contrib/sort/vqsort.h"'; sed "s/$call/$vq/" "$base"; } > "$base.new"
    mv "$base.new" "$base"
fi

ips() { build "$1" -DIPS -I"$src/ips4o/include" -I"$src/ips2ra/include" "$bridge/bridge.cpp"; }
ips ips4o_11
ips ips2ra_11
build dtsort_21 -I"$src/DovetailSort/include" "$bridge/bridge.cpp"
hwy="$src/highway/hwy"
build ipsvq_11 -I"$src/ips4o_vq/include" -I"$src/highway" "$bridge/bridge_ipsvq.cpp" \
    "$hwy"/contrib/sort/vqsort.cc "$hwy"/contrib/sort/vqsort_*.cc \
    "$hwy"/{abort,aligned_allocator,per_target,print,targets,timer}.cc
[ "$x86" = 0 ] ||
    build xssmt_11 $openmp -DXSS_USE_OPENMP -I"$src/x86-simd-sort/src" "$bridge/bridge_xss.cpp"
