import argparse
import pickle
import sys
import time
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
import torchvision
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from data import N, RES, ROOT, SIZE, sites
from targets import building, even_odd, px
from targets import A as AREA

DEV = "cuda"
CROP = 192
HEADS = {
    "roof": ["gable", "hip", "flat", "gambrel", "saltbox", "shed", "mansard"],
    "style": ["colonial", "ranch", "cape", "raised_ranch", "split", "contemporary", "conventional", "townhouse", "multi_family", "bungalow"],
    "wall": ["siding", "brick", "stucco", "stone"],
    "cover": ["asphalt", "tar", "wood", "slate", "metal", "tile"],
    "dormer": ["none", "dormers"],
    "storeys": ["1", "1.5", "2", "3"],
}
RUNS = ROOT / "runs"


def first(text, pairs):
    t = (text or "").lower()
    return next((v for k, v in pairs if k in t), None)


def attributes(s, r):
    if s.labels == "ct":
        roof = first(r.get("roof_structure_description"), [("gambrel", "gambrel"), ("mansard", "mansard"), ("salt", "saltbox"), ("gable/hip", None), ("gable or hip", None), ("gable", "gable"), ("hip", "hip"), ("flat", "flat"), ("shed", "shed")])
        style, walls, cover = r.get("style_desc"), r.get("ext_wall1_description"), r.get("roof_cover_description")
        st = r.get("stories")
        dormer = None
    elif s.labels == "fairfax":
        roof, style, walls, cover = None, r.get("STYLE_DESC"), r.get("EXTWALL_DESC"), r.get("USER13_DESC")
        st = (style or "").split(" ")[0] + (".5" if "1/2" in (style or "") else "")
        dormer = "dormers" if r.get("USER7_DESC") else "none"
    else:
        roof, style, walls, cover, st, dormer = None, r.get("STYLE"), None, None, r.get("STORIES"), None
    try:
        st = float(st)
        st = "1" if st < 1.3 else "1.5" if st < 1.8 else "2" if st < 2.6 else "3"
    except (TypeError, ValueError):
        st = None
    return {
        "roof": roof,
        "style": first(style, [("raised ranch", "raised_ranch"), ("split", "split"), ("bi-level", "split"), ("ranch", "ranch"), ("cape", "cape"), ("colonial", "colonial"), ("contemp", "contemporary"), ("modern", "contemporary"),
                               ("townh", "townhouse"), ("condo", "townhouse"), ("family", "multi_family"), ("bungalow", "bungalow"), ("convention", "conventional"), ("old style", "conventional")]),
        "wall": first(walls, [("brick", "brick"), ("stucco", "stucco"), ("stone", "stone"), ("vinyl", "siding"), ("clap", "siding"), ("wood", "siding"), ("alum", "siding"), ("shin", "siding"), ("frame", "siding"), ("cedar", "siding")]),
        "cover": first(cover, [("slate", "slate"), ("metal", "metal"), ("tile", "tile"), ("tar", "tar"), ("t&g", "tar"), ("rubber", "tar"), ("wood", "wood"), ("shake", "wood"), ("asph", "asphalt"), ("arch", "asphalt"), ("shingle", "asphalt"), ("compos", "asphalt")]),
        "dormer": dormer,
        "storeys": st,
    }


def houses(s):
    z = pickle.load(open(s.dir / "labels.pkl", "rb"))
    rec = z.get("record") or []
    if not rec or not (s.dir / "photo.npy").exists():
        return
    key = {"ct": ("cover", lambda p: p["CateTitle"] == "building"), "fairfax": ("imp", lambda p: p["IMPERVIOUS_TYPE"] == "Building"), "cape": ("bld", lambda p: True)}.get(s.labels)
    if key is None:
        return
    bld = [g if g.is_valid else even_odd(g) for g, p in z[key[0]] if key[1](p)]
    bld = [g for g in bld if g is not None and not g.is_empty]
    tree = STRtree(bld)
    photo = np.load(s.dir / "photo.npy", mmap_mode="r")
    hag = cv2.resize(np.nan_to_num(np.load(s.dir / "hag.npy").astype(np.float32)), (N, N)) if (s.dir / "hag.npy").exists() else np.zeros((N, N), np.float32)
    for g, r in rec:
        g = g if g.is_valid else g.buffer(0)
        own = [bld[i] for i in tree.query(g) if bld[i].centroid.within(g) and bld[i].area >= 45]
        if not own or len(own) > 3:
            continue
        b = max(own, key=lambda q: q.area)
        if b.area > 700:
            continue
        a = attributes(s, r)
        if not any(a.values()):
            continue
        c, q = b.centroid, CROP // 2
        x, y = round(c.x / RES), round((SIZE - c.y) / RES)
        if x < q or y < q or x >= N - q or y >= N - q:
            continue
        m = np.zeros((N, N), np.uint8) if False else None
        box = (slice(y - q, y + q), slice(x - q, x + q))
        poly = max(getattr(b, "geoms", [b]), key=lambda k: k.area)
        m = np.zeros((CROP, CROP), np.uint8)
        cv2.fillPoly(m, [px(poly.exterior.coords) - np.array([(x - q) * 16, (y - q) * 16], np.int32)], 255, shift=4)
        ph = np.array(photo[box])
        if (ph[..., :3].sum(2) == 0).mean() > 0.05:
            continue
        yield np.dstack([ph, np.clip(hag[box] * 10, 0, 255).astype(np.uint8), m]), [HEADS[k].index(a[k]) if a[k] in HEADS[k] else -1 for k in HEADS]


