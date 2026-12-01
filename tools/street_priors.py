import json
import math
import sys
from collections import Counter
from pathlib import Path

import numpy as np
from shapely.geometry import LineString, Point, Polygon
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "lots"))
from common import areas

MODELS = ROOT / "crates" / "area_describer" / "models"

FEATS = [
    "cls", "default_w", "lanes", "oneway", "speed", "lit", "unpaved", "road_len",
    "junc_deg", "has_sep_foot",
    "bld_left_med", "bld_right_med", "bld_corridor", "bld_near_15m", "bld_density",
    "is_us",
]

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
            per.append({"f": np.where(leaf, -1, n["feature_idx"]).astype(int).tolist(), "t": [float(np.clip(v, -1e30, 1e30)) if not np.isnan(v) else 0.0 for v in n["num_threshold"]],
                        "m": n["missing_go_to_left"].astype(int).tolist(), "l": n["left"].astype(int).tolist(), "r": n["right"].astype(int).tolist(),
                        "v": [float(v) for v in n["value"]]})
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


def load_area(a):
    gp = a.dir / "g.npz"
    op = a.dir / "osm.json"
    if not gp.exists() or not op.exists():
        return []
    t = np.load(gp)["t"]
    if (t == 1).mean() <= 0.003:
        return []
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
    is_us = 1.0 if a.id.startswith("us_") or a.id.endswith("_us") else 0.0
    rows = []
    for idx, (line, tags, (cls_id, def_w)) in enumerate(roads):
        coords = list(line.coords)
        length = line.length
        p0, p1 = Point(coords[0]), Point(coords[-1])
        deg = 0
        for j in rtree.query(line.buffer(5.0)):
            if j != idx:
                oj = roads[j][0]
                if p0.distance(oj) < 5.0 or p1.distance(oj) < 5.0:
                    deg += 1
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
        walks = [p[2] for p in (left_t if has_l else []) + (right_t if has_r else []) if p[2] > 0]
        twalk = float(np.median(walks)) if walks else 0.0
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
            "width": tw, "has_walk": int(has_l or has_r), "walk_m": twalk,
            "X": np.array([
                float(cls_id), float(def_w), lanes, oneway, spd, lit, unp, float(length),
                float(deg), sep_foot, blm, brm, bcor, bn15, bld_dens, is_us,
            ], float),
        })
    return rows


def active_cols(X):
    return [j for j in range(X.shape[1]) if len(np.unique(X[np.isfinite(X[:, j]), j])) >= 2]


def run_width(rows, out_name):
    tr = [r for r in rows if r["split"] in ("train", "val")]
    te = [r for r in rows if r["split"] == "test"]
    Xtr = np.stack([r["X"] for r in tr])
    cols = active_cols(Xtr)
    ytr = np.array([r["width"] for r in tr], float)
    m = HistGradientBoostingRegressor(max_iter=150, learning_rate=0.05, max_leaf_nodes=23, l2_regularization=1.5, random_state=0).fit(Xtr[:, cols], ytr)
    print(f"\n=== street width_m (train={len(tr)}, test={len(te)}) ===", flush=True)
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms, ds = [], []
    for s, lst in sorted(by.items()):
        X = np.stack([r["X"] for r in lst])
        y = np.array([r["width"] for r in lst], float)
        d = np.array([r["default_w"] for r in lst], float)
        p = m.predict(X[:, cols])
        mae_m = float(np.mean(np.abs(p - y)))
        mae_d = float(np.mean(np.abs(d - y)))
        ms.append(mae_m)
        ds.append(mae_d)
        print(f"    {s:16s} n={len(y):4d}  MAE={mae_m:5.2f} m  vs OSM-default={mae_d:5.2f} m", flush=True)
    print(f"  mean MAE={np.mean(ms):.2f} m vs OSM-default={np.mean(ds):.2f} m", flush=True)
    if out_name:
        doc = export(m, [FEATS[j] for j in cols], MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols])[:, 0] - m.predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, max|diff|={chk:.2e}", flush=True)


def run_sidewalk(rows, out_name):
    tr = [r for r in rows if r["split"] in ("train", "val")]
    te = [r for r in rows if r["split"] == "test"]
    Xtr = np.stack([r["X"] for r in tr])
    cols = active_cols(Xtr)
    ytr = np.array(["yes" if r["has_walk"] else "no" for r in tr])
    m = HistGradientBoostingClassifier(max_iter=150, learning_rate=0.05, max_leaf_nodes=23, l2_regularization=1.5, random_state=0).fit(Xtr[:, cols], ytr)
    common = Counter(ytr).most_common(1)[0][0]
    print(f"\n=== street has_sidewalk (train={len(tr)}, test={len(te)}) ===", flush=True)
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms, bs = [], []
    for s, lst in sorted(by.items()):
        X = np.stack([r["X"] for r in lst])
        y = np.array(["yes" if r["has_walk"] else "no" for r in lst])
        p = m.predict(X[:, cols])
        acc = float(np.mean(p == y))
        bacc = float(np.mean(y == common))
        ms.append(acc)
        bs.append(bacc)
        print(f"    {s:16s} n={len(y):4d}  acc={acc:5.1%}  vs global-{common}={bacc:5.1%}", flush=True)
    print(f"  mean acc={np.mean(ms):.1%} vs global={np.mean(bs):.1%}", flush=True)
    if out_name:
        doc = export(m, [FEATS[j] for j in cols], MODELS / out_name, m.classes_)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols]) - m._raw_predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, max|diff|={chk:.2e}", flush=True)


def main():
    do_export = "--export" in sys.argv
    rows = []
    for sp in ("train", "val", "test"):
        for a in areas(sp):
            rs = load_area(a)
            if rs:
                rows.extend(rs)
    print(f"total roads: {len(rows)}", flush=True)
    run_width(rows, "street_width.json" if do_export else None)
    run_sidewalk(rows, "street_sidewalk.json" if do_export else None)


if __name__ == "__main__":
    main()
