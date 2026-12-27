"""Coverage of the lines changed since the last release tag (report only).

Usage: diff_coverage.py <unified diff, -U0> <lcov of the unit tests>
                        <lcov of all the tests> <title>

Prints a Markdown section: how many changed executable lines the unit tests
and all the tests run, then the changed lines no test runs and the changed
branches never taken, by file. Works on macro code too: the coverage maps
the code a macro generates to the lines of its body (and of its include!
parts), which cargo-mutants does not see.
"""
import collections
import os
import re
import sys

LIST_MAX = 150


def changed_lines(diff_path):
    """{file: set of line numbers added or changed in the new version}."""
    out = collections.defaultdict(set)
    path = None
    line = 0
    for raw in open(diff_path, encoding='utf-8', errors='replace'):
        if raw.startswith('+++ '):
            name = raw[4:].strip()
            path = name[2:] if name.startswith('b/') else None
            continue
        m = re.match(r'@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@', raw)
        if m:
            line = int(m.group(1))
            continue
        if path is None or raw.startswith('---'):
            continue
        if raw.startswith('+'):
            out[path].add(line)
            line += 1
        elif raw.startswith(' '):
            line += 1
    return out


def lcov(path):
    """({file: {line: hits}}, {file: {line: [taken...]}}), files relative."""
    lines = collections.defaultdict(dict)
    branches = collections.defaultdict(lambda: collections.defaultdict(list))
    root = os.getcwd().replace('\\', '/') + '/'
    cur = None
    if not os.path.exists(path):
        return lines, branches
    for raw in open(path, encoding='utf-8', errors='replace'):
        raw = raw.strip()
        if raw.startswith('SF:'):
            cur = raw[3:].replace('\\', '/')
            if cur.startswith(root):
                cur = cur[len(root):]
        elif raw.startswith('DA:') and cur:
            n, hits = raw[3:].split(',')[:2]
            n = int(n)
            lines[cur][n] = max(lines[cur].get(n, 0), int(hits))
        elif raw.startswith('BRDA:') and cur:
            parts = raw[5:].split(',')
            taken = 0 if parts[3] == '-' else int(parts[3])
            branches[cur][int(parts[0])].append(taken)
    return lines, branches


def main():
    diff, unit_path, all_path, title = sys.argv[1:5]
    changed = changed_lines(diff)
    unit_lines, _ = lcov(unit_path)
    all_lines, all_branches = lcov(all_path)
    exe = unit_cov = all_cov = 0
    not_run = collections.defaultdict(list)
    e2e_only = collections.defaultdict(list)
    branch_missed = collections.defaultdict(list)
    for f in sorted(changed):
        for n in sorted(changed[f]):
            if n not in all_lines.get(f, {}) and n not in unit_lines.get(f, {}):
                continue
            exe += 1
            u = unit_lines.get(f, {}).get(n, 0) > 0
            a = all_lines.get(f, {}).get(n, 0) > 0
            unit_cov += u
            all_cov += a
            if not a:
                not_run[f].append(n)
            elif not u:
                e2e_only[f].append(n)
            taken = all_branches.get(f, {}).get(n, [])
            if taken and min(taken) == 0:
                branch_missed[f].append(n)
    pct = lambda k: f'{100 * k / exe:.0f} %' if exe else '-'
    print(f'### {title}: lines changed since the last release')
    print()
    print(f'- changed executable lines: {exe}')
    print(f'- run by the library's unit tests (`--lib`): {unit_cov} ({pct(unit_cov)})')
    print(f'- run by some test: {all_cov} ({pct(all_cov)})')
    print(f'- lines with a branch never taken: {sum(len(v) for v in branch_missed.values())}')
    for head, table in [('changed lines no test runs', not_run),
                        ('changed lines with a branch never taken', branch_missed),
                        ('changed lines run only by the end-to-end tests', e2e_only)]:
        total = sum(len(v) for v in table.values())
        if not total:
            continue
        print()
        print(f'<details><summary>{head} ({total})</summary>')
        print()
        print('```')
        shown = 0
        for f in sorted(table):
            if shown >= LIST_MAX:
                print('...')
                break
            print(f'{f}: {", ".join(map(str, table[f][:40]))}{" ..." if len(table[f]) > 40 else ""}')
            shown += 1
        print('```')
        print('</details>')


if __name__ == '__main__':
    main()
