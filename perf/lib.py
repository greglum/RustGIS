"""Shared A/B timing for RustGIS performance cases. Standard library only.

A case imports this, builds its data, and calls `ab(...)` once per scenario. Runs alternate
base, candidate, base, candidate so drift in machine load lands on both. Reported: median and
min..max of user CPU seconds, median wall seconds, peak memory, and whether outputs are equal.
"""
import argparse, hashlib, os, statistics, subprocess, sys, time


def args():
    p = argparse.ArgumentParser()
    p.add_argument("--base", required=True, help="rustgis-cli built from the base commit")
    p.add_argument("--cand", required=True, help="rustgis-cli built from the candidate commit")
    p.add_argument("--work", required=True, help="scratch folder for data and outputs")
    p.add_argument("--reps", type=int, default=5)
    p.add_argument("--quick", action="store_true", help="smallest sizes only, 1 rep: a smoke run")
    a = p.parse_args()
    os.makedirs(a.work, exist_ok=True)
    if a.quick:
        a.reps = 1
    return a


def run(argv, timeout=600):
    """Runs argv; returns dict(user, sys, wall, rss_mb, code, timed_out, err)."""
    t = time.monotonic()
    # GNU time gives this run's own peak, which getrusage over all children cannot.
    peak = None
    if os.path.exists("/usr/bin/time") and sys.platform != "darwin":
        peak = os.path.join(os.environ.get("TMPDIR", "/tmp"), f"peak-{os.getpid()}.txt")
        argv = ["/usr/bin/time", "-f", "%M", "-o", peak] + list(argv)
    p = subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        out, err = p.communicate(timeout=timeout)
        timed_out = False
    except subprocess.TimeoutExpired:
        p.kill()
        out, err = p.communicate()
        timed_out = True
    wall = time.monotonic() - t
    # Children's totals since the last call would mix runs, so read this child's own usage.
    ru = _usage(p)
    rss = ru.ru_maxrss / (1024 * 1024 if sys.platform == "darwin" else 1024)
    own = False
    if peak:
        try:
            rss, own = int(open(peak).read().split()[-1]) / 1024, True
        except (OSError, ValueError, IndexError):
            pass
    return dict(user=ru.ru_utime, sys=ru.ru_stime, wall=wall, rss_mb=rss, code=p.returncode,
                timed_out=timed_out, own_peak=own, err=err.decode("utf-8", "replace")[-2000:],
                out=out.decode("utf-8", "replace"))


_last = None


def _usage(p):
    import resource
    global _last
    now = resource.getrusage(resource.RUSAGE_CHILDREN)
    prev = _last
    _last = now

    class R:
        pass

    r = R()
    r.ru_utime = now.ru_utime - (prev.ru_utime if prev else 0.0)
    r.ru_stime = now.ru_stime - (prev.ru_stime if prev else 0.0)
    r.ru_maxrss = now.ru_maxrss  # a high-water mark over all children: see `rss_note`
    return r


rss_note = "Peak memory is the highest of any run so far in this case, so read it only for the first scenario or as an upper bound."


def digest(path):
    if not os.path.exists(path):
        return None
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()[:16]


def ab(name, base, cand, make, reps=5, timeout=600, outputs=("out",), baseline=None):
    """Times `make(bin, tag) -> (argv, [output paths])` for base and cand, alternating.

    `baseline(bin, tag) -> argv` is an optional load-only run whose median user CPU is
    subtracted, to isolate the step. Returns a dict and prints one markdown row.
    """
    res = {"base": [], "cand": []}
    net = {"base": 0.0, "cand": 0.0}
    digs = {"base": set(), "cand": set()}
    fail = []
    if baseline:
        for who, b in (("base", base), ("cand", cand)):
            xs = [run(baseline(b, who), timeout)["user"] for _ in range(min(3, reps))]
            net[who] = statistics.median(xs)
    for i in range(reps):
        for who, b in (("base", base), ("cand", cand)) if i % 2 == 0 else (("cand", cand), ("base", base)):
            argv, outs = make(b, who)
            for o in outs:
                if os.path.exists(o):
                    os.remove(o)
            r = run(argv, timeout)
            if r["code"] != 0 or r["timed_out"]:
                fail.append(f"{who}: code {r['code']} timed_out {r['timed_out']}: {r['err'][-300:]}")
            res[who].append(r)
            digs[who].add(tuple(digest(o) for o in outs))
    def med(who, k):
        return statistics.median(x[k] for x in res[who])
    bu, cu = med("base", "user") - net["base"], med("cand", "user") - net["cand"]
    same = "same" if digs["base"] == digs["cand"] and len(digs["base"]) == 1 and None not in next(iter(digs["base"])) else f"DIFFER {digs}"
    spread = lambda who: f"{min(x['user'] for x in res[who]) - net[who]:.2f}..{max(x['user'] for x in res[who]) - net[who]:.2f}"
    ratio = bu / cu if cu > 0.005 else float("inf")
    peaks = lambda who: f"{max(x['rss_mb'] for x in res[who]):.0f}" if all(x.get("own_peak") for x in res[who]) else "n/a"
    print(f"| {name} | {bu:.2f} ({spread('base')}) | {cu:.2f} ({spread('cand')}) | {ratio:.1f}x | "
          f"{med('base','wall'):.2f} | {med('cand','wall'):.2f} | {peaks('base')} | {peaks('cand')} | {same} | {'; '.join(fail)[:200]} |", flush=True)
    return dict(name=name, base=bu, cand=cu, ratio=ratio, same=same, fail=fail)


def header(title, note=""):
    print(f"\n### {title}\n")
    if note:
        print(note + "\n")
    print("| scenario | base user CPU s, median (min..max) | candidate | ratio | base wall s | cand wall s | base peak MiB | cand peak MiB | output | failures |")
    print("|---|---|---|---|---|---|---|---|---|---|", flush=True)
