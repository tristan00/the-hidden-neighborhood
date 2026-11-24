"""Train one lot-segmentation model on one source and score it on whole held-out areas.

  python tools/lots/train.py --source photo --name photo_base [--bw 3 --crop 256 --epochs 12 --tiles 10000 ...]

Every training area is held on the GPU; each step cuts random crops (rotated and flipped) from areas whose crop is
at least a quarter lot. After training, the model runs over each val and test area in overlapping windows and the
area is scored as a whole (metrics.py). The boundary threshold of the instance step is picked on the val areas and
used on the test areas. Results go to DATA/runs/<name>/ (metrics.json, model.pt, preview JPEGs).
"""

import argparse
import json
import math
import sys
import time
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
import torchvision

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, areas  # noqa: E402
import metrics  # noqa: E402

DEV = "cuda"
MEAN = torch.tensor([0.485, 0.456, 0.406]).view(1, 3, 1, 1) * 255
STD = torch.tensor([0.229, 0.224, 0.225]).view(1, 3, 1, 1) * 255


# ------------------------------------------------------------------------------------------------ sources
def load_source(src, a):
    """(C, PX, PX) tensor (uint8, or float16 for elevation) for an area, or None when the source has no data there."""
    d = a.dir
    if src == "photo":
        x = np.load(d / "photo_r.npy")
        return torch.from_numpy(np.ascontiguousarray(x.transpose(2, 0, 1)))
    if src == "footprints":
        return torch.from_numpy(np.load(d / "in_footprints.npy"))
    if src == "osm":
        return torch.from_numpy(np.load(d / "in_osm.npy"))
    if src == "elevation":
        p = d / "ndsm_r.npy"
        if not p.exists():
            return None
        x = np.nan_to_num(np.load(p).astype(np.float32), nan=0.0).clip(0, 30)
        return torch.from_numpy(x[None].astype(np.float16))
    raise ValueError(src)


CHANNELS = {"photo": 3, "footprints": 1, "osm": 9, "elevation": 1}


def norm(src, x):
    x = x.float()
    if src == "photo":
        return (x - MEAN.to(x.device)) / STD.to(x.device)
    if src == "elevation":
        return x / 5.0 - 0.5
    return x * 2 - 1


# ------------------------------------------------------------------------------------------------ model
class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(
            nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
            nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))

    def forward(self, x, skip):
        x = F.interpolate(x, size=skip.shape[-2:], mode="bilinear", align_corners=False)
        return self.conv(torch.cat([x, skip], 1))


class UNet(nn.Module):
    """U-Net on a torchvision ResNet encoder, with a full-resolution branch so 1 m lines survive."""

    def __init__(self, in_ch, enc="resnet34", pretrained=True, n_cls=3):
        super().__init__()
        m = getattr(torchvision.models, enc)(weights="DEFAULT" if pretrained else None)
        if in_ch != 3:
            w = m.conv1.weight.data
            conv = nn.Conv2d(in_ch, 64, 7, 2, 3, bias=False)
            conv.weight.data = w.mean(1, keepdim=True).repeat(1, in_ch, 1, 1) * (3 / in_ch) if pretrained else conv.weight.data
            m.conv1 = conv
        self.stem = nn.Sequential(m.conv1, m.bn1, m.relu)  # 1/2, 64
        self.pool = m.maxpool
        self.l1, self.l2, self.l3, self.l4 = m.layer1, m.layer2, m.layer3, m.layer4
        ch = [64] + [self._out(l) for l in (self.l1, self.l2, self.l3, self.l4)]
        self.full = nn.Sequential(nn.Conv2d(in_ch, 32, 3, padding=1, bias=False), nn.BatchNorm2d(32), nn.ReLU(inplace=True),
                                  nn.Conv2d(32, 32, 3, padding=1, bias=False), nn.BatchNorm2d(32), nn.ReLU(inplace=True))
        self.u4 = Up(ch[4], ch[3], 256)
        self.u3 = Up(256, ch[2], 128)
        self.u2 = Up(128, ch[1], 64)
        self.u1 = Up(64, ch[0], 64)
        self.u0 = Up(64, 32, 32)
        self.head = nn.Conv2d(32, n_cls, 1)

    @staticmethod
    def _out(layer):
        last = layer[-1]
        return (last.conv3 if hasattr(last, "conv3") else last.conv2).out_channels

    def forward(self, x):
        f0 = self.full(x)
        s = self.stem(x)
        e1 = self.l1(self.pool(s))
        e2 = self.l2(e1)
        e3 = self.l3(e2)
        e4 = self.l4(e3)
        d = self.u4(e4, e3)
        d = self.u3(d, e2)
        d = self.u2(d, e1)
        d = self.u1(d, s)
        d = self.u0(d, f0)
        return self.head(d)