class Net(nn.Module):
    def __init__(self, pretrained=False):
        super().__init__()
        m = torchvision.models.resnet34(weights="DEFAULT" if pretrained else None)
        w = m.conv1.weight.data
        m.conv1 = nn.Conv2d(6, 64, 7, 2, 3, bias=False)
        m.conv1.weight.data = w.mean(1, keepdim=True).repeat(1, 6, 1, 1) * 0.5
        m.conv1.weight.data[:, :3] = w
        m.fc = nn.Identity()
        self.m = m
        self.heads = nn.ModuleDict({k: nn.Linear(512, len(v)) for k, v in HEADS.items()})

    def forward(self, x):
        f = F.dropout(self.m((x / 255 - 0.45) / 0.22), 0.3, self.training)
        return {k: h(f) for k, h in self.heads.items()}


def load(split):
    X, Y, n = [], [], Counter()
    for s in sites(split):
        for x, y in houses(s):
            X.append(x)
            Y.append(y)
            n[s.id] += 1
    print(split, sum(n.values()), "houses", dict(n), flush=True)
    return torch.from_numpy(np.stack(X)).permute(0, 3, 1, 2), torch.tensor(Y)


def train(a):
    torch.manual_seed(0)
    X, Y = load("train,house")
    Xv, Yv = load("val")
    net = Net(True).to(DEV)
    opt = torch.optim.AdamW(net.parameters(), lr=a.lr, weight_decay=5e-2)
    steps = a.epochs * (len(X) // a.bs)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, a.lr, total_steps=steps + 1, pct_start=0.1)
    weight = {}
    for i, k in enumerate(HEADS):
        n = torch.bincount(Y[:, i][Y[:, i] >= 0], minlength=len(HEADS[k])).float()
        weight[k] = (n.sum() / n.clamp_min(1) / max(1, (n > 0).sum())).pow(0.5).clamp(0.3, 4).to(DEV)
    t0 = time.time()
    for ep in range(a.epochs):
        net.train()
        for idx in torch.randperm(len(X)).split(a.bs)[:len(X) // a.bs]:
            x, y = X[idx].to(DEV).float(), Y[idx].to(DEV)
            k = int(torch.randint(0, 8, (1,)))
            x = torch.rot90(x.flip(-1) if k > 3 else x, k % 4, (-2, -1))
            d = int(torch.randint(0, 17, (1,)))
            e = int(torch.randint(0, 17, (1,)))
            x = x[..., d:d + CROP - 16, e:e + CROP - 16].clone()
            x[:, :4] = (x[:, :4] * (0.8 + 0.4 * torch.rand(len(x), 4, 1, 1, device=DEV))).clamp(0, 255)
            x[torch.rand(len(x)) < 0.3, 3] = 0
            x[torch.rand(len(x)) < 0.3, 4] = 0
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = net(x)
            loss = sum(F.cross_entropy(o[h].float(), y[:, i], weight=weight[h], ignore_index=-1, label_smoothing=0.05) for i, h in enumerate(HEADS) if (y[:, i] >= 0).any())
            opt.zero_grad(set_to_none=True)
            loss.backward()
            opt.step()
            sched.step()
        if (ep + 1) % 5 == 0 or ep + 1 == a.epochs:
            print(f"epoch {ep + 1} loss {float(loss.detach()):.2f} {time.time() - t0:.0f}s", flush=True)
            report(net, Xv, Yv, Y)
    (RUNS / a.name).mkdir(parents=True, exist_ok=True)
    torch.save(net.state_dict(), RUNS / a.name / "model.pt")


@torch.no_grad()
def report(net, X, Y, Ytrain):
    net.eval()
    out = {k: [] for k in HEADS}
    for x in X.split(128):
        o = net(x[..., 8:-8, 8:-8].to(DEV).float())
        for k in HEADS:
            out[k].append(o[k].argmax(1).cpu())
    for i, k in enumerate(HEADS):
        p, y = torch.cat(out[k]), Y[:, i]
        ok = y >= 0
        if ok.sum() < 20:
            continue
        common = int(torch.bincount(Ytrain[:, i][Ytrain[:, i] >= 0], minlength=len(HEADS[k])).argmax())
        each = " ".join(f"{c} {float((p[ok & (y == j)] == j).float().mean()):.2f}({int((y == j).sum())})" for j, c in enumerate(HEADS[k]) if (y == j).sum() >= 8)
        print(f"  {k:8s} right {float((p[ok] == y[ok]).float().mean()):.2f}  always-{HEADS[k][common]} {float((y[ok] == common).float().mean()):.2f}  n {int(ok.sum())} | {each}", flush=True)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", default="house_a")
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--bs", type=int, default=64)
    ap.add_argument("--lr", type=float, default=4e-4)
    train(ap.parse_args())
