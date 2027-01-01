"""The figures of the site's speed page (website/speed.html) from the published benchmark files:

    python tools/speed_data.py resultsbenchs/benchmark_2_1_13 "2.1.13" > website/js/speed-data.js

One thread: the time of one sort (ns per key) for a few kinds of data and sizes, and the share of all
the kinds of data on which no other sort is faster (a tie within 3 % or 2 ns per sort, as in the
bench viewer).
"""
import json
import pathlib
import sys

TYPES = ["u32", "u64", "f32", "f64"]
SIZES = [1000, 100_000, 1_000_000, 10_000_000]
# The name of a distribution in the files, by type when it differs, and how the page calls it.
KINDS = {
    "random": ["Unif"],
    "nearly sorted": ["Almost Asc"],
    "few values": ["Few 16", "Int 0..100"],
    "dates": ["Timestamps"],
}
SORTS = {
    "v2": "Voracious",
    "std unstable": "Rust's own sort",
    "blazing": "blazing-radix",
    "glidesort": "glidesort",
    "rdst": "rdst",
    "radsort": "radsort",
    "turbosort": "turbosort",
    "tessera": "tessera-order",
}
CPUS = {
    "amd-ryzen-9-3950x-16-core": "AMD Ryzen 9 3950X",
    "intel-core-ultra-9-185h": "Intel Core Ultra 9 185H",
    "apple-m2": "Apple M2",
    "snapdragon-x-12-core-x1e80100": "Snapdragon X Elite",
}


def number(text):
    try:
        return float(text)
    except ValueError:
        return None


def rows(path):
    """The sorts of a file, then for each (size, distribution) their times."""
    names, cells = [], {}
    for line in path.read_text(encoding="utf-8").splitlines():
        fields = line.split(",")
        if fields[0] == "cols":
            names = fields[4:]
        elif fields[0] == "row":
            cells[int(fields[2]), fields[3]] = [number(x) for x in fields[4:]]
    return names, cells


def tied_or_won(ours, others, size):
    best = min(others)
    return ours <= 1.03 * best or (ours - best) * size < 2


def main(folder, version):
    data = {"version": version, "sizes": SIZES, "kinds": list(KINDS), "types": TYPES, "cpus": {}}
    for cpu, title in CPUS.items():
        for kind in TYPES:
            files = sorted((pathlib.Path(folder) / cpu).glob(f"*-{kind}-generic-*.csv"))
            # This page shows the sorts on one thread.
            files = [file for file in files if "-mt-" not in file.name]
            if not files:
                continue
            names, cells = rows(files[-1])
            shown = [(i, SORTS[n]) for i, n in enumerate(names) if n in SORTS]
            times = {}
            for size in SIZES:
                for label, dists in KINDS.items():
                    found = next((cells[size, d] for d in dists if (size, d) in cells), None)
                    if found:
                        times.setdefault(size, {})[label] = {
                            name: found[i] for i, name in shown if found[i] is not None
                        }
            won = {}
            for size in SIZES:
                all_ = [
                    tied_or_won(c[0], [c[i] for i, _ in shown[1:] if c[i] is not None], size)
                    for (n, _), c in cells.items()
                    if n == size
                ]
                won[size] = [sum(all_), len(all_)]
            data["cpus"].setdefault(title, {})[kind] = {"times": times, "won": won}
    print("// Written by tools/speed_data.py from the published benchmark files.")
    print("const SPEED = " + json.dumps(data, separators=(",", ":")) + ";")


main(*sys.argv[1:])
