"""Train the area describer's ground surface model (crates/area_describer/src/models.rs, `surface`) on its own input.

The describer dumps its model input (AREA_DESCRIBER_DUMP: the registered photo on a 0.4 m grid, with near-infrared,
its presence, the building, way and water masks it draws, and the height above ground from the registered cloud; describer_models.py dump makes the dumps) for five
800 m squares in each training place. Truth is surface.py's tg_surf.npy (0.2 m: paved, pervious, water, bare; 255
unknown) from C-CAP (needham_us), AV land cover (uster_ch), CoSIA (tournefeuille_fr) and BGT (houten_nl), sampled at
each 0.4 m cell's centre. hiltrup_de is left out: its truth is OSM paving only. The novel places are never used.

A small U-Net (widths in WIDTHS, two 3x3 conv + batch norm + ReLU per level, max pool down, nearest up) trains on
256-cell crops; one square per place (+500 +500) is held out for validation. The weights, with batch norm folded in,
go to crates/area_describer/models/surface.bin (little-endian f32, layer by layer) with surface.json describing them.

python tools/property/describer_surface.py train [--epochs 30]
"""

import argparse
import json
import math
import struct
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).parent))
from common import SIZE  # noqa: E402
from describer_models import MODELS, WORK, squares, to_place  # noqa: E402

DEV = "cuda"
WIDTHS = [16, 32, 48, 64]
IN = 9
NCLS = 4
NO_HEIGHT = False
TRAIN_PLACES = {"needham_us", "houten_nl", "uster_ch", "tournefeuille_fr"}
HOLD = "+500_+500"
CROP = 256


def load():
    items = []
    for p, name, lat, lon in squares():
        if p.id not in TRAIN_PLACES:
            continue
        d = WORK / "dump" / name
        if not (d / "surface.bin").exists():
            print("no surface dump", name)
            continue
        meta = json.load(open(d / "surface.json"))
        n = meta["n"]
        x = np.fromfile(d / "surface.bin", np.uint8).reshape(meta["planes"], n, n)
        if NO_HEIGHT:
            x = x.copy()
            x[8] = 0
        tg = np.load(p.dir / "tg_surf.npy", mmap_mode="r")
        T = to_place(p, lat, lon)
        jj, ii = np.mgrid[0:n, 0:n]
        sx, sy = (ii + 0.5) * meta["mpp"], meta["size"] - (jj + 0.5) * meta["mpp"]
        xy = T(np.stack([sx.ravel(), sy.ravel()], 1))
        c = np.floor(xy[:, 0] / 0.2).astype(int)
        r = np.floor((SIZE - xy[:, 1]) / 0.2).astype(int)
        ok = (c >= 0) & (r >= 0) & (c < tg.shape[1]) & (r < tg.shape[0])
        t = np.full(n * n, 255, np.uint8)
        t[ok] = np.asarray(tg)[r[ok], c[ok]]
        t = t.reshape(n, n)
        t[t > 3] = 255
        items.append(dict(name=name, place=p.id, x=x, t=t, val=name.endswith(HOLD), photo_mpp=meta["photo_mpp"]))
        cnt = np.bincount(t.ravel(), minlength=256)
        print(f"{name:28s} photo {meta['photo_mpp']:.2f} m  known {1 - cnt[255] / t.size:.0%}  paved {cnt[0] / t.size:.0%} pervious {cnt[1] / t.size:.0%} "
              f"water {cnt[2] / t.size:.1%} bare {cnt[3] / t.size:.1%}", flush=True)
    return items


class Block(nn.Sequential):
    def __init__(self, cin, cout):
        super().__init__(nn.Conv2d(cin, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
                         nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))


class Net(nn.Module):
    def __init__(self):
        super().__init__()
        w = WIDTHS
        self.enc = nn.ModuleList([Block(IN, w[0])] + [Block(w[i - 1], w[i]) for i in range(1, len(w))])
        self.dec = nn.ModuleList([Block(w[i] + w[i - 1], w[i - 1]) for i in range(len(w) - 1, 0, -1)])
        self.head = nn.Conv2d(w[0], NCLS, 1)

    def forward(self, x):
        x = x / 255.0 - 0.5
        skips = []
        for i, b in enumerate(self.enc):
            if i:
                x = F.max_pool2d(x, 2)
            x = b(x)
            skips.append(x)
        for b, s in zip(self.dec, reversed(skips[:-1])):
            x = F.interpolate(x, scale_factor=2, mode="nearest")
            x = b(torch.cat([x, s], 1))
        return self.head(x)


def batch(items, bs, gen):
    xs, ts = [], []
    tr = [it for it in items if not it["val"]]
    for _ in range(bs):
        it = tr[int(torch.randint(len(tr), (1,), generator=gen))]
        n = it["x"].shape[-1]
        r, c = (int(torch.randint(0, n - CROP, (1,), generator=gen)) for _ in range(2))
        xs.append(it["xg"][:, r:r + CROP, c:c + CROP])
        ts.append(it["tg"][r:r + CROP, c:c + CROP])
    x, t = torch.stack(xs).float(), torch.stack(ts).long()
    k = int(torch.randint(4, (1,), generator=gen))
    x, t = torch.rot90(x, k, (2, 3)), torch.rot90(t, k, (1, 2))
    if bool(torch.rand(1, generator=gen) < 0.5):
        x, t = x.flip(3), t.flip(2)
    # Photo brightness and contrast jitter (planes 0-3); masks and the NIR flag untouched.
    g = 1 + 0.2 * (torch.rand(len(x), 1, 1, 1, device=DEV) * 2 - 1)
    o = 20 * (torch.rand(len(x), 1, 1, 1, device=DEV) * 2 - 1)
    x[:, :4] = (x[:, :4] * g + o).clamp(0, 255)
    return x, t


