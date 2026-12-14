"""Building attribute classifier on image chips (VIS-011, SRC159): one small CNN with a head per
attribute (roof shape, roof material, wall material, storeys class, style), each head learning only
from buildings whose sources state that attribute (a missing label is no loss). Chips are the
model's input channels (trainlib/inputs.py) cut around each building's centre. Each head is scored
on the test split against always-majority; its claims rank below stated records."""
import json
import os

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

from . import claims as cl
from . import defs, draw, export, inputs
from .features import label_of
from .seg import device

UNKNOWN = -1


def head_label(h, c):
    return label_of({"label": h}, c)


def harvest(m, dump, base):
    side = int(round(m["chip_m"] / dump.px))
    x, present = inputs.build(dump, m["input"])
    n = dump.n
    X, Y = [], []
    heads = m["head"]
    for c, _ in cl.select(m["objects"], dump.claims):
        ys = []
        for h in heads:
            v = head_label(h, c)
            ys.append(h["classes"].index(v) if v in h["classes"] else UNKNOWN)
        if all(y == UNKNOWN for y in ys):
            continue
        s = draw.shape(c["geom"])
        if s is None or s.is_empty:
            continue
        cx, cy = s.centroid.x, s.centroid.y
        col = int((cx + dump.half) / dump.px) - side // 2
        row = int((dump.half - cy) / dump.px) - side // 2
        if row < 0 or col < 0 or row + side > n or col + side > n:
            continue
        X.append(x[:, row:row + side, col:col + side])
        Y.append(ys)
    if not X:
        return {"ok": False, "why": "no building with a stated attribute inside the square"}
    np.savez_compressed(base + ".npz", x=np.stack(X), y=np.array(Y, np.int16))
    Y = np.array(Y)
    return {"ok": True, "chips": len(X), "labelled": {h["name"]: int((Y[:, k] != UNKNOWN).sum()) for k, h in enumerate(heads)}}


class Net(nn.Module):
    def __init__(self, mean, std, heads, base, levels):
        super().__init__()
        c = len(mean)
        self.register_buffer("mean", torch.tensor(mean, dtype=torch.float32).view(1, c, 1, 1))
        self.register_buffer("std", torch.tensor(std, dtype=torch.float32).view(1, c, 1, 1))
        layers, w = [], c
        for i in range(levels):
            o = base << i
            layers += [nn.Conv2d(w, o, 3, padding=1, bias=False), nn.BatchNorm2d(o), nn.ReLU(inplace=True), nn.MaxPool2d(2)]
            w = o
        self.body = nn.Sequential(*layers)
        self.sizes = [len(h["classes"]) for h in heads]
        self.out = nn.Linear(w, sum(self.sizes))
        self.multiple = 1 << levels

    def forward(self, x):
        x = self.body((x / 255.0 - self.mean) / self.std)
        return self.out(F.adaptive_avg_pool2d(x, 1).flatten(1))


def build(m):
    return Net([i["mean"] for i in m["input"]], [i["std"] for i in m["input"]], m["head"], m["arch"]["base"], m["arch"]["levels"])


def load(name, split, tiny):
    d = defs.data_dir(name)
    idx_p = os.path.join(d, "index.json")
    idx = json.load(open(idx_p)) if os.path.exists(idx_p) else {}
    fs = [os.path.join(d, s + ".npz") for s, v in sorted(idx.items()) if v.get("ok") and (tiny or v["split"] == split)]
    if tiny and not fs:
        cd = defs.data_dir("check", name)
        fs = [os.path.join(cd, f) for f in sorted(os.listdir(cd)) if f.endswith(".npz")]
    if not fs:
        return None, None
    zs = [np.load(f) for f in fs]
    return np.concatenate([z["x"] for z in zs]), np.concatenate([z["y"] for z in zs])


def loss_fn(logits, y, sizes):
    tot, k0 = 0.0, 0
    for k, s in enumerate(sizes):
        known = y[:, k] != UNKNOWN
        if known.any():
            tot = tot + F.cross_entropy(logits[known, k0:k0 + s], y[known, k].long())
        k0 += s
    return tot


def head_scores(logits, y, m):
    out, k0 = {}, 0
    for k, h in enumerate(m["head"]):
        s = len(h["classes"])
        known = y[:, k] != UNKNOWN
        yk = y[known, k]
        if known.any():
            pred = logits[known, k0:k0 + s].argmax(1)
            maj = np.bincount(yk, minlength=s).argmax()
            out[h["name"]] = {"accuracy": float((pred == yk).mean()), "majority_accuracy": float((yk == maj).mean()), "rows": int(known.sum())}
        k0 += s
    return out


def train(m, o, cfg, log):
    dev = device(cfg)
    T = m["train"]
    Xtr, Ytr = load(m["name"], "train", o.tiny)
    if Xtr is None:
        raise SystemExit(f"{m['name']}: no harvested chips: run `python tools/labels.py {m['name']}` (or tools/setup.py)")
    Xte, Yte = load(m["name"], "test", o.tiny)
    if Xte is None:
        Xte, Yte = Xtr, Ytr
    net = build(m).to(dev)
    opt = torch.optim.AdamW(net.parameters(), lr=T["lr"], weight_decay=T["weight_decay"])
    g = torch.Generator().manual_seed(0)
    steps = o.steps or (cfg["tiny_steps"] if o.tiny else T["steps"])
    xt, yt = torch.from_numpy(Xtr).float(), torch.from_numpy(Ytr.astype(np.int64))
    net.train()
    for step in range(steps):
        i = torch.randint(len(xt), (T["batch"],), generator=g)
        k = int(torch.randint(8, (1,), generator=g))
        from .augment import dihedral
        xb = dihedral(xt[i], k).to(dev)
        loss = loss_fn(net(xb), yt[i].to(dev), net.sizes)
        opt.zero_grad()
        loss.backward()
        opt.step()
        if (step + 1) % T["eval_every"] == 0:
            log(json.dumps({"step": step + 1, "loss": float(loss)}))
    net.eval()
    with torch.no_grad():
        lg = torch.cat([net(torch.from_numpy(Xte[j:j + T["batch"]]).float().to(dev)).cpu() for j in range(0, len(Xte), T["batch"])]).numpy()
    sc = head_scores(lg, Yte, m)
    path = export.model_path(m["name"], "onnx")
    net = net.cpu()
    side = Xtr.shape[-1]
    torch.onnx.export(net, torch.zeros(1, Xtr.shape[1], side, side), path, input_names=["bytes"], output_names=["logits"], opset_version=17, dynamo=False, dynamic_axes={"bytes": {0: "n"}, "logits": {0: "n"}})
    entry = {"file": os.path.basename(path), "kind": "chips", "tiny": bool(o.tiny), "heads": [{"name": h["name"], "classes": h["classes"]} for h in m["head"]],
             "test_scores": sc, "chips": {"train": int(len(Xtr)), "test": int(len(Xte))}}
    export.record(m["name"], entry)
    return entry
