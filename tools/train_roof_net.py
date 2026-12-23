import argparse
import json
import math
import os
import random
import sys
import time
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
import torch
import torch.nn.functional as F

sys.path.insert(0, str(Path(__file__).resolve().parent))

from roof_model import (
    BACKBONE_NAME,
    CROP_PAD,
    CROP_SIZE,
    FEAT_DIM,
    IMAGENET_MEAN,
    IMAGENET_STD,
    ROOF_MATERIALS,
    ROOF_SHAPES,
    RoofNet,
    encode_crop,
    extract_crop,
    save_compact,
)

HOLD = {
    "be_0004", "us_s_0110", "au_0003", "uk_en_0041", "ca_qc_0017", "jp_0021",
    "de_0042", "nl_0033", "us_mw_0027", "pl_0008", "us_w_0090", "dk_0007",
    "us_ne_0027", "kr_0009", "fr_0002", "ch_0010", "cz_0007", "pt_0002",
    "ca_on_0023", "us_s_0119",
}

DEFAULT_POOL = os.environ.get("MAPMAKER_TRAIN_POOL")
DEFAULT_HOLD_FILE = "out/stage1_audit/sites_20.json"
DEFAULT_VAL_SITES = {
    "de_0012", "nl_0025", "fr_0032", "be_0015",
    "us_ne_0008", "us_ne_0046", "es_0033",
}

BAD_SHAPE_SRC = {"", "default", "guess", "roof_imagery", "prior_us_resstock_roof", "imagery"}
BAD_MAT_SRC = {"", "default", "guess", "roof_imagery", "prior_us_resstock_roof", "facade", "facade_heuristic"}
BAD_SOLAR_SRC = {"owl_ortho", "detect_owl"}

SHAPE_IDX = {s: i for i, s in enumerate(ROOF_SHAPES)}
MAT_IDX = {m: i for i, m in enumerate(ROOF_MATERIALS)}


def load_pool_ids(pool_path):
    if not pool_path or pool_path.lower() == "none":
        return None
    p = Path(pool_path)
    if not p.is_file():
        return None
    raw = json.loads(p.read_text(encoding="utf-8"))
    items = raw["sites"] if isinstance(raw, dict) and "sites" in raw else raw
    return {it["id"] if isinstance(it, dict) else str(it) for it in items}


def load_hold_ids(hold_path=DEFAULT_HOLD_FILE):
    ids = set(HOLD)
    p = Path(hold_path)
    if p.is_file():
        raw = json.loads(p.read_text(encoding="utf-8"))
        items = raw["sites"] if isinstance(raw, dict) and "sites" in raw else raw
        ids.update(it["id"] if isinstance(it, dict) else str(it) for it in items)
    return ids


def check_site_allowed(sid, pool_ids):
    assert sid not in load_hold_ids(), f"FORBIDDEN HOLDOUT SITE: {sid}"
    if pool_ids is not None:
        assert sid in pool_ids, f"SITE NOT IN TRAIN POOL: {sid}"


def norm_shape(s):
    if not s:
        return None
    low = s.strip().lower().replace("_", "-")
    aliases = {
        "gable": "gabled",
        "pitched-gable": "gabled",
        "hip": "hipped",
        "halfhip": "half-hipped",
        "clipped-gable": "half-hipped",
        "pyramid": "pyramidal",
        "lean-to": "skillion",
        "shed": "skillion",
        "mono-pitch": "skillion",
        "monopitch": "skillion",
    }
    return aliases.get(low, low)


def norm_mat(m):
    if not m:
        return None
    low = m.strip().lower().replace("-", "_").replace(" ", "_")
    aliases = {
        "shingle": "asphalt",
        "shingles": "asphalt",
        "asphalt_shingle": "asphalt",
        "bitumen": "asphalt",
        "tar_paper": "asphalt",
        "roof_tiles": "tile",
        "tiles": "tile",
        "clay_tile": "tile",
        "clay": "tile",
        "terracotta": "tile",
        "concrete_tile": "tile",
        "steel": "metal",
        "zinc": "metal",
        "sheet_metal": "metal",
        "tin": "metal",
        "copper": "metal",
        "aluminium": "metal",
        "aluminum": "metal",
        "corrugated": "metal",
    }
    return aliases.get(low, low)


