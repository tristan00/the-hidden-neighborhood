import argparse
import json
import math
import sys
import time
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
import torchvision

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(0, str(Path(__file__).parents[1]))
import score
from common import DATA, RES, areas
from holdout_guard import is_train_clean

DEV = "cuda"
IMG, VEC = 8, 12
IN = IMG + VEC
DMAX = 8.0
RUNS = DATA / "runs"
MEAN = [0.45, 0.45, 0.42, 0.45, 0.10] + [0.5] * 3 + [0.15] * VEC
STD = [0.2, 0.2, 0.2, 0.2, 0.17] + [0.5] * 3 + [0.35] * VEC


class Up(nn.Module):
    def __init__(self, cin, cskip, cout):
        super().__init__()
        self.conv = nn.Sequential(
            nn.Conv2d(cin + cskip, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True),
            nn.Conv2d(cout, cout, 3, padding=1, bias=False), nn.BatchNorm2d(cout), nn.ReLU(inplace=True))

    def forward(self, x, skip):
        return self.conv(torch.cat([F.interpolate(x, scale_factor=2, mode="nearest"), skip], 1))


class UNet(nn.Module):
    def __init__(self, n_out, enc="resnet34", pretrained=True, dec=(192, 128, 64, 40, 24), full=16):
        super().__init__()
        m = getattr(torchvision.models, enc)(weights="DEFAULT" if pretrained else None)
        w = m.conv1.weight.data
        conv = nn.Conv2d(IN, 64, 7, 2, 3, bias=False)
        conv.weight.data = w.mean(1, keepdim=True).repeat(1, IN, 1, 1) * 0.3
        conv.weight.data[:, :3] = w
        m.conv1 = conv
        self.stem = nn.Sequential(m.conv1, m.bn1, m.relu)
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


def edges(ids):
    e = torch.zeros_like(ids, dtype=torch.bool)
    d = ids[..., 1:, :] != ids[..., :-1, :]
    e[..., 1:, :] |= d
    e[..., :-1, :] |= d
    d = ids[..., :, 1:] != ids[..., :, :-1]
    e[..., :, 1:] |= d
    e[..., :, :-1] |= d
    return e


