import os, sys, json, math
import pyproj
from pyproj import Transformer

if os.environ.get("MAPMAKER_OFFLINE") != "1":
    pyproj.network.set_network_enabled(True)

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
