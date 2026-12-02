import json
import math
import sys
from collections import Counter
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
import torch
from shapely import wkb
from shapely.geometry import LineString, Point, Polygon
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "lots"))
from common import areas
from ground_net import K as GROUND_K, predict as ground_predict
from holdout_guard import is_train_clean
from net import DEV, RUNS, UNet

MODELS = ROOT / "crates" / "area_describer" / "models"
EXP_DIR = Path(r"D:\urban_life_data\expanded")

FEATS = [
    "cls", "default_w", "lanes", "oneway", "speed", "lit", "unpaved", "road_len",
    "junc_deg", "has_sep_foot",
    "bld_left_med", "bld_right_med", "bld_corridor", "bld_near_15m", "bld_density",
    "lat", "lon", "abs_lat", "is_us", "is_eu",
    "cross_w", "cross_walk", "cross_verge", "cross_stations", "cross_has_walk",
]
N_CROSS = 5

EU_CC = {"GB", "IE", "FR", "DE", "NL", "BE", "LU", "CH", "AT", "IT", "ES", "PT", "PL", "SE", "FI", "NO", "DK", "CZ", "EE"}

HW_CLS = {
    "motorway": (0, 14.0), "motorway_link": (0, 10.0), "trunk": (0, 14.0), "trunk_link": (0, 10.0),
    "primary": (1, 11.0), "primary_link": (1, 8.5), "secondary": (1, 10.0), "secondary_link": (1, 8.0),
    "tertiary": (2, 8.5), "tertiary_link": (2, 7.5),
    "residential": (3, 7.0), "unclassified": (3, 7.0),
    "living_street": (4, 5.5),
}


def export(m, feats, path, classes=None):
    trees = []
    for it in m._predictors:
        per = []
        for pr in it:
            n = pr.nodes
            leaf = n["is_leaf"].astype(bool)
            per.append({
                "f": np.where(leaf, -1, n["feature_idx"]).astype(int).tolist(),
                "t": [float(np.clip(v, -1e30, 1e30)) if not np.isnan(v) else 0.0 for v in n["num_threshold"]],
                "m": n["missing_go_to_left"].astype(int).tolist(),
                "l": n["left"].astype(int).tolist(),
                "r": n["right"].astype(int).tolist(),
                "v": [float(v) for v in n["value"]],
            })
        trees.append(per)
    base = np.asarray(m._baseline_prediction, float).ravel().tolist()
    doc = {"features": feats, "classes": [str(c) for c in classes] if classes is not None else [], "baseline": base, "trees": trees}
    path.write_text(json.dumps(doc, separators=(",", ":")))
    return doc


def eval_doc(doc, X):
    out = np.tile(np.array(doc["baseline"]), (len(X), 1))
    for it in doc["trees"]:
        for k, t in enumerate(it):
            for r, x in enumerate(X):
                n = 0
                while t["f"][n] >= 0:
                    v = x[t["f"][n]]
                    left = t["m"][n] if np.isnan(v) else v <= t["t"][n]
                    n = t["l"][n] if left else t["r"][n]
                out[r, k] += t["v"][n]
    return out


def parse_float(s):
    if s is None:
        return np.nan
    tok = str(s).strip().split()[0].replace(",", ".")
    try:
        return float(tok)
    except ValueError:
        return np.nan


def area_cc(aid):
    parts = aid.split("_")
    for tok in (parts[0].upper(), parts[-1].upper()):
        if len(tok) == 2 and tok.isalpha():
            return tok
    return ""


