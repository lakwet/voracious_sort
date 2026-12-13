#!/bin/bash
# 8-bit counting test: u16 vs u32 counters, sign of i8 on the table (columns v2, v2eq1536, v2eq2048,
# v2eq2560), against blazing and std; cold, fresh pages, 5 repetitions; pinned to the first core.
set -e
cd "$(dirname "$0")/../../bench-vora"
OUT=../zen8-result.txt
{ echo "== cpu"; (lscpu 2>/dev/null | grep -E "Model name|Vendor|Family" || sysctl -n machdep.cpu.brand_string); uname -a; } > $OUT
cargo build -q --release --example ab_u32 --features ab
B=target/release/examples/ab_u32
M=v2,v2eq1536,v2eq2048,v2eq2560
PIN=""; command -v taskset > /dev/null && PIN="taskset -c 0"
for t in u8 i8; do
  T=$t CHECK=1 TOTAL=200000 REPS=1 SORTS=$M DOM_SIZES=33,1000,65535,65536 $B >> $OUT 2>&1
  echo "== $t" >> $OUT
  COLD=1 FRESH=1 REPS=5 T=$t SORTS=$M,blz,std DOM_SIZES=500,1000,5000,10000,20000,50000,65535,80000,100000,1000000 $PIN $B >> $OUT 2>&1
done
echo "done: $(cd .. && pwd)/zen8-result.txt"
