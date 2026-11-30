import json
import os
import subprocess
import sys
import tempfile
from collections import defaultdict
from pathlib import Path

import numpy as np

EXE = Path(os.environ.get("MAPGEN_EXE", Path(__file__).resolve().parents[1] / "target" / "release" / "mapgen.exe"))


def heights(area, points):
    with tempfile.TemporaryDirectory() as d:
        f = Path(d) / "p.txt"
        f.write_text("\n".join(f"{x},{y}" for x, y, _ in points))
        out = subprocess.run([str(EXE), "roofs", area, str(f)], check=True, capture_output=True, text=True).stdout
    return np.array([[float(v) for v in l.split(",")] for l in out.splitlines()])


def main():
    total = defaultdict(list)
    for arg in sys.argv[1:]:
        points, *areas = arg.split(",")
        rows = [np.array(json.loads(l)["points"]) for l in open(points)]
        rows = [r[:: max(1, len(r) // 150)] for r in rows if len(r) >= 15]
        pts = np.concatenate(rows)
        home = np.repeat(np.arange(len(rows)), [len(r) for r in rows])
        got = [heights(a, pts) for a in areas]
        ok = np.all([g[:, 0] >= 0 for g in got], axis=0)
        for k, g in enumerate(got):
            e = np.abs(g[:, 1] - pts[:, 2])
            for h in np.unique(home[ok]):
                m = ok & (home == h)
                if m.sum() >= 10:
                    total[k].append((np.median(e[m]), np.mean(e[m] < 0.3), np.sqrt(np.mean(np.minimum(e[m], 5) ** 2)), g[m][0, 2]))
    for k, v in total.items():
        v = np.array(v)
        print(f"version {k}: {len(v)} buildings  median error {np.median(v[:, 0]):.2f} m  points within 30 cm {v[:, 1].mean():.0%}  rms {np.mean(v[:, 2]):.2f} m  buildings with 80% of points within 30 cm {np.mean(v[:, 1] > 0.8):.0%}  faces per building {v[:, 3].mean():.1f}")


if __name__ == "__main__":
    main()
