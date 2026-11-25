"""Multi-source segmentation networks. Every model takes all four input sources stacked: photo (RGB + NIR, with a flag
for "no NIR here"), height above ground, and the vector rasters (Overture footprints, OSM layers).

  --task scene  0.2 m: buildings (1 logit), roof type (len(ROOFS) classes), yard objects (len(YARD) sigmoid logits)
  --task lot    0.4 m: not-lot / lot / lot line (3 classes) and distance to the nearest lot line (lots experiment)
  --task surf   0.2 m: ground surface (surface.SURF: paved, pervious, water, bare), where tg_surf.npy knows it
  --holdout ID  leaves a place out of training, to score the model where it has seen nothing of the place

Training uses each place's north half; val is the south-west quadrant and test the south-east (common.split_of).
Partial labels: a yard class only trains in places whose register maps it (targets.VALID); roof classes only where
a roof is known; 3D BAG's "sloped" pushes P(flat) down without saying which slope.

python tools/property/net.py train --task scene --name scene_v1
python tools/property/net.py predict --task scene --name scene_v1      writes DATA/runs/<name>/<place>_*.npy
"""

import argparse
import json
import math
import sys
import time
import warnings
from pathlib import Path

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, RES, SIZE, places  # noqa: E402
from targets import LOT_PX, LOT_RES, ROOFS, VALID, YARD  # noqa: E402

from unet import DMAX, UNet  # noqa: E402

DEV = "cuda"
RUNS = DATA / "runs"
IN_CH = 4 + 1 + 1 + 12  # RGBN, NIR-present flag, nDSM, vector channels
MEAN = torch.tensor([0.485, 0.456, 0.406, 0.45]).view(1, 4, 1, 1) * 255
STD = torch.tensor([0.229, 0.224, 0.225, 0.22]).view(1, 4, 1, 1) * 255


def load_inputs(p, res=RES):
    """uint8 photo (4, H, W), float16 nDSM (1, H, W), uint8 vectors (12, H, W), nir flag; downsampled for res > RES."""
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
    vec = np.load(p.dir / "in_vec.npy", mmap_mode="r")
    meta = json.load(open(p.dir / "in_meta.json"))
    ph = torch.from_numpy(np.ascontiguousarray(np.moveaxis(ph, 2, 0)))
    nd = torch.from_numpy(np.ascontiguousarray(nd))[None]
    vec = torch.from_numpy(np.ascontiguousarray(vec))
    if res != RES:
        k = int(round(res / RES))
        ph = F.avg_pool2d(ph[None].float(), k)[0].round().to(torch.uint8)
        nd = F.max_pool2d(nd[None].float(), k)[0].half()
        vec = F.max_pool2d(vec[None].float(), k)[0].to(torch.uint8)
    return ph, nd.half(), vec, bool(meta["nir"])


def make_x(ph, nd, vec, nir):
    """Batch tensors on the GPU (B, C, h, w) -> network input (B, IN_CH, h, w) float."""
    x = (ph.float() - MEAN.to(ph.device)) / STD.to(ph.device)
    nir = nir.float().view(-1, 1, 1, 1)
    x[:, 3:4] = x[:, 3:4] * nir
    flag = nir.expand(-1, 1, *ph.shape[-2:])
    h = (nd.float().clamp(-2, 30) / 8.0)
    return torch.cat([x, flag, h, vec.float() * 2 - 1], 1)