def parse_rings(rings):
    if not rings:
        return [], []
    outers, holes = [], []
    for poly in rings:
        if not poly:
            continue
        first = poly[0]
        if first and isinstance(first[0], (list, tuple)) and len(first[0]) >= 2 and isinstance(first[0][0], (int, float)):
            outers.append([[float(p[0]), float(p[1])] for p in first])
            for hr in poly[1:]:
                if len(hr) >= 3:
                    holes.append([[float(p[0]), float(p[1])] for p in hr])
        elif isinstance(first, (list, tuple)) and len(first) >= 2 and isinstance(first[0], (int, float)):
            outers.append([[float(p[0]), float(p[1])] for p in poly])
    return outers, holes


def face_z_spread(b):
    faces = b.get("roof_faces") or []
    zs = []
    for f in faces:
        for v in (f.get("ring") or f.get("vertices") or []):
            if len(v) >= 3:
                zs.append(float(v[2]))
    return (max(zs) - min(zs)) if len(zs) >= 2 else 0.0


def filter_shape_label(b, r_raw, rs, country, feats):
    if r_raw not in SHAPE_IDX:
        return -1, False
    if b.get("roof_measured") == "complex":
        return -1, False
    parts = b.get("parts") or []
    if len(parts) >= 2:
        part_shapes = {norm_shape(p.get("roof")) for p in parts if p.get("roof")}
        if len(part_shapes) >= 2:
            return -1, False
    faces = b.get("roof_faces") or []
    fsrc = str((faces[0] or {}).get("source", "")) if faces else ""
    is_auth = (rs == "osm") or rs.startswith("lod2") or fsrc.startswith("lod2")
    has_faces = bool(faces)
    if not is_auth and not has_faces:
        return -1, False
    if country == "Switzerland" and r_raw != "pyramidal":
        return -1, False
    if r_raw == "flat":
        if face_z_spread(b) > 0.6:
            return -1, False
        ridge_h = b.get("ridge") if b.get("ridge") is not None else b.get("ridge_height_m")
        eave_h = b.get("eave") if b.get("eave") is not None else b.get("eave_height_m")
        if ridge_h is not None and eave_h is not None and float(ridge_h) > float(eave_h) + 0.2:
            return -1, False
    aspect = float(feats[1]) * 8.0
    rect = float(feats[3])
    if r_raw == "pyramidal" and (aspect > 1.65 or rect < 0.80):
        return -1, False
    if not is_auth and rect < 0.85:
        return -1, False
    return SHAPE_IDX[r_raw], is_auth


def is_valid_crop(crop, mask, holes, feats):
    if holes:
        return False
    m = mask > 0
    if int(m.sum()) < 20 or float(crop.std()) < 4.0:
        return False
    pixel_m = (math.exp(float(feats[6]) * 3.0) - 1.0) / 10.0
    min_w = float(feats[2]) * 40.0
    aspect = float(feats[1]) * 8.0
    solidity = float(feats[4])
    if pixel_m > 0.35 or min_w < 3.5 or aspect > 4.5 or solidity < 0.72:
        return False
    rf = crop[:, :, 0].astype(np.float32)
    gf = crop[:, :, 1].astype(np.float32)
    bf = crop[:, :, 2].astype(np.float32)
    exg = 2.0 * gf - rf - bf
    if float((exg[m] > 22.0).mean()) > 0.30:
        return False
    return True


def iter_site_sources(data_dir):
    root = Path(data_dir)
    idx_path = root / "index.json"
    if idx_path.is_file():
        idx = json.loads(idx_path.read_text(encoding="utf-8"))
        for sid in sorted(idx.keys()):
            sdir = root / sid
            area_p = sdir / "area.json"
            ortho_p = sdir / "ortho.png"
            ometa_p = sdir / "ortho.json"
            if not (area_p.is_file() and ortho_p.is_file() and ometa_p.is_file()):
                continue
            om = json.loads(ometa_p.read_text(encoding="utf-8"))
            info = idx[sid]
            yield sid, info.get("country", "Unknown"), area_p, ortho_p, float(om["lat0"]), float(om["lon0"]), om["merc"]
        return
    for meta_p in sorted(root.glob("*.json")):
        if meta_p.name == "index.json":
            continue
        jpg_p = meta_p.with_suffix(".jpg")
        if not jpg_p.is_file():
            continue
        meta = json.loads(meta_p.read_text(encoding="utf-8"))
        yield meta_p.stem, meta.get("country", "Unknown"), Path(meta["json_path"]), jpg_p, float(meta["lat"]), float(meta["lon"]), meta["merc"]


