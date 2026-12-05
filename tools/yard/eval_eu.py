import json
import os
import sys
from pathlib import Path

import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
from targets import AREAS
from yardnet import DEV, IN, K, NOUT, RUNS, UNet


@torch.no_grad()
def infer_crop(model, x, win=1024, ov=128):
    H, W = x.shape[1:]
    out = torch.zeros(K, H, W, dtype=torch.float16 if DEV == "cuda" else torch.float32, device=DEV)
    cnt = torch.zeros(1, H, W, dtype=out.dtype, device=DEV)
    rs = sorted(set(list(range(0, H - win, win - ov)) + [H - win]))
    cs = sorted(set(list(range(0, W - win, win - ov)) + [W - win]))
    for r in rs:
        for c in cs:
            t = torch.from_numpy(x[None, :, r:r + win, c:c + win]).to(DEV).float()
            with torch.autocast("cuda", dtype=torch.bfloat16, enabled=(DEV == "cuda")):
                o = model(t)[:, :K].float().softmax(1)[0]
            a = ov // 2
            top, left = (a if r else 0), (a if c else 0)
            out[:, r + top:r + win, c + left:c + win] += o[:, top:, left:].to(out.dtype)
            cnt[:, r + top:r + win, c + left:c + win] += 1
    return (out / cnt).argmax(0).cpu().numpy()

PROP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "property" / "places"
PAVED_IDS = [AREAS.index(c) for c in ("street", "driveway", "parking", "walk", "patio", "deck", "court")]
GREEN_IDS = [AREAS.index(c) for c in ("lawn", "shrub", "canopy", "grassland", "wetland")]
BLD_IDS = [AREAS.index(c) for c in ("house", "shed", "garage", "carport", "greenhouse")]
WATER_ID = AREAS.index("water")
BARE_ID = AREAS.index("bare")
POOL_ID = AREAS.index("pool")
OUT_IDS = [AREAS.index(c) for c in ("shed", "garage", "carport", "greenhouse")]


def iou(a, b, mask=None):
    if mask is not None:
        a = a & mask
        b = b & mask
    u = int((a | b).sum())
    return float((a & b).sum()) / u if u else float("nan")


def eval_place(model, name, crop=2500):
    d = PROP_DIR / name
    meta = json.load(open(d / "in_meta.json"))
    ph = np.load(d / "in_photo.npy", mmap_mode="r")[2500:2500 + crop, 2500:2500 + crop]
    nd = np.load(d / "in_ndsm.npy", mmap_mode="r")[2500:2500 + crop, 2500:2500 + crop].astype(np.float32)
    vec = np.load(d / "in_vec.npy", mmap_mode="r")[:, 2500:2500 + crop, 2500:2500 + crop]
    tb = np.load(d / "tg_build.npy", mmap_mode="r")[2500:2500 + crop, 2500:2500 + crop]
    ts = np.load(d / "tg_surf.npy", mmap_mode="r")[2500:2500 + crop, 2500:2500 + crop]
    ty = np.load(d / "tg_yard.npy", mmap_mode="r")[:, 2500:2500 + crop, 2500:2500 + crop]
    has_nir = 255 if meta.get("nir") and ph[..., 3].any() else 0
    x = np.zeros((IN, crop, crop), np.uint8)
    x[0] = ph[..., 0]
    x[1] = ph[..., 1]
    x[2] = ph[..., 2]
    x[3] = ph[..., 3] if has_nir else 0
    x[4] = np.clip(nd * 10.0, 0, 255).astype(np.uint8)
    x[5] = has_nir
    x[6] = 255
    x[7] = ((vec[0] > 0) | (vec[1] > 0)).astype(np.uint8) * 255
    x[8] = ((vec[2] > 0) | (vec[3] > 0)).astype(np.uint8) * 255
    cls = infer_crop(model, x)
    valid = (ph[..., :3].sum(-1) > 0) & (tb != 255)
    pb = np.isin(cls, BLD_IDS)
    pp = np.isin(cls, PAVED_IDS)
    pg = np.isin(cls, GREEN_IDS)
    pw = cls == WATER_ID
    pr_pool = cls == POOL_ID
    pr_out = np.isin(cls, OUT_IDS)
    sv = valid & (ts < 4) & (tb == 0)
    b_iou = iou(pb, tb == 1, valid)
    p_iou = iou(pp, ts == 0, sv)
    g_iou = iou(pg, ts == 1, sv)
    w_iou = iou(pw, ts == 2, sv)
    s_acc = float(((pp & (ts == 0)) | (pg & (ts == 1)) | (pw & (ts == 2)) | ((cls == BARE_ID) & (ts == 3)))[sv].mean()) if sv.any() else float("nan")
    maj = float(max((ts[sv] == c).mean() for c in range(4))) if sv.any() else float("nan")
    out_iou = iou(pr_out, ty[1] > 0, valid)
    pool_iou = iou(pr_pool, ty[0] > 0, valid) if (ty[0] > 0).sum() > 200 else float("nan")
    print(f"  {name:16s} bld={b_iou:.3f}  surf_acc={s_acc:.3f} (maj={maj:.3f})  paved={p_iou:.3f}  green={g_iou:.3f}  water={w_iou:.3f}  outbld={out_iou:.3f}  pool={pool_iou:.3f}", flush=True)


def main():
    name = sys.argv[1] if len(sys.argv) > 1 else "yard_v3"
    m = UNet(pretrained=False).to(DEV)
    m.load_state_dict(torch.load(RUNS / name / "best.pt", map_location=DEV, weights_only=True))
    m.eval()
    print(f"=== {name} zero-shot on held-out European 0.20 m/px orthos ===", flush=True)
    for place in ("zeist_nl", "balma_fr", "winterthur_ch", "paderborn_de"):
        eval_place(m, place)


if __name__ == "__main__":
    main()
