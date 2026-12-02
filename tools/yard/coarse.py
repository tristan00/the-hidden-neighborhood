import argparse
import copy
import json
import pickle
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
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "lots"))
from data import N, RES, ROOT, SIZE, sites
from holdout_guard import is_train_clean
from targets import A, AREAS
from yardnet import BASE_RARE, CORE_OBJS, COUNTY, DEV, K, OBJECTS, OUT, RUNS, SURE, Ema, Up, f1_of, fix_bgt_road, make_optimizer, shifts_on

RES_C = 0.4
N_C = N // 2
IN_C = 11
MEAN_C = [0.45, 0.45, 0.42, 0.45, 0.10, 0.5, 0.5, 0.15, 0.1, 0.5, 0.05]
STD_C = [0.2, 0.2, 0.2, 0.2, 0.17, 0.5, 0.5, 0.35, 0.3, 0.5, 0.25]
PACK_VER = 1


class UNetCoarse(nn.Module):
    def __init__(self, n_out=K, pretrained=False, dec=(192, 128, 64, 48, 32), full=16):
        super().__init__()
        m = torchvision.models.resnet34(weights="DEFAULT" if pretrained else None)
        w = m.conv1.weight.data
        conv = nn.Conv2d(IN_C, 64, 7, 2, 3, bias=False)
        conv.weight.data = w.mean(1, keepdim=True).repeat(1, IN_C, 1, 1) * 0.3
        conv.weight.data[:, :3] = w
        self.stem = nn.Sequential(conv, m.bn1, m.relu)
        self.pool = m.maxpool
        self.l1, self.l2, self.l3, self.l4 = m.layer1, m.layer2, m.layer3, m.layer4
        self.full = nn.Sequential(
            nn.Conv2d(IN_C, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True),
            nn.Conv2d(full, full, 3, padding=1, bias=False), nn.BatchNorm2d(full), nn.ReLU(inplace=True),
        )
        self.u = nn.ModuleList([Up(512, 256, dec[0]), Up(dec[0], 128, dec[1]), Up(dec[1], 64, dec[2]), Up(dec[2], 64, dec[3]), Up(dec[3], full, dec[4])])
        self.head = nn.Conv2d(dec[4], n_out, 1)
        self.register_buffer("mean", torch.tensor(MEAN_C).view(1, IN_C, 1, 1))
        self.register_buffer("std", torch.tensor(STD_C).view(1, IN_C, 1, 1))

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


def lot_lines(s):
    out = np.zeros((N_C, N_C), np.uint8)
    lp = s.dir / "labels.pkl"
    if not lp.exists():
        return out
    z = pickle.load(open(lp, "rb"))
    recs = z.get("record") or []
    for g, _ in recs:
        if g is None or g.is_empty:
            continue
        for poly in getattr(g, "geoms", [g]):
            if poly.geom_type != "Polygon":
                continue
            xy = np.asarray(poly.exterior.coords, np.float32)
            px = np.round(xy[:, 0] / RES_C).astype(np.int32)
            py = np.round((SIZE - xy[:, 1]) / RES_C).astype(np.int32)
            cv2.polylines(out, [np.stack([px, py], 1)], True, 255, thickness=2, lineType=cv2.LINE_8)
    return out


def height_c(s):
    f = s.dir / "hag.npy"
    if not f.exists():
        z = np.zeros((N_C, N_C), np.uint8)
        return z, z
    raw = np.load(f).astype(np.float32)
    valid = np.isfinite(raw)
    h = np.where(valid, raw, 0.0)
    h_u8 = np.clip(cv2.resize(h, (N_C, N_C), interpolation=cv2.INTER_LINEAR) * 10.0, 0, 255).astype(np.uint8)
    v_u8 = (cv2.resize(valid.astype(np.uint8), (N_C, N_C), interpolation=cv2.INTER_NEAREST) > 0).astype(np.uint8) * 255
    h_u8[v_u8 == 0] = 0
    return h_u8, v_u8


