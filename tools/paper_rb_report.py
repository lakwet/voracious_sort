"""Summary of a reduced-buffer paper campaign (tools/paper_reduced_buffer.sh).

Usage: python tools/paper_rb_report.py <campaign folder> [<folder> ...]

Per folder (one machine):
  1. ratio reduced / full per kind, mode and size: median over the builds of
     each family (vec, novec) and its range; '+' when every build of the
     family is below 0.97 (a win in every code placement), '-' when every one
     is above 1.03, '~' otherwise;
  2. page faults per sort, full -> reduced (cold, median over the builds);
  3. 4 KiB aliasing: char with the buffer placed (managed) and where the
     allocator puts it (raw), full ns per key and ratio;
  4. auto-vectorisation: full and reduced ns per key, vec against novec;
  5. char first-digit sweep: the fastest LB per size (reduced, cold).
"""
import os
import re
import statistics as st
import sys


def parse(path):
    """{(kind, mode): {n: (full, red, ratio, ff, fr)}} of one build file."""
    out, cur = {}, None
    for line in open(path, encoding='utf8', errors='replace'):
        m = re.match(r'# KIND=(\S+) MODE=(\S+)', line)
        if m:
            cur = (m.group(1), m.group(2))
            out.setdefault(cur, {})
            continue
        p = line.split()
        if cur and len(p) == 6 and p[0].isdigit():
            n = int(p[0])
            out[cur][n] = tuple(map(float, p[1:]))
    return out


def fmt_range(vals):
    lo, mid, hi = min(vals), st.median(vals), max(vals)
    tag = '+' if hi < 0.97 else '-' if lo > 1.03 else '~'
    return f"{mid:5.2f}{tag}[{lo:.2f}-{hi:.2f}]"


def report(folder):
    builds = {}
    for f in sorted(os.listdir(folder)):
        m = re.match(r'(vec|novec)-align(\d+)-cgu(\d+)\.txt$', f)
        if m:
            builds[f[:-4]] = parse(os.path.join(folder, f))
    if not builds:
        print(f"{folder}: no build file")
        return
    print(f"===== {folder}  ({len(builds)} builds)")
    keys = sorted({k for b in builds.values() for k in b if not k[0].startswith('char_lb')})
    for fam in ('vec', 'novec'):
        fb = {k: v for k, v in builds.items() if k.startswith(fam + '-')}
        if not fb:
            continue
        print(f"--- 1. ratio reduced / full, {fam} builds ({len(fb)}): median+tag[min-max]")
        for key in keys:
            sizes = sorted({n for b in fb.values() for n in b.get(key, {})})
            cells = []
            for n in sizes:
                vals = [b[key][n][2] for b in fb.values() if n in b.get(key, {})]
                cells.append(f"{n}:{fmt_range(vals)}")
            print(f"  {key[0]:9} {key[1]:5} " + '  '.join(cells))
    print("--- 2. page faults per sort, full -> reduced (cold, median over builds)")
    for key in keys:
        if key[1] != 'cold':
            continue
        sizes = sorted({n for b in builds.values() for n in b.get(key, {})})
        cells = []
        for n in sizes:
            ff = st.median(b[key][n][3] for b in builds.values() if n in b.get(key, {}))
            fr = st.median(b[key][n][4] for b in builds.values() if n in b.get(key, {}))
            cells.append(f"{n}:{ff:.0f}->{fr:.0f}")
        print(f"  {key[0]:9} " + ' '.join(cells))
    print("--- 3. aliasing: char full ns/key managed vs raw, and ratios (median over builds)")
    for mode in ('cold', 'warm'):
        a, r = ('char', mode), ('char_raw', mode)
        sizes = sorted({n for b in builds.values() for n in b.get(a, {})})
        cells = []
        for n in sizes:
            fa = st.median(b[a][n][0] for b in builds.values() if n in b.get(a, {}))
            fr = st.median(b[r][n][0] for b in builds.values() if n in b.get(r, {}))
            ra = st.median(b[a][n][2] for b in builds.values() if n in b.get(a, {}))
            rr = st.median(b[r][n][2] for b in builds.values() if n in b.get(r, {}))
            cells.append(f"{n}:full {fa:.2f}/{fr:.2f} ratio {ra:.2f}/{rr:.2f}")
        print(f"  {mode}: " + '  '.join(cells))
    print("--- 4. auto-vectorisation: ns/key vec / novec (median over the 4 placements)")
    for key in keys:
        sizes = sorted({n for b in builds.values() for n in b.get(key, {})})
        cells = []
        for n in sizes:
            def med(fam, i):
                v = [b[key][n][i] for k, b in builds.items() if k.startswith(fam + '-') and n in b.get(key, {})]
                return st.median(v) if v else float('nan')
            cells.append(f"{n}:F{med('vec', 0):.2f}/{med('novec', 0):.2f} R{med('vec', 1):.2f}/{med('novec', 1):.2f}")
        print(f"  {key[0]:9} {key[1]:5} " + ' '.join(cells))
    print("--- 5. char first digit: reduced ns/key per LB (cold, median over builds)")
    lbs = sorted({int(k[0][7:]) for b in builds.values() for k in b if k[0].startswith('char_lb')})
    sizes = sorted({n for b in builds.values() for k in b if k[0].startswith('char_lb') for n in b[k]})
    for n in sizes:
        row = []
        for lb in lbs:
            key = (f'char_lb{lb}', 'cold')
            v = [b[key][n][1] for b in builds.values() if n in b.get(key, {})]
            if v:
                row.append((st.median(v), lb))
        best = min(row)[1] if row else None
        print(f"  {n:>9}: " + ' '.join(f"LB{lb}={t:.2f}" for t, lb in sorted(row, key=lambda x: x[1])) + f"  best LB{best}")


for folder in sys.argv[1:]:
    report(folder)
