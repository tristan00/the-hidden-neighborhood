import argparse
import sys
import time
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(0, str(Path(__file__).parents[1]))
from common import areas
from ground import ANY_ROOF, C, NAMES
from holdout_guard import is_train_clean
from net import DEV, RUNS, Data, Ema, UNet

K = len(NAMES)
RARE = [1.0, 2.0, 2.0, 2.0, 1.0, 1.0, 2.0, 2.0, 1.5, 1.0, 2.0, 4.0, 3.0, 3.0]


def loss_fn(out, t, high):
    logp = out.float().log_softmax(1)
    bits = torch.stack([(t >> i) & 1 for i in range(K)], 1).bool()
    single = bits.sum(1) == 1
    w = (bits.float() * torch.tensor(RARE, device=out.device).view(1, K, 1, 1)).amax(1)
    w = torch.where(single, w, torch.where(t == ANY_ROOF, torch.full_like(w, 0.2), torch.full_like(w, 0.5))) * torch.where(high, torch.full_like(w, 0.3), torch.ones_like(w))
    ok = t > 0
    nll = -torch.logsumexp(logp.masked_fill(~bits, -1e4), 1)
    return (nll * w * ok).sum() / (w * ok).sum().clamp_min(1)


@torch.no_grad()
def predict(model, x, win=1024, ov=128):
    H = x.shape[-1]
    out = torch.zeros(K, H, H, device=DEV)
    starts = sorted(set(list(range(0, max(1, H - win), win - ov)) + [H - win]))
    for r in starts:
        for c in starts:
            xx = x[None, :, r:r + win, c:c + win].to(DEV).float()
            with torch.autocast("cuda", dtype=torch.bfloat16):
                o = model(xx).float().softmax(1) + model(xx.flip(3)).float().softmax(1).flip(3)
            out[:, r:r + win, c:c + win] += o[0]
    return out.argmax(0)


def evaluate(model, todo, drop=()):
    model.eval()
    acc = {}
    for a in todo:
        x = torch.from_numpy(np.load(a.dir / "x.npy"))
        if drop:
            x[list(drop)] = 0
        pr = predict(model, x).cpu().numpy()
        g = np.load(a.dir / "g.npz")
        t = g["t"]
        k = (t > 0) & ((t & ANY_ROOF) == 0) & ~g["high"]
        hit = ((t >> pr) & 1) > 0
        row = [f"acc {hit[k].mean():.3f}"]
        coarse = np.array([0, 0, 0, 0, 0, 1, 2, 3, 4, 4, 4, 4, 4, 0])[pr]
        ct = np.full(t.shape, 255, np.uint8)
        ct[(t > 0) & ((t & ~np.uint16(31 | C["driveway"])) == 0)] = 0
        for i in (5, 6, 7):
            ct[t == 1 << i] = i - 4
        kc = k & (ct != 255)
        row.append(f"paved/green/water/bare {(coarse[kc] == ct[kc]).mean():.3f}")
        for c in NAMES[:8] + NAMES[13:]:
            i = NAMES.index(c)
            tc = (t == 1 << i) & k
            single = k & ((t & (t - 1)) == 0)
            if tc.mean() > 0.0005:
                row.append(f"{c} {(tc & (pr == i)).sum() / max(1, ((tc | (pr == i)) & single).sum()):.2f}")
        rk = ((t & ANY_ROOF) > 0) & ((t & (t - 1)) == 0)
        if rk.sum() > 5000:
            row.append(f"roof px {((t[rk] >> pr[rk]) & 1).mean():.3f}")
        print(f"  {a.split:5s} {a.id:20s} " + " ".join(row), flush=True)
    model.train()


def train(args):
    torch.manual_seed(0)
    gen = torch.Generator().manual_seed(0)
    ready = [a for a in areas("train") if (a.dir / "g.npz").exists() and is_train_clean(a.lat, a.lon)]
    data = Data(ready, args.crop, ground=True)
    print(len(data.items), "areas", flush=True)
    model = UNet(K).to(DEV).to(memory_format=torch.channels_last)
    if args.init:
        own = model.state_dict()
        for k, v in torch.load(RUNS / args.init / "model.pt").items():
            if k.startswith("head") and args.init.startswith("ground"):
                own[k][:min(len(v), K)] = v[:K]
            elif not k.startswith("head"):
                own[k].copy_(v)
        model.load_state_dict(own)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=1e-2)
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, args.lr, total_steps=args.steps, pct_start=0.05)
    out = Path(args.out_dir) / args.name if args.out_dir else RUNS / args.name
    out.mkdir(parents=True, exist_ok=True)
    ema = Ema(model)
    t0, tot = time.time(), 0.0
    for step in range(1, args.steps + 1):
        x, t, high = data.batch(args.bs, gen)
        with torch.autocast("cuda", dtype=torch.bfloat16):
            o = model(x.contiguous(memory_format=torch.channels_last))
        loss = loss_fn(o, t, high)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        torch.nn.utils.clip_grad_norm_(model.parameters(), 5.0)
        opt.step()
        sched.step()
        ema.step(model)
        tot += float(loss)
        if step % 500 == 0:
            print(f"step {step} loss {tot / 500:.3f} {time.time() - t0:.0f}s", flush=True)
            tot = 0.0
        if step % args.every == 0 or step == args.steps:
            torch.save(ema.m.state_dict(), out / "model.pt")
            evaluate(ema.m, [a for a in areas("val") if (a.dir / "g.npz").exists()])


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train", "eval"])
    ap.add_argument("--name", required=True)
    ap.add_argument("--init")
    ap.add_argument("--crop", type=int, default=512)
    ap.add_argument("--bs", type=int, default=12)
    ap.add_argument("--steps", type=int, default=8000)
    ap.add_argument("--every", type=int, default=4000)
    ap.add_argument("--lr", type=float, default=5e-4)
    ap.add_argument("--split", default="test")
    ap.add_argument("--out_dir")
    args = ap.parse_args()
    if args.step == "train":
        train(args)
    else:
        model = UNet(K, pretrained=False).to(DEV)
        model.load_state_dict(torch.load(RUNS / args.name / "model.pt"))
        evaluate(model, [a for a in areas(args.split) if (a.dir / "g.npz").exists()])