def planes_c(s, zero_photo=False, drop_lidar=False, drop_lots=False):
    p = cv2.resize(np.load(s.dir / "naip.npy"), (N_C, N_C), interpolation=cv2.INTER_LINEAR)
    y = np.load(s.dir / "y.npz")
    h, hf = height_c(s)
    if drop_lidar:
        h[:] = 0
        hf[:] = 0
    bld = (y["building"].reshape(N_C, 2, N_C, 2).max((1, 3)) > 0).astype(np.uint8) * 255
    rd = (y["road"].reshape(N_C, 2, N_C, 2).max((1, 3)) > 0).astype(np.uint8) * 255
    lots = np.zeros((N_C, N_C), np.uint8) if drop_lots else lot_lines(s)
    if zero_photo:
        p = np.zeros((N_C, N_C, 4), np.uint8)
        has_ph = np.zeros((N_C, N_C), np.uint8)
        nir_p = np.zeros((N_C, N_C), np.uint8)
    else:
        has_ph = np.full((N_C, N_C), 255, np.uint8)
        nir = 255 if p[..., 3].any() else 0
        if nir == 0:
            p = p.copy()
            p[..., 3] = 0
        nir_p = np.full((N_C, N_C), nir, np.uint8)
    x = np.stack([p[..., 0], p[..., 1], p[..., 2], p[..., 3], h, nir_p, hf, bld, rd, has_ph, lots])
    t = y["t"][::2, ::2]
    return x, t


def pack_c(s):
    f = s.dir / "pack_coarse.npy"
    mf = s.dir / "pack_coarse_meta.npz"
    if f.exists() and mf.exists() and f.stat().st_mtime > (s.dir / "y.npz").stat().st_mtime:
        z = np.load(mf)
        if int(z["ver"]) == PACK_VER:
            return np.load(f, mmap_mode="r"), z
    x, t_raw = planes_c(s)
    values, t = np.unique(t_raw, return_inverse=True)
    assert len(values) < 256
    out = np.empty((N_C, N_C, 7), np.uint8)
    out[..., :5] = np.moveaxis(x[:5], 0, -1)
    out[..., 5] = (x[7] > 0) | ((x[8] > 0) << 1) | ((x[6] > 0) << 2) | ((x[10] > 0) << 3)
    out[..., 6] = t.reshape(N_C, N_C)
    fg_bits = A["house"] | A["outbuilding"] | A["driveway"] | A["deck"] | A["patio"] | A["pool"]
    fg = (t_raw[::12, ::12] > 0) & ((t_raw[::12, ::12] & ~fg_bits) == 0)
    pts = np.argwhere(fg).astype(np.uint16) * 12
    np.savez(mf, ver=PACK_VER, values=values, nir=x[5, 0, 0], fg=pts)
    np.save(f, out)
    return np.load(f, mmap_mode="r"), np.load(mf)


