# Coordinates from one coordinate system to another (PROJ, through pyproj).
# usage: reproject.py   with stdin line(s) {"from": crs, "to": crs, "xy": [x0, y0, x1, y1, ...]}
#        (crs: anything pyproj reads, e.g. "EPSG:25830"; coordinates easting/longitude first)
# out (stdout): one JSON line {"xy": [...]} per request in the same order, easting/longitude first
# A point PROJ cannot transform comes back as null (the caller fails on it: no silent fallback).
import sys, json, math
from pyproj import Transformer

cache = {}
for line in sys.stdin:
    if not line.strip():
        continue
    try:
        a = json.loads(line)
        key = (a["from"], a["to"])
        t = cache.get(key)
        if t is None:
            t = Transformer.from_crs(a["from"], a["to"], always_xy=True)
            cache[key] = t
        xy = a["xy"]
        xs, ys = t.transform(xy[0::2], xy[1::2])
        out = []
        for x, y in zip(xs, ys):
            ok = math.isfinite(x) and math.isfinite(y)
            out += [x if ok else None, y if ok else None]
        sys.stdout.write(json.dumps({"xy": out}) + "\n")
        sys.stdout.flush()
    except Exception as e:
        sys.stdout.write(json.dumps({"error": str(e)}) + "\n")
        sys.stdout.flush()