# ---------------------------------------------------------------------------------------------------- data
class Data:
    """Every place's train half on the GPU; random crops whose centre lies in the train half."""

    def __init__(self, task, crop, split="train", holdout=None):
        self.task, self.crop = task, crop
        self.items = []
        res = LOT_RES if task == "lot" else RES
        n = LOT_PX if task == "lot" else PX
        half = n // 2
        for p in places():
            if holdout and p.id in holdout.split(","):
                continue
            ph, nd, vec, nir = load_inputs(p, res)
            if task == "scene":
                tb = torch.from_numpy(np.load(p.dir / "tg_build.npy"))[None]
                tr = torch.from_numpy(np.load(p.dir / "tg_roof.npy"))[None]
                ty = torch.from_numpy(np.load(p.dir / "tg_yard.npy"))
                tgt = torch.cat([tb, tr, ty], 0)
                valid = torch.tensor([y in VALID[p.id] for y in YARD], dtype=torch.bool)
            elif task == "surf":
                tgt = torch.from_numpy(np.load(p.dir / "tg_surf.npy"))[None]
                valid = None
            else:
                z = np.load(p.dir / "tg_lot.npz")
                cls = torch.from_numpy(z["cls"])
                dist = torch.from_numpy(lot_distance(z["ids"]))
                tgt = torch.stack([cls.float(), dist], 0)
                valid = None
            rows = slice(0, half) if split == "train" else slice(half, n)
            self.items.append(dict(place=p.id, ph=ph[:, rows].to(DEV), nd=nd[:, rows].to(DEV), vec=vec[:, rows].to(DEV),
                                   tgt=tgt[:, rows].to(DEV), nir=nir, valid=valid))
        self.h = half

    def batch(self, bs, gen):
        xs, ts, ns, vs, ps = [], [], [], [], []
        for _ in range(bs):
            it = self.items[int(torch.randint(len(self.items), (1,), generator=gen))]
            H, W = it["ph"].shape[-2:]
            r = int(torch.randint(0, H - self.crop, (1,), generator=gen))
            c = int(torch.randint(0, W - self.crop, (1,), generator=gen))
            s = (slice(None), slice(r, r + self.crop), slice(c, c + self.crop))
            xs.append((it["ph"][s], it["nd"][s], it["vec"][s]))
            ts.append(it["tgt"][s])
            ns.append(it["nir"])
            vs.append(it["valid"])
            ps.append(it["place"])
        ph = torch.stack([x[0] for x in xs])
        nd = torch.stack([x[1] for x in xs])
        vec = torch.stack([x[2] for x in xs])
        t = torch.stack(ts)
        nir = torch.tensor(ns, device=DEV)
        k = int(torch.randint(4, (1,), generator=gen))
        flip = bool(torch.rand(1, generator=gen) < 0.5)

        def aug(a):
            a = torch.rot90(a, k, (2, 3))
            return a.flip(3) if flip else a

        ph, nd, vec, t = aug(ph), aug(nd), aug(vec), aug(t)
        x = make_x(ph, nd, vec, nir)
        g = (1 + 0.15 * (torch.rand(len(x), 1, 1, 1, device=DEV) * 2 - 1))
        x[:, :4] = x[:, :4] * g + 0.15 * (torch.rand(len(x), 1, 1, 1, device=DEV) * 2 - 1)
        valid = torch.stack(vs).to(DEV) if vs[0] is not None else None
        return x, t, valid


# ---------------------------------------------------------------------------------------------------- losses
def scene_loss(out, t, valid):
    nb, nr = 1, len(ROOFS)
    lb, lr, ly = out[:, :nb], out[:, nb:nb + nr], out[:, nb + nr:]
    tb, tr, ty = t[:, 0], t[:, 1], t[:, 2:]
    known = tb != 255
    loss_b = F.binary_cross_entropy_with_logits(lb[:, 0][known], tb[known].float()) if known.any() else lb.sum() * 0
    roof_ok = tr < len(ROOFS)
    loss_r = F.cross_entropy(lr.permute(0, 2, 3, 1)[roof_ok], tr[roof_ok].long()) if roof_ok.any() else lr.sum() * 0
    sloped = tr == 254
    if sloped.any():
        p_flat = lr.softmax(1)[:, 0][sloped]
        loss_r = loss_r + (-torch.log((1 - p_flat).clamp_min(1e-4))).mean() * 0.5
    vmask = valid[:, :, None, None].expand_as(ly).float()
    pos_w = torch.tensor([20, 8, 10, 15, 15, 10, 1, 1], device=out.device, dtype=torch.float32).view(1, -1, 1, 1)
    l = F.binary_cross_entropy_with_logits(ly, ty.float(), reduction="none", pos_weight=pos_w)
    loss_y = (l * vmask).sum() / vmask.sum().clamp_min(1)
    return loss_b + loss_r + loss_y, dict(b=float(loss_b), r=float(loss_r), y=float(loss_y))


def lot_loss(out, t):
    cls = t[:, 0].long()
    dist = t[:, 1]
    w = torch.tensor([1.0, 1.0, 3.0], device=out.device)
    ok = cls != 255
    ce = F.cross_entropy(out[:, :3], cls.clamp(max=2), weight=w, reduction="none")
    ce = (ce * ok).sum() / ok.sum().clamp_min(1)
    lot = (cls == 1) | (cls == 2)
    pd = torch.sigmoid(out[:, 3]) * DMAX
    ld = F.smooth_l1_loss(pd[lot], dist[lot]) if lot.any() else pd.sum() * 0
    return ce + ld, dict(ce=float(ce), d=float(ld))


def lot_distance(ids, dmax=DMAX):
    """Metres from each lot pixel to its lot's nearest line, capped; 0 outside lots."""
    from scipy.ndimage import distance_transform_edt

    e = np.zeros(ids.shape, bool)
    e[:-1] |= ids[:-1] != ids[1:]
    e[1:] |= ids[:-1] != ids[1:]
    e[:, :-1] |= ids[:, :-1] != ids[:, 1:]
    e[:, 1:] |= ids[:, :-1] != ids[:, 1:]
    d = distance_transform_edt(~e).astype(np.float32) * LOT_RES
    d[ids == 0] = 0
    return np.minimum(d, dmax)


def surf_loss(out, t):
    w = torch.tensor([1.0, 1.0, 3.0, 3.0], device=out.device)
    ce = F.cross_entropy(out, t[:, 0].long(), weight=w, ignore_index=255)
    return ce, dict(ce=float(ce))


def n_out(task):
    return 1 + len(ROOFS) + len(YARD) if task == "scene" else 4


