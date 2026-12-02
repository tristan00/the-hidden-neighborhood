import argparse
import copy
import json
import os
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
import torchvision

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(0, str(Path(__file__).parents[1]))
from data import N, RES, ROOT, sites
from holdout_guard import is_train_clean
from targets import A, AREAS, LINES, POINTS

DEV = "cuda" if torch.cuda.is_available() else "cpu"
IN = 9
MEAN = [0.45, 0.45, 0.42, 0.45, 0.10, 0.5, 0.5, 0.15, 0.1]
STD = [0.2, 0.2, 0.2, 0.2, 0.17, 0.5, 0.5, 0.35, 0.3]
MARKS = LINES + POINTS
ACTIVE_MARKS = ("fence", "hedge", "wall", "curb", "crosswalk", "solar")
ACTIVE_MARK_MASK = torch.tensor([float(c in ACTIVE_MARKS) for c in MARKS])
K, M = len(AREAS), len(MARKS)
NOUT = K + M
PACK_VER = 2
SAVE_EVERY = 250
RUNS = ROOT / "runs"
OUT = [AREAS.index(c) for c in ("shed", "garage", "carport", "greenhouse")]
PHOTO_SHIFT = {"kc": (-1.13, -0.85), "cc": (-0.66, -0.17)}
BASE_RARE = torch.tensor([1.0, 1.5, 1.3, 1.8, 2.5, 2.5, 3.0, 3.0, 1.0, 3.0, 3.0, 3.0, 3.0, 1.0, 1.8, 1.0, 1.0, 1.3, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 3.0, 3.0])
OBJECTS = {"house": 45, "outbuilding": 4, "driveway": 8, "parking": 30, "walk": 4, "patio": 4, "deck": 4, "pool": 5}
CORE_OBJS = ("house", "outbuilding", "driveway", "walk", "patio", "deck", "pool")
SURE = {
    "cc": set(AREAS),
    "fx": {"house", "driveway", "parking", "deck", "patio", "pool", "walk", "street"},
    "ct": {"house", "outbuilding", "driveway", "parking", "pool", "walk", "street"},
    "kc": {"house", "outbuilding", "driveway", "parking", "deck", "patio", "pool", "walk", "street", "shrub", "canopy"},
}
SHIFTS_CACHE = {}


def shifts_on(dev):
    if dev not in SHIFTS_CACHE:
        SHIFTS_CACHE[dev] = torch.arange(K, dtype=torch.int32, device=dev).view(1, K, 1, 1)
    return SHIFTS_CACHE[dev]


class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(
            nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
            nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
        )

    def forward(self, x, skip):
        return self.conv(torch.cat([F.interpolate(x, scale_factor=2, mode="nearest"), skip], 1))


class UNet(nn.Module):
    def __init__(self, n_out=NOUT, pretrained=False, dec=(192, 128, 64, 48, 32), full=16):
        super().__init__()
        m = torchvision.models.resnet34(weights="DEFAULT" if pretrained else None)
        w = m.conv1.weight.data
        conv = nn.Conv2d(IN, 64, 7, 2, 3, bias=False)
        conv.weight.data = w.mean(1, keepdim=True).repeat(1, IN, 1, 1) * 0.3
        conv.weight.data[:, :3] = w
        self.stem = nn.Sequential(conv, m.bn1, m.relu)
        self.pool = m.maxpool
        self.l1, self.l2, self.l3, self.l4 = m.layer1, m.layer2, m.layer3, m.layer4
        self.full = nn.Sequential(
            nn.Conv2d(IN, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True),
            nn.Conv2d(full, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True),
        )
        self.u = nn.ModuleList([Up(512, 256, dec[0]), Up(dec[0], 128, dec[1]), Up(dec[1], 64, dec[2]), Up(dec[2], 64, dec[3]), Up(dec[3], full, dec[4])])
        self.head = nn.Conv2d(dec[4], n_out, 1)
        if n_out > K:
            nn.init.constant_(self.head.bias[K:], -3.5)
        self.register_buffer("mean", torch.tensor(MEAN).view(1, IN, 1, 1))
        self.register_buffer("std", torch.tensor(STD).view(1, IN, 1, 1))

    def forward(self, x):
        x = (x / 255.0 - self.mean) / self.std
        f0 = self.full(x)
        s = self.stem(x)
        e1 = self.l1(self.pool(s))
        e2 = self.l2(e1)
        e3 = self.l3(e2)
        d = self.l4(e3)
        for up, skip in zip(self.u, (e3, e2, e1, s, f0)):
            d = up(d, skip)
        return self.head(d)


