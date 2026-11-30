import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import harness
import score
from common import DATA, areas

if __name__ == "__main__":
    weights, tag, split = sys.argv[1:4]
    drop = [int(v) for v in sys.argv[4].split(",")] if len(sys.argv) > 4 else []
    out = DATA / "scores" / tag
    out.mkdir(parents=True, exist_ok=True)
    new, old = {}, {}
    for a in areas(None, split) if "_" in split else areas(split):
        if not (a.dir / "y.npz").exists():
            continue
        x = np.array(np.load(a.dir / "x.npy", mmap_mode="r")[:8])
        x[drop] = 0
        x.tofile(out / f"{a.id}.img")
        harness.run("model", a, 400, out / f"{a.id}.json", out / f"{a.id}.img", weights)
        (out / f"{a.id}.img").unlink()
        new[a.id] = score.score(a, json.load(open(out / f"{a.id}.json")))
        old[a.id] = score.score(a, json.load(open(DATA / "scores" / "rule" / f"{a.id}.json")))
        n, o = new[a.id].out(), old[a.id].out()
        print(f"{a.id:20s} " + " ".join(f"{k} {n[k]:.3f}/{o[k]:.3f}" for k in ("pq", "bf1", "right")), flush=True)
    for name, t in (("model", new), ("rule", old)):
        print(name)
        score.table(t)
