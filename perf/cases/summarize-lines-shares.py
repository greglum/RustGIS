"""Summarize Within on lines: the length of road in each district, with and without a weighted sum."""
import json, math, os, random, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
import lib

a = lib.args()
SIDE, VERTICES = 20, 9


def write(path, features, epsg=None):
    fc = {"type": "FeatureCollection", "features": features}
    if epsg:
        fc["crs"] = {"type": "name", "properties": {"name": f"urn:ogc:def:crs:EPSG::{epsg}"}}
    with open(path, "w") as f:
        json.dump(fc, f, separators=(",", ":"))
    return path


def feature(props, kind, coordinates):
    return {"type": "Feature", "properties": props, "geometry": {"type": kind, "coordinates": coordinates}}


def districts(name, x0, y0, size, epsg=None):
    s, fs = size / SIDE, []
    for i in range(SIDE * SIDE):
        x, y = x0 + (i % SIDE) * s, y0 + (i // SIDE) * s
        fs.append(feature({"d": i}, "Polygon", [[[x, y], [x + s, y], [x + s, y + s], [x, y + s], [x, y]]]))
    return write(os.path.join(a.work, name + ".geojson"), fs, epsg)


def roads(name, n, x0, y0, size, epsg=None):
    """n wandering lines of 9 vertices, each about a fifth of a district long."""
    r, step, fs = random.Random(1), size / SIDE / 40, []
    for i in range(n):
        x, y, turn = x0 + r.random() * size, y0 + r.random() * size, r.random() * 2 * math.pi
        line = [[x, y]]
        for _ in range(VERTICES - 1):
            turn += r.uniform(-0.5, 0.5)
            x, y = x + step * math.cos(turn), y + step * math.sin(turn)
            line.append([x, y])
        fs.append(feature({"id": i, "lanes": r.randint(1, 6)}, "LineString", line))
    return write(os.path.join(a.work, name + ".geojson"), fs, epsg)


def case(title, zones, lines, statistics, threads=1):
    params = {"polygons": "zones" if "zones_m" not in zones else "zones_m",
              "points": os.path.splitext(os.path.basename(lines))[0], "output": "summary"}
    if statistics:
        params["statistics"] = [{"field": "lanes", "statistic": s} for s in statistics]

    def load(b):
        return [b, "run", "--no-plugins", "--threads", str(threads), "--data", zones, "--data", lines]

    def make(b, who):
        out = os.path.join(a.work, f"out_{who}.geojson")
        return load(b) + ["--cmd", "gp.run=" + json.dumps({"tool": "countPoints", "params": params}),
                          "--cmd", "share.exportLayer=" + json.dumps({"layer": "summary", "path": out})], [out]

    lib.ab(title, a.base, a.cand, make=make, baseline=lambda b, who: load(b) + ["--cmd", "gp.env={}"], reps=a.reps)


LONLAT, UTM = (-100.0, 40.0, 1.0), (500000.0, 4400000.0, 100000.0)
sizes = [10000] if a.quick else [10000, 20000, 40000]
zones, zones_m = districts("zones", *LONLAT), districts("zones_m", *UTM, epsg=32614)
layers = {n: roads(f"roads_{n}", n, *LONLAT) for n in sizes}
top = sizes[-1]

lib.header("Summarize Within: road length per district",
           f"{SIDE}x{SIDE} districts, lines of {VERTICES} vertices. Loading is subtracted from user CPU, not from wall time.")
for n in sizes:
    case(f"{n:,} lines, count and length (default)", zones, layers[n], [])
case(f"{top:,} lines, weighted mean and max", zones, layers[top], ["MEAN", "MAX"])
for n in sizes:
    case(f"{n:,} lines, weighted sum (needs the shares: no change expected)", zones, layers[n], ["SUM"])
case(f"{top:,} lines, default, 4 threads", zones, layers[top], [], threads=4)
projected = roads(f"roads_m_{top}", top, *UTM, epsg=32614)
case(f"{top:,} lines in UTM metres (EPSG:32614), default", zones_m, projected, [])
case(f"{top:,} lines in UTM metres, weighted sum (no change expected)", zones_m, projected, ["SUM"])
