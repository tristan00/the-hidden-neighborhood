import argparse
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
from data import N, ROOT, sites
from targets import AREAS, LINES, POINTS

DEV = "cuda"
IN = 9
MEAN = [0.45, 0.45, 0.42, 0.45, 0.10, 0.5, 0.5, 0.15, 0.1]
STD = [0.2, 0.2, 0.2, 0.2, 0.17, 0.5, 0.5, 0.35, 0.3]
MARKS = LINES + POINTS
K = len(AREAS)
RUNS = ROOT / "runs"
RARE = torch.tensor([1.0, 1.5, 1.5, 2.0, 3.0, 3.0, 4.0, 4.0, 1.0, 4.0, 1.0, 2.0, 1.0, 1.0, 1.5, 1.0, 1.0, 3.0, 3.0])


class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
                                  nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))

    def forward(self, x, skip):
        return self.conv(torch.cat([F.interpolate(x, scale_factor=2, mode="nearest"), skip], 1))


class UNet(nn.Module):
    def __init__(self, n_out=K + len(MARKS), pretrained=False, dec=(192, 128, 64, 48, 32), full=16):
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


def planes(s):
    p = np.load(s.dir / "photo.npy")
    y = np.load(s.dir / "y.npz")
    h, hf = height(s)
    nir = 255 if p[..., 3].any() else 0
    flag = lambda v: np.full((N, N), v, np.uint8)
    return np.stack([p[..., 0], p[..., 1], p[..., 2], p[..., 3], h, flag(nir), flag(hf), y["building"] * 255, y["road"] * 255]), y


