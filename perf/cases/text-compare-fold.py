"""Summary Statistics by a text field: its groups are sorted with `cmp_values`, as the attribute
table's text columns are. Controls that never reach the changed code: an integer case field, and a
sorted table export (`share.exportTable` orders text by its bytes with a comparator of its own).
Greek names reach it but have no ASCII start to skip, so they shouldn't change."""
import os
import random
import sys

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import lib

a = lib.args()
WORK = os.path.abspath(a.work)
FIELDS = ("id", "name", "addr", "greek")
LOWER, GREEK = "abcdefghijklmnopqrstuvwxyz", "αβγδεζηθικλμνξοπρστυφχψω"


def names(rng, letters, n):
    """n distinct names of seven letters, a fifth of them all capitals."""
    seen = set()
    while len(seen) < n:
        seen.add("".join(rng.choices(letters, k=7)))
    out = sorted(seen)
    rng.shuffle(out)
    return [s.upper() if i % 5 == 0 else s.capitalize() for i, s in enumerate(out)]


def make_csv(n):
    path = os.path.join(WORK, f"t{n}.csv")
    rng = random.Random(1)
    ids = list(range(n))
    rng.shuffle(ids)
    short, greek = names(rng, LOWER, n), names(rng, GREEK, n)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(",".join(FIELDS) + "\n")
        for i, s, g in zip(ids, short, greek):
            f.write(f"{i},{s},Springfield Township North Washington Street Building {i:07},{g}\n")
    return path


def command(b, path, threads, *cmds):
    argv = [b, "run", "--no-plugins", "--threads", str(threads), "--cmd", f'layer.addData={{"path":"{path}","name":"t"}}']
    for c in cmds:
        argv += ["--cmd", c]
    return argv


def scenario(label, path, tail, threads=1):
    """`tail(out)` gives the commands after the load; the load alone is subtracted."""
    def make(b, who):
        out = os.path.join(WORK, f"out-{who}.csv")
        return command(b, path, threads, *tail(out)), [out]
    results.append(lib.ab(label, a.base, a.cand, make=make, baseline=lambda b, who: command(b, path, threads), reps=a.reps))


def stats(field):
    return lambda out: (f'gp.run={{"tool":"summaryStatistics","params":{{"input":"t","case":"{field}"}}}}',
                        f'share.exportTable={{"table":"t_Statistics","path":"{out}"}}')


def sorted_export(out):
    return (f'share.exportTable={{"table":"t","path":"{out}","sort":[{{"field":"name"}}]}}',)


results = []
sizes = [20_000] if a.quick else [100_000, 200_000, 400_000]
lib.header("Sort by a text field",
           "Summary Statistics with a distinct case value in every row, then its table as CSV. CPU has the load of the CSV taken off; "
           "it still holds the grouping and the export, which the change doesn't touch.")
for n in sizes:
    csv = make_csv(n)
    scenario(f"{n:,} rows, short ASCII names", csv, stats("name"))
    scenario(f"{n:,} rows, long ASCII with a shared start", csv, stats("addr"))
    scenario(f"{n:,} rows, Greek names (control)", csv, stats("greek"))
    scenario(f"{n:,} rows, integer (control)", csv, stats("id"))
    scenario(f"{n:,} rows, export sorted by name (control: another comparator)", csv, sorted_export)
    if n == sizes[-1]:
        scenario(f"{n:,} rows, long ASCII with a shared start, 4 threads", csv, stats("addr"), threads=4)
    os.remove(csv)
sys.exit(any(r["fail"] or r["same"] != "same" for r in results))