def profile_truth(t, size, x0, y0, nx, ny):
    n = t.shape[0]
    mpp = size / n
    step = 0.25
    k = 64
    ds = (np.arange(k) + 0.5) * step
    xs = x0 + nx * ds
    ys = y0 + ny * ds
    q = np.floor(xs / mpp).astype(int)
    r = np.floor((size - ys) / mpp).astype(int)
    ok = (q >= 0) & (r >= 0) & (q < n) & (r < n)
    v = np.full(k, 255, np.uint16)
    v[ok] = t[r[ok], q[ok]]
    cw = v == 1
    starts = np.flatnonzero(cw)
    if len(starts) == 0 or starts[0] * step > 2.5:
        return None
    i = last = int(starts[0])
    while i < k and i - last <= 3:
        if cw[i]:
            last = i
        i += 1
    if last + 1 >= k or v[last + 1] == 255 or v[last + 1] == 0:
        return None
    edge = (last + 1) * step
    near = v[last + 1:min(k, last + 1 + 32)]
    sw_pos = np.flatnonzero(near == 4)
    allowed = (near == 1) | (near == 2) | (near == 4) | (near == 8) | (near == 32)
    blk_pos = np.flatnonzero(~allowed)
    verge = walk = 0.0
    if len(sw_pos) and (len(blk_pos) == 0 or sw_pos[0] < blk_pos[0]):
        w0 = int(sw_pos[0])
        verge = float((near[:w0] == 32).sum()) * step
        w = 0
        while w0 + w < len(near) and near[w0 + w] == 4:
            w += 1
        walk = w * step
    return edge, verge, walk if walk >= 0.75 else 0.0


def profile_pred(cls_map, size, x0, y0, nx, ny):
    n = cls_map.shape[0]
    mpp = size / n
    step = 0.25
    k = 64
    ds = (np.arange(k) + 0.5) * step
    xs = x0 + nx * ds
    ys = y0 + ny * ds
    q = np.floor(xs / mpp).astype(int)
    r = np.floor((size - ys) / mpp).astype(int)
    ok = (q >= 0) & (r >= 0) & (q < n) & (r < n)
    v = np.full(k, 255, np.uint8)
    v[ok] = cls_map[r[ok], q[ok]]
    cw = v == 0
    starts = np.flatnonzero(cw)
    if len(starts) == 0 or starts[0] * step > 2.5:
        return None
    i = last = int(starts[0])
    while i < k and i - last <= 3:
        if cw[i]:
            last = i
        i += 1
    if i >= k or v[last + 1] == 255:
        return None
    edge = (last + 1) * step
    near = v[last + 1:min(k, last + 1 + 32)]
    sw_pos = np.flatnonzero(near == 2)
    allowed = (near == 0) | (near == 1) | (near == 2) | (near == 3) | (near == 5)
    blk_pos = np.flatnonzero(~allowed)
    verge = walk = 0.0
    if len(sw_pos) and (len(blk_pos) == 0 or sw_pos[0] < blk_pos[0]):
        w0 = int(sw_pos[0])
        verge = float((near[:w0] == 5).sum()) * step
        w = 0
        while w0 + w < len(near) and near[w0 + w] == 2:
            w += 1
        walk = w * step
    return edge, verge, walk if walk >= 0.75 else 0.0


def load_ground_model():
    ckpt = RUNS / "ground_g" / "model.pt"
    if not ckpt.exists():
        return None
    m = UNet(GROUND_K).to(DEV)
    m.load_state_dict(torch.load(ckpt, map_location=DEV))
    m.eval()
    return m


