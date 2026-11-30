import argparse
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
from data import N, ROOT, Site, sites
from records import HEADS
from targets import A, AREAS, LINES, POINTS

DEV = "cuda"
IN = 9
MEAN = [0.45, 0.45, 0.42, 0.45, 0.10, 0.5, 0.5, 0.15, 0.1]
STD = [0.2, 0.2, 0.2, 0.2, 0.17, 0.5, 0.5, 0.35, 0.3]
MARKS = LINES + POINTS
K, M = len(AREAS), len(MARKS)
NOUT = K + M + sum(map(len, HEADS.values()))
PULL = torch.tensor([6.0] * len(LINES) + [30.0] * (len(POINTS) - 1) + [6.0])
RUNS = ROOT / "runs"
OUT = [AREAS.index(c) for c in ("shed", "garage", "carport", "greenhouse")]
RARE = torch.tensor([1.0, 1.5, 1.5, 2.0, 3.0, 3.0, 4.0, 4.0, 1.0, 4.0, 4.0, 4.0, 4.0, 1.0, 2.0, 1.0, 1.0, 1.5, 1.0, 1.0, 3.0, 3.0, 4.0, 4.0, 4.0, 4.0])


class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
                                  nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))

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
        self.full = nn.Sequential(nn.Conv2d(IN, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True),
                                  nn.Conv2d(full, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True))
        self.u = nn.ModuleList([Up(512, 256, dec[0]), Up(dec[0], 128, dec[1]), Up(dec[1], 64, dec[2]), Up(dec[2], 64, dec[3]), Up(dec[3], full, dec[4])])
        self.head = nn.Conv2d(dec[4], n_out, 1)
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
        return np.zeros((N, N), np.uint8), 0
    h = np.nan_to_num(np.load(f).astype(np.float32))
    return np.clip(cv2.resize(h, (N, N), interpolation=cv2.INTER_LINEAR) * 10, 0, 255).astype(np.uint8), 255


def planes(s, naip=False):
    p = cv2.resize(np.load(s.dir / "naip.npy"), (N, N), interpolation=cv2.INTER_LINEAR) if naip else np.load(s.dir / "photo.npy")
    y = np.load(s.dir / "y.npz")
    h, hf = height(s)
    nir = 255 if p[..., 3].any() else 0
    flag = lambda v: np.full((N, N), v, np.uint8)
    return np.stack([p[..., 0], p[..., 1], p[..., 2], p[..., 3], h, flag(nir), flag(hf), y["building"] * 255, y["road"] * 255]), y


def pack(s):
    f = s.dir / "pack.npy"
    if f.exists() and f.stat().st_mtime > (s.dir / "y.npz").stat().st_mtime:
        return np.load(f, mmap_mode="r")
    x, y = planes(s)
    l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
    m = np.packbits(np.concatenate([l, p, y["solar"][None]]), axis=0)
    values, t = np.unique(np.where(x[:3].sum(0) == 0, 0, y["t"]), return_inverse=True)
    assert len(values) < 256
    out = np.empty((N, N, 11), np.uint8)
    out[..., :5] = np.moveaxis(x[:5], 0, -1)
    out[..., 5] = (y["building"] > 0) | (y["road"] > 0) << 1
    out[..., 6] = t.reshape(N, N)
    out[..., 7:9] = np.moveaxis(m, 0, -1)
    out[..., 9], out[..., 10] = y["house"] & 255, y["house"] >> 8
    np.savez(s.dir / "pack_meta.npz", values=values, nir=x[5, 0, 0], height=x[6, 0, 0])
    np.save(f, out)
    return np.load(f, mmap_mode="r")