def augment_c(raw, has_nir, values, gen, dev):
    k = int(torch.randint(0, 8, (1,), generator=gen))
    p = raw.to(dev, non_blocking=True).permute(2, 0, 1)
    p = torch.rot90(p.flip(-1) if k > 3 else p, k % 4, (-2, -1))
    c = p.shape[-1]
    x = torch.empty(IN_C, c, c, device=dev)
    x[:5] = p[:5]
    x[5] = float(has_nir)
    x[6] = ((p[5] >> 2) & 1).float() * 255.0
    x[7] = (p[5] & 1).float() * 255.0
    x[8] = ((p[5] >> 1) & 1).float() * 255.0
    x[9] = 255.0
    x[10] = ((p[5] >> 3) & 1).float() * 255.0
    t = values[p[6].long()]
    u = torch.rand(10, generator=gen).tolist()
    if u[0] < 0.35:
        x[:4] = 0.0
        x[5] = 0.0
        x[9] = 0.0
    else:
        if u[1] < 0.30:
            f = 1.5 if u[2] < 0.6 else 2.2
            low = F.interpolate(x[None, :4], scale_factor=1.0 / f, mode="area")
            x[:4] = F.interpolate(low, size=(c, c), mode="bilinear", align_corners=False)[0]
        gain = (1.0 + 0.4 * (torch.rand(4, generator=gen) - 0.5)).to(dev)
        contrast = 0.75 + 0.5 * u[3]
        shift = 50.0 * (u[4] - 0.5)
        rgb = x[:3]
        x[:3] = ((rgb - 110.0) * contrast + 110.0 + shift).mul(0.5).add(rgb * 0.5 * gain[:3].view(3, 1, 1)).clamp(0.0, 255.0)
        if has_nir > 0 and u[5] >= 0.4:
            nir = x[3]
            x[3] = ((nir - 110.0) * contrast + 110.0 + shift).mul(0.5).add(nir * 0.5 * gain[3]).clamp(0.0, 255.0)
        else:
            x[3] = 0.0
            x[5] = 0.0
    if u[6] < 0.45:
        x[4] = 0.0
        x[6] = 0.0
    else:
        x[4] = x[4] * (x[6] > 0).float()
    if u[7] < 0.15:
        x[7] = 0.0
    if u[8] < 0.15:
        x[8] = 0.0
    if u[9] < 0.35:
        x[10] = 0.0
    return x, t