def load_area(a, gmodel):
    gp = a.dir / "g.npz"
    op = a.dir / "osm.json"
    if not gp.exists() or not op.exists():
        return []
    if a.split in ("train", "val") and not is_train_clean(a.lat, a.lon):
        return []
    t = np.load(gp)["t"]
    if (t == 1).mean() <= 0.003:
        return []
    cls_map = None
    if gmodel is not None and (a.dir / "x.npy").exists():
        x = torch.from_numpy(np.load(a.dir / "x.npy"))
        cls_map = ground_predict(gmodel, x).cpu().numpy().astype(np.uint8)
        if (a.dir / "y.npz").exists():
            lot = np.load(a.dir / "y.npz")["lot"]
            cls_map[(lot > 0) & ((cls_map == 2) | (cls_map == 3))] = 4
    ky = 111320.0
    kx = ky * math.cos(math.radians(a.lat))
    to_xy = lambda lo, la: ((lo - a.lon) * kx + a.size / 2.0, (la - a.lat) * ky + a.size / 2.0)
    osm = json.load(open(op, encoding="utf-8"))
    roads, foots, blds = [], [], []
    for e in osm.get("elements", []):
        tags = e.get("tags") or {}
        geom = e.get("geometry") or []
        if len(geom) < 2:
            continue
        pts = [to_xy(q["lon"], q["lat"]) for q in geom]
        hw = tags.get("highway")
        if hw in HW_CLS:
            line = LineString(pts)
            if line.length >= 25.0:
                roads.append((line, tags, HW_CLS[hw]))
        elif hw in ("footway", "path", "cycleway", "pedestrian"):
            foots.append(LineString(pts))
        elif tags.get("building") and len(pts) >= 4:
            p = Polygon(pts)
            if p.is_valid and p.area >= 15.0:
                blds.append(p)
    ovp = a.dir / "overture.json"
    if ovp.exists() and len(blds) < 50:
        for o in json.load(open(ovp, encoding="utf-8")):
            r = o.get("ring") or []
            if len(r) >= 3:
                p = Polygon([to_xy(q[1], q[0]) for q in r])
                if p.is_valid and p.area >= 15.0:
                    blds.append(p)
    if not roads:
        return []
    rtree = STRtree([r[0] for r in roads])
    ftree = STRtree(foots) if foots else None
    btree = STRtree(blds) if blds else None
    cc = area_cc(a.id)
    is_us = 1.0 if cc == "US" else 0.0
    is_eu = 1.0 if cc in EU_CC else 0.0
    rows = []
    for idx, (line, tags, (cls_id, def_w)) in enumerate(roads):
        coords = list(line.coords)
        length = line.length
        p0, p1 = Point(coords[0]), Point(coords[-1])
        deg = sum(1 for j in rtree.query(line.buffer(5.0)) if j != idx and (p0.distance(roads[j][0]) < 5.0 or p1.distance(roads[j][0]) < 5.0))
        sep_foot = 0.0
        if ftree is not None:
            for j in ftree.query(line.buffer(10.0)):
                if line.distance(foots[j]) <= 10.0 and foots[j].length >= 12.0:
                    sep_foot = 1.0
                    break
        near_blds = [blds[j] for j in btree.query(line.buffer(45.0))] if btree is not None else []
        bld_cnt40 = sum(1 for b in near_blds if line.distance(b) <= 40.0)
        bld_dens = bld_cnt40 / max(length / 100.0, 0.5)
        other_roads = [roads[j][0] for j in rtree.query(line.buffer(12.0)) if j != idx]
        left_t, right_t = [], []
        left_p, right_p = [], []
        bld_l, bld_r = [], []
        near15_hits = near15_tot = 0
        n_st = max(2, int(length // 3.0))
        for si in range(n_st):
            s = (si + 0.5) * 3.0
            if s >= length:
                break
            q0 = line.interpolate(max(0.0, s - 0.5))
            q1 = line.interpolate(min(length, s + 0.5))
            dx, dy = q1.x - q0.x, q1.y - q0.y
            ll = math.hypot(dx, dy)
            if ll < 0.1:
                continue
            ux, uy = dx / ll, dy / ll
            c = line.interpolate(s)
            if any(c.distance(o) < 9.0 for o in other_roads):
                continue
            pl = profile_truth(t, a.size, c.x, c.y, -uy, ux)
            pr = profile_truth(t, a.size, c.x, c.y, uy, -ux)
            if pl is not None:
                left_t.append(pl)
            if pr is not None:
                right_t.append(pr)
            if cls_map is not None:
                ql = profile_pred(cls_map, a.size, c.x, c.y, -uy, ux)
                qr = profile_pred(cls_map, a.size, c.x, c.y, uy, -ux)
                if ql is not None:
                    left_p.append(ql)
                if qr is not None:
                    right_p.append(qr)
            if si % 2 == 0:
                near15_tot += 1
                dl = dr = 50.0
                if near_blds:
                    ray_l = LineString([(c.x, c.y), (c.x - uy * 45.0, c.y + ux * 45.0)])
                    ray_r = LineString([(c.x, c.y), (c.x + uy * 45.0, c.y - ux * 45.0)])
                    for b in near_blds:
                        if ray_l.intersects(b):
                            dl = min(dl, c.distance(ray_l.intersection(b)))
                        if ray_r.intersects(b):
                            dr = min(dr, c.distance(ray_r.intersection(b)))
                if dl < 45.0:
                    bld_l.append(dl)
                if dr < 45.0:
                    bld_r.append(dr)
                if min(dl, dr) <= 15.0:
                    near15_hits += 1
        if len(left_t) < 4 or len(right_t) < 4:
            continue
        tw = float(np.median([p[0] for p in left_t]) + np.median([p[0] for p in right_t]))
        has_l = sum(p[2] > 0 for p in left_t) * 2 >= len(left_t)
        has_r = sum(p[2] > 0 for p in right_t) * 2 >= len(right_t)
        cw = cwk = cvg = cst = chas = np.nan
        if len(left_p) >= 4 and len(right_p) >= 4:
            cw = float(np.median([p[0] for p in left_p]) + np.median([p[0] for p in right_p]))
            hlp = sum(p[2] > 0 for p in left_p) * 2 >= len(left_p)
            hrp = sum(p[2] > 0 for p in right_p) * 2 >= len(right_p)
            wks = ([p for p in left_p if p[2] > 0] if hlp else []) + ([p for p in right_p if p[2] > 0] if hrp else [])
            cwk = float(np.median([p[2] for p in wks])) if wks else 0.0
            cvg = float(np.median([p[1] for p in wks])) if wks else 0.0
            cst = float(min(len(left_p), len(right_p)))
            chas = 1.0 if cwk > 0.0 else 0.0
        lanes = parse_float(tags.get("lanes"))
        if np.isfinite(lanes) and not (1 <= lanes <= 12):
            lanes = np.nan
        ow = tags.get("oneway")
        oneway = 1.0 if ow in ("yes", "1", "true", "-1") else (0.0 if ow == "no" else np.nan)
        spd = parse_float(tags.get("maxspeed"))
        if np.isfinite(spd) and "mph" in str(tags.get("maxspeed", "")).lower():
            spd *= 1.60934
        if np.isfinite(spd) and not (5 <= spd <= 140):
            spd = np.nan
        lt = tags.get("lit")
        lit = 1.0 if lt in ("yes", "24/7", "automatic") else (0.0 if lt in ("no", "disused") else np.nan)
        unp = 1.0 if tags.get("surface") in ("unpaved", "gravel", "dirt", "ground", "grass", "sand") else 0.0
        blm = float(np.median(bld_l)) if len(bld_l) >= 2 else np.nan
        brm = float(np.median(bld_r)) if len(bld_r) >= 2 else np.nan
        bcor = (blm + brm) if (np.isfinite(blm) and np.isfinite(brm)) else np.nan
        bn15 = (near15_hits / near15_tot) if near15_tot else 0.0
        rows.append({
            "split": a.split, "site": a.id, "default_w": def_w,
            "width": tw, "has_walk": int(has_l or has_r),
            "X": np.array([
                float(cls_id), float(def_w), lanes, oneway, spd, lit, unp, float(length),
                float(deg), sep_foot, blm, brm, bcor, bn15, bld_dens,
                float(a.lat), float(a.lon), abs(float(a.lat)), is_us, is_eu,
                cw, cwk, cvg, cst, chas,
            ], float),
        })
    return rows


def load_overture_roads():
    rdir = EXP_DIR / "overture_r"
    bdir = EXP_DIR / "overture_b"
    if not rdir.exists():
        return []
    rows = []
    for pf in sorted(rdir.glob("*.parquet")):
        tr = pq.read_table(pf)
        if tr.num_rows == 0:
            continue
        cid = pf.stem
        cc = tr["cc"][0].as_py()
        split = tr["split"][0].as_py()
        lat0 = float(tr["lat"][0].as_py())
        lon0 = float(tr["lon"][0].as_py())
        if split in ("train", "val") and not is_train_clean(lat0, lon0):
            continue
        is_us = 1.0 if cc == "US" else 0.0
        is_eu = 1.0 if cc in EU_CC else 0.0
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        roads, foots, sw_segs = [], [], []
        for cls, sub, wm, surf, spv, spu, flg, gw in zip(
            tr["class"].to_pylist(), tr["subclass"].to_pylist(), tr["width_m"].to_pylist(),
            tr["surface"].to_pylist(), tr["speed_v"].to_pylist(), tr["speed_u"].to_pylist(),
            tr["flags_s"].to_pylist(), tr["geom_wkb"].to_pylist(),
        ):
            try:
                g = wkb.loads(gw)
                if g.geom_type != "LineString":
                    continue
                ln = LineString([((x - lon0) * kx, (y - lat0) * ky) for x, y in g.coords])
            except Exception:
                continue
            if cls in HW_CLS and ln.length >= 20.0:
                roads.append((ln, HW_CLS[cls], wm, surf, spv, spu, flg))
            elif cls in ("footway", "path", "cycleway", "pedestrian") and ln.length >= 10.0:
                foots.append(ln)
                if sub == "sidewalk":
                    sw_segs.append(ln)
        if not roads:
            continue
        blds = []
        bf = bdir / pf.name
        if bf.exists():
            tb = pq.read_table(bf, columns=["geom_wkb"])
            for gw in tb["geom_wkb"].to_pylist()[:8000]:
                try:
                    g = wkb.loads(gw)
                    if g.geom_type == "MultiPolygon":
                        g = max(g.geoms, key=lambda q: q.area)
                    if g.geom_type == "Polygon":
                        p = Polygon([((x - lon0) * kx, (y - lat0) * ky) for x, y in g.exterior.coords])
                        if p.is_valid and p.area >= 20.0:
                            blds.append(p)
                except Exception:
                    pass
        city_has_sw_map = len(sw_segs) >= 120
        rtree = STRtree([r[0] for r in roads])
        ftree = STRtree(foots) if foots else None
        swtree = STRtree(sw_segs) if sw_segs else None
        btree = STRtree(blds) if blds else None
        for i, (ln, (cls_id, def_w), wm, surf, spv, spu, flg) in enumerate(roads):
            w_ok = wm is not None and 2.5 <= float(wm) <= 35.0
            has_sw = -1
            if city_has_sw_map and swtree is not None:
                near_sw = any(ln.distance(sw_segs[j]) <= 12.0 and sw_segs[j].length >= 12.0 for j in swtree.query(ln.buffer(12.0)))
                has_sw = 1 if near_sw else 0
            if not w_ok and has_sw < 0:
                continue
            coords = list(ln.coords)
            p0, p1 = Point(coords[0]), Point(coords[-1])
            deg = sum(1 for j in rtree.query(ln.buffer(5.0)) if j != i and (p0.distance(roads[j][0]) < 5.0 or p1.distance(roads[j][0]) < 5.0))
            sep_foot = 0.0
            if ftree is not None:
                for j in ftree.query(ln.buffer(10.0)):
                    if ln.distance(foots[j]) <= 10.0 and foots[j].length >= 12.0:
                        sep_foot = 1.0
                        break
            near_blds = [blds[j] for j in btree.query(ln.buffer(45.0))] if btree is not None else []
            bld_cnt40 = sum(1 for b in near_blds if ln.distance(b) <= 40.0)
            bld_dens = bld_cnt40 / max(ln.length / 100.0, 0.5)
            spd = np.nan
            if spv is not None:
                v = float(spv) * (1.60934 if spu == "mph" else 1.0)
                if 5.0 <= v <= 140.0:
                    spd = v
            unp = 1.0 if surf in ("unpaved", "gravel", "dirt", "ground", "grass", "sand") else 0.0
            oneway = 1.0 if (flg and "is_oneway" in flg) else np.nan
            rows.append({
                "split": split, "site": cid + "_ov", "default_w": def_w,
                "width": float(wm) if w_ok else np.nan,
                "has_walk": has_sw,
                "X": np.array([
                    float(cls_id), float(def_w), np.nan, oneway, spd, np.nan, unp, float(ln.length),
                    float(deg), sep_foot, np.nan, np.nan, np.nan, np.nan, bld_dens,
                    lat0, lon0, abs(lat0), is_us, is_eu,
                    np.nan, np.nan, np.nan, np.nan, np.nan,
                ], float),
            })
    return rows


def active_cols(X):
    return [j for j in range(X.shape[1]) if len(np.unique(X[np.isfinite(X[:, j]), j])) >= 2]


def cap_site(rows, limit=1200):
    rng = np.random.default_rng(3)
    by = {}
    for r in rows:
        by.setdefault(r["site"], []).append(r)
    out = []
    for _, lst in sorted(by.items()):
        if len(lst) > limit:
            idx = rng.choice(len(lst), limit, replace=False)
            out.extend(lst[i] for i in idx)
        else:
            out.extend(lst)
    return out


def augment_cross(X, y):
    has_c = np.isfinite(X[:, -N_CROSS])
    if not has_c.any():
        return X, y
    Xd = X[has_c].copy()
    Xd[:, -N_CROSS:] = np.nan
    return np.vstack([X, Xd]), np.concatenate([y, y[has_c]])


def run_width(rows, out_name):
    tr = cap_site([r for r in rows if r["split"] in ("train", "val") and np.isfinite(r["width"])])
    te = [r for r in rows if r["split"] == "test" and np.isfinite(r["width"])]
    Xraw = np.stack([r["X"] for r in tr])
    yraw = np.array([r["width"] for r in tr], float)
    Xtr, ytr = augment_cross(Xraw, yraw)
    cols = active_cols(Xtr)
    m = HistGradientBoostingRegressor(max_iter=240, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=20, l2_regularization=2.5, random_state=0).fit(Xtr[:, cols], ytr)
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms_c, ms_n, ds = [], [], []
    print(f"\n=== street width_m (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}) ===", flush=True)
    for s, lst in sorted(by.items()):
        if len(lst) < 10:
            continue
        X = np.stack([r["X"] for r in lst])
        X0 = X.copy()
        X0[:, -N_CROSS:] = np.nan
        y = np.array([r["width"] for r in lst], float)
        d = np.array([r["default_w"] for r in lst], float)
        ms_c.append(float(np.mean(np.abs(m.predict(X[:, cols]) - y))))
        ms_n.append(float(np.mean(np.abs(m.predict(X0[:, cols]) - y))))
        ds.append(float(np.mean(np.abs(d - y))))
    print(f"  out-of-city MAE: with_cross={np.mean(ms_c):.3f}m | no_cross={np.mean(ms_n):.3f}m | default={np.mean(ds):.3f}m", flush=True)
    if out_name:
        feats = [FEATS[j] for j in cols]
        doc = export(m, feats, MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols])[:, 0] - m.predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feats)} feats, max|diff|={chk:.2e}", flush=True)