# ------------------------------------------------------------------------------------------------ data
class Areas:
    def __init__(self, src, area_list, crop):
        self.src, self.crop = src, crop
        self.x, self.y, self.pos, self.dist = [], [], [], []
        for a in area_list:
            x = load_source(src, a)
            if x is None:
                continue
            L = np.load(a.dir / "labels.npz")
            y = torch.from_numpy(L["cls"])
            self.dist.append(torch.from_numpy(lot_distance(L["lot"])).to(DEV))
            # Crop corners (stride 32) where the crop is at least a quarter lot and under a fifth ignore.
            lotf = ((y == 1) | (y == 2)).float()[None, None]
            ign = (y == 255).float()[None, None]
            k = crop
            lf = F.avg_pool2d(lotf, k, stride=32)[0, 0]
            ig = F.avg_pool2d(ign, k, stride=32)[0, 0]
            ok = torch.nonzero((lf >= 0.25) & (ig < 0.2)) * 32
            if len(ok) == 0:
                self.dist.pop()
                continue
            self.x.append(x.to(DEV))
            self.y.append(y.to(DEV))
            self.pos.append(ok.to(DEV))
            self.names = getattr(self, "names", []) + [a.id]
        self.n = sum(len(p) for p in self.pos)

    def batch(self, bs, gen):
        xs, ys, ds = [], [], []
        ai = torch.randint(len(self.x), (bs,), generator=gen)
        for i in ai.tolist():
            p = self.pos[i][torch.randint(len(self.pos[i]), (1,), generator=gen).item()]
            r, c = p.tolist()
            xs.append(self.x[i][:, r:r + self.crop, c:c + self.crop])
            ys.append(self.y[i][r:r + self.crop, c:c + self.crop])
            ds.append(self.dist[i][r:r + self.crop, c:c + self.crop])
        x = norm(self.src, torch.stack(xs))
        y = torch.stack(ys).long()
        d = torch.stack(ds).float()
        k = int(torch.randint(4, (1,), generator=gen))
        x, y, d = torch.rot90(x, k, (2, 3)), torch.rot90(y, k, (1, 2)), torch.rot90(d, k, (1, 2))
        if torch.rand(1, generator=gen) < 0.5:
            x, y, d = x.flip(3), y.flip(2), d.flip(2)
        if self.src == "photo":  # brightness and contrast per sample
            g = (1 + 0.15 * (torch.rand(len(x), 1, 1, 1, generator=gen) * 2 - 1)).to(DEV)
            b = (0.15 * (torch.rand(len(x), 1, 1, 1, generator=gen) * 2 - 1)).to(DEV)
            x = x * g + b
        return x, y, d


def lot_distance(lot):
    """Metres from each lot pixel to the nearest line of its lot (lines to neighbours and to not-a-lot), capped at
    DMAX; 0 outside lots. float16."""
    from scipy.ndimage import distance_transform_edt

    e = metrics._edges(lot)
    d = distance_transform_edt(~e) * 0.5
    d[lot == 0] = 0
    return np.minimum(d, DMAX).astype(np.float16)


DMAX = 10.0