class DataC:
    def __init__(self, todo, crop, bs, dev=DEV, eu=False):
        self.crop, self.bs, self.dev, self.items = crop, bs, dev, []
        for s in todo:
            x, z = pack_c(s)
            self.items.append(dict(id=s.id, group=COUNTY[s.labels], x=x, fg=z["fg"], values=torch.from_numpy(z["values"]).to(dev), nir=float(z["nir"])))
        if eu:
            from eu_data import EU_TRAIN, pack_eu_coarse
            for name in EU_TRAIN:
                x, z = pack_eu_coarse(name)
                self.items.append(dict(id=name, group="eu", x=x, fg=z["fg"], values=torch.from_numpy(z["values"]).to(dev), nir=float(z["nir"])))
            bgt_root = Path(r"D:\urban_life_data\expanded\bgt_yard")
            if bgt_root.exists():
                for d in sorted(bgt_root.iterdir()):
                    pf, mf = d / "yard_pack_sharp.npy", d / "yard_pack_sharp_meta.npz"
                    if not (pf.exists() and mf.exists()):
                        continue
                    z = np.load(mf)
                    if str(z.get("split", "")) != "train":
                        continue
                    cf, cmf = d / "yard_pack_coarse.npy", d / "yard_pack_coarse_meta.npz"
                    if not (cf.exists() and cmf.exists()):
                        raw = np.load(pf, mmap_mode="r")
                        h2, w2 = raw.shape[0] // 2, raw.shape[1] // 2
                        out = np.empty((h2, w2, 7), np.uint8)
                        out[..., :4] = cv2.resize(np.asarray(raw[..., :4]), (w2, h2), interpolation=cv2.INTER_AREA)
                        out[..., 4] = cv2.resize(np.asarray(raw[..., 4]), (w2, h2), interpolation=cv2.INTER_LINEAR)
                        b5 = np.asarray(raw[..., 5]).reshape(h2, 2, w2, 2)
                        out[..., 5] = (b5 & 1).max((1, 3)) | (((b5 >> 1) & 1).max((1, 3)) << 1) | (((b5 >> 2) & 1).max((1, 3)) << 2)
                        out[..., 6] = np.asarray(raw[::2, ::2, 6])
                        fg = (z["fg"] // 2).astype(np.uint16) if len(z["fg"]) else z["fg"]
                        np.savez(cmf, values=z["values"], nir=z["nir"], fg=fg)
                        np.save(cf, out)
                    cz = np.load(cmf)
                    self.items.append(dict(id=d.name, group="bgt_eu", x=fix_bgt_road(np.load(cf, mmap_mode="r"), rad_px=5), fg=cz["fg"], values=torch.from_numpy(cz["values"]).to(dev), nir=float(cz["nir"])))
        groups = {}
        for it in self.items:
            groups.setdefault(it["group"], []).append(it)
        w = np.array([1.0 / len(groups[it["group"]]) for it in self.items])
        self.w = w / w.sum()
        self.pool = ThreadPoolExecutor(6)
        self.seen = 0
        self.queue = [self.pool.submit(self.load, k) for k in range(6)]
        self.seen = len(self.queue)

    def load(self, seed):
        rng, c = np.random.default_rng(seed), self.crop
        out = []
        for i in rng.choice(len(self.items), self.bs, p=self.w):
            it = self.items[i]
            h = it["x"].shape[0]
            fg = it["fg"]
            if len(fg) > 0 and rng.random() < 0.7:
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
        X, T = [], []
        for i, raw in self.queue.pop(0).result():
            it = self.items[i]
            x, t = augment_c(raw, it["nir"], it["values"], gen, self.dev)
            X.append(x)
            T.append(t)
        return torch.stack(X), torch.stack(T)

    def close(self):
        self.pool.shutdown(wait=False)


def loss_c(o, t):
    o = o.float()
    dev = o.device
    logp = o.log_softmax(1)
    bits = ((t[:, None] >> shifts_on(dev)) & 1).bool()
    n = bits.sum(1)
    out = (bits[:, OUT].sum(1) == len(OUT)) & (n == len(OUT))
    if out.any():
        bits[:, OUT] = bits[:, OUT] & ~out[:, None]
        bits[:, OUT[0]] = bits[:, OUT[0]] | out
        n = bits.sum(1)
    rare = BASE_RARE.to(dev).view(1, K, 1, 1)
    w = torch.where(n == 1, (bits * rare).amax(1), torch.full((o.shape[0], o.shape[2], o.shape[3]), 0.4, device=dev))
    ok = n > 0
    nll = -torch.logsumexp(logp.masked_fill(~bits, -1e4), 1)
    ce = (nll * w * ok).sum() / (w * ok).sum().clamp_min(1.0)
    q = logp.exp()
    sole = bits & (n == 1)[:, None]
    judged = ok[:, None] & (sole | ~bits)
    size_a = ((q + sole) * judged).sum((0, 2, 3))
    here = sole.sum((0, 2, 3)) > 25
    dice = (1.0 - (2.0 * (q * sole).sum((0, 2, 3)) + 25.0) / (size_a + 25.0))[here].mean() if here.any() else ce * 0.0
    return ce + dice


@torch.no_grad()
def predict_c(model, x, win=1024, ov=128, dev=DEV):
    out = torch.zeros(K, N_C, N_C, dtype=torch.half if dev == "cuda" else torch.float32, device=dev)
    cnt = torch.zeros(1, N_C, N_C, dtype=out.dtype, device=dev)
    starts = sorted(set(list(range(0, N_C - win, win - ov)) + [N_C - win]))
    for r in starts:
        for c in starts:
            tile = torch.from_numpy(x[None, :, r:r + win, c:c + win]).to(dev).float()
            with torch.autocast("cuda", dtype=torch.bfloat16, enabled=(dev == "cuda")):
                o = model(tile).float().softmax(1)[0]
            a = ov // 2
            top, left = (a if r else 0), (a if c else 0)
            out[:, r + top:r + win, c + left:c + win] += o[:, top:, left:].to(out.dtype)
            cnt[:, r + top:r + win, c + left:c + win] += 1
    return (out / cnt).argmax(0).cpu().numpy()


def pieces_c(mask, least):
    n, lab, st, _ = cv2.connectedComponentsWithStats(mask.astype(np.uint8), connectivity=4)
    return lab, st, [i for i in range(1, n) if st[i, 4] * (RES_C * RES_C) >= least]


def strict_matched_c(pred, true, least):
    lp, sp, ip = pieces_c(pred, least)
    lt, st, it = pieces_c(true, least)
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


@torch.no_grad()
def evaluate_c(model, todo, zero_photo=False, drop_lidar=False, drop_lots=False, label=""):
    model.eval()
    obj_by, iou_by = {}, {}
    for s in todo:
        x, t = planes_c(s, zero_photo=zero_photo, drop_lidar=drop_lidar, drop_lots=drop_lots)
        pr = predict_c(model, x)
        g = COUNTY[s.labels]
        for c in SURE.get(g, ()) | {"lawn", "canopy", "water", "bare", "grassland", "wetland"}:
            if c not in A:
                continue
            bit = A[c]
            mine = np.isin(pr, [i for i in range(K) if (bit >> i) & 1])
            tc = (t > 0) & ((t & ~bit) == 0)
            if tc.sum() < 500:
                continue
            judged = (t > 0) & (tc | ((t & bit) == 0))
            row = iou_by.setdefault(c, [0, 0])
            row[0] += int((tc & mine).sum())
            row[1] += int(((tc | mine) & judged).sum())
            if c in OBJECTS:
                r = obj_by.setdefault((c, g), np.zeros(3, dtype=np.int64))
                r += strict_matched_c(mine & judged, tc, OBJECTS[c])
    print(f"--- coarse eval [{label}] ---", flush=True)
    core = []
    for c in OBJECTS:
        by = {g: r for (k, g), r in obj_by.items() if k == c}
        if not by:
            continue
        tot = sum(by.values())
        f1 = f1_of(tot[0], tot[1], tot[2])
        iou = iou_by[c][0] / max(iou_by[c][1], 1) if c in iou_by else 0.0
        if c in ("house", "driveway", "parking", "outbuilding", "pool"):
            core.append(f1)
        per = "  ".join(f"{g} {r[0] / max(r[1], 1):3.0%}/{r[0] / max(r[2], 1):3.0%}" for g, r in sorted(by.items()))
        print(f"  {c:12s} IoU {iou:.2f}  F1 {f1:.2f}  ({tot[0] / max(tot[1], 1):3.0%}/{tot[0] / max(tot[2], 1):3.0%} of {int(tot[1]):4d})  {per}", flush=True)
    for c in ("street", "lawn", "canopy", "water", "bare", "grassland", "wetland"):
        if c in iou_by:
            print(f"  {c:12s} IoU {iou_by[c][0] / max(iou_by[c][1], 1):.2f}", flush=True)
    score = float(np.mean(core)) if core else 0.0
    print(f"  >> core score: {score:.4f}", flush=True)
    model.train()
    return score


def ready_c(split):
    todo = sites("train") + sites("house") if split == "train" else sites(split)
    return [s for s in todo if s.labels in COUNTY and (s.dir / "y.npz").exists() and (s.dir / "naip.npy").exists() and (split != "train" or is_train_clean(s.lat, s.lon))]


def train(args):
    out = Path(args.out_dir) / args.name if args.out_dir else RUNS / args.name
    out.mkdir(parents=True, exist_ok=True)
    tr = ready_c("train")
    va = ready_c("val")
    print(f"yard_coarse: {len(tr)} train, {len(va)} val sites @ {RES_C} m/px", flush=True)
    data = DataC(tr, args.crop, args.bs, eu=args.eu)
    model = UNetCoarse(K, pretrained=True).to(DEV)
    if args.init:
        model.load_state_dict(torch.load(RUNS / args.init / "best.pt", map_location=DEV, weights_only=True))
    ema = Ema(model)
    opt = make_optimizer(model, args.lr, 0.25, 1e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, args.steps, eta_min=args.lr * 0.05)
    gen = torch.Generator().manual_seed(args.seed)
    t0 = time.time()
    best = -1.0
    run_loss = 0.0
    for step in range(1, args.steps + 1):
        x, t = data.batch(gen)
        opt.zero_grad(set_to_none=True)
        with torch.autocast("cuda", dtype=torch.bfloat16, enabled=(DEV == "cuda")):
            l = loss_c(model(x), t)
        l.backward()
        nn.utils.clip_grad_norm_(model.parameters(), 2.0)
        opt.step()
        sched.step()
        ema.step(model)
        run_loss += float(l.detach())
        if step % 500 == 0:
            print(f"step {step:5d} loss {run_loss / 500:.3f} {time.time() - t0:.0f}s", flush=True)
            run_loss = 0.0
        if step % args.every == 0 or step == args.steps:
            s_naip = evaluate_c(ema.m, va, zero_photo=False, label=f"val naip @{step}")
            s_zero = evaluate_c(ema.m, va, zero_photo=True, drop_lidar=True, label=f"val zero_photo @{step}")
            comb = 0.6 * s_naip + 0.4 * s_zero
            torch.save(ema.m.state_dict(), out / "model.pt")
            if comb > best:
                best = comb
                torch.save(ema.m.state_dict(), out / "best.pt")
            print(f"  combined={comb:.4f} (naip={s_naip:.4f}, zero={s_zero:.4f}, best={best:.4f})", flush=True)
    data.close()


def do_eval(args):
    m = UNetCoarse(K, pretrained=False).to(DEV)
    m.load_state_dict(torch.load(RUNS / args.name / "best.pt", map_location=DEV, weights_only=True))
    todo = ready_c(args.split)
    evaluate_c(m, todo, zero_photo=False, label=f"{args.split} naip+lidar")
    evaluate_c(m, todo, zero_photo=False, drop_lidar=True, label=f"{args.split} naip_no_lidar")
    evaluate_c(m, todo, zero_photo=True, drop_lidar=True, label=f"{args.split} zero_photo_no_lidar")
    evaluate_c(m, todo, zero_photo=True, drop_lidar=True, drop_lots=True, label=f"{args.split} pure_osm_only")


def do_export(args):
    from export import export, quantised
    base = Path(args.out_dir) if args.out_dir else RUNS
    m = UNetCoarse(K, pretrained=False)
    m.load_state_dict(torch.load(base / args.name / "best.pt", map_location="cpu", weights_only=True))
    m.eval()
    mb = export(m, args.out) / 1e6
    print(f"exported {args.out}: {mb:.2f} MB", flush=True)
    q = quantised(copy.deepcopy(m)).to(DEV).eval()
    todo = ready_c("test")
    evaluate_c(q, todo, zero_photo=False, label="test int8 naip")
    evaluate_c(q, todo, zero_photo=True, drop_lidar=True, label="test int8 zero_photo")


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    tr = sub.add_parser("train")
    tr.add_argument("--name", default="yard_coarse")
    tr.add_argument("--steps", type=int, default=5000)
    tr.add_argument("--every", type=int, default=2500)
    tr.add_argument("--crop", type=int, default=512)
    tr.add_argument("--bs", type=int, default=12)
    tr.add_argument("--lr", type=float, default=4e-4)
    tr.add_argument("--seed", type=int, default=0)
    tr.add_argument("--init")
    tr.add_argument("--eu", action="store_true")
    tr.add_argument("--out_dir")
    ev = sub.add_parser("eval")
    ev.add_argument("--name", default="yard_coarse")
    ev.add_argument("--split", default="test")
    ex = sub.add_parser("export")
    ex.add_argument("--name", default="yard_coarse")
    ex.add_argument("--out_dir")
    ex.add_argument("--out", default=str(Path(__file__).resolve().parents[2] / "crates" / "area_describer" / "models" / "yard_coarse.w8"))
    args = ap.parse_args()
    {"train": train, "eval": do_eval, "export": do_export}[args.cmd](args)


if __name__ == "__main__":
    main()
