# Running the reduced-buffer measurements

Measurements for a paper on the *reduced buffer* (an idea of Axelle Piot): in an
out-of-place LSD radix sort, each intermediate array stores keys without the
digit of the pass that wrote it, in a narrower type; the next pass reads its
source bucket by bucket and puts the digit back. The program
(`examples/reduced_buffer.rs`) times the same sort with a full-width and a
reduced buffer.

## Requirements

- Rust (stable), `git`, `make`, `bash`.
- An idle machine, plugged in, in its best-performance power mode, other
  applications closed. The campaign takes several hours.

## Run

```sh
git clone https://github.com/lakwet/voracious_sort.git
cd voracious_sort
git checkout paper_reduced_buffer
make paper-reduced-buffer
```

The results land in `bench_work/paper-reduced-buffer/<cpu>-<date>/`. Please
send that whole folder (text files only, a few hundred KB). It contains the
processor name, the Rust version and the OS (`info.txt`), nothing else about
the machine.

## What it measures

- 8 builds: LLVM auto-vectorisation on / off, times 4 code placements (loop
  alignment 16 / 32 bytes, 1 / 16 codegen units). A difference counts only if
  it holds in every build.
- Cold runs (a new buffer with fresh pages for every sort, as an isolated
  call) and warm runs (one buffer reused).
- Plain and tuned kernels (4 counter lanes, unrolled by 4).
- 21-bit keys (Unicode code points), 16-bit keys, 32-bit keys of a 24-bit
  range, 64-bit keys of a 40-bit range, full-range 32-bit and 64-bit keys
  with 8-bit digits and intermediates packed on 3 and 7 bytes, and a 32-bit
  control where nothing shrinks.
- 4 KiB aliasing managed (the buffer placed half a page plus a cache line away
  from the keys) and raw (where the allocator puts it).
- Sizes on and off the powers of two, from 16 384 to 16 777 216 keys.

On macOS the thread cannot be pinned; on Linux it runs on cpu 2 (`taskset`);
on Windows on cpu 0 (`PIN_CPU=n make paper-reduced-buffer` to change it; on a
hybrid Intel, cpu 0 is a performance core).

## Summary

```sh
python3 tools/paper_rb_report.py bench_work/paper-reduced-buffer/<cpu>-<date>
```
