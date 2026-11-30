import json
import sys
from pathlib import Path

import numpy as np
from shapely import STRtree
from shapely.geometry import Polygon
from shapely.ops import unary_union

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, areas

if __name__ == "__main__":
    tag, split = sys.argv[1:3]
    for a in areas(split):
        f = DATA / "scores" / tag / f"{a.id}.json"
        if not f.exists():
            continue
        homes = miss = bad = lots = 0
        over, corners = 0.0, []
        for r in json.load(open(f)):
            P = [Polygon(p) for p in r["lots"]]
            bad += sum(not p.is_valid for p in P)
            lots += len(P)
            corners += [len(p) for p in r["lots"]]
            P = [p if p.is_valid else p.buffer(0) for p in P]
            t = STRtree(P)
            for h in r["homes"]:
                c = Polygon(h).representative_point()
                homes += 1
                miss += not any(P[j].contains(c) for j in t.query(c))
            over += sum(p.area for p in P) - unary_union(P).area if P else 0
        print(f"{tag} {a.id:22s} homes {homes} without a lot {miss / max(1, homes):.3f} overlap {over:.0f} m2 not simple {bad}/{lots} corners median {np.median(corners):.0f} p90 {np.percentile(corners, 90):.0f}")
