#!/bin/bash
# make reach [REACH_OLD=<git rev>] [REACH_TYPES=u32,i32]: the user-space instructions of every cell
# (type, size, shape) sorted by the library at REACH_OLD (default: dev) and by the working tree, then
# the cells whose count moved by more than REACH_TOL (default 0.001 = 0.1 %): the reach of a change,
# without timing. Linux only, x86-64 or ARM64 (perf_event_open; kernel.perf_event_paranoid <= 2):
# the Ryzen and the Haswell, not the Surface (Windows) or the M2 (macOS). See tools/reach/src/main.rs.
# Without the git repository (sources from a tar): REACH_OLD_DIR=<extracted old tree>.
set -e
OLD=${REACH_OLD:-dev}
TOL=${REACH_TOL:-0.001}
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
T=${REACH_DIR:-/tmp/reach}
rm -rf "$T" && mkdir -p "$T/old"
# The old library: REACH_OLD_DIR (an extracted tree, for machines without the git repository), else
# REACH_OLD from git.
if [ -n "$REACH_OLD_DIR" ]; then
  cp -r "$REACH_OLD_DIR/." "$T/old/"
  OLD=$REACH_OLD_DIR
else
  git -C "$ROOT" archive "$OLD" | tar -xm -C "$T/old"
fi
for side in old new; do
  lib=$([ $side = old ] && echo "$T/old" || echo "$ROOT")
  d="$T/tool_$side"
  mkdir -p "$d/src"
  cp "$ROOT/tools/reach/src/main.rs" "$d/src/"
  cat > "$d/Cargo.toml" <<TOML
[package]
name = "reach"
version = "0.1.0"
edition = "2021"
publish = false

[dependencies]
voracious_radix_sort = { path = "$lib" }

[profile.release]
codegen-units = 1

[workspace]
TOML
  cargo build -q --release --manifest-path "$d/Cargo.toml"
  "$d/target/release/reach" > "$T/$side.txt"
done
python3 - "$T/old.txt" "$T/new.txt" "$TOL" "$OLD" <<'PY'
import sys, collections
def load(p):
    return {tuple(l.split()[:3]): int(l.split()[3]) for l in open(p) if l.strip()}
old, new, tol, rev = load(sys.argv[1]), load(sys.argv[2]), float(sys.argv[3]), sys.argv[4]
moved = [(k, old[k], new[k]) for k in old if k in new and abs(new[k] / max(old[k], 1) - 1) > tol]
per = collections.Counter(k[0] for k, _, _ in moved)
total = collections.Counter(k[0] for k in old)
print(f"reach: {len(moved)} of {len(old)} cells moved against {rev} (tolerance {tol:.1%})")
for t in total:
    print(f"  {t:5s} {per[t]:4d} / {total[t]}")
for (t, n, s), a, b in sorted(moved, key=lambda m: (m[0][0], int(m[0][1]), m[0][2])):
    print(f"{t:5s} {n:>8s} {s:12s} {a:>12d} -> {b:>12d}  x{b / max(a, 1):.3f}")
PY
