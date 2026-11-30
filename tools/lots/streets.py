import json
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
import harness
from common import DATA, areas
from ground import CLASSES
from ground_net import K, predict
from net import DEV, RUNS, UNet


def lots_of(a):
    import net

    m = UNet(3, pretrained=False).to(DEV)
    m.load_state_dict(torch.load(RUNS / "lot_c" / "model.pt"))
    m.eval()
    return net.predict(m, torch.from_numpy(np.load(a.dir / "x.npy")), flips=1)[0].cpu().numpy() > 0.5


def rasters(a, model):
    d = DATA / "scores" / "streets"
    d.mkdir(parents=True, exist_ok=True)
    t = np.load(a.dir / "g.npz")["t"]
    cls = np.full(t.shape, 255, np.uint8)
    for i in range(8):
        cls[t == 1 << i] = i
    cls.tofile(d / f"{a.id}_truth.bin")
    pr = predict(model, torch.from_numpy(np.load(a.dir / "x.npy"))).cpu().numpy().astype(np.uint8)
    lot = lots_of(a)
    pr[lot & (pr > 1) & (pr < 4)] = 4
    pr.tofile(d / f"{a.id}_pred.bin")
    out = d / f"{a.id}.json"
    harness.run("streets", a, out, d / f"{a.id}_truth.bin", d / f"{a.id}_pred.bin")
    return json.load(open(out))


def table(name, rows):
    T = [r for r in rows if r["truth"]]
    P = [r for r in T if r["pred"]]
    W = [r for r in P if r["truth"][2] > 0 and r["pred"][2] > 0]
    mae = lambda v: np.mean(np.abs(v)) if len(v) else float("nan")
    print(f"{name:18s} roads {len(T)} covered {len(P) / max(1, len(T)):.0%} | width MAE {mae([r['pred'][0] - r['truth'][0] for r in P]):.2f}, OSM default {mae([r['default'] - r['truth'][0] for r in P]):.2f}"
          f" | sidewalk present {np.mean([(r['pred'][2] > 0) == (r['truth'][2] > 0) for r in P]) if P else 0:.2f} width MAE {mae([r['pred'][2] - r['truth'][2] for r in W]):.2f} verge MAE {mae([r['pred'][1] - r['truth'][1] for r in W]):.2f}"
          f" sides right {np.mean([r['pred'][3] == r['truth'][3] for r in W]) if W else 0:.2f}")


if __name__ == "__main__":
    model = UNet(K, pretrained=False).to(DEV)
    model.load_state_dict(torch.load(RUNS / sys.argv[1] / "model.pt"))
    model.eval()
    for a in areas(sys.argv[2]):
        if (a.dir / "g.npz").exists() and (np.load(a.dir / "g.npz")["t"] == 1 << CLASSES.index("carriageway")).mean() > 0.005:
            table(f"{a.split} {a.id}", rasters(a, model))