@torch.no_grad()
def predict(model, x):
    """Whole square, as the describer runs it: 512-cell tiles with 64-cell margins."""
    n = x.shape[-1]
    out = torch.zeros(NCLS, n, n, device=DEV)
    core, m = 384, 64
    for r0 in range(0, n, core):
        for c0 in range(0, n, core):
            tile = torch.zeros(1, IN, core + 2 * m, core + 2 * m, device=DEV)
            rs, cs = max(0, r0 - m), max(0, c0 - m)
            re, ce = min(n, r0 + core + m), min(n, c0 + core + m)
            tile[0, :, rs - (r0 - m):re - (r0 - m), cs - (c0 - m):ce - (c0 - m)] = x[:, rs:re, cs:ce].float()
            o = model(tile)[0]
            h, w = min(core, n - r0), min(core, n - c0)
            out[:, r0:r0 + h, c0:c0 + w] = o[:, m:m + h, m:m + w]
    return out


def evaluate(model, items):
    model.eval()
    for it in items:
        if not it["val"]:
            continue
        pr = predict(model, it["xg"]).argmax(0).cpu().numpy()
        t = it["t"]
        k = (t != 255) & (t != 3) & (it["x"][5] < 128)
        acc = (pr[k] == t[k]).mean()
        iou = []
        for i, c in enumerate(("paved", "pervious", "water")):
            a, b = (t == i) & k, (pr == i) & k
            u = (a | b).sum()
            iou.append(f"{c} {((a & b).sum() / u if u else float('nan')):.2f}")
        print(f"  val {it['name']:28s} acc {acc:.3f}  " + " ".join(iou), flush=True)
    model.train()


def fold(conv, bn):
    w = conv.weight.detach().float()
    s = bn.weight.detach() / torch.sqrt(bn.running_var + bn.eps)
    return (w * s[:, None, None, None]).cpu().numpy(), (bn.bias.detach() - bn.running_mean * s).cpu().numpy()


def export(model):
    layers = []
    blobs = []
    for b in list(model.enc) + list(model.dec):
        for conv, bn in ((b[0], b[1]), (b[3], b[4])):
            w, bias = fold(conv, bn)
            layers.append({"cin": int(w.shape[1]), "cout": int(w.shape[0]), "k": 3})
            blobs += [w.ravel(), bias.ravel()]
    w = model.head.weight.detach().cpu().numpy()
    layers.append({"cin": int(w.shape[1]), "cout": int(w.shape[0]), "k": 1})
    blobs += [w.ravel(), model.head.bias.detach().cpu().numpy().ravel()]
    data = np.concatenate(blobs).astype("<f4")
    (MODELS / "surface.bin").write_bytes(data.tobytes())
    json.dump({"widths": WIDTHS, "in": IN, "classes": ["paved", "pervious", "water", "bare"], "input": "x / 255 - 0.5", "layers": layers,
               "floats": int(data.size), "trained": "tools/property/describer_surface.py"}, open(MODELS / "surface.json", "w"), indent=1)
    print(f"surface.bin: {data.size} weights ({data.nbytes / 1e6:.1f} MB)")


def train(a):
    torch.manual_seed(0)
    gen = torch.Generator().manual_seed(0)
    items = load()
    for it in items:
        it["xg"] = torch.from_numpy(it["x"]).to(DEV)
        it["tg"] = torch.from_numpy(it["t"]).to(DEV)
    model = Net().to(DEV)
    steps = a.epochs * a.steps
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, a.lr, total_steps=steps, pct_start=0.1)
    w = torch.tensor([1.0, 1.0, 3.0, 2.0], device=DEV)
    t0 = time.time()
    for step in range(steps):
        x, t = batch(items, a.bs, gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            out = model(x)
        loss = F.cross_entropy(out.float(), t, weight=w, ignore_index=255)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        opt.step()
        sched.step()
        if step % a.steps == a.steps - 1:
            print(f"epoch {step // a.steps + 1} loss {float(loss):.3f} {time.time() - t0:.0f}s", flush=True)
            if (step // a.steps + 1) % 10 == 0:
                evaluate(model, items)
    model.eval()
    evaluate(model, items)
    export(model.float())
    torch.save(model.state_dict(), WORK / "surface.pt")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train"])
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--steps", type=int, default=300)
    ap.add_argument("--bs", type=int, default=16)
    ap.add_argument("--lr", type=float, default=2e-3)
    ap.add_argument("--no-height", action="store_true", help="zero the height plane (the comparison run)")
    a = ap.parse_args()
    NO_HEIGHT = a.no_height
    train(a)
