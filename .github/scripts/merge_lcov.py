"""Merges lcov tracefiles (the coverage shards of one architecture) and
prints a Markdown summary.

Usage: merge_lcov.py <output lcov> <input lcov>...

Every shard runs the same instrumented build on a part of the tests: a
line, branch or function counts as run when any shard ran it, so the counts
are summed per file, line, branch and function, and the totals recomputed.
"""
import collections
import sys


def parse(path, files):
    """Adds the records of one tracefile to `files`."""
    cur = None
    for raw in open(path, encoding='utf-8', errors='replace'):
        line = raw.rstrip('\n')
        if line.startswith('SF:'):
            cur = files.setdefault(line[3:], {
                'fn': {}, 'fnda': collections.Counter(),
                'da': collections.Counter(), 'brda': {},
            })
        elif cur is None:
            continue
        elif line.startswith('FN:'):
            start, name = line[3:].split(',', 1)
            cur['fn'][name] = start
        elif line.startswith('FNDA:'):
            count, name = line[5:].split(',', 1)
            cur['fnda'][name] += int(count)
        elif line.startswith('DA:'):
            parts = line[3:].split(',')
            cur['da'][int(parts[0])] += int(parts[1])
        elif line.startswith('BRDA:'):
            ln, block, branch, taken = line[5:].split(',')
            key = (int(ln), block, branch)
            # '-': the branch's line never ran in that shard.
            if taken != '-':
                cur['brda'][key] = (cur['brda'].get(key) or 0) + int(taken)
            else:
                cur['brda'].setdefault(key, None)
        elif line == 'end_of_record':
            cur = None


def write(path, files):
    """Writes the merged tracefile; returns {file: (lines run, lines,
    branches taken, branches, functions run, functions)}."""
    totals = {}
    with open(path, 'w', encoding='utf-8', newline='\n') as out:
        for name in sorted(files):
            f = files[name]
            out.write(f'SF:{name}\n')
            for fname, start in f['fn'].items():
                out.write(f'FN:{start},{fname}\n')
            for fname in f['fn']:
                out.write(f'FNDA:{f["fnda"][fname]},{fname}\n')
            fnh = sum(1 for fname in f['fn'] if f['fnda'][fname] > 0)
            out.write(f'FNF:{len(f["fn"])}\nFNH:{fnh}\n')
            for (ln, block, branch), taken in sorted(f['brda'].items()):
                out.write(f'BRDA:{ln},{block},{branch},{"-" if taken is None else taken}\n')
            brh = sum(1 for t in f['brda'].values() if t)
            out.write(f'BRF:{len(f["brda"])}\nBRH:{brh}\n')
            for ln, count in sorted(f['da'].items()):
                out.write(f'DA:{ln},{count}\n')
            lh = sum(1 for c in f['da'].values() if c > 0)
            out.write(f'LF:{len(f["da"])}\nLH:{lh}\nend_of_record\n')
            totals[name] = (lh, len(f['da']), brh, len(f['brda']), fnh, len(f['fn']))
    return totals


def pct(hit, total):
    return f'{100.0 * hit / total:.2f} %' if total else '-'


def main():
    files = {}
    for path in sys.argv[2:]:
        parse(path, files)
    totals = write(sys.argv[1], files)
    rows = []
    sums = [0] * 6
    for name, t in sorted(totals.items()):
        sums = [a + b for a, b in zip(sums, t)]
        short = name.split('/src/', 1)[-1] if '/src/' in name else name
        rows.append(f'{short:<70} {pct(t[0], t[1]):>9} {pct(t[2], t[3]):>9} {pct(t[4], t[5]):>9}')
    head = f'{"file":<70} {"lines":>9} {"branches":>9} {"functions":>9}'
    total = f'{"TOTAL":<70} {pct(sums[0], sums[1]):>9} {pct(sums[2], sums[3]):>9} '
    total += f'{pct(sums[4], sums[5]):>9}'
    print('```')
    print(head)
    print(total)
    print('```')
    print('<details><summary>per file</summary>\n\n```')
    print(head)
    print('\n'.join(rows))
    print('```\n</details>')


if __name__ == '__main__':
    main()