def height(s):
    f = s.dir / "hag.npy"
    if not f.exists():
        z = np.zeros((N, N), np.uint8)
        return z, z
    raw = np.load(f).astype(np.float32)
    valid = np.isfinite(raw)
    h = np.where(valid, raw, 0.0)
    h_u8 = np.clip(cv2.resize(h, (N, N), interpolation=cv2.INTER_LINEAR) * 10.0, 0, 255).astype(np.uint8)
    v_u8 = (cv2.resize(valid.astype(np.uint8), (N, N), interpolation=cv2.INTER_NEAREST) > 0).astype(np.uint8) * 255
    h_u8[v_u8 == 0] = 0
    return h_u8, v_u8


def shift_photo(p, site_id):
    sh = PHOTO_SHIFT.get(site_id[:2])
    if sh is None:
        return p
    M = np.float32([[1.0, 0.0, sh[0] / RES], [0.0, 1.0, sh[1] / RES]])
    return cv2.warpAffine(p, M, (N, N), flags=cv2.INTER_LINEAR, borderMode=cv2.BORDER_CONSTANT, borderValue=0)


def planes(s, naip=False):
    if naip:
        p = cv2.resize(np.load(s.dir / "naip.npy"), (N, N), interpolation=cv2.INTER_LINEAR)
    else:
        p = shift_photo(np.load(s.dir / "photo.npy"), s.id)
    y = np.load(s.dir / "y.npz")
    h, hf = height(s)
    nir = 255 if p[..., 3].any() else 0
    if nir == 0:
        p = p.copy()
        p[..., 3] = 0
    nir_plane = np.full((N, N), nir, np.uint8)
    return np.stack([p[..., 0], p[..., 1], p[..., 2], p[..., 3], h, nir_plane, hf, y["building"] * 255, y["road"] * 255]), y


def pack(s):
    f = s.dir / "pack_v2.npy"
    mf = s.dir / "pack_v2_meta.npz"
    if f.exists() and mf.exists() and f.stat().st_mtime > (s.dir / "y.npz").stat().st_mtime:
        z = np.load(mf)
        if int(z["ver"]) == PACK_VER:
            return np.load(f, mmap_mode="r"), z
    x, y = planes(s)
    l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
    m = np.packbits(np.concatenate([l, p, y["solar"][None]]), axis=0)
    t_raw = np.where(x[:3].sum(0) == 0, 0, y["t"])
    values, t = np.unique(t_raw, return_inverse=True)
    assert len(values) < 256
    out = np.empty((N, N, 9), np.uint8)
    out[..., :5] = np.moveaxis(x[:5], 0, -1)
    out[..., 5] = (y["building"] > 0) | ((y["road"] > 0) << 1) | ((x[6] > 0) << 2)
    out[..., 6] = t.reshape(N, N)
    out[..., 7:9] = np.moveaxis(m, 0, -1)
    fg_bits = A["house"] | A["outbuilding"] | A["driveway"] | A["deck"] | A["patio"] | A["pool"]
    fg = ((t_raw[::25, ::25] > 0) & ((t_raw[::25, ::25] & ~fg_bits) == 0)) | (l[0, ::25, ::25] > 0)
    pts = np.argwhere(fg).astype(np.uint16) * 25
    np.savez(mf, ver=PACK_VER, values=values, nir=x[5, 0, 0], fg=pts)
    np.save(f, out)
    return np.load(f, mmap_mode="r"), np.load(mf)