def run_sidewalk(rows, out_name):
    tr = cap_site([r for r in rows if r["split"] in ("train", "val") and r["has_walk"] in (0, 1)])
    te = [r for r in rows if r["split"] == "test" and r["has_walk"] in (0, 1)]
    Xraw = np.stack([r["X"] for r in tr])
    yraw = np.array(["yes" if r["has_walk"] else "no" for r in tr])
    Xtr, ytr = augment_cross(Xraw, yraw)
    cols = active_cols(Xtr)
    m = HistGradientBoostingClassifier(max_iter=240, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=20, l2_regularization=2.5, random_state=0).fit(Xtr[:, cols], ytr)
    common = Counter(ytr).most_common(1)[0][0]
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ac_c, ac_n, bs = [], [], []
    print(f"\n=== street has_sidewalk (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}) ===", flush=True)
    for s, lst in sorted(by.items()):
        if len(lst) < 10:
            continue
        X = np.stack([r["X"] for r in lst])
        X0 = X.copy()
        X0[:, -N_CROSS:] = np.nan
        y = np.array(["yes" if r["has_walk"] else "no" for r in lst])
        ac_c.append(float(np.mean(m.predict(X[:, cols]) == y)))
        ac_n.append(float(np.mean(m.predict(X0[:, cols]) == y)))
        bs.append(float(np.mean(y == common)))
    print(f"  out-of-city acc: with_cross={np.mean(ac_c):.1%} | no_cross={np.mean(ac_n):.1%} | baseline-{common}={np.mean(bs):.1%}", flush=True)
    if out_name:
        feats = [FEATS[j] for j in cols]
        doc = export(m, feats, MODELS / out_name, m.classes_)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols]) - m._raw_predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feats)} feats, max|diff|={chk:.2e}", flush=True)


def main():
    do_export = "--export" in sys.argv
    gmodel = load_ground_model()
    print(f"ground model loaded={gmodel is not None} dev={DEV}", flush=True)
    rows = []
    for a in areas():
        rows.extend(load_area(a, gmodel))
    ov_rows = load_overture_roads()
    print(f"loaded {len(rows)} planimetric roads + {len(ov_rows)} overture roads", flush=True)
    all_rows = rows + ov_rows
    run_width(all_rows, "street_width.json" if do_export else None)
    run_sidewalk(all_rows, "street_sidewalk.json" if do_export else None)


if __name__ == "__main__":
    main()