# ------------------------------------------------------------------------------------------------ inference
@torch.no_grad()
def predict_area(model, src, x, win=512, overlap=128):
    """Softmax probabilities (3, PX, PX) over a whole area, from overlapping windows blended with a tapered weight."""
    model.eval()
    H = W = PX
    step = win - overlap
    n_out = model.head.out_channels
    out = torch.zeros((n_out, H, W), device=DEV)
    wsum = torch.zeros((1, H, W), device=DEV)
    t = torch.linspace(0, math.pi, win, device=DEV)
    w1 = (0.1 + torch.sin(t)).clamp(max=1.0)
    wgt = (w1[:, None] * w1[None, :])[None]
    xs = x.to(DEV)
    starts = list(range(0, H - win, step)) + [H - win]
    for r in starts:
        tiles, rcs = [], []
        for c in starts:
            tiles.append(xs[:, r:r + win, c:c + win])
            rcs.append(c)
        inp = norm(src, torch.stack(tiles))
        def act(z):
            z = z.float()
            parts = [z[:, :3].softmax(1)]
            if z.shape[1] == 4:
                parts.append(torch.sigmoid(z[:, 3:4]) * DMAX)
            return torch.cat(parts, 1)

        with torch.autocast("cuda", dtype=torch.bfloat16):
            p = (act(model(inp)) + act(model(inp.flip(3))).flip(3)) / 2
        for c, pi in zip(rcs, p):
            out[:, r:r + win, c:c + win] += pi * wgt
            wsum[:, r:r + win, c:c + win] += wgt
    return (out / wsum).cpu().numpy()


def preview(path, a, src, prob, pred, cls):
    """Photo (registered) with true lines in green, predicted lot lines in red, 400 m square from the area's centre."""
    ph = np.load(a.dir / "photo_r.npy")
    r0 = c0 = PX // 2 - 400
    n = 800
    img = ph[r0:r0 + n, c0:c0 + n].copy()
    ge = cls[r0:r0 + n, c0:c0 + n] == 2
    pe = metrics._edges(pred[r0:r0 + n, c0:c0 + n])
    a2 = img.copy()
    a2[ge] = (60, 255, 60)
    b2 = img.copy()
    b2[pe] = (255, 50, 50)
    b2[prob[0, r0:r0 + n, c0:c0 + n] >= 0.5] = (b2[prob[0, r0:r0 + n, c0:c0 + n] >= 0.5] * 0.5).astype(np.uint8)
    cv2.imwrite(str(path), cv2.cvtColor(np.concatenate([a2, b2], 1), cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])