class Data:
    def __init__(self, todo, crop):
        self.crop, self.items = crop, []
        for s in todo:
            x, y = planes(s)
            l, p = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
            m = np.packbits(np.concatenate([l, p, y["solar"][None]]), axis=0)
            known = torch.tensor([float(k in set(y["known"].tolist())) for k in MARKS])
            dead = x[:3].sum(0) == 0
            t = y["t"].copy()
            t[dead] = 0
            self.items.append(dict(id=s.id, x=torch.from_numpy(x), t=torch.from_numpy(t), m=torch.from_numpy(m), known=known))
        groups = {}
        for it in self.items:
            groups.setdefault(it["id"][:2], []).append(it)
        self.w = torch.tensor([1.0 / len(groups[it["id"][:2]]) ** 0.5 for it in self.items])

    def batch(self, bs, gen):
        c = self.crop
        X, T, M, W = [], [], [], []
        for i in torch.multinomial(self.w, bs, True, generator=gen).tolist():
            it = self.items[i]
            r, q = (int(torch.randint(0, N - c + 1, (1,), generator=gen)) for _ in range(2))
            x = it["x"][:, r:r + c, q:q + c].to(DEV, non_blocking=True).float()
            t = it["t"][r:r + c, q:q + c].to(DEV, non_blocking=True)
            b = it["m"][:, r:r + c, q:q + c].to(DEV, non_blocking=True)
            m = torch.stack([(b[k // 8] >> (7 - k % 8)) & 1 for k in range(len(MARKS))]).bool()
            k = int(torch.randint(0, 8, (1,), generator=gen))
            turn = lambda v: torch.rot90(v.flip(-1) if k > 3 else v, k % 4, (-2, -1))
            x, t, m = turn(x), turn(t), turn(m)
            u = torch.rand(8, generator=gen).tolist()
            if u[0] < 0.35:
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
            M.append(m)
            W.append(it["known"])
        return torch.stack(X), torch.stack(T), torch.stack(M), torch.stack(W).to(DEV)


def loss_fn(o, t, m, known):
    o = o.float()
    logp = o[:, :K].log_softmax(1)
    bits = torch.stack([(t >> i) & 1 for i in range(K)], 1).bool()
    n = bits.sum(1)
    w = (bits * RARE.to(o.device).view(1, K, 1, 1)).amax(1)
    w = torch.where(n == 1, w, torch.full_like(w, 0.4))
    ok = n > 0
    nll = -torch.logsumexp(logp.masked_fill(~bits, -1e4), 1)
    area = (nll * w * ok).sum() / (w * ok).sum().clamp_min(1)
    z = o[:, K:]
    y = m.float()
    bce = F.binary_cross_entropy_with_logits(z, y, reduction="none")
    p = z.sigmoid()
    focal = bce * torch.where(m, (1 - p) ** 2 * 6, p ** 2 * 1.0)
    kk = known[:, :, None, None]
    mark = (focal * kk).sum() / (kk.sum() * o.shape[-1] * o.shape[-2]).clamp_min(1)
    inter = (p * y * kk).sum((0, 2, 3))
    size = ((p + y) * kk).sum((0, 2, 3))
    seen = (y * kk).sum((0, 2, 3)) > 0
    dice = (1 - (2 * inter + 1) / (size + 1))[seen].mean() if seen.any() else area * 0
    return area + 20 * mark + 0.5 * dice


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
    out = torch.zeros(K + len(MARKS), N, N, dtype=torch.half, device=DEV)
    cnt = torch.zeros(1, N, N, dtype=torch.half, device=DEV)
    starts = sorted(set(list(range(0, N - win, win - ov)) + [N - win]))
    for r in starts:
        for c in starts:
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = model(torch.from_numpy(x[None, :, r:r + win, c:c + win]).to(DEV).float()).float()
            o = torch.cat([o[:, :K].softmax(1), o[:, K:].sigmoid()], 1)[0]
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


OBJECTS = {"house": 45, "outbuilding": 4, "driveway": 8, "deck": 4, "patio": 4, "steps": 1, "pool": 5, "walk": 4, "shrub": 3, "lawn": 10, "parking": 30}
SURE = {"cc": set(AREAS), "fx": {"house", "driveway", "parking", "deck", "patio", "pool", "walk", "street"}, "ct": {"house", "outbuilding", "driveway", "parking", "pool", "walk", "street"},
        "kc": {"house", "outbuilding", "driveway", "parking", "deck", "patio", "pool", "walk", "street", "shrub", "canopy"}}


def evaluate(model, todo, low=0):
    model.eval()
    total = {}
    for s in todo:
        x, y = planes(s)
        if low:
            for i in range(4):
                small = cv2.resize(x[i], None, fx=1 / low, fy=1 / low, interpolation=cv2.INTER_AREA)
                x[i] = cv2.resize(small, (N, N), interpolation=cv2.INTER_LINEAR)
        o = predict(model, x)
        pr = o[:K].argmax(0).cpu().numpy()
        t, g = y["t"], s.id[:2]
        for c in SURE.get(g, ()):
            i = AREAS.index(c)
            tc = t == 1 << i
            if tc.sum() < 2000:
                continue
            row = total.setdefault(c, [0] * 6)
            may = (t & (1 << i)) > 0
            judged = (t > 0) & (tc | ~may)
            row[0] += int((tc & (pr == i)).sum())
            row[1] += int(((tc | (pr == i)) & judged).sum())
            if c in OBJECTS:
                for k, v in enumerate(object_scores((pr == i) & judged, tc, OBJECTS[c])):
                    row[2 + k] += v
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
    for c in AREAS + MARKS:
        if c in total:
            a, b, hit, n, good, made = total[c]
            print(f"  {c:12s} " + (f"IoU {a / max(b, 1):.2f}  " if b else "          ") + (f"found {hit / max(n, 1):4.0%} of {n if c in AREAS else ''}  right {good / max(made, 1):4.0%}" if n else ""), flush=True)
    model.train()


def ready(split):
    return [s for s in sites(split) if (s.dir / "y.npz").exists() and (s.dir / "photo.npy").exists()]


def train(a):
    torch.manual_seed(0)
    gen = torch.Generator().manual_seed(0)
    data = Data(ready("train"), a.crop)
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
        x, t, m, k = data.batch(a.bs, gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            o = model(x.contiguous(memory_format=torch.channels_last))
        loss = loss_fn(o, t, m, k)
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
            evaluate(ema.m, ready("val"))


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "eval"])
    ap.add_argument("--name", required=True)
    ap.add_argument("--init")
    ap.add_argument("--crop", type=int, default=640)
    ap.add_argument("--bs", type=int, default=12)
    ap.add_argument("--steps", type=int, default=20000)
    ap.add_argument("--every", type=int, default=5000)
    ap.add_argument("--lr", type=float, default=6e-4)
    ap.add_argument("--split", default="val")
    ap.add_argument("--low", type=float, default=0)
    a = ap.parse_args()
    if a.step == "train":
        train(a)
    else:
        model = UNet().to(DEV)
        model.load_state_dict(torch.load(RUNS / a.name / "model.pt"))
        for s in ready(a.split):
            print(s.id)
            evaluate(model, [s], a.low)
        evaluate(model, ready(a.split), a.low)
