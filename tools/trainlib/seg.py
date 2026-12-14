"""Training and evaluating image models (YardNet, the ground net, the lot net).

Samples are the per-site files tools/labels.py writes (x: input bytes; the targets of the model's
task). Training (SRC150): AdamW with a cosine schedule, an exponential moving average of the
weights used for evaluation and export, an atomic checkpoint with the random state so a resumed run
continues exactly (EVL-101), early stop on the validation loss, a metrics.jsonl line per
evaluation, and an overfit mode (one batch, to see the model can learn at all).
"""
import json
import os
import time

import numpy as np
import torch
import torch.nn.functional as F
from scipy import ndimage

from . import augment, defs, metrics, tiles, unet
from . import inputs as inp

TARGETS = {"classes": ("allowed", "marks", "mark_known"), "partition": ("lot", "void")}


def device(cfg):
    if cfg["device"] == "auto":
        return "cuda" if torch.cuda.is_available() else "cpu"
    return cfg["device"]


def load(files, task):
    out = []
    for f in files:
        z = np.load(f)
        s = {"id": os.path.basename(f)[:-4], "x": z["x"]}
        for k in TARGETS[task]:
            s[k] = z[k]
        if task == "partition":
            e = metrics.boundary(s["lot"])
            s["edge"] = e.astype(np.uint8)
            s["dist"] = ndimage.distance_transform_edt(~e).astype(np.float32)
        out.append(s)
    return out


def known_mask(s, task):
    if task == "partition":
        return s["void"] == 0
    return s["allowed"] != 0


def rare_pixels(s, m):
    """the pixels labelled only as one of the model's rare classes (train.rare), cached on the sample"""
    if "_rare" not in s:
        names = [c["name"] for c in m.get("class", [])]
        bits = sum(1 << names.index(r) for r in m["train"].get("rare", []) if r in names)
        a = s.get("allowed")
        s["_rare"] = np.nonzero((a > 0) & ((a & ~bits) == 0)) if bits and a is not None else (np.array([]), np.array([]))
    return s["_rare"]


