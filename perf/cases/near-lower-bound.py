"""Near and Spatial Join "Closest" in longitude/latitude: shops in towns, shops spread evenly, a 1 km
search, and a projected layer as a control. See perf/lib.py."""
import json, os, random, sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import lib

a = lib.args()
X0, Y0, W, H = -100.0, 40.0, 0.6, 0.45  # about 50 km square at 40 degrees north
KM_X, KM_Y = W / 51.2, H / 50.0


def write(name, geoms, crs=None):
    path = os.path.join(a.work, name + ".geojson")
    fc = {"type": "FeatureCollection", "features": [
        {"type": "Feature", "properties": {"id": i}, "geometry": g} for i, g in enumerate(geoms)]}
    if crs:
        fc["crs"] = {"type": "name", "properties": {"name": crs}}
    with open(path, "w") as f:
        json.dump(fc, f, separators=(",", ":"))
    return path


def point(x, y):
    return {"type": "Point", "coordinates": [x, y]}


def parcels(n):
    m = round(n ** 0.5)
    s, t = W / m, H / m
    out = []
    for i in range(m):
        for j in range(m):
            x, y = X0 + i * s, Y0 + j * t
            w, h = s * 0.9, t * 0.9
            out.append({"type": "Polygon", "coordinates": [[[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]]]})
    return out


def towns(n, seed=1):
    """n points in 20 towns about 0.5 km wide."""
    r = random.Random(seed)
    c = [(X0 + r.random() * W, Y0 + r.random() * H) for _ in range(20)]
    return [point(c[i % 20][0] + r.uniform(-.25, .25) * KM_X, c[i % 20][1] + r.uniform(-.25, .25) * KM_Y) for i in range(n)]


def even(n, seed=2):
    r = random.Random(seed)
    return [point(X0 + r.random() * W, Y0 + r.random() * H) for _ in range(n)]


def scenario(name, left, right, tool, params, threads=1, reps=None):
    files = [os.path.join(a.work, f + ".geojson") for f in (left, right)]
    data = [x for f in files for x in ("--data", f)]
    start = lambda b: [b, "run", "--no-plugins", "--threads", str(threads), *data]

    def make(b, who):
        out = os.path.join(a.work, f"out-{who}.csv")
        return start(b) + ["--cmd", "gp.run=" + json.dumps({"tool": tool, "params": params}),
                           "--cmd", "share.exportLayer=" + json.dumps({"path": out})], [out]

    lib.ab(name, a.base, a.cand, make=make, baseline=lambda b, who: start(b) + ["--cmd", "gp.env={}"], reps=reps or a.reps)


def near(left, right, **more):
    return "near", {"input": left, "near": right, "units": "Meters", **more}


def closest(left, right):
    return "spatialJoin", {"target": left, "join": right, "match": "Closest", "units": "Meters", "distanceField": "d"}


sizes = [10_000] if a.quick else [10_000, 20_000, 40_000]
write("towns", towns(2000))
write("even", even(2000))
for n in sizes:
    write(f"parcels{n}", parcels(n))

lib.header("Near and Spatial Join Closest, longitude/latitude",
           "Parcels over a 50 km city to 2,000 shops, in 20 towns 0.5 km wide or spread evenly. Times are the tool and its "
           "CSV export, with reading the files taken off.")
big = sizes[-1]
few = min(3, a.reps)  # the slow base runs at the largest size, to keep the whole case under 15 minutes
for n in sizes:
    scenario(f"Near, {n:,} parcels, shops in towns", f"parcels{n}", "towns", *near(f"parcels{n}", "towns"), reps=few if n == big else a.reps)
for n in sizes:
    scenario(f"Spatial Join Closest, {n:,} parcels, shops in towns", f"parcels{n}", "towns", *closest(f"parcels{n}", "towns"),
             reps=few if n == big else a.reps)
if not a.quick:
    scenario(f"Near, {big:,} parcels, shops in towns, 4 threads", f"parcels{big}", "towns", *near(f"parcels{big}", "towns"), threads=4, reps=few)
scenario(f"Near, {big:,} parcels, shops spread evenly", f"parcels{big}", "even", *near(f"parcels{big}", "even"))
scenario(f"Spatial Join Closest, {big:,} parcels, shops spread evenly", f"parcels{big}", "even", *closest(f"parcels{big}", "even"))

lib.header("Near within 1 km, longitude/latitude", "n points spread evenly to n points in 20 towns 0.5 km wide.")
for n in [10_000] if a.quick else [40_000, 80_000, 160_000]:
    write(f"pts{n}", even(n, 3))
    write(f"stops{n}", towns(n, 4))
    scenario(f"Near within 1 km, {n:,} to {n:,} points", f"pts{n}", f"stops{n}", *near(f"pts{n}", f"stops{n}", distance=1000),
             reps=few if n == 160_000 else a.reps)

lib.header("Control: a projected layer (EPSG:32614)", "Distances are flat in the layer's own system; this change does not reach it.")
r = random.Random(5)
flat = [(5e5 + r.random() * 5e4, 45e5 + r.random() * 5e4) for _ in range(big)]
c = [(5e5 + r.random() * 5e4, 45e5 + r.random() * 5e4) for _ in range(20)]
crs = "urn:ogc:def:crs:EPSG::32614"
write("flatpts", [point(*p) for p in flat], crs)
write("flattowns", [point(c[i % 20][0] + r.uniform(-250, 250), c[i % 20][1] + r.uniform(-250, 250)) for i in range(2000)], crs)
scenario(f"Near, {big:,} points, shops in towns, projected", "flatpts", "flattowns", *near("flatpts", "flattowns"))
print("\n" + lib.rss_note)