# ------------------------------------------------------------------------------------------------ main
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--source", required=True, choices=list(CHANNELS))
    ap.add_argument("--name", required=True)
    ap.add_argument("--enc", default="resnet34")
    ap.add_argument("--pretrained", type=int, default=1)
    ap.add_argument("--crop", type=int, default=256)
    ap.add_argument("--bs", type=int, default=32)
    ap.add_argument("--tiles", type=int, default=10000, help="crops per epoch")
    ap.add_argument("--epochs", type=int, default=12)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--bw", type=float, default=3.0, help="loss weight of the boundary class")
    ap.add_argument("--dice", type=float, default=0.0, help="weight of a soft Dice loss on the boundary class")
    ap.add_argument("--dist", type=float, default=1.0, help="weight of a distance-to-lot-line regression head (0 = none)")
    ap.add_argument("--h", type=float, default=0.6, help="watershed peak height, metres (distance head only)")
    ap.add_argument("--train-regions", default="nl,fr,us,au")
    ap.add_argument("--test-regions", default="nl,fr,us,au")
    ap.add_argument("--test-split", default="test", help="'test', or 'all' to score every area of the test regions")
    ap.add_argument("--seed", type=int, default=0)
    args = ap.parse_args()

    out = DATA / "runs" / args.name
    out.mkdir(parents=True, exist_ok=True)
    torch.manual_seed(args.seed)
    gen = torch.Generator().manual_seed(args.seed)
    tr_regions = args.train_regions.split(",")
    te_regions = args.test_regions.split(",")
    train_areas = [a for a in areas("train") if a.region in tr_regions]
    t0 = time.time()
    data = Areas(args.source, train_areas, args.crop)
    print(f"{args.name}: {len(data.x)} training areas, {data.n} crop positions, loaded in {time.time() - t0:.0f}s", flush=True)

    n_out = 4 if args.dist > 0 else 3
    model = UNet(CHANNELS[args.source], args.enc, bool(args.pretrained), n_out).to(DEV).to(memory_format=torch.channels_last)
    steps_per_epoch = max(1, args.tiles // args.bs)
    total = steps_per_epoch * args.epochs
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=args.lr, total_steps=total, pct_start=0.1)
    wts = torch.tensor([1.0, 1.0, args.bw], device=DEV)
    t1 = time.time()
    model.train()
    log = []
    for step in range(total):
        x, y, dtrue = data.batch(args.bs, gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            logits = model(x.contiguous(memory_format=torch.channels_last))
        logits = logits.float()
        loss = F.cross_entropy(logits[:, :3], y, weight=wts, ignore_index=255)
        if args.dist > 0:
            dp = torch.sigmoid(logits[:, 3]) * DMAX
            on = ((y == 1) | (y == 2)).float()
            loss = loss + args.dist * (F.smooth_l1_loss(dp, dtrue, reduction="none") * on).sum() / on.sum().clamp(min=1)
        if args.dice > 0:
            p = logits[:, :3].softmax(1)[:, 2]
            valid = (y != 255).float()
            tgt = (y == 2).float()
            inter = (p * tgt * valid).sum()
            dice = 1 - (2 * inter + 1) / ((p * valid).sum() + (tgt * valid).sum() + 1)
            loss = loss + args.dice * dice
        opt.zero_grad(set_to_none=True)
        loss.backward()
        opt.step()
        sched.step()
        if (step + 1) % steps_per_epoch == 0:
            log.append({"epoch": (step + 1) // steps_per_epoch, "loss": float(loss.detach()), "s": round(time.time() - t1)})
            print(f"  epoch {(step + 1) // steps_per_epoch} loss {float(loss.detach()):.3f} {time.time() - t1:.0f}s", flush=True)
    train_s = time.time() - t1
    torch.save(model.state_dict(), out / "model.pt")
    del data
    torch.cuda.empty_cache()

    # Score: pick the boundary threshold on val areas, then apply it to the test areas.
    res = {"args": vars(args), "train_s": round(train_s), "log": log, "areas": {}}
    val = [a for a in areas("val") if a.region in te_regions]
    test = [a for a in areas() if a.region in te_regions and (args.test_split == "all" or a.split == "test")]
    if args.test_split == "all":
        val = [a for a in areas("val") if a.region in tr_regions] or val
    thresholds = (args.h,) if args.dist > 0 else (0.05, 0.1, 0.2, 0.3, 0.5)
    probs = {}
    if len(thresholds) == 1:  # nothing to choose: skip the val areas
        val = []
    for a in {x.id: x for x in val + test}.values():
        x = load_source(args.source, a)
        if x is None:
            continue
        probs[a.id] = (a, predict_area(model, args.source, x))
    vs = {t: [] for t in thresholds}
    for a in val:
        if a.id not in probs:
            continue
        L = np.load(a.dir / "labels.npz")
        for t in thresholds:
            s, _ = metrics.score(probs[a.id][1], L["cls"], L["lot"], t)
            vs[t].append(s["lot_score"])
    t_best = max(thresholds, key=lambda t: np.mean(vs[t]) if vs[t] else 0)
    res["t_boundary"] = t_best
    res["val_lot_score"] = {str(t): float(np.mean(v)) if v else None for t, v in vs.items()}
    for a in test:
        if a.id not in probs:
            continue
        L = np.load(a.dir / "labels.npz")
        s, pred = metrics.score(probs[a.id][1], L["cls"], L["lot"], t_best)
        res["areas"][a.id] = s
        preview(out / f"preview_{a.id}.jpg", a, args.source, probs[a.id][1], pred, L["cls"])
        print(f"  {a.id:26s} " + " ".join(f"{k} {v:.3f}" for k, v in s.items() if isinstance(v, float)), flush=True)
    keys = [k for k in next(iter(res["areas"].values())) if isinstance(next(iter(res["areas"].values()))[k], float)] if res["areas"] else []
    res["mean"] = {k: float(np.mean([s[k] for s in res["areas"].values()])) for k in keys}
    json.dump(res, open(out / "metrics.json", "w"), indent=1)
    print(f"{args.name}: train {train_s:.0f}s, mean " + " ".join(f"{k} {v:.3f}" for k, v in res["mean"].items()), flush=True)


if __name__ == "__main__":
    main()