def load_dataset(data_dir, pool_path=DEFAULT_POOL, cache_path=None):
    pool_ids = load_pool_ids(pool_path)
    if cache_path and Path(cache_path).is_file():
        z = np.load(cache_path, allow_pickle=False)
        sids = z["sids"].tolist()
        for sid in set(sids):
            check_site_allowed(sid, pool_ids)
        return {
            "crops": z["crops"],
            "masks": z["masks"],
            "feats": z["feats"].astype(np.float32),
            "y_s": z["y_s"].astype(np.int64),
            "y_m": z["y_m"].astype(np.int64),
            "y_sol": z["y_sol"].astype(np.int64),
            "sids": np.array(sids),
            "countries": z["countries"],
            "auth_s": z["auth_s"].astype(bool),
        }

    crops, masks, feats_l = [], [], []
    ys_l, ym_l, ysol_l, sids_l, countries_l, auth_l = [], [], [], [], [], []
    for sid, country, area_p, img_p, lat0, lon0, merc in iter_site_sources(data_dir):
        check_site_allowed(sid, pool_ids)
        data = json.loads(area_p.read_text(encoding="utf-8"))
        img = cv2.imread(str(img_p))
        if img is None:
            continue
        img = cv2.cvtColor(img, cv2.COLOR_BGR2RGB)
        blds = data.get("buildings", [])
        sol_count = sum(
            1 for b in blds for el in (b.get("elements") or [])
            if el.get("kind") == "solar_panel" and el.get("source", "") not in BAD_SOLAR_SRC
        )
        has_solar_gt = sol_count > 0
        for b in blds:
            src = b.get("attr_sources") or {}
            rs = src.get("roof", "")
            ms = src.get("roof_material", "")
            r_raw = norm_shape(b.get("roof")) if rs not in BAD_SHAPE_SRC else None
            m_raw = norm_mat(b.get("roof_material")) if ms not in BAD_MAT_SRC and "facade" not in ms else None
            y_m = MAT_IDX.get(m_raw, -1)
            y_sol = -1
            if has_solar_gt:
                has_p = any(
                    el.get("kind") == "solar_panel" and el.get("source", "") not in BAD_SOLAR_SRC
                    for el in (b.get("elements") or [])
                )
                y_sol = 1 if has_p else 0
            if r_raw not in SHAPE_IDX and y_m < 0:
                continue
            outers, holes = parse_rings(b.get("rings") or [])
            if not outers:
                continue
            res = extract_crop(img, outers, holes, lat0, lon0, merc, crop_size=CROP_SIZE, pad=CROP_PAD)
            if res is None:
                continue
            crop, mask, feats = res
            if not is_valid_crop(crop, mask, holes, feats):
                continue
            y_s, is_auth = filter_shape_label(b, r_raw, rs, country, feats)
            if y_s < 0 and y_m < 0:
                continue
            crops.append(crop)
            masks.append(mask)
            feats_l.append(feats)
            ys_l.append(y_s)
            ym_l.append(y_m)
            ysol_l.append(y_sol)
            sids_l.append(sid)
            countries_l.append(country)
            auth_l.append(is_auth)

    ds = {
        "crops": np.stack(crops).astype(np.uint8),
        "masks": np.stack(masks).astype(np.uint8),
        "feats": np.stack(feats_l).astype(np.float32),
        "y_s": np.array(ys_l, dtype=np.int64),
        "y_m": np.array(ym_l, dtype=np.int64),
        "y_sol": np.array(ysol_l, dtype=np.int64),
        "sids": np.array(sids_l),
        "countries": np.array(countries_l),
        "auth_s": np.array(auth_l, dtype=bool),
    }
    if cache_path:
        Path(cache_path).parent.mkdir(parents=True, exist_ok=True)
        np.savez_compressed(cache_path, **ds)
    return ds