class Data:
    def __init__(self, todo, crop, ground=False):
        self.crop, self.items = crop, []
        for a in todo:
            x = np.load(a.dir / "x.npy", mmap_mode="r")
            if ground:
                g = np.load(a.dir / "g.npz")
                lot, void = g["t"].astype(np.int32), g["high"]
            else:
                y = np.load(a.dir / "y.npz")
                lot, void = score.relabel(y["lot"]), y["void"]
            bits = np.packbits(np.asarray(x[IMG:]) > 127, axis=0)
            it = dict(id=a.id, img=torch.from_numpy(np.array(x[:5])).to(DEV), bits=torch.from_numpy(bits).to(DEV), flags=[bool(x[k].any()) for k in (5, 6, 7)],
                      lot=torch.from_numpy(lot).to(DEV), void=torch.from_numpy(void).to(DEV))
            cover = F.avg_pool2d((it["lot"] > 0).float()[None, None], 128, 32)[0, 0]
            it["pos"] = torch.nonzero(cover > 0.15) * 32 + 64
            if len(it["pos"]):
                self.items.append(it)
        region = {}
        for it in self.items:
            region.setdefault(it["id"].split("_")[0] if it["id"][2] == "_" else it["id"].split("_")[-1], []).append(it)
        w = []
        for it in self.items:
            k = it["id"].split("_")[0] if it["id"][2] == "_" else it["id"].split("_")[-1]
            w.append(1.0 / math.sqrt(len(region[k])))
        self.w = torch.tensor(w)

    def batch(self, bs, gen, aug=True, drop_photo=0.45, drop_lidar=0.50):
        c = self.crop
        X, L, V = [], [], []
        ang = torch.rand(bs, generator=gen)
        for b, k in enumerate(torch.multinomial(self.w, bs, replacement=True, generator=gen).tolist()):
            it = self.items[k]
            p = it["pos"][int(torch.randint(len(it["pos"]), (1,), generator=gen))].tolist()
            H = it["lot"].shape[0]
            th = float(ang[b]) * 2 * math.pi if torch.rand(1, generator=gen) < 0.7 else float(torch.randint(4, (1,), generator=gen)) * math.pi / 2
            zoom = math.exp(float(torch.rand(1, generator=gen) - 0.5) * 0.3)
            fl = -1.0 if torch.rand(1, generator=gen) < 0.5 else 1.0
            jit = (torch.rand(2, generator=gen) - 0.5) * c * 0.6
            cy, cx = p[0] + float(jit[0]), p[1] + float(jit[1])
            half = c / 2 * zoom
            s = 2 / H
            T = torch.tensor([[math.cos(th) * half * s * fl, -math.sin(th) * half * s, (cx * s) - 1], [math.sin(th) * half * s * fl, math.cos(th) * half * s, (cy * s) - 1]])
            r = int(half * 1.5) + 4
            y0, y1, x0, x1 = max(0, int(cy) - r), min(H, int(cy) + r), max(0, int(cx) - r), min(H, int(cx) + r)
            if y1 - y0 < 8 or x1 - x0 < 8:
                y0, y1, x0, x1 = 0, H, 0, H
            hh, ww = y1 - y0, x1 - x0
            T2 = torch.stack([(T[0] + torch.tensor([0, 0, 1.0])) * H / ww, (T[1] + torch.tensor([0, 0, 1.0])) * H / hh])
            T2[0, 2] -= 2 * x0 / ww + 1
            T2[1, 2] -= 2 * y0 / hh + 1
            g = F.affine_grid(T2[None].to(DEV), (1, 1, c, c), align_corners=False)
            img = F.grid_sample(it["img"][None, :, y0:y1, x0:x1].float(), g, mode="bilinear", align_corners=False)
            jd = (torch.randint(-2, 3, (2,), generator=gen)).tolist()
            img[:, :4] = torch.roll(img[:, :4], jd, (2, 3)) if torch.rand(1, generator=gen) < 0.4 else img[:, :4]
            nn_ = lambda t: F.grid_sample(t[None, None].float(), g, mode="nearest", align_corners=False)[0, 0]
            raw = it["bits"][:, y0:y1, x0:x1]
            b2 = F.grid_sample(raw[None].float(), g, mode="nearest", align_corners=False)[0].to(torch.uint8)
            vec = torch.stack([(b2[i // 8] >> (7 - i % 8)) & 1 for i in range(VEC)]).float() * 255
            fl3 = torch.tensor(it["flags"], dtype=torch.float32, device=DEV).view(3, 1, 1).expand(3, c, c) * 255
            x = torch.cat([img[0], fl3, vec])
            u = torch.rand(8, generator=gen).tolist()
            if u[0] < drop_photo:
                x[:4] = 0
                x[5:7] = 0
            elif u[1] < 0.35:
                x[3] = 0
                x[6] = 0
            if u[2] < drop_lidar:
                x[4] = 0
                x[7] = 0
            if u[3] < 0.25:
                x[IMG + 10] = 0
            if u[4] < 0.25:
                x[IMG + 6:IMG + 10] = 0
            if u[5] < 0.04:
                x[IMG + 2:IMG + 6] = 0
            if u[6] < 0.06:
                x[IMG:IMG + 2] = 0
                x[IMG + 11] = 0
            if u[7] < 0.3:
                x[IMG + 4] = 0
            ph = x[5] > 0
            gain = (0.7 + 0.6 * torch.rand(4, 1, 1, generator=gen)).to(DEV)
            off = ((torch.rand(4, 1, 1, generator=gen) - 0.5) * 50).to(DEV)
            if torch.rand(1, generator=gen) < 0.2:
                x[:4] = F.avg_pool2d(x[None, :4], 3, 1, 1)[0]
            keep = (x[:4] > 0) & ph
            x[:4] = torch.where(keep, (x[:4] * gain + off).clamp(1, 255), x[:4])
            if x[6].max() == 0:
                x[3] = 0
            X.append(x)
            L.append(nn_(it["lot"][y0:y1, x0:x1]).long())
            V.append(nn_(it["void"][y0:y1, x0:x1]) > 0.5)
        return torch.stack(X), torch.stack(L), torch.stack(V)


def gpu_dist(e, n=16):
    d = torch.full(e.shape, float(n), device=e.device)
    cur = e[:, None].float()
    d[e] = 0
    for k in range(1, n):
        cur = F.max_pool2d(cur, 3, 1, 1) if k % 2 else torch.maximum(F.max_pool2d(cur, (3, 1), 1, (1, 0)), F.max_pool2d(cur, (1, 3), 1, (0, 1)))
        new = (cur[:, 0] > 0) & (d == n)
        d[new] = float(k)
    return d * RES


def loss_fn(out, lot, void):
    out = out.float()
    e = edges(lot)
    ok = ~void
    inside = lot > 0
    lm = F.binary_cross_entropy_with_logits(out[:, 0], inside.float(), reduction="none")
    lm = (lm * ok).sum() / ok.sum().clamp_min(1)
    nv = F.max_pool2d(void[:, None].float(), 5, 1, 2)[:, 0] == 0
    ed = e.float()
    lb = F.binary_cross_entropy_with_logits(out[:, 1], ed, reduction="none", pos_weight=torch.tensor(4.0, device=out.device))
    lb = (lb * nv).sum() / nv.sum().clamp_min(1)
    p = torch.sigmoid(out[:, 1])
    dice = 1 - (2 * (p * ed * nv).sum() + 1) / (((p + ed) * nv).sum() + 1)
    d = gpu_dist(e).clamp(max=DMAX)
    on = inside & nv
    ld = (F.smooth_l1_loss(torch.sigmoid(out[:, 2]) * DMAX, d, reduction="none", beta=0.5) * on).sum() / on.sum().clamp_min(1)
    return lm + lb + 0.5 * dice + 0.7 * ld, (float(lm), float(lb), float(ld))


def act(z):
    z = z.float().sigmoid()
    return torch.stack([z[:, 0], z[:, 1], z[:, 2]], 1)


@torch.no_grad()
def predict(model, x, win=1024, ov=128, flips=2):
    H, W = x.shape[-2:]
    out, ws = torch.zeros(3, H, W, device=DEV), torch.zeros(1, H, W, device=DEV)
    t = torch.linspace(0, math.pi, win, device=DEV)
    w1 = (0.05 + torch.sin(t)).clamp(max=1.0)
    wt = w1[:, None] * w1[None]
    starts = sorted(set(list(range(0, max(1, H - win), win - ov)) + [H - win]))
    for r in starts:
        for c in starts:
            xx = x[None, :, r:r + win, c:c + win].to(DEV).float()
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = act(model(xx))
                if flips > 1:
                    o = (o + act(model(xx.flip(3))).flip(3)) / 2
            out[:, r:r + win, c:c + win] += o[0] * wt
            ws[:, r:r + win, c:c + win] += wt
    return out / ws


def watershed(prob, h=0.06):
    from scipy import ndimage as ndi
    from skimage.morphology import h_maxima
    from skimage.segmentation import watershed as ws

    lot = prob[0] > 0.5
    d = ndi.gaussian_filter(prob[2] - 0.5 * prob[1], 1.0)
    mk, _ = ndi.label(h_maxima(d.astype(np.float32), h) & lot)
    return ws(-d, mk, mask=lot).astype(np.int32)


@torch.no_grad()
def square_probs(model, x, sq=400.0, flips=2):
    n = int(sq / RES)
    k = x.shape[-1] // n
    out = []
    for r in range(k):
        for c in range(k):
            xx = x[None, :, r * n:(r + 1) * n, c * n:(c + 1) * n].to(DEV).float()
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = act(model(xx))
                if flips > 1:
                    o = (o + act(model(xx.flip(3))).flip(3)) / 2
            out.append((o[0] * 255).round().to(torch.uint8).cpu().numpy())
    return np.stack(out)


def polygons(model, todo, tag, flips=2, drop=None):
    from concurrent.futures import ThreadPoolExecutor

    import harness

    model.eval()
    out = DATA / "scores" / tag
    out.mkdir(parents=True, exist_ok=True)
    jobs = []
    for a in todo:
        x = torch.from_numpy(np.load(a.dir / "x.npy"))
        if drop:
            x[list(drop)] = 0
        square_probs(model, x, flips=flips).tofile(out / f"{a.id}.bin")
        jobs.append(a)
    with ThreadPoolExecutor(8) as ex:
        list(ex.map(lambda a: harness.run("lots", a, 400, out / f"{a.id}.json", out / f"{a.id}.bin"), jobs))
    return {a.id: score.score(a, json.load(open(out / f"{a.id}.json"))) for a in todo}


def evaluate(model, todo, flips=1, drop=None):
    model.eval()
    res = {}
    for a in todo:
        x = torch.from_numpy(np.load(a.dir / "x.npy"))
        if drop:
            x = x.clone()
            x[list(drop)] = 0
        y = np.load(a.dir / "y.npz")
        prob = predict(model, x, flips=flips).cpu().numpy()
        t = score.Tally()
        rows = {(round(r["x"]), round(r["y"])): r for r in json.load(open(DATA / "scores" / "rule" / f"{a.id}.json"))} if (DATA / "scores" / "rule" / f"{a.id}.json").exists() else {}
        n = int(400 / RES)
        for dx, dy, lot, void in score.area_squares(a, y, 400.0):
            if (lot > 0).mean() < 0.1:
                continue
            c0, r0 = int(dx / RES), int((a.size - dy - 400) / RES)
            pr = watershed(prob[:, r0:r0 + n, c0:c0 + n])
            hs = rows.get((round(dx), round(dy)), {"homes": []})["homes"]
            t.add(pr, score.relabel(lot), void > 0, [(np.mean([p[0] for p in h]) - dx, np.mean([p[1] for p in h]) - dy) for h in hs])
        res[a.id] = t
    model.train()
    return res


class Ema:
    def __init__(self, model, decay=0.999):
        import copy

        self.m, self.d, self.n = copy.deepcopy(model).eval(), decay, 0

    @torch.no_grad()
    def step(self, model):
        self.n += 1
        d = min(self.d, self.n / (self.n + 10.0))
        for a, b in zip(self.m.state_dict().values(), model.state_dict().values()):
            if a.dtype.is_floating_point:
                a.lerp_(b, 1.0 - d)
            else:
                a.copy_(b)


def mean_pq(res):
    return float(np.mean([t.out()["pq"] for t in res.values()]))


def train(args):
    torch.manual_seed(args.seed)
    gen = torch.Generator().manual_seed(args.seed)
    ready = [a for a in areas("train") if (a.dir / "x.npy").exists() and (a.dir / "y.npz").exists() and is_train_clean(a.lat, a.lon)]
    val = [a for a in areas("val") if (a.dir / "x.npy").exists() and (a.dir / "y.npz").exists()]
    data = Data(ready, args.crop)
    print(f"{len(data.items)} training areas, {len(val)} val areas, drop_photo={args.drop_photo}, drop_lidar={args.drop_lidar}", flush=True)
    model = UNet(3, args.enc).to(DEV).to(memory_format=torch.channels_last)
    if args.init:
        p = RUNS / args.init / "best.pt"
        if not p.exists():
            p = RUNS / args.init / "model.pt"
        model.load_state_dict(torch.load(p, map_location=DEV, weights_only=True))
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-2)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, args.lr, total_steps=args.steps, pct_start=0.05)
    out = Path(args.out_dir) / args.name if args.out_dir else RUNS / args.name
    out.mkdir(parents=True, exist_ok=True)
    t0, tot, best = time.time(), np.zeros(4), -1.0
    model.train()
    ema = Ema(model)
    for step in range(1, args.steps + 1):
        x, lot, void = data.batch(args.bs, gen, drop_photo=args.drop_photo, drop_lidar=args.drop_lidar)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            o = model(x.contiguous(memory_format=torch.channels_last))
        loss, parts = loss_fn(o, lot, void)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0)
        opt.step()
        sched.step()
        ema.step(model)
        tot += np.array([float(loss), *parts])
        if step % 500 == 0:
            print(f"step {step} loss {tot[0] / 500:.3f} mask {tot[1] / 500:.3f} line {tot[2] / 500:.3f} dist {tot[3] / 500:.3f} {time.time() - t0:.0f}s", flush=True)
            tot[:] = 0
        if step % args.every == 0 or step == args.steps:
            torch.save(ema.m.state_dict(), out / "model.pt")
            r_all = evaluate(ema.m, val)
            r_vec = evaluate(ema.m, val, drop=(0, 1, 2, 3, 4, 5, 6, 7))
            print(f"--- val all_inputs @ {step} ---", flush=True)
            score.table(r_all)
            print(f"--- val no_photo_no_lidar @ {step} ---", flush=True)
            score.table(r_vec)
            comb = 0.5 * mean_pq(r_all) + 0.5 * mean_pq(r_vec)
            print(f"combined PQ: {comb:.4f} (all {mean_pq(r_all):.4f}, vec {mean_pq(r_vec):.4f}, best {best:.4f})", flush=True)
            if comb > best + 1e-4:
                best = comb
                torch.save(ema.m.state_dict(), out / "best.pt")
            sys.stdout.flush()


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "eval"])
    ap.add_argument("--name", required=True)
    ap.add_argument("--enc", default="resnet34")
    ap.add_argument("--init")
    ap.add_argument("--crop", type=int, default=512)
    ap.add_argument("--bs", type=int, default=12)
    ap.add_argument("--steps", type=int, default=12000)
    ap.add_argument("--every", type=int, default=4000)
    ap.add_argument("--lr", type=float, default=6e-4)
    ap.add_argument("--drop_photo", type=float, default=0.45)
    ap.add_argument("--drop_lidar", type=float, default=0.50)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--split", default="test")
    ap.add_argument("--out_dir")
    args = ap.parse_args()
    if args.step == "train":
        train(args)
    else:
        model = UNet(3, args.enc, False).to(DEV)
        p = RUNS / args.name / "best.pt"
        if not p.exists():
            p = RUNS / args.name / "model.pt"
        model.load_state_dict(torch.load(p, map_location=DEV, weights_only=True))
        todo = [a for a in areas(args.split) if (a.dir / "x.npy").exists() and (a.dir / "y.npz").exists()]
        score.table(evaluate(model, todo, flips=2))
        score.table(polygons(model, todo, args.name))