def augment_crop(raw, has_nir, values, known, gen, dev, blur_p=0.25):
    k = int(torch.randint(0, 8, (1,), generator=gen))
    p = raw.to(dev, non_blocking=True).permute(2, 0, 1)
    p = torch.rot90(p.flip(-1) if k > 3 else p, k % 4, (-2, -1))
    c = p.shape[-1]
    x = torch.empty(IN, c, c, device=dev)
    x[:5] = p[:5]
    x[5] = float(has_nir)
    x[6] = ((p[5] >> 2) & 1).float() * 255.0
    x[7] = (p[5] & 1).float() * 255.0
    x[8] = ((p[5] >> 1) & 1).float() * 255.0
    t = values[p[6].long()]
    m = torch.stack([(p[7 + j // 8] >> (7 - j % 8)) & 1 for j in range(M)]).bool()
    u = torch.rand(9, generator=gen).tolist()
    if u[0] < blur_p:
        f = 1.5 if u[1] < 0.7 else 2.5
        low = F.interpolate(x[None, :4], scale_factor=1.0 / f, mode="area")
        x[:4] = F.interpolate(low, size=(c, c), mode="bilinear", align_corners=False)[0]
    gain = (1.0 + 0.4 * (torch.rand(4, generator=gen) - 0.5)).to(dev)
    contrast = 0.75 + 0.5 * u[2]
    shift = 50.0 * (u[3] - 0.5)
    rgb = x[:3]
    x[:3] = ((rgb - 110.0) * contrast + 110.0 + shift).mul(0.5).add(rgb * 0.5 * gain[:3].view(3, 1, 1)).clamp(0.0, 255.0)
    if has_nir > 0 and u[4] >= 0.4:
        nir = x[3]
        x[3] = ((nir - 110.0) * contrast + 110.0 + shift).mul(0.5).add(nir * 0.5 * gain[3]).clamp(0.0, 255.0)
    else:
        x[3] = 0.0
        x[5] = 0.0
    if u[5] < 0.3:
        x[4] = 0.0
        x[6] = 0.0
    else:
        x[4] = x[4] * (x[6] > 0).float()
    if u[6] < 0.2:
        x[7] = 0.0
    if u[7] < 0.2:
        x[8] = 0.0
    return x, t, m, known


def fix_bgt_road(raw, rad_px=10):
    arr = np.array(raw)
    rd = ((arr[..., 5] >> 1) & 1).astype(np.uint8)
    dist = cv2.distanceTransform(rd, cv2.DIST_L2, 5)
    ridge = ((dist > 0) & (dist >= cv2.dilate(dist, np.ones((5, 5), np.uint8)) - 0.5)).astype(np.uint8)
    k = 2 * rad_px + 1
    stripe = (cv2.dilate(ridge, cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (k, k))) > 0).astype(np.uint8)
    arr[..., 5] = (arr[..., 5] & ~np.uint8(2)) | (stripe << 1)
    return arr


class Data:
    def __init__(self, todo, crop, bs, fg_p=0.75, dev=DEV, start_seen=0, eu=False):
        self.crop, self.bs, self.fg_p, self.dev, self.items = crop, bs, fg_p, dev, []
        for s in todo:
            x, z = pack(s)
            y = np.load(s.dir / "y.npz")
            kn = set(y["known"].tolist())
            self.items.append(dict(
                id=s.id, group=COUNTY[s.labels], x=x, fg=z["fg"],
                values=torch.from_numpy(z["values"]).to(dev),
                nir=float(z["nir"]),
                known=torch.tensor([float(c in kn and c in ACTIVE_MARKS) for c in MARKS]),
            ))
        if eu:
            from eu_data import EU_TRAIN, pack_eu_sharp
            for name in EU_TRAIN:
                x, z = pack_eu_sharp(name)
                kn = set(z["known"].tolist())
                self.items.append(dict(
                    id=name, group="eu", x=x, fg=z["fg"],
                    values=torch.from_numpy(z["values"]).to(dev),
                    nir=float(z["nir"]),
                    known=torch.tensor([float(c in kn and c in ACTIVE_MARKS) for c in MARKS]),
                ))
            bgt_root = Path(r"D:\urban_life_data\expanded\bgt_yard")
            if bgt_root.exists():
                for d in sorted(bgt_root.iterdir()):
                    pf, mf = d / "yard_pack_sharp.npy", d / "yard_pack_sharp_meta.npz"
                    if not (pf.exists() and mf.exists()):
                        continue
                    z = np.load(mf)
                    if str(z.get("split", "")) != "train":
                        continue
                    x = fix_bgt_road(np.load(pf, mmap_mode="r"), rad_px=10)
                    kn = set(z["known"].tolist())
                    self.items.append(dict(
                        id=d.name, group="bgt_eu", x=x, fg=z["fg"],
                        values=torch.from_numpy(z["values"]).to(dev),
                        nir=float(z["nir"]),
                        known=torch.tensor([float(c in kn and c in ACTIVE_MARKS) for c in MARKS]),
                    ))
        groups = {}
        for it in self.items:
            groups.setdefault(it["group"], []).append(it)
        g_sum = {g: sum(2.0 if it["known"].any() else 1.0 for it in lst) for g, lst in groups.items()}
        w = np.array([(2.0 if it["known"].any() else 1.0) / g_sum[it["group"]] for it in self.items])
        self.w = w / w.sum()
        self.pool = ThreadPoolExecutor(6)
        self.seen = start_seen
        self.queue = [self.pool.submit(self.load, self.seen + k) for k in range(6)]
        self.seen += len(self.queue)

    def load(self, seed):
        rng, c = np.random.default_rng(seed), self.crop
        out = []
        for i in rng.choice(len(self.items), self.bs, p=self.w):
            it = self.items[i]
            h = it["x"].shape[0]
            fg = it["fg"]
            if len(fg) > 0 and rng.random() < self.fg_p:
                cy, cx = fg[int(rng.integers(0, len(fg)))]
                r = int(np.clip(int(cy) - c // 2 + int(rng.integers(-c // 3, c // 3 + 1)), 0, h - c))
                q = int(np.clip(int(cx) - c // 2 + int(rng.integers(-c // 3, c // 3 + 1)), 0, h - c))
            else:
                r, q = int(rng.integers(0, h - c + 1)), int(rng.integers(0, h - c + 1))
            out.append((i, torch.from_numpy(np.array(it["x"][r:r + c, q:q + c]))))
        return out

    def batch(self, gen):
        self.queue.append(self.pool.submit(self.load, self.seen))
        self.seen += 1
        X, T, Y, W = [], [], [], []
        for i, raw in self.queue.pop(0).result():
            it = self.items[i]
            x, t, m, w = augment_crop(raw, it["nir"], it["values"], it["known"], gen, self.dev)
            X.append(x)
            T.append(t)
            Y.append(m)
            W.append(w)
        return torch.stack(X), torch.stack(T), torch.stack(Y), torch.stack(W).to(self.dev)

    def close(self):
        self.pool.shutdown(wait=False)


def loss_fn(o, t, m, known, rare_pow=1.0, mark_w=3.0, pull=4.0):
    o = o.float()
    dev = o.device
    logp = o[:, :K].log_softmax(1)
    bits = ((t[:, None] >> shifts_on(dev)) & 1).bool()
    n = bits.sum(1)
    out = (bits[:, OUT].sum(1) == len(OUT)) & (n == len(OUT))
    if out.any():
        bits[:, OUT] = bits[:, OUT] & ~out[:, None]
        bits[:, OUT[0]] = bits[:, OUT[0]] | out
        n = bits.sum(1)
    rare = (BASE_RARE.to(dev) ** rare_pow).view(1, K, 1, 1)
    w = (bits * rare).amax(1)
    w = torch.where(n == 1, w, torch.full_like(w, 0.4))
    ok = n > 0
    nll = -torch.logsumexp(logp.masked_fill(~bits, -1e4), 1)
    area_ce = (nll * w * ok).sum() / (w * ok).sum().clamp_min(1.0)
    q = logp.exp()
    sole = bits & (n == 1)[:, None]
    judged = ok[:, None] & (sole | ~bits)
    size_a = ((q + sole) * judged).sum((0, 2, 3))
    here = sole.sum((0, 2, 3)) > 50
    area_dice = (1.0 - (2.0 * (q * sole).sum((0, 2, 3)) + 50.0) / (size_a + 50.0))[here].mean() if here.any() else area_ce * 0.0
    z = o[:, K:]
    y = m.float()
    bce = F.binary_cross_entropy_with_logits(z, y, reduction="none")
    p = z.sigmoid()
    focal = bce * torch.where(m, (1.0 - p) ** 2 * pull, p ** 2)
    kk = (known * ACTIVE_MARK_MASK.to(dev)[None, :])[:, :, None, None]
    mark_focal = (focal * kk).sum() / (kk.sum() * o.shape[-1] * o.shape[-2]).clamp_min(1.0)
    inter = (p * y * kk).sum((0, 2, 3))
    size = ((p + y) * kk).sum((0, 2, 3))
    seen = (y * kk).sum((0, 2, 3)) > 0
    mark_dice = (1.0 - (2.0 * inter + 1.0) / (size + 1.0))[seen].mean() if seen.any() else area_ce * 0.0
    total = area_ce + area_dice + mark_w * mark_focal + mark_dice
    stats = {
        "area_ce": float(area_ce.detach()),
        "area_dice": float(area_dice.detach()),
        "mark_focal": float(mark_focal.detach()),
        "mark_dice": float(mark_dice.detach()),
    }
    return total, stats


class Ema:
    def __init__(self, m, d=0.999):
        self.m, self.d, self.n = copy.deepcopy(m).eval(), d, 0

    def step(self, m):
        self.n += 1
        d = min(self.d, self.n / (self.n + 10.0))
        for a, b in zip(self.m.state_dict().values(), m.state_dict().values()):
            a.copy_(a * d + b * (1.0 - d) if a.is_floating_point() else b)


@torch.no_grad()
def predict(model, x, win=1280, ov=160, dev=DEV):
    out = torch.zeros(NOUT, N, N, dtype=torch.half if dev == "cuda" else torch.float32, device=dev)
    cnt = torch.zeros(1, N, N, dtype=out.dtype, device=dev)
    starts = sorted(set(list(range(0, N - win, win - ov)) + [N - win]))
    for r in starts:
        for c in starts:
            tile = torch.from_numpy(x[None, :, r:r + win, c:c + win]).to(dev).float()
            if dev == "cuda":
                with torch.autocast("cuda", dtype=torch.bfloat16):
                    o = model(tile).float()
            else:
                o = model(tile).float()
            o = torch.cat([o[:, :K].softmax(1), o[:, K:].sigmoid()], 1)[0]
            a = ov // 2
            t, l = (a if r else 0), (a if c else 0)
            out[:, r + t:r + win, c + l:c + win] += o[:, t:, l:].to(out.dtype)
            cnt[:, r + t:r + win, c + l:c + win] += 1
    return out / cnt


def pieces(mask, least):
    n, lab, st, _ = cv2.connectedComponentsWithStats(mask.astype(np.uint8), connectivity=4)
    return lab, st, [i for i in range(1, n) if st[i, 4] * (RES * RES) >= least]


def strict_matched(pred, true, least):
    lp, sp, ip = pieces(pred, least)
    lt, st, it = pieces(true, least)
    hit = 0
    for i in it:
        x, y, w, h, a = st[i]
        box = (slice(y, y + h), slice(x, x + w))
        mine = lt[box] == i
        under = np.bincount(lp[box][mine], minlength=1)
        under[0] = 0
        if len(under) > 1 and under.max():
            j = int(under.argmax())
            hit += int(under[j] / (a + sp[j, 4] - under[j]) >= 0.5)
    return hit, len(it), len(ip)


def f1_of(hit, n_true, n_pred):
    r = hit / max(n_true, 1)
    p = hit / max(n_pred, 1)
    return 2 * p * r / max(p + r, 1e-6)


@torch.no_grad()
def evaluate(model, todo, low=0, naip=False, verbose=True):
    model.eval()
    obj_by = {}
    iou_by = {}
    marks = {}
    ker = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (11, 11))
    for s in todo:
        x, y = planes(s, naip)
        if low:
            for i in range(4):
                small = cv2.resize(x[i], None, fx=1.0 / low, fy=1.0 / low, interpolation=cv2.INTER_AREA)
                x[i] = cv2.resize(small, (N, N), interpolation=cv2.INTER_LINEAR)
        o = predict(model, x)
        pr = o[:K].argmax(0).cpu().numpy()
        t, g = y["t"], COUNTY[s.labels]
        for c in SURE.get(g, ()):
            bit = A[c]
            mine = np.isin(pr, [i for i in range(K) if (bit >> i) & 1])
            tc = (t > 0) & ((t & ~bit) == 0)
            if tc.sum() < 2000:
                continue
            judged = (t > 0) & (tc | ((t & bit) == 0))
            row = iou_by.setdefault(c, [0, 0])
            row[0] += int((tc & mine).sum())
            row[1] += int(((tc | mine) & judged).sum())
            if c in OBJECTS:
                r = obj_by.setdefault((c, g), np.zeros(3, dtype=np.int64))
                r += strict_matched(mine & judged, tc, OBJECTS[c])
        known = set(y["known"].tolist())
        l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
        m = np.concatenate([l, p, y["solar"][None]])
        for i, c in enumerate(MARKS):
            if c not in ACTIVE_MARKS or c not in known or m[i].sum() < 50:
                continue
            q = (o[K + i] > 0.5).cpu().numpy().astype(np.uint8)
            row = marks.setdefault(c, [0, 0, 0, 0])
            row[0] += int((m[i] & cv2.dilate(q, ker)).sum())
            row[1] += int(m[i].sum())
            row[2] += int((q & cv2.dilate(m[i].astype(np.uint8), ker)).sum())
            row[3] += int(q.sum())
    summary = {"objects": {}, "marks": {}, "iou": {}}
    core_f1s = []
    for c in OBJECTS:
        by = {g: r for (k, g), r in obj_by.items() if k == c}
        if not by:
            continue
        tot = sum(by.values())
        f1 = f1_of(tot[0], tot[1], tot[2])
        iou = iou_by[c][0] / max(iou_by[c][1], 1) if c in iou_by else 0.0
        summary["objects"][c] = {
            "f1": round(f1, 4), "iou": round(iou, 4),
            "rec": round(tot[0] / max(tot[1], 1), 4), "prec": round(tot[0] / max(tot[2], 1), 4),
            "by": {g: round(f1_of(r[0], r[1], r[2]), 3) for g, r in sorted(by.items())},
        }
        if c in CORE_OBJS:
            core_f1s.append(f1)
        if verbose:
            per = "  ".join(f"{g} {r[0] / max(r[1], 1):3.0%}/{r[0] / max(r[2], 1):3.0%}" for g, r in sorted(by.items()))
            print(f"  {c:12s} IoU {iou:.2f}  F1 {f1:.2f}  ({tot[0] / max(tot[1], 1):3.0%}/{tot[0] / max(tot[2], 1):3.0%} of {int(tot[1]):4d})  {per}", flush=True)
    mark_f1s = []
    for c in ACTIVE_MARKS:
        if c not in marks:
            continue
        a, b, d, e = marks[c]
        r, p = a / max(b, 1), d / max(e, 1)
        f1 = 2 * p * r / max(p + r, 1e-6)
        summary["marks"][c] = {"f1": round(f1, 4), "rec": round(r, 4), "prec": round(p, 4)}
        mark_f1s.append(f1)
        if verbose:
            print(f"  {c:12s} F1 {f1:.2f}  found {r:3.0%}  right {p:3.0%}", flush=True)
    summary["score"] = round(float(np.mean(core_f1s)) + 0.25 * (float(np.mean(mark_f1s)) if mark_f1s else 0.0), 4)
    if verbose:
        print(f"  >> composite score: {summary['score']:.4f} (obj {np.mean(core_f1s):.3f}, mark {np.mean(mark_f1s) if mark_f1s else 0.0:.3f})", flush=True)
    model.train()
    return summary


COUNTY = {"cape": "cc", "easton": "cc", "fairfax": "fx", "ct": "ct", "king": "kc"}


def ready(split):
    todo = sites("train") + sites("house") if split == "train" else sites(split)
    return [s for s in todo if s.labels in COUNTY and (s.dir / "y.npz").exists() and (s.dir / "photo.npy").exists() and (split != "train" or is_train_clean(s.lat, s.lon))]


def make_optimizer(model, lr, backbone_mult, wd):
    enc = [model.stem, model.l1, model.l2, model.l3, model.l4]
    enc_ids = {id(p) for m in enc for p in m.parameters()}
    groups = [
        {"params": [], "lr": lr * backbone_mult, "weight_decay": wd},
        {"params": [], "lr": lr * backbone_mult, "weight_decay": 0.0},
        {"params": [], "lr": lr, "weight_decay": wd},
        {"params": [], "lr": lr, "weight_decay": 0.0},
    ]
    for p in model.parameters():
        if not p.requires_grad:
            continue
        is_enc = id(p) in enc_ids
        no_decay = p.ndim < 2
        groups[(0 if is_enc else 2) + (1 if no_decay else 0)]["params"].append(p)
    return torch.optim.AdamW([g for g in groups if g["params"]])


def save_ckpt(path, step, best, model, ema, opt, sched, gen, seen):
    tmp = path.with_suffix(".tmp")
    payload = {
        "step": step, "best": best, "seen": seen,
        "model": model.state_dict(), "ema": ema.m.state_dict(),
        "opt": opt.state_dict(), "sched": sched.state_dict(),
        "torch_rng": torch.get_rng_state(), "gen_rng": gen.get_state(),
    }
    if torch.cuda.is_available():
        payload["cuda_rng"] = torch.cuda.get_rng_state_all()
    torch.save(payload, tmp)
    os.replace(tmp, path)


def sanity(a):
    torch.manual_seed(a.seed)
    torch.backends.cudnn.benchmark = True
    gen = torch.Generator().manual_seed(a.seed)
    data = Data(ready("train")[:8], a.crop, 8, fg_p=1.0, dev=DEV)
    fixed = data.batch(gen)
    data.close()
    model = UNet(pretrained=True).to(DEV).to(memory_format=torch.channels_last)
    opt = make_optimizer(model, a.lr, a.backbone_mult, a.wd)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, [g["lr"] for g in opt.param_groups], total_steps=a.steps, pct_start=0.05)
    t0 = time.time()
    x, t, m, k = fixed
    for step in range(1, a.steps + 1):
        with torch.autocast("cuda", dtype=torch.bfloat16) if DEV == "cuda" else torch.no_grad():
            o = model(x.contiguous(memory_format=torch.channels_last))
        loss, st = loss_fn(o, t, m, k, a.rare_pow, a.mark_w, a.pull)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        gn = float(torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0))
        opt.step()
        sched.step()
        if step in (1, 50, 150, a.steps):
            pr = o.detach()[:, :K].argmax(1)
            ious = {}
            for c in ("house", "driveway", "walk", "patio", "deck"):
                bit = A[c]
                mine = ((bit >> pr) & 1).bool()
                tc = (t > 0) & ((t & ~bit) == 0)
                if tc.sum() > 20:
                    judged = (t > 0) & (tc | ((t & bit) == 0))
                    ious[c] = round(float((tc & mine).sum()) / max(float(((tc | mine) & judged).sum()), 1.0), 3)
            print(f"sanity step {step:3d} loss={float(loss.detach()):.3f} ce={st['area_ce']:.3f} dice={st['area_dice']:.3f} mf={st['mark_focal']:.3f} md={st['mark_dice']:.3f} gn={gn:.2f} {time.time() - t0:.1f}s ious={ious}", flush=True)


def train(a):
    torch.manual_seed(a.seed)
    if torch.cuda.is_available():
        torch.cuda.manual_seed_all(a.seed)
    torch.backends.cudnn.benchmark = True
    gen = torch.Generator().manual_seed(a.seed)
    out = Path(a.out_dir) / a.name if a.out_dir else RUNS / a.name
    out.mkdir(parents=True, exist_ok=True)
    train_sites = ready("train")
    val_sites = ready("val")
    train_probe = [next(s for s in train_sites if s.id.startswith(g)) for g in ("cc_", "fx_", "ct_", "kc_")]
    model = UNet(pretrained=True).to(DEV).to(memory_format=torch.channels_last)
    if a.init:
        old = torch.load(RUNS / a.init / "best.pt", map_location=DEV, weights_only=True)
        model.load_state_dict({k: v[:NOUT] if k.startswith("head.") else v for k, v in old.items()})
    opt = make_optimizer(model, a.lr, a.backbone_mult, a.wd)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, [g["lr"] for g in opt.param_groups], total_steps=a.steps, pct_start=0.05)
    ema = Ema(model)
    start, best, start_seen, bad_evals = 0, -1.0, 0, 0
    if a.resume and (out / "last.pt").exists():
        z = torch.load(out / "last.pt", map_location=DEV, weights_only=False)
        for k, v in (("model", model), ("ema", ema.m), ("opt", opt), ("sched", sched)):
            v.load_state_dict(z[k])
        start, best, start_seen = int(z["step"]), float(z["best"]), int(z["seen"])
        ema.n = start
        torch.set_rng_state(z["torch_rng"].cpu())
        gen.set_state(z["gen_rng"].cpu())
        if torch.cuda.is_available() and "cuda_rng" in z:
            torch.cuda.set_rng_state_all([s.cpu() for s in z["cuda_rng"]])
    data = Data(train_sites, a.crop, a.bs, fg_p=a.fg_p, dev=DEV, start_seen=start_seen, eu=a.eu)
    print(f"train={len(train_sites)} val={len(val_sites)} bs={a.bs} crop={a.crop} lr={a.lr} enc={a.lr * a.backbone_mult} mark_w={a.mark_w} pull={a.pull} start={start}", flush=True)
    t0 = time.time()
    acc = {"loss": 0.0, "area_ce": 0.0, "area_dice": 0.0, "mark_focal": 0.0, "mark_dice": 0.0, "gn": 0.0, "n": 0}
    log_path = out / "metrics.jsonl"
    try:
        for step in range(start + 1, a.steps + 1):
            x, t, m, k = data.batch(gen)
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = model(x.contiguous(memory_format=torch.channels_last))
            loss, st = loss_fn(o, t, m, k, a.rare_pow, a.mark_w, a.pull)
            opt.zero_grad(set_to_none=True)
            loss.backward()
            gn = float(torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0))
            opt.step()
            sched.step()
            ema.step(model)
            acc["loss"] += float(loss.detach())
            for key in ("area_ce", "area_dice", "mark_focal", "mark_dice"):
                acc[key] += st[key]
            acc["gn"] += gn
            acc["n"] += 1
            if step % SAVE_EVERY == 0:
                save_ckpt(out / "last.pt", step, best, model, ema, opt, sched, gen, data.seen - len(data.queue))
            if step % a.log_every == 0:
                n = max(acc["n"], 1)
                row = {
                    "type": "train", "step": step, "sec": round(time.time() - t0, 1),
                    "lr": round(opt.param_groups[-1]["lr"], 6),
                    "loss": round(acc["loss"] / n, 4),
                    "area_ce": round(acc["area_ce"] / n, 4), "area_dice": round(acc["area_dice"] / n, 4),
                    "mark_focal": round(acc["mark_focal"] / n, 4), "mark_dice": round(acc["mark_dice"] / n, 4),
                    "gn": round(acc["gn"] / n, 3),
                }
                print(f"step {step:5d} loss {row['loss']:.3f} (ce {row['area_ce']:.3f} dice {row['area_dice']:.3f} mf {row['mark_focal']:.3f} md {row['mark_dice']:.3f}) gn {row['gn']:.2f} lr {row['lr']:.5f} {row['sec']:.0f}s", flush=True)
                with open(log_path, "a", encoding="utf-8") as fp:
                    fp.write(json.dumps(row) + "\n")
                acc = {k: 0.0 for k in acc}
                acc["n"] = 0
            if step % a.every == 0 or step == a.steps:
                print(f"--- val @ step {step} ---", flush=True)
                val_s = evaluate(ema.m, val_sites, verbose=True)
                tr_s = evaluate(ema.m, train_probe, verbose=False)
                print(f"  train_probe score={tr_s['score']:.4f} vs val score={val_s['score']:.4f} (best={best:.4f})", flush=True)
                with open(log_path, "a", encoding="utf-8") as fp:
                    fp.write(json.dumps({"type": "eval", "step": step, "val": val_s, "train_probe": tr_s}) + "\n")
                torch.save(ema.m.state_dict(), out / "model.pt")
                if val_s["score"] > best + 1e-4:
                    best = val_s["score"]
                    bad_evals = 0
                    torch.save(ema.m.state_dict(), out / "best.pt")
                else:
                    bad_evals += 1
                save_ckpt(out / "last.pt", step, best, model, ema, opt, sched, gen, data.seen - len(data.queue))
                if a.patience and bad_evals >= a.patience:
                    print(f"early stop at step {step} (no val gain for {bad_evals} evals, best {best:.4f})", flush=True)
                    break
    finally:
        data.close()


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "eval", "export", "sanity"])
    ap.add_argument("--name", required=True)
    ap.add_argument("--init")
    ap.add_argument("--resume", action="store_true")
    ap.add_argument("--ckpt", default="best.pt")
    ap.add_argument("--crop", type=int, default=640)
    ap.add_argument("--bs", type=int, default=16)
    ap.add_argument("--steps", type=int, default=6000)
    ap.add_argument("--every", type=int, default=1000)
    ap.add_argument("--log_every", type=int, default=250)
    ap.add_argument("--patience", type=int, default=0)
    ap.add_argument("--lr", type=float, default=6e-4)
    ap.add_argument("--backbone_mult", type=float, default=0.25)
    ap.add_argument("--wd", type=float, default=1e-2)
    ap.add_argument("--rare_pow", type=float, default=1.0)
    ap.add_argument("--mark_w", type=float, default=3.0)
    ap.add_argument("--pull", type=float, default=4.0)
    ap.add_argument("--fg_p", type=float, default=0.75)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--split", default="val")
    ap.add_argument("--low", type=float, default=0)
    ap.add_argument("--naip", action="store_true")
    ap.add_argument("--eu", action="store_true")
    ap.add_argument("--out_dir")
    a = ap.parse_args()
    if a.step == "sanity":
        sanity(a)
    elif a.step == "train":
        train(a)
    else:
        model = UNet().to(DEV)
        base = Path(a.out_dir) if a.out_dir else RUNS
        ckpt_path = next((base / a.name / n for n in (a.ckpt, "model.pt") if (base / a.name / n).exists()), base / a.name / a.ckpt)
        state = torch.load(ckpt_path, map_location=DEV, weights_only=True)
        model.load_state_dict({k: v[:NOUT] if k.startswith("head.") else v for k, v in state.items()})
        if a.step == "export":
            sys.path.insert(0, str(Path(__file__).parents[1] / "lots"))
            from export import export

            size_b = export(model.eval(), Path(__file__).resolve().parents[2] / "crates/area_describer/models/yard.w8")
            print(f"exported {ckpt_path} -> yard.w8 ({size_b / 1e6:.2f} MB)", flush=True)
        else:
            evaluate(model, ready(a.split), a.low, naip=a.naip)