# ---------------------------------------------------------------------------------------------------- train / predict
def train(a):
    torch.manual_seed(a.seed)
    gen = torch.Generator().manual_seed(a.seed)
    D = Data(a.task, a.crop, holdout=a.holdout)
    model = UNet(IN_CH, a.enc, True, n_out(a.task)).to(DEV).to(memory_format=torch.channels_last)
    steps = a.epochs * a.steps
    opt = torch.optim.AdamW(model.parameters(), lr=a.lr, weight_decay=1e-4)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, a.lr, total_steps=steps, pct_start=0.1)
    out_dir = RUNS / a.name
    out_dir.mkdir(parents=True, exist_ok=True)
    t0, log = time.time(), []
    model.train()
    for step in range(steps):
        x, t, valid = D.batch(a.bs, gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            out = model(x.contiguous(memory_format=torch.channels_last))
        out = out.float()
        loss, parts = scene_loss(out, t, valid) if a.task == "scene" else surf_loss(out, t) if a.task == "surf" else lot_loss(out, t)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        opt.step()
        sched.step()
        if step % a.steps == a.steps - 1:
            log.append(dict(epoch=step // a.steps + 1, loss=float(loss), **parts, s=round(time.time() - t0)))
            print(log[-1], flush=True)
    torch.save(model.state_dict(), out_dir / "model.pt")
    json.dump(dict(args=vars(a), log=log, train_s=round(time.time() - t0)), open(out_dir / "train.json", "w"), indent=1)
    del D
    torch.cuda.empty_cache()
    predict(a, model)


@torch.no_grad()
def predict(a, model=None):
    if model is None:
        model = UNet(IN_CH, a.enc, False, n_out(a.task)).to(DEV)
        model.load_state_dict(torch.load(RUNS / a.name / "model.pt", map_location=DEV))
    model.eval()
    res = LOT_RES if a.task == "lot" else RES
    n = LOT_PX if a.task == "lot" else PX
    win, ov = 512, 128
    step = win - ov
    t = torch.linspace(0, math.pi, win, device=DEV)
    w1 = (0.1 + torch.sin(t)).clamp(max=1.0)
    wgt = (w1[:, None] * w1[None, :])[None]
    starts = list(range(0, n - win, step)) + [n - win]
    for p in places(getattr(a, "place", None)):
        ph, nd, vec, nir = load_inputs(p, res)
        no = n_out(a.task)
        acc = torch.zeros((no, n, n), device="cpu")
        wsum = torch.zeros((1, n, n), device="cpu")
        for r in starts:
            tiles = [(ph[:, r:r + win, c:c + win], nd[:, r:r + win, c:c + win], vec[:, r:r + win, c:c + win]) for c in starts]
            P = torch.stack([q[0] for q in tiles]).to(DEV)
            N = torch.stack([q[1] for q in tiles]).to(DEV)
            V = torch.stack([q[2] for q in tiles]).to(DEV)
            x = make_x(P, N, V, torch.full((len(tiles),), nir, device=DEV))
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = (act(model(x), a.task) + act(model(x.flip(3)), a.task).flip(3)) / 2
            for c, oi in zip(starts, o):
                acc[:, r:r + win, c:c + win] += (oi * wgt).cpu()
                wsum[:, r:r + win, c:c + win] += wgt.cpu()
        prob = (acc / wsum).numpy()
        out = RUNS / a.name
        if a.task == "scene":
            np.save(out / f"{p.id}_build.npy", (prob[0] * 255).astype(np.uint8))
            np.save(out / f"{p.id}_roof.npy", (prob[1:1 + len(ROOFS)] * 255).astype(np.uint8))
            np.save(out / f"{p.id}_yard.npy", (prob[1 + len(ROOFS):] * 255).astype(np.uint8))
        elif a.task == "surf":
            np.save(out / f"{p.id}_surf.npy", (prob * 255).astype(np.uint8))
        else:
            np.save(out / f"{p.id}_lot.npy", prob.astype(np.float16))
        print("predicted", p.id, flush=True)


def act(z, task):
    z = z.float()
    if task == "scene":
        nr = len(ROOFS)
        return torch.cat([torch.sigmoid(z[:, :1]), z[:, 1:1 + nr].softmax(1), torch.sigmoid(z[:, 1 + nr:])], 1)
    if task == "surf":
        return z.softmax(1)
    return torch.cat([z[:, :3].softmax(1), torch.sigmoid(z[:, 3:4]) * DMAX], 1)


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "predict"])
    ap.add_argument("--task", choices=["scene", "lot", "surf"], required=True)
    ap.add_argument("--holdout")
    ap.add_argument("--place", help="predict: these places only (novel places too)")
    ap.add_argument("--name", required=True)
    ap.add_argument("--enc", default="resnet34")
    ap.add_argument("--crop", type=int, default=384)
    ap.add_argument("--bs", type=int, default=12)
    ap.add_argument("--epochs", type=int, default=16)
    ap.add_argument("--steps", type=int, default=500)
    ap.add_argument("--lr", type=float, default=1e-3)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    train(a) if a.step == "train" else predict(a)