def encode_subset(ds, idx):
    xs, fs = [], []
    crops, masks, feats = ds["crops"], ds["masks"], ds["feats"]
    for i in idx:
        x, f = encode_crop(crops[i], masks[i], feats[i])
        xs.append(x.astype(np.float16))
        fs.append(f)
    return (
        torch.from_numpy(np.stack(xs)),
        torch.from_numpy(np.stack(fs)),
        torch.from_numpy(ds["y_s"][idx].astype(np.int64)),
        torch.from_numpy(ds["y_m"][idx].astype(np.int64)),
        torch.from_numpy(ds["y_sol"][idx].astype(np.float32)),
    )


def gpu_aug(bx, bf, mean_t, std_t):
    b = bx.shape[0]
    x = bx.float()
    hflip = torch.rand(b, 1, 1, 1, device=x.device) < 0.5
    x = torch.where(hflip, torch.flip(x, (-1,)), x)
    vflip = torch.rand(b, 1, 1, 1, device=x.device) < 0.5
    x = torch.where(vflip, torch.flip(x, (-2,)), x)
    rgb = x[:, :3] * std_t + mean_t
    gain = 0.90 + 0.20 * torch.rand(b, 1, 1, 1, device=x.device)
    bias = -0.04 + 0.08 * torch.rand(b, 1, 1, 1, device=x.device)
    ch_g = 0.95 + 0.10 * torch.rand(b, 3, 1, 1, device=x.device)
    rgb = rgb * gain * ch_g + bias
    rgb = rgb + 0.01 * torch.randn_like(rgb)
    x = torch.cat([(rgb - mean_t) / std_t, x[:, 3:]], dim=1)
    f = bf.float() + 0.01 * torch.randn_like(bf.float())
    return x, f


def compute_weights(labels, n_cls, power=0.48, min_w=0.55, max_w=5.0):
    cnt = np.zeros(n_cls, dtype=np.float64)
    for y in labels:
        if 0 <= int(y) < n_cls:
            cnt[int(y)] += 1.0
    w = np.ones(n_cls, dtype=np.float32)
    pos = cnt > 0
    if pos.any():
        total = float(cnt[pos].sum())
        n_pos = int(pos.sum())
        raw = np.power(total / (n_pos * cnt[pos]), power)
        raw = raw / max(float(raw.mean()), 1e-8)
        w[pos] = np.clip(raw, min_w, max_w).astype(np.float32)
        w[~pos] = 0.0
    return torch.tensor(w, dtype=torch.float32)


def focal_ce(logits, target, weight=None, gamma=1.4, label_smoothing=0.04):
    log_p = F.log_softmax(logits.float(), dim=-1)
    p = log_p.exp()
    pt = p.gather(1, target.unsqueeze(1)).squeeze(1)
    focal = (1.0 - pt).clamp(min=0.0) ** gamma
    nll = -log_p.gather(1, target.unsqueeze(1)).squeeze(1)
    smooth = -log_p.mean(dim=-1)
    loss = (1.0 - label_smoothing) * nll + label_smoothing * smooth
    if weight is not None:
        loss = loss * weight[target]
    return (focal * loss).mean()


def fit_temperature_ce(logits, targets, t_min=0.5, t_max=2.5):
    if len(targets) < 20:
        return 1.0
    lt = torch.from_numpy(logits.astype(np.float32))
    yt = torch.from_numpy(targets.astype(np.int64))
    best_t = 1.0
    best_nll = float("inf")
    for t in np.linspace(t_min, t_max, 81):
        nll = float(F.cross_entropy(lt / float(t), yt).item())
        if nll < best_nll:
            best_nll = nll
            best_t = float(t)
    for t in np.linspace(max(t_min, best_t - 0.05), min(t_max, best_t + 0.05), 41):
        nll = float(F.cross_entropy(lt / float(t), yt).item())
        if nll < best_nll:
            best_nll = nll
            best_t = float(t)
    return best_t


def fit_temperature_bce(logits, targets, t_min=0.5, t_max=2.5):
    if len(targets) < 20:
        return 1.0
    lt = torch.from_numpy(logits.astype(np.float32))
    yt = torch.from_numpy(targets.astype(np.float32))
    best_t = 1.0
    best_nll = float("inf")
    for t in np.linspace(t_min, t_max, 81):
        nll = float(F.binary_cross_entropy_with_logits(lt / float(t), yt).item())
        if nll < best_nll:
            best_nll = nll
            best_t = float(t)
    return best_t


