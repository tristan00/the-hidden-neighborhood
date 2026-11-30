import os
import pickle
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent / "lots"))
from common import areas
from ground import even_odd
from labels import fill

ROOT = Path(__file__).resolve().parents[1]
EXE = Path(os.environ.get("MAPGEN_EXE", ROOT / "target" / "release" / "mapgen.exe"))
NAMES = ["green", "building", "road", "sidewalk", "drive", "parking", "water"]
COVER = {13: 4, 15: 4, 14: 4, 10: 5, 18: 3, 19: 3, 20: 2, 21: 2, 22: 2, 23: 2, 24: 2, 25: 2, 100: 1, 101: 6}
TRUTH = {"building": 1, "pavement": 2, "road": 2, "bridge": 2, "sidewalk": 3, "driveway": 4, "parking": 5, "swimming_pool": 6}
DC = {"Road": 2, "Intersection": 2, "Alley": 2, "Paved Drive": 4, "Parking Lot": 5, "Sidewalk": 3, "Stairs": 3}


def truth(a, size):
    z = pickle.load(open(a.dir / "ground.pkl", "rb"))
    rows = z["cover"] if "cover" in z else z["roads"] + z["walks"]
    codes = TRUTH if "cover" in z else DC
    t = np.zeros((a.px, a.px), np.uint8)
    for c in (2, 5, 4, 3, 6, 1):
        t[fill(a.size, [(even_odd(g), 1) for g, k in rows if codes.get(k) == c]) > 0] = c
    k, h = int(size * 2), a.px // 2
    return t[h - k // 2:h + k // 2, h - k // 2:h + k // 2]


def score(path, a):
    with tempfile.TemporaryDirectory() as d:
        out = Path(d) / "c.bin"
        subprocess.run([str(EXE), "cover", str(path), str(out)], check=True)
        raw = np.fromfile(out, np.uint8)
    n = int(len(raw) ** 0.5)
    m = np.vectorize(lambda v: COVER.get(v, 0), otypes=[np.uint8])(raw).reshape(n, n)[::-1]
    return m, truth(a, n / 2)


def main():
    total = np.zeros((7, 7), int)
    for arg in sys.argv[1:]:
        name, path = arg.split("=")
        m, t = score(path, areas(None, name)[0])
        c = np.zeros((7, 7), int)
        np.add.at(c, (t.ravel(), m.ravel()), 1)
        total += c
        print(f"{name}: right {np.trace(c) / c.sum():.1%}")
    print("truth / map " + " ".join(f"{n:>9s}" for n in NAMES) + "   recall  precision")
    for i, n in enumerate(NAMES):
        if total[i].sum():
            print(f"{n:11s} " + " ".join(f"{v / 4:9.0f}" for v in total[i]) + f"   {total[i, i] / total[i].sum():6.0%}  {total[i, i] / max(total[:, i].sum(), 1):6.0%}")


if __name__ == "__main__":
    main()