class Data:
    def __init__(self, todo, crop, bs):
        self.crop, self.bs, self.items = crop, bs, []
        for s in todo:
            x = pack(s)
            z, y = np.load(s.dir / "pack_meta.npz"), np.load(s.dir / "y.npz")
            self.items.append(dict(id=s.id, x=x, naip=np.load(s.dir / "naip.npy") if (s.dir / "naip.npy").exists() else None, values=torch.from_numpy(z["values"]).to(DEV), attr=torch.from_numpy(y["attr"].astype(np.int64)).to(DEV), flags=(float(z["nir"]), float(z["height"])),
                                   known=torch.tensor([float(k in set(y["known"].tolist())) for k in MARKS])))
        groups = {}
        for it in self.items:
            groups.setdefault(it["id"][:2], []).append(it)
        w = np.array([(0.3 if it["id"][:2] == "sp" else 1.0) / len(groups[it["id"][:2]]) ** 0.5 for it in self.items])
        self.w = w / w.sum()
        self.pool = ThreadPoolExecutor(8)
        self.queue = [self.pool.submit(self.load, k) for k in range(8)]
        self.seen = len(self.queue)

    def load(self, seed):
        rng, c = np.random.default_rng(seed), self.crop
        out = []
        for i in rng.choice(len(self.items), self.bs, p=self.w):
            it = self.items[i]
            r, q = rng.integers(0, (N - c) // 5 + 1, 2) * 5
            x = np.array(it["x"][r:r + c, q:q + c])
            coarse = it["naip"] is not None and rng.random() < 0.4
            if coarse:
                a, b, k = r * 2 // 5, q * 2 // 5, c * 2 // 5
                x[..., :4] = cv2.resize(it["naip"][a:a + k, b:b + k], (c, c), interpolation=cv2.INTER_LINEAR)
            out.append((i, torch.from_numpy(x), coarse))
        return out

    def batch(self, gen):
        self.queue.append(self.pool.submit(self.load, self.seen))
        self.seen += 1
        c = self.crop
        X, T, Y, W, H = [], [], [], [], []
        for i, raw, coarse in self.queue.pop(0).result():
            it = self.items[i]
            k = int(torch.randint(0, 8, (1,), generator=gen))
            p = raw.to(DEV, non_blocking=True).permute(2, 0, 1)
            p = torch.rot90(p.flip(-1) if k > 3 else p, k % 4, (-2, -1))
            x = torch.empty(IN, c, c, device=DEV)
            x[:5] = p[:5]
            x[5], x[6] = it["flags"]
            if coarse:
                x[5] = 255
            x[7], x[8] = (p[5] & 1) * 255.0, (p[5] >> 1) * 255.0
            t = it["values"][p[6].long()]
            m = torch.stack([(p[7 + j // 8] >> (7 - j % 8)) & 1 for j in range(M)]).bool()
            h = it["attr"][p[9].long() + 256 * p[10].long()]
            u = torch.rand(8, generator=gen).tolist()
            if u[0] < 0.35 and not coarse:
                f = 1.5 if u[1] < 0.6 else 3.0
                low = F.interpolate(x[None, :4], scale_factor=1 / f, mode="area")
                x[:4] = F.interpolate(low, size=(c, c), mode="bilinear", align_corners=False)[0]
            gain = 1 + 0.5 * (torch.rand(4, device=DEV) - 0.5)
            x[:4] = ((x[:4] - 110) * (0.7 + 0.6 * u[2]) + 110 + 60 * (u[3] - 0.5)).mul(0.5).add(x[:4] * 0.5 * gain.view(4, 1, 1)).clamp(0, 255)
            if u[4] < 0.4:
                x[3] = 0
                x[5] = 0
            if u[5] < 0.3:
                x[4] = 0
                x[6] = 0
            if u[6] < 0.2:
                x[7] = 0
            if u[7] < 0.2:
                x[8] = 0
            X.append(x)
            T.append(t)
            Y.append(m)
            W.append(it["known"])
            H.append(h)
        return torch.stack(X), torch.stack(T), torch.stack(Y), torch.stack(W).to(DEV), torch.stack(H)

    def weights(self):
        a = torch.cat([it["attr"][1:] for it in self.items])
        counts = [torch.bincount(a[:, i][a[:, i] >= 0], minlength=len(v)).float() for i, v in enumerate(HEADS.values())]
        self.common = [int(n.argmax()) for n in counts]
        return [(n.sum() / n.clamp_min(1) / max(1, (n > 0).sum())).pow(0.5).clamp(0.3, 4) for n in counts]


def loss_fn(o, t, m, known, house, weights):
    o = o.float()
    logp = o[:, :K].log_softmax(1)
    bits = torch.stack([(t >> i) & 1 for i in range(K)], 1).bool()
    n = bits.sum(1)
    w = (bits * RARE.to(o.device).view(1, K, 1, 1)).amax(1)
    out = (bits[:, OUT].sum(1) == n) & (n > 0)
    w = torch.where((n == 1) | out, w, torch.full_like(w, 0.4))
    ok = n > 0
    nll = -torch.logsumexp(logp.masked_fill(~bits, -1e4), 1)
    area = (nll * w * ok).sum() / (w * ok).sum().clamp_min(1)
    q = logp.exp()
    q = torch.cat([q, q[:, OUT].sum(1, keepdim=True)], 1)
    sole = bits & (n == 1)[:, None]
    sole = torch.cat([sole, out[:, None]], 1)
    judged = ok[:, None] & (sole | ~torch.cat([bits, bits[:, OUT].any(1, keepdim=True)], 1))
    size_a = ((q + sole) * judged).sum((0, 2, 3))
    here = sole.sum((0, 2, 3)) > 50
    area = area + (1 - (2 * (q * sole).sum((0, 2, 3)) + 50) / (size_a + 50))[here].mean()
    z = o[:, K:K + M]
    y = m.float()
    bce = F.binary_cross_entropy_with_logits(z, y, reduction="none")
    p = z.sigmoid()
    focal = bce * torch.where(m, (1 - p) ** 2 * PULL.to(o.device)[:, None, None], p ** 2)
    kk = known[:, :, None, None]
    mark = (focal * kk).sum() / (kk.sum() * o.shape[-1] * o.shape[-2]).clamp_min(1)
    inter = (p * y * kk).sum((0, 2, 3))
    size = ((p + y) * kk).sum((0, 2, 3))
    seen = (y * kk).sum((0, 2, 3)) > 0
    dice = (1 - (2 * inter + 1) / (size + 1))[seen].mean() if seen.any() else area * 0
    at, attr = K + M, area * 0
    for i, v in enumerate(HEADS.values()):
        if (house[..., i] >= 0).any():
            attr = attr + F.cross_entropy(o[:, at:at + len(v)], house[..., i], weight=weights[i], ignore_index=-1, label_smoothing=0.05)
        at += len(v)
    return area + 20 * mark + 0.5 * dice + 0.1 * attr


class Ema:
    def __init__(self, m, d=0.999):
        import copy

        self.m, self.d, self.n = copy.deepcopy(m).eval(), d, 0

    def step(self, m):
        self.n += 1
        d = min(self.d, self.n / (self.n + 10))
        for a, b in zip(self.m.state_dict().values(), m.state_dict().values()):
            a.copy_(a * d + b * (1 - d) if a.is_floating_point() else b)


@torch.no_grad()
def predict(model, x, win=1280, ov=160):
    out = torch.zeros(NOUT, N, N, dtype=torch.half, device=DEV)
    cnt = torch.zeros(1, N, N, dtype=torch.half, device=DEV)
    starts = sorted(set(list(range(0, N - win, win - ov)) + [N - win]))
    for r in starts:
        for c in starts:
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = model(torch.from_numpy(x[None, :, r:r + win, c:c + win]).to(DEV).float()).float()
            o = torch.cat([o[:, :K].softmax(1), o[:, K:K + M].sigmoid(), o[:, K + M:].clamp(-20, 20)], 1)[0]
            a = ov // 2
            t, l = (a if r else 0), (a if c else 0)
            out[:, r + t:r + win, c + l:c + win] += o[:, t:, l:].half()
            cnt[:, r + t:r + win, c + l:c + win] += 1
    return out / cnt


def objects(mask, least):
    n, lab, st, _ = cv2.connectedComponentsWithStats(mask.astype(np.uint8), connectivity=8)
    return lab, [i for i in range(1, n) if st[i, cv2.CC_STAT_AREA] * 0.04 >= least], st


def object_scores(pred, true, least):
    lp, ip, sp = objects(pred, least)
    lt, it, st = objects(true, least)

    def hit(lab, ids, stats, other, share):
        ok = 0
        for i in ids:
            x, y, w, h, a = stats[i]
            ok += other[y:y + h, x:x + w][lab[y:y + h, x:x + w] == i].mean() >= share
        return ok

    return hit(lt, it, st, pred, 0.4), len(it), hit(lp, ip, sp, true, 0.4), len(ip)


OBJECTS = {"house": 45, "outbuilding": 4, "shed": 3, "garage": 12, "driveway": 8, "deck": 4, "patio": 4, "steps": 1, "pool": 5, "walk": 4, "shrub": 3, "lawn": 10, "parking": 30}
SURE = {"cc": set(AREAS), "fx": {"house", "driveway", "parking", "deck", "patio", "pool", "walk", "street"}, "ct": {"house", "outbuilding", "driveway", "parking", "pool", "walk", "street"}, "os": {"house", "shed", "garage"},
        "kc": {"house", "outbuilding", "driveway", "parking", "deck", "patio", "pool", "walk", "street", "shrub", "canopy"}}


def evaluate(model, todo, low=0, common=None, naip=False):
    model.eval()
    total, guess = {}, []
    for s in todo:
        x, y = planes(s, naip)
        if low:
            for i in range(4):
                small = cv2.resize(x[i], None, fx=1 / low, fy=1 / low, interpolation=cv2.INTER_AREA)
                x[i] = cv2.resize(small, (N, N), interpolation=cv2.INTER_LINEAR)
        o = predict(model, x)
        pr = o[:K].argmax(0).cpu().numpy()
        t, g = y["t"], s.id[:2]
        for c in SURE.get(g, ()):
            bit, mine = A[c], np.isin(pr, [i for i in range(K) if A[c] >> i & 1])
            tc = (t > 0) & ((t & ~bit) == 0)
            if tc.sum() < 2000:
                continue
            row = total.setdefault(c, [0] * 6)
            may = (t & bit) > 0
            judged = (t > 0) & (tc | ~may)
            row[0] += int((tc & mine).sum())
            row[1] += int(((tc | mine) & judged).sum())
            if c in OBJECTS:
                for k, v in enumerate(object_scores(mine & judged, tc, OBJECTS[c])):
                    row[2 + k] += v
        guess.append(house_votes(o, y))
        known = set(y["known"].tolist())
        l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
        m = np.concatenate([l, p, y["solar"][None]])
        ker = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (11, 11))
        for i, c in enumerate(MARKS):
            if c not in known or m[i].sum() < 50:
                continue
            q = (o[K + i] > 0.5).cpu().numpy().astype(np.uint8)
            row = total.setdefault(c, [0] * 6)
            row[2] += int((m[i] & cv2.dilate(q, ker)).sum())
            row[3] += int(m[i].sum())
            row[4] += int((q & cv2.dilate(m[i].astype(np.uint8), ker)).sum())
            row[5] += int(q.sum())
    for c in list(A) + MARKS:
        if c in total:
            a, b, hit, n, good, made = total[c]
            print(f"  {c:12s} " + (f"IoU {a / max(b, 1):.2f}  " if b else "          ") + (f"found {hit / max(n, 1):4.0%} of {n if c in A else ''}  right {good / max(made, 1):4.0%}" if n else ""), flush=True)
    houses(np.concatenate(guess), common)
    model.train()


def house_votes(o, y):
    n = len(y["attr"])
    idx = torch.from_numpy(y["house"].astype(np.int64)).to(DEV).flatten()
    on = idx > 0
    votes = torch.zeros(n, NOUT - K - M, device=DEV).index_add_(0, idx[on], o[K + M:].flatten(1)[:, on].T.float())
    return np.concatenate([votes.cpu().numpy(), y["attr"]], 1)[1:]


def houses(v, common):
    at, names = 0, list(HEADS)
    for i, k in enumerate(names):
        p, t = v[:, at:at + len(HEADS[k])].argmax(1), v[:, i - len(names)].astype(int)
        at += len(HEADS[k])
        ok = t >= 0
        if ok.sum() < 20:
            continue
        base = np.bincount(t[ok]).argmax() if common is None else common[i]
        each = " ".join(f"{c} {(p[t == j] == j).mean():.2f}({(t == j).sum()})" for j, c in enumerate(HEADS[k]) if (t == j).sum() >= 8)
        print(f"  {k:8s} right {(p[ok] == t[ok]).mean():.2f}  always-{HEADS[k][base]} {(t[ok] == base).mean():.2f}  n {ok.sum()} | {each}", flush=True)


def cuts(o, y, total):
    known = set(y["known"].tolist())
    l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
    m = np.concatenate([l, p, y["solar"][None]])
    ker = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (15, 15))
    for i, c in enumerate(MARKS):
        if c not in known or m[i].sum() < 50:
            continue
        real = m[i].astype(np.uint8)
        near, (n, lab) = cv2.dilate(real, ker), cv2.connectedComponents(real)
        for k in (0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75):
            q = (o[K + i] > k).cpu().numpy().astype(np.uint8)
            row = total.setdefault(c, {}).setdefault(k, [0, 0, 0, 0])
            if c in LINES or c == "solar":
                add = (int((real & cv2.dilate(q, ker)).sum()), int(real.sum()), int((q & near).sum()), int(q.sum()))
            else:
                nq, lq = cv2.connectedComponents(q)
                add = (len(np.unique(lab[cv2.dilate(q, ker) > 0])) - 1, n - 1, len(np.unique(lq[near > 0])) - 1, nq - 1)
            for j, v in enumerate(add):
                row[j] += max(v, 0)


@torch.no_grad()
def tune(model, todo):
    kept, marks = [], {}
    for s in todo:
        x, y = planes(s)
        o = predict(model, x)
        cuts(o, y, marks)
        o = o[:K]
        t = torch.from_numpy(y["t"]).to(DEV)
        sure = [A[c] for c in SURE.get(s.id[:2], ())]
        ok = torch.zeros_like(t, dtype=torch.bool)
        for b in sure:
            ok |= (t > 0) & ((t & ~b) == 0)
        full = (t > 0) & ((t & A["lawn"]) > 0)
        kept.append((o.clamp_min(1e-4).log()[:, ok | full].cpu(), t[ok | full].cpu(), s.id[:2]))
    off = torch.zeros(K, device=DEV)

    def score():
        total = {}
        for o, t, g in kept:
            t = t.to(DEV)
            p = torch.cat([(q.to(DEV).float() + off[:, None]).argmax(0) for q in o.split(4_000_000, 1)])
            for c in SURE.get(g, ()):
                mine = ((A[c] >> p) & 1).bool()
                true = (t & ~A[c]) == 0
                may = (t & A[c]) > 0
                a = total.setdefault(c, [0, 0])
                a[0] += int((mine & true).sum())
                a[1] += int(((mine | true) & (true | ~may)).sum())
        return sum(i / max(u, 1) for i, u in total.values()) / len(total)

    best = score()
    for step in (0.8, 0.4):
        for c in range(AREAS.index("trampoline")):
            for d in (-step, step):
                off[c] += d
                v = score()
                if v > best + 1e-4:
                    best = v
                else:
                    off[c] -= d
    print(f"mean IoU {best:.3f}", {AREAS[i]: round(float(off[i]), 1) for i in range(K) if off[i]})
    model.head.bias[:K] += off
    for c, v in marks.items():
        f = {k: 2 * p * q / max(p + q, 1e-6) for k, (p, q) in ((k, (a / max(b, 1), d / max(e, 1))) for k, (a, b, d, e) in v.items())}
        k = max(f, key=f.get)
        a, b, d, e = v[k]
        print(f"  {c:10s} cut {k:.2f}  found {a / max(b, 1):4.0%}  right {d / max(e, 1):4.0%}")


def ready(split):
    made = [Site(p.name, 0, 0, "train", "patch", "") for p in sorted(ROOT.glob("sp_*"))] if "train" in split else []
    return made + [s for s in sites(split) if (s.dir / "y.npz").exists() and (s.dir / "photo.npy").exists()]


def train(a):
    torch.manual_seed(0)
    gen = torch.Generator().manual_seed(0)
    data = Data(ready("train,house"), a.crop, a.bs)
    weights = data.weights()
    print(len(data.items), "sites", [it["id"] for it in data.items], flush=True)
    model = UNet(pretrained=True).to(DEV).to(memory_format=torch.channels_last)
    if a.init:
        model.load_state_dict(torch.load(RUNS / a.init / "model.pt"))
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-2)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, a.lr, total_steps=a.steps, pct_start=0.05)
    out = RUNS / a.name
    out.mkdir(parents=True, exist_ok=True)
    ema, t0, tot = Ema(model), time.time(), 0.0
    for step in range(1, a.steps + 1):
        x, t, m, k, h = data.batch(gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            o = model(x.contiguous(memory_format=torch.channels_last))
        loss = loss_fn(o, t, m, k, h, weights)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0)
        opt.step()
        sched.step()
        ema.step(model)
        tot += float(loss.detach())
        if step % 500 == 0:
            print(f"step {step} loss {tot / 500:.3f} {time.time() - t0:.0f}s", flush=True)
            tot = 0.0
        if step % a.every == 0 or step == a.steps:
            torch.save(ema.m.state_dict(), out / "model.pt")
            evaluate(ema.m, ready("val"), common=data.common)
            evaluate(ema.m, [s for s in ready("val") if (s.dir / "naip.npy").exists()], common=data.common, naip=True)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "eval", "tune", "export"])
    ap.add_argument("--name", required=True)
    ap.add_argument("--init")
    ap.add_argument("--crop", type=int, default=640)
    ap.add_argument("--bs", type=int, default=12)
    ap.add_argument("--steps", type=int, default=20000)
    ap.add_argument("--every", type=int, default=5000)
    ap.add_argument("--lr", type=float, default=6e-4)
    ap.add_argument("--split", default="val")
    ap.add_argument("--low", type=float, default=0)
    ap.add_argument("--naip", action="store_true")
    a = ap.parse_args()
    if a.step == "train":
        train(a)
    else:
        model = UNet().to(DEV)
        model.load_state_dict(torch.load(RUNS / a.name / ("tuned.pt" if a.step == "export" else "model.pt")))
        if a.step == "tune":
            tune(model.eval(), ready(a.split))
            torch.save(model.state_dict(), RUNS / a.name / "tuned.pt")
            evaluate(model, ready(a.split))
        elif a.step == "export":
            from export import export

            export(model.eval(), Path(__file__).resolve().parents[2] / "crates/area_describer/models/yard.w8")
        else:
            evaluate(model, ready(a.split), a.low, naip=a.naip)