def infer_logits(model, vx, vf, dev, tta=True):
    model.eval()
    bs = 128
    sl_all, ml_all, soll_all = [], [], []
    with torch.inference_mode():
        for st in range(0, len(vx), bs):
            bx = vx[st:st + bs].to(dev, non_blocking=True).float()
            bf = vf[st:st + bs].to(dev, non_blocking=True).float()
            if tta:
                sl_a = ml_a = soll_a = None
                for dims in ((), (-1,), (-2,), (-2, -1)):
                    xx = torch.flip(bx, dims) if dims else bx
                    sl, ml, soll = model(xx, bf)
                    sl_a = sl.float() if sl_a is None else sl_a + sl.float()
                    ml_a = ml.float() if ml_a is None else ml_a + ml.float()
                    soll_a = soll.float() if soll_a is None else soll_a + soll.float()
                sl_all.append((sl_a * 0.25).cpu().numpy())
                ml_all.append((ml_a * 0.25).cpu().numpy())
                soll_all.append((soll_a * 0.25).cpu().numpy())
            else:
                sl, ml, soll = model(bx, bf)
                sl_all.append(sl.float().cpu().numpy())
                ml_all.append(ml.float().cpu().numpy())
                soll_all.append(soll.float().cpu().numpy())
    return np.concatenate(sl_all), np.concatenate(ml_all), np.concatenate(soll_all)


def class_metrics(y_true, y_pred, names):
    out = {}
    f1s = []
    for i, name in enumerate(names):
        tp = int(np.sum((y_true == i) & (y_pred == i)))
        fp = int(np.sum((y_true != i) & (y_pred == i)))
        fn = int(np.sum((y_true == i) & (y_pred != i)))
        sup = int(np.sum(y_true == i))
        p = tp / (tp + fp) if (tp + fp) > 0 else 0.0
        r = tp / (tp + fn) if (tp + fn) > 0 else 0.0
        f1 = 2 * p * r / (p + r) if (p + r) > 0 else 0.0
        if sup > 0:
            f1s.append(f1)
        out[name] = (p, r, f1, sup)
    return out, float(np.mean(f1s)) if f1s else 0.0