def crop(s, task, c, gen, m=None):
    """a crop of side c centred near a labelled pixel (a rare class's at the model's rare_share),
    turned by a random dihedral element"""
    n = s["x"].shape[-1]
    kn = known_mask(s, task)
    ys, xs = np.nonzero(kn[::4, ::4])
    rys, rxs = rare_pixels(s, m) if m is not None and task != "partition" else (np.array([]), np.array([]))
    if len(rys) and float(torch.rand(1, generator=gen)) < m["train"].get("rare_share", 0.0):
        i = int(torch.randint(len(rys), (1,), generator=gen))
        cy, cx = int(rys[i]), int(rxs[i])
    elif len(ys):
        i = int(torch.randint(len(ys), (1,), generator=gen))
        cy, cx = ys[i] * 4, xs[i] * 4
    else:
        cy, cx = n // 2, n // 2
    y0 = int(np.clip(cy - c // 2, 0, max(0, n - c)))
    x0 = int(np.clip(cx - c // 2, 0, max(0, n - c)))
    k = int(torch.randint(8, (1,), generator=gen))
    sl = (slice(y0, y0 + c), slice(x0, x0 + c))
    keys = ["x"] + list(TARGETS[task]) + (["edge", "dist"] if task == "partition" else [])
    out = {}
    for key in keys:
        a = torch.from_numpy(np.ascontiguousarray(s[key][(..., *sl)]).astype(np.float32 if key != "allowed" else np.int64))
        out[key] = augment.dihedral(a, k)
    return out


def batch(samples, m, bs, crop_px, groups, gen, aug):
    # crops and augmentation run on data_threads CPU threads: many threads on these small tensors
    # spin far longer than they work (defs/models/setup.toml)
    n = torch.get_num_threads()
    torch.set_num_threads(defs.setup()["train"]["data_threads"])
    try:
        return _batch(samples, m, bs, crop_px, groups, gen, aug)
    finally:
        torch.set_num_threads(n)


def _batch(samples, m, bs, crop_px, groups, gen, aug):
    task = m["task"]
    items = []
    for _ in range(bs):
        s = samples[int(torch.randint(len(samples), (1,), generator=gen))]
        it = crop(s, task, crop_px, gen, m)
        if aug:
            augment.apply(it["x"], groups, m["train"], gen)
        items.append(it)
    return {k: torch.stack([it[k] for it in items]) for k in items[0]}


def loss_classes(out, b, m):
    k = len(m["class"])
    logp = F.log_softmax(out[:, :k], 1)
    allowed = b["allowed"]
    bits = torch.stack([(allowed >> i) & 1 for i in range(k)], 1).bool()
    known = allowed != 0
    ll = torch.logsumexp(logp.masked_fill(~bits, float("-inf")), 1)
    n_bits = bits.sum(1)
    w = torch.where(n_bits > 1, torch.full_like(ll, m["loss"]["ambiguous_weight"]), torch.ones_like(ll)) * known
    la = -(ll.masked_fill(~known, 0) * w).sum() / w.sum().clamp_min(1)
    if "mark" not in m:
        return la
    mk = out[:, k:]
    kn = b["mark_known"]
    pw = torch.tensor(m["loss"]["mark_pos_weight"], device=out.device)
    lm = F.binary_cross_entropy_with_logits(mk, b["marks"], reduction="none", pos_weight=pw)
    return la + (lm * kn).sum() / kn.sum().clamp_min(1)


def loss_partition(out, b, m, px):
    L = m["loss"]
    ok = (b["void"] == 0).float()
    inside = (b["lot"] > 0).float()
    li = (F.binary_cross_entropy_with_logits(out[:, 0], inside, reduction="none") * ok).sum() / ok.sum().clamp_min(1)
    edge = b["edge"]
    pw = torch.tensor(L["boundary_pos_weight"], device=out.device)
    lb = (F.binary_cross_entropy_with_logits(out[:, 1], edge, reduction="none", pos_weight=pw) * ok).sum() / ok.sum().clamp_min(1)
    p = torch.sigmoid(out[:, 1])
    dice = 1 - (2 * (p * edge * ok).sum() + 1) / (((p + edge) * ok).sum() + 1)
    d = (b["dist"] * px).clamp(max=L["dmax_m"]) / L["dmax_m"]
    on = ok * inside
    ld = (F.smooth_l1_loss(torch.sigmoid(out[:, 2]), d, reduction="none") * on).sum() / on.sum().clamp_min(1)
    return li + lb + L["dice_weight"] * dice + L["distance_weight"] * ld


def loss_fn(out, b, m):
    return loss_partition(out, b, m, m["px"]) if m["task"] == "partition" else loss_classes(out, b, m)


def activate(o, m):
    """model outputs as probabilities (numpy, 1 x K x h x w)"""
    if m["task"] == "partition":
        return 1 / (1 + np.exp(-o))
    k = len(m["class"])
    a = o[:, :k] - o[:, :k].max(1, keepdims=True)
    e = np.exp(a)
    return np.concatenate([e / e.sum(1, keepdims=True), 1 / (1 + np.exp(-o[:, k:]))], 1)


def watershed(prob, post):
    from skimage.morphology import h_maxima
    from skimage.segmentation import watershed as ws

    lot = prob[0] > post["inside"]
    d = ndimage.gaussian_filter(prob[2] - post["boundary_weight"] * prob[1], post["sigma_px"])
    mk, _ = ndimage.label(h_maxima(d.astype(np.float32), post["h"]) & lot)
    return ws(-d, mk, mask=lot).astype(np.int32)


def score(prob_fn, samples, m, counts):
    """score probabilities (prob_fn(sample) -> K x n x n) on samples into counts"""
    e = m["eval"]
    for s in samples:
        prob = prob_fn(s)
        if m["task"] == "partition":
            metrics.partition(counts, watershed(prob, m["post"]), s["lot"], s["void"], e["boundary_tol_px"], e["match_iou"])
        else:
            k = len(m["class"])
            metrics.classes(counts, prob[:k].argmax(0), s["allowed"], [c["name"] for c in m["class"]], e["match_iou"])
            if m.get("mark"):
                metrics.marks(counts, prob[k:], s["marks"], s["mark_known"], [x["name"] for x in m["mark"]], e["mark_threshold"], e["mark_tol_px"])
    return counts


def torch_prob_fn(model, m, dev, win):
    model.eval()

    def fn(t):
        with torch.no_grad():
            return activate(model(torch.from_numpy(t).float().to(dev)).cpu().numpy(), m)

    return lambda s: tiles.run(fn, s["x"].astype(np.float32), win, win // 4, model.multiple)


class EMA:
    def __init__(self, model, decay):
        self.decay = decay
        self.shadow = {k: v.detach().clone() for k, v in model.state_dict().items()}

    def update(self, model):
        with torch.no_grad():
            for k, v in model.state_dict().items():
                if v.dtype.is_floating_point:
                    self.shadow[k].mul_(self.decay).add_(v.detach(), alpha=1 - self.decay)
                else:
                    self.shadow[k].copy_(v)


def save_atomic(obj, path):
    torch.save(obj, path + ".part")
    os.replace(path + ".part", path)


def val_loss(model, samples, m, dev, groups, crop_px, n_batches, seed):
    g = torch.Generator().manual_seed(seed)
    model.eval()
    tot = 0.0
    with torch.no_grad():
        for _ in range(n_batches):
            b = {k: v.to(dev) for k, v in batch(samples, m, m["train"]["batch"], crop_px, groups, g, aug=False).items()}
            tot += float(loss_fn(model(b["x"]), b, m))
    model.train()
    return tot / n_batches


def train(m, train_s, val_s, run_dir, cfg, steps=None, crop_px=None, overfit=False, seed=0, log=print):
    """train; returns the EMA model (eval mode). Resumes from run_dir/ckpt.pt when it is there."""
    dev = device(cfg)
    if cfg.get("threads"):
        torch.set_num_threads(cfg["threads"])
    T = m["train"]
    steps = steps or T["steps"]
    crop_px = crop_px or T["crop"]
    torch.manual_seed(seed)  # the initial weights: a rerun from scratch is the same run
    model = unet.build(m).to(dev)
    crop_px = max(model.multiple, crop_px // model.multiple * model.multiple)
    groups = inp.groups(m["input"])
    names = [i["name"] for i in m["input"]]
    groups["_photometric"] = [names.index(c) for c in T.get("photometric", {}).get("channels", []) if c in names]
    no_decay = [p for n, p in model.named_parameters() if p.ndim <= 1]
    decay = [p for n, p in model.named_parameters() if p.ndim > 1]
    opt = torch.optim.AdamW([{"params": decay, "weight_decay": T["weight_decay"]}, {"params": no_decay, "weight_decay": 0.0}], lr=T["lr"])
    sched = torch.optim.lr_scheduler.OneCycleLR(opt, max_lr=T["lr"], total_steps=steps)
    ema = EMA(model, T["ema"])
    gen = torch.Generator().manual_seed(seed)
    step, best, bad = 0, float("inf"), 0
    os.makedirs(run_dir, exist_ok=True)
    ck = os.path.join(run_dir, "ckpt.pt")
    st = torch.load(ck, weights_only=False) if os.path.exists(ck) else None
    if st is not None and st.get("total") != steps:
        # a run planned for another number of steps (its schedule differs): start again
        log(f"checkpoint is for {st.get('total')} steps, not {steps}: starting again")
        for f in ("ckpt.pt", "best_ema.pt", "metrics.jsonl"):
            if os.path.exists(os.path.join(run_dir, f)):
                os.remove(os.path.join(run_dir, f))
        st = None
    if st is not None:
        model.load_state_dict(st["model"])
        opt.load_state_dict(st["opt"])
        sched.load_state_dict(st["sched"])
        ema.shadow = st["ema"]
        gen.set_state(st["gen"])
        torch.set_rng_state(st["torch"])
        step, best, bad = st["step"], st["best"], st["bad"]
        log(f"resumed at step {step}")
    fixed = batch(train_s, m, T["batch"], crop_px, groups, gen, aug=False) if overfit else None
    t0 = time.time()
    model.train()
    while step < steps:
        b = fixed if overfit else batch(train_s, m, T["batch"], crop_px, groups, gen, aug=True)
        b = {k: v.to(dev) for k, v in b.items()}
        loss = loss_fn(model(b["x"]), b, m)
        opt.zero_grad(set_to_none=True)
        loss.backward()
        opt.step()
        sched.step()
        ema.update(model)
        step += 1
        last = step == steps
        if step % T["eval_every"] == 0 or last:
            vl = val_loss(model, val_s, m, dev, groups, crop_px, max(1, T["batch"] // 2), seed) if val_s else float(loss)
            rec = {"step": step, "train_loss": float(loss), "val_loss": vl, "s": round(time.time() - t0, 1)}
            with open(os.path.join(run_dir, "metrics.jsonl"), "a") as f:
                f.write(json.dumps(rec) + "\n")
            log(json.dumps(rec))
            if vl < best:
                best, bad = vl, 0
                save_atomic(ema.shadow, os.path.join(run_dir, "best_ema.pt"))
            else:
                bad += 1
            save_atomic({"model": model.state_dict(), "opt": opt.state_dict(), "sched": sched.state_dict(), "ema": ema.shadow, "gen": gen.get_state(),
                         "torch": torch.get_rng_state(), "step": step, "total": steps, "best": best, "bad": bad}, ck)
            if bad >= T["patience"] and not overfit:
                log(f"early stop at step {step}: no lower validation loss in {bad} evaluations")
                break
    final = unet.build(m).to(dev)
    best_p = os.path.join(run_dir, "best_ema.pt")
    final.load_state_dict(torch.load(best_p, weights_only=False) if os.path.exists(best_p) else ema.shadow)
    return final.eval()
