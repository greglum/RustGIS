"""Near, Select By Location and Spatial Join over one city, with and without one record at 0,0.

Points in a 0.1 degree box in longitude/latitude; the stray is one more point at 0,0 in the
layer the tool looks features up in (or, as a control, in the layer it loops over).
"""
import json, os, random, sys
sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import lib

a = lib.args()
X0, Y0, W = -122.4, 47.5, 0.1


def points(name, n, seed, stray, country=0):
    """Writes `n` points, the last `stray` at 0,0 and the first `country` over a 10 degree
    box around the city; returns the path (its stem is the layer's name)."""
    path = os.path.join(a.work, f"{name}.geojson")
    r = random.Random(seed)
    at = [[round(X0 + r.random() * W, 7), round(Y0 + r.random() * W, 7)] for _ in range(n)]
    for i in range(country):
        at[i] = [round(X0 - 5 + r.random() * 10, 7), round(Y0 - 5 + r.random() * 10, 7)]
    for i in range(int(stray)):
        at[-1 - i] = [0.0, 0.0]
    with open(path, "w") as f:
        json.dump({"type": "FeatureCollection", "features": [
            {"type": "Feature", "properties": {"id": i}, "geometry": {"type": "Point", "coordinates": c}}
            for i, c in enumerate(at)]}, f, separators=(",", ":"))
    return path


def squares(name, n, seed, stray):
    """Like `points`, of squares about 30 m a side."""
    path = os.path.join(a.work, f"{name}.geojson")
    r = random.Random(seed)
    at = [(X0 + r.random() * W, Y0 + r.random() * W) for _ in range(n)]
    if stray:
        at[-1] = (0.0, 0.0)
    s = 0.0003
    with open(path, "w") as f:
        json.dump({"type": "FeatureCollection", "features": [
            {"type": "Feature", "properties": {"id": i}, "geometry": {"type": "Polygon", "coordinates": [[
                [round(x + dx, 7), round(y + dy, 7)] for dx, dy in ((0, 0), (s, 0), (s, s), (0, s), (0, 0))]]}}
            for i, (x, y) in enumerate(at)]}, f, separators=(",", ":"))
    return path


def cmd(command, **params):
    return ["--cmd", f"{command}={json.dumps(params)}"]


def case(label, tool, first, second, params, threads=1, select=False):
    """`tool` over the layers of two files, its result exported as GeoJSON."""
    def start(b):
        return [b, "run", "--threads", str(threads), "--data", first, "--data", second]

    def make(b, who):
        out = os.path.join(a.work, f"out-{who}.geojson")
        argv = start(b) + cmd("gp.run", tool=tool, params=params)
        if select:
            argv += cmd("select.layerFromSelection", layer=params["input"])
        # The layer just made is the active one, which is what an export without a name takes.
        return argv + cmd("share.exportLayer", path=out), [out]

    return lib.ab(label, a.base, a.cand, make, reps=a.reps, timeout=300, baseline=lambda b, who: start(b) + cmd("select.clear"))


def near(n, m, stray_near, stray_input, threads=1):
    x = points("features", n, 1, stray_input)
    y = points("lookup", m, 2, stray_near)
    where = f"{int(stray_near)} near feature(s) at 0,0" if stray_near else "one input at 0,0" if stray_input else "no stray"
    case(f"Near, {n:,} to {m:,}, {where}, {threads} thread(s)", "near", x, y, {"input": "features", "near": "lookup"}, threads)


def near_country(n, share, features_share):
    """Features out in the country, looked up from the city or from the country."""
    x = points("features", n, 1, False, int(n * features_share))
    y = points("lookup", n, 2, False, int(n * share))
    case(f"Near, {n:,} to {n:,}, {int(n * share)} of the near layer and {features_share:.0%} of the input over 10 degrees",
         "near", x, y, {"input": "features", "near": "lookup"})


def select(n, stray, relationship="Within a distance", make=points, **more):
    x = points("features", n, 1, False)
    y = make("lookup", n, 2, stray)
    where = "one selecting feature at 0,0" if stray else "no stray"
    case(f"Select By Location, {relationship}{' of 10 m' if 'distance' in more else ''}, {n:,} by {n:,}, {where}", "selectByLocation", x, y,
         {"input": "features", "select": "lookup", "relationship": relationship, **more}, select=True)


def join(n, stray, threads=1):
    x = points("features", n, 1, False)
    y = points("lookup", n, 2, stray)
    where = "one join feature at 0,0" if stray else "no stray"
    case(f"Spatial Join, Closest, {n:,} to {n:,}, {where}, {threads} thread(s)", "spatialJoin", x, y,
         {"target": "features", "join": "lookup", "match": "Closest"}, threads)


Q = a.quick
lib.header("One record at 0,0 in a city's layer", "Points in a 0.1 degree box; user CPU less that of loading both layers. " + lib.rss_note)
METRES = {"distance": 10, "units": "Meters"}
for n in [2000] if Q else [20000, 40000, 80000]:
    near(n, 2000, True, False)
for n in [] if Q else [10000, 20000]:
    near(n, n, True, False)
for n in [2000] if Q else [5000, 10000, 20000]:
    select(n, True, **METRES)
for n in [2000] if Q else [5000, 10000, 20000]:
    select(n, True, "Intersects", squares)
for n in [2000] if Q else [5000, 10000, 20000]:
    join(n, True)
if not Q:
    near(80000, 2000, True, False, threads=4)
    join(20000, True, threads=4)

lib.header("Controls: nothing should change", "The same with no stray record, and with the stray in the layer looped over.")
n = 2000 if Q else 80000
near(n, 2000, False, True)
near(n, 2000, False, False)
n = 2000 if Q else 40000
near(n, n, False, False)
select(n, False, **METRES)
select(n, False, "Intersects", squares)
join(n, False)

lib.header("Controls: more than 64 features outside the city", "The grid stays the one over the whole layer, so nothing should change.")
n = 2000 if Q else 20000
near(n, n, 200, False)
near_country(n, 200 / n, 200 / n)
near_country(n, 200 / n, 1.0)

lib.header("Up to 64 features outside the city", "These are kept out of the grid. The second row, every input out in the country, is the one that could be slower.")
near_country(n, 60 / n, 60 / n)
near_country(n, 60 / n, 1.0)

lib.header("Control: a distance with Intersects", "This path has limits on bytes and checks, and keeps the grid over the whole layer.")
select(2000 if Q else 5000, True, "Intersects", **METRES)