def run_split_train(ds, tr_idx, va_idx, args, dev, seed=42):
    random.seed(seed)
    np.random.seed(seed)
    torch.manual_seed(seed)
    if dev == "cuda":
        torch.cuda.manual_seed_all(seed)

    tx, tf, tys, tym, tysol = encode_subset(ds, tr_idx)
    vx, vf, vys, vym, vysol = encode_subset(ds, va_idx)

    if dev == "cuda":
        tx = tx.to(dev)
        tf = tf.to(dev)
        tys = tys.to(dev)
        tym = tym.to(dev)
        tysol = tysol.to(dev)

    w_s = compute_weights(ds["y_s"][tr_idx], len(ROOF_SHAPES), power=0.48, min_w=0.55, max_w=5.0).to(dev)
    w_m = compute_weights(ds["y_m"][tr_idx], len(ROOF_MATERIALS), power=0.38, min_w=0.60, max_w=3.2).to(dev)
    pos_sol = max(float((ds["y_sol"][tr_idx] == 1).sum()), 1.0)
    neg_sol = max(float((ds["y_sol"][tr_idx] == 0).sum()), 1.0)
    pos_w_sol = torch.tensor([min(max(neg_sol / pos_sol, 1.0), 4.0)], device=dev)

    mean_t = torch.tensor(IMAGENET_MEAN, device=dev).view(1, 3, 1, 1)
    std_t = torch.tensor(IMAGENET_STD, device=dev).view(1, 3, 1, 1)

    model = RoofNet(backbone_name=args.backbone, pretrained=True).to(dev)
    opt = torch.optim.AdamW(model.parameters(), lr=args.lr, weight_decay=args.wd)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(opt, T_max=args.epochs, eta_min=1e-6)
    use_bf16 = dev == "cuda" and torch.cuda.is_bf16_supported()
    amp_dtype = torch.bfloat16 if use_bf16 else torch.float16
    scaler = torch.amp.GradScaler("cuda", enabled=(dev == "cuda" and not use_bf16))

    best_score = -1.0
    best_sd = None
    n_tr = len(tx)
    ys_va = vys.numpy()
    ym_va = vym.numpy()
    auth_va = ds["auth_s"][va_idx]

    for ep in range(1, args.epochs + 1):
        model.train()
        perm = torch.randperm(n_tr, device=tx.device)
        for st in range(0, n_tr, args.batch):
            idx_b = perm[st:st + args.batch]
            if len(idx_b) < 2:
                continue
            bx, bf = gpu_aug(tx[idx_b], tf[idx_b], mean_t, std_t)
            bys = tys[idx_b].to(dev)
            bym = tym[idx_b].to(dev)
            bysol = tysol[idx_b].to(dev)
            opt.zero_grad(set_to_none=True)
            with torch.amp.autocast("cuda", dtype=amp_dtype, enabled=(dev == "cuda")):
                sl, ml, soll = model(bx, bf)
                loss = torch.zeros((), device=dev)
                sm = bys >= 0
                if sm.any():
                    loss = loss + focal_ce(sl[sm], bys[sm], weight=w_s, gamma=1.4, label_smoothing=0.04)
                mm = bym >= 0
                if mm.any():
                    loss = loss + 0.65 * focal_ce(ml[mm], bym[mm], weight=w_m, gamma=1.2, label_smoothing=0.03)
                solm = bysol >= 0
                if solm.any():
                    loss = loss + 0.25 * F.binary_cross_entropy_with_logits(soll[solm].float(), bysol[solm], pos_weight=pos_w_sol)
            if scaler.is_enabled():
                scaler.scale(loss).backward()
                scaler.unscale_(opt)
                torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0)
                scaler.step(opt)
                scaler.update()
            else:
                loss.backward()
                torch.nn.utils.clip_grad_norm_(model.parameters(), 2.0)
                opt.step()
        sched.step()

        if ep >= 8 and (ep % 2 == 0 or ep == args.epochs):
            sl_v, ml_v, _ = infer_logits(model, vx, vf, dev, tta=False)
            s_acc = float((sl_v[ys_va >= 0].argmax(1) == ys_va[ys_va >= 0]).mean()) if (ys_va >= 0).any() else 0.0
            _, s_mf1 = class_metrics(ys_va[ys_va >= 0], sl_v[ys_va >= 0].argmax(1), ROOF_SHAPES) if (ys_va >= 0).any() else ({}, 0.0)
            m_acc = float((ml_v[ym_va >= 0].argmax(1) == ym_va[ym_va >= 0]).mean()) if (ym_va >= 0).any() else 0.0
            score = s_acc + 0.30 * s_mf1 + 0.25 * m_acc
            if score > best_score:
                best_score = score
                best_sd = {k: v.detach().cpu().clone() for k, v in model.state_dict().items()}

    if best_sd is not None:
        model.load_state_dict(best_sd)
    sl_v, ml_v, soll_v = infer_logits(model, vx, vf, dev, tta=True)

    cal_s_mask = (ys_va >= 0) & auth_va
    if int(cal_s_mask.sum()) < 100:
        cal_s_mask = ys_va >= 0
    shape_temp = fit_temperature_ce(sl_v[cal_s_mask], ys_va[cal_s_mask])
    mat_temp = fit_temperature_ce(ml_v[ym_va >= 0], ym_va[ym_va >= 0])
    sol_va = vysol.numpy()
    sol_mask = sol_va >= 0
    solar_temp = fit_temperature_bce(soll_v[sol_mask], sol_va[sol_mask])

    return model, sl_v, ml_v, soll_v, shape_temp, mat_temp, solar_temp


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--data", default=os.environ.get("MAPMAKER_ROOF_DATA"))
    ap.add_argument("--out", default="assets/models/roof_net.pt")
    ap.add_argument("--pool", default=DEFAULT_POOL)
    ap.add_argument("--cache", default=None)
    ap.add_argument("--backbone", default=BACKBONE_NAME)
    ap.add_argument("--val", default=",".join(sorted(DEFAULT_VAL_SITES)))
    ap.add_argument("--epochs", type=int, default=30)
    ap.add_argument("--batch", type=int, default=64)
    ap.add_argument("--lr", type=float, default=3e-4)
    ap.add_argument("--wd", type=float, default=5e-2)
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--save", action="store_true", default=True)
    ap.add_argument("--no-save", dest="save", action="store_false")
    args = ap.parse_args()

    if not args.data:
        raise SystemExit("pass --data or set MAPMAKER_ROOF_DATA")
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    val_sites = {s.strip() for s in args.val.split(",") if s.strip()}
    hold_ids = load_hold_ids()
    for sid in val_sites:
        assert sid not in hold_ids, f"FORBIDDEN HOLDOUT SITE: {sid}"

    cache_path = args.cache or str(Path(args.data) / "cache_roof_v7.npz")
    t0 = time.perf_counter()
    ds = load_dataset(args.data, pool_path=args.pool, cache_path=cache_path)
    print(f"loaded {len(ds['sids'])} samples across {len(set(ds['sids'].tolist()))} sites in {time.perf_counter() - t0:.1f}s")

    va_mask = np.array([s in val_sites for s in ds["sids"]])
    tr_idx = np.nonzero(~va_mask)[0]
    va_idx = np.nonzero(va_mask)[0]
    print(f"train={len(tr_idx)} ({len(set(ds['sids'][tr_idx].tolist()))} sites), val={len(va_idx)} ({len(set(ds['sids'][va_idx].tolist()))} sites)")
    print("train shape dist:", {ROOF_SHAPES[k]: int(v) for k, v in Counter(ds["y_s"][tr_idx][ds["y_s"][tr_idx] >= 0].tolist()).items()})
    print("train mat dist:", {ROOF_MATERIALS[k]: int(v) for k, v in Counter(ds["y_m"][tr_idx][ds["y_m"][tr_idx] >= 0].tolist()).items()})

    model, sl_v, ml_v, soll_v, shape_temp, mat_temp, solar_temp = run_split_train(ds, tr_idx, va_idx, args, dev, seed=args.seed)

    ys_va = ds["y_s"][va_idx]
    ym_va = ds["y_m"][va_idx]
    sm = ys_va >= 0
    if sm.any():
        sp = torch.softmax(torch.from_numpy(sl_v[sm]) / shape_temp, dim=-1).numpy()
        yt, yp = ys_va[sm], sp.argmax(1)
        maj = Counter(yt.tolist()).most_common(1)[0][0]
        cm, mf1 = class_metrics(yt, yp, ROOF_SHAPES)
        print(f"val shape: n={len(yt)} acc={np.mean(yt == yp):.4f} maj={np.mean(yt == maj):.4f} mf1={mf1:.4f} temp={shape_temp:.3f}")
        for k, (p, r, f1, sup) in cm.items():
            if sup > 0:
                print(f"  {k:12s} n={sup:4d} P={p:.3f} R={r:.3f} F1={f1:.3f}")
    mm = ym_va >= 0
    if mm.any():
        mp = torch.softmax(torch.from_numpy(ml_v[mm]) / mat_temp, dim=-1).numpy()
        yt, yp = ym_va[mm], mp.argmax(1)
        maj = Counter(yt.tolist()).most_common(1)[0][0]
        cm, mf1 = class_metrics(yt, yp, ROOF_MATERIALS)
        print(f"val mat: n={len(yt)} acc={np.mean(yt == yp):.4f} maj={np.mean(yt == maj):.4f} mf1={mf1:.4f} temp={mat_temp:.3f}")
        for k, (p, r, f1, sup) in cm.items():
            if sup > 0:
                print(f"  {k:12s} n={sup:4d} P={p:.3f} R={r:.3f} F1={f1:.3f}")

    if args.save:
        out_p = Path(args.out)
        out_p.parent.mkdir(parents=True, exist_ok=True)
        save_compact(model, str(out_p), shape_temp=shape_temp, mat_temp=mat_temp, solar_temp=solar_temp)
        sz = out_p.stat().st_size
        assert sz <= 4_194_304, f"Model exceeds 4 MiB cap: {sz} bytes"
        print(f"saved {out_p} ({sz} bytes, shape_temp={shape_temp:.3f}, mat_temp={mat_temp:.3f}, solar_temp={solar_temp:.3f})")


if __name__ == "__main__":
    main()
