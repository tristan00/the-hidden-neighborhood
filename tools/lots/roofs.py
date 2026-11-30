import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
from common import areas
from ground import CLASSES, ROOFS, outlines
from ground_net import K
from labels import fill
from net import DEV, RUNS, UNet


@torch.no_grad()
def probabilities(model, x, win=800):
    H = x.shape[-1]
    out = torch.zeros(len(ROOFS), H, H)
    for r in range(0, H, win):
        for c in range(0, H, win):
            xx = x[None, :, r:r + win, c:c + win].to(DEV).float()
            p = [(32 - s % 32) % 32 for s in xx.shape[-2:]]
            xx = torch.nn.functional.pad(xx, (0, p[1], 0, p[0]))
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = model(xx).float().softmax(1)[0, len(CLASSES):len(CLASSES) + len(ROOFS)]
            out[:, r:r + win, c:c + win] = o[:, :H - r if H - r < win else win, :H - c if H - c < win else win].cpu()
    return out.numpy()


if __name__ == "__main__":
    model = UNet(K, pretrained=False).to(DEV)
    model.load_state_dict(torch.load(RUNS / sys.argv[1] / "model.pt"))
    model.eval()
    for a in areas(sys.argv[2]):
        if not (a.dir / "g.npz").exists():
            continue
        t = np.load(a.dir / "g.npz")["t"]
        gs = outlines(a)
        ids = fill(a.size, [(g, i + 1) for i, g in enumerate(gs) if not g.is_empty])
        n = len(gs) + 1
        votes = np.zeros((n, len(ROOFS)))
        for i in range(len(ROOFS)):
            votes[:, i] = np.bincount(ids.ravel(), weights=(t == 1 << (8 + i)).ravel(), minlength=n)
        sloped = np.bincount(ids.ravel(), weights=((t >= 256) & ((t & 256) == 0) & ((t & (t - 1)) > 0)).ravel(), minlength=n)
        size = np.bincount(ids.ravel(), minlength=n)
        known = (votes.sum(1) > 0.6 * size) & (size >= 120)
        truth = votes.argmax(1)
        slope = (sloped > 0.6 * size) & (size >= 120)
        if known.sum() < 50:
            continue
        x = torch.from_numpy(np.load(a.dir / "x.npy"))
        for name, drop in (("all inputs", ()), ("no height", (4, 7))):
            y = x.clone()
            y[list(drop)] = 0
            p = probabilities(model, y)
            pv = np.stack([np.bincount(ids.ravel(), weights=p[i].ravel(), minlength=n) for i in range(len(ROOFS))], 1)
            pr = pv.argmax(1)
            k = known
            const = np.bincount(truth[k], minlength=5).argmax()
            f = known | slope
            tf = np.where(slope, 1, truth)
            print(f"{a.split:5s} {a.id:18s} {name:11s} n {k.sum():5d} exact {np.mean(pr[k] == truth[k]):.3f} (always {ROOFS[const]} {np.mean(truth[k] == const):.3f}) flat-or-sloped {np.mean((pr[f] == 0) == (tf[f] == 0)):.3f} (always sloped {np.mean(tf[f] != 0):.3f}, n {f.sum()}) "
                  + " ".join(f"{q} {np.mean(pr[k & (truth == i)] == i):.2f}" for i, q in enumerate(ROOFS) if (k & (truth == i)).sum() >= 15))
