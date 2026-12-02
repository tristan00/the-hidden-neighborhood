import json
import math
import pickle
import sys
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
import pyarrow.parquet as pq
from sklearn.ensemble import HistGradientBoostingClassifier

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import SIZE, sites as yard_sites
from yardnet import shift_photo

MODELS = ROOT / "crates" / "area_describer" / "models"
EXP_DIR = Path(r"D:\urban_life_data\expanded")

FEATS = [
    "mean_r", "mean_g", "mean_b",
    "med_r", "med_g", "med_b",
    "std_r", "std_g", "std_b",
    "lum_mean", "lum_std", "sat_mean",
    "rg_diff", "rb_diff", "grad_mean",
    "area", "mean_width", "is_walk",
    "lat", "lon", "is_us",
]

SURF_MAP = {
    "Asphalt": "asphalt",
    "Concrete": "concrete",
    "Gravel": "gravel",
    "Shell": "gravel",
    "Brickpaver": "paving_stones",
    "Cobblestone": "paving_stones",
    "Dirt": "dirt",
}


def export(m, feats, path, classes):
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
    doc = {"features": feats, "classes": [str(c) for c in classes], "baseline": base, "trees": trees}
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


def sample_poly(img, poly, is_walk, lat, lon, is_us):
    if poly is None or poly.is_empty or poly.geom_type != "Polygon":
        return None
    area = float(poly.area)
    perim = float(poly.length)
    if area < 4.0 or perim < 1.0:
        return None
    mw = 2.0 * area / perim
    h, w = img.shape[:2]
    mpp = SIZE / w
    minx, miny, maxx, maxy = poly.bounds
    c0 = max(1, int(math.floor(minx / mpp)))
    c1 = min(w - 2, int(math.ceil(maxx / mpp)))
    r0 = max(1, int(math.floor((SIZE - maxy) / mpp)))
    r1 = min(h - 2, int(math.ceil((SIZE - miny) / mpp)))
    if c1 <= c0 + 1 or r1 <= r0 + 1:
        return None
    crop = img[r0:r1 + 1, c0:c1 + 1, :3]
    mask = np.zeros((r1 - r0 + 1, c1 - c0 + 1), np.uint8)
    xy = np.asarray(poly.exterior.coords, np.float32)
    pts = np.stack([np.round(xy[:, 0] / mpp) - c0, np.round((SIZE - xy[:, 1]) / mpp) - r0], 1).astype(np.int32)
    cv2.fillPoly(mask, [pts], 1)
    if mask.shape[0] > 4 and mask.shape[1] > 4:
        er = cv2.erode(mask, np.ones((3, 3), np.uint8))
        if er.sum() >= 12:
            mask = er
    ys, xs = np.nonzero(mask)
    if len(ys) < 9:
        return None
    rgb = crop[ys, xs].astype(np.float32) / 255.0
    lum = rgb.mean(1)
    ok = (lum >= 18.0 / 255.0) & (lum <= 238.0 / 255.0)
    if ok.sum() < 9 or ok.sum() * 2 < len(ys):
        return None
    rgb = rgb[ok]
    lum = lum[ok]
    mx = rgb.max(1)
    mn = rgb.min(1)
    sat = (mx - mn) / np.maximum(mx, 1e-4)
    gray = crop.mean(2).astype(np.float32) / 255.0
    gx = np.abs(gray[:, 2:] - gray[:, :-2])
    gy = np.abs(gray[2:, :] - gray[:-2, :])
    grad = np.zeros_like(gray)
    grad[1:-1, 1:-1] = 0.5 * (gx[1:-1, :] + gy[:, 1:-1])
    gm = float(grad[ys[ok], xs[ok]].mean())
    mr, mg, mb = rgb.mean(0)
    dr, dg, db = np.median(rgb, axis=0)
    sr, sg, sb = rgb.std(0)
    return np.array([
        mr, mg, mb, dr, dg, db, sr, sg, sb,
        float(lum.mean()), float(lum.std()), float(sat.mean()),
        float(mr - mg), float(mr - mb), gm, area, mw, float(is_walk),
        float(lat), float(lon), float(is_us),
    ], float)


def load_all():
    rows = []
    for sp in ("train", "val", "test"):
        for s in yard_sites(sp):
            if s.labels != "cape" or not (s.dir / "labels.pkl").exists():
                continue
            z = pickle.load(open(s.dir / "labels.pkl", "rb"))
            sharp = shift_photo(np.load(s.dir / "photo.npy"), s.id)[..., :3]
            naip = np.load(s.dir / "naip.npy")[..., :3] if (s.dir / "naip.npy").exists() else None
            items = []
            for g, p in z.get("walk", []):
                lbl = SURF_MAP.get(p.get("SURFTYPE"))
                if lbl:
                    items.append((g, lbl, 1))
            for g, p in z.get("street", []):
                if p.get("SURFUSE") in ("Driveway", "Parking Lot"):
                    lbl = SURF_MAP.get(p.get("SURFTYPE"))
                    if lbl:
                        items.append((g, lbl, 0))
            for g, lbl, is_w in items:
                if g is None or g.is_empty:
                    continue
                poly = max(getattr(g, "geoms", [g]), key=lambda q: q.area) if g.geom_type != "Polygon" else g
                fs = sample_poly(sharp, poly, is_w, s.lat, s.lon, 1.0)
                if fs is not None:
                    rows.append({"split": sp, "site": s.id, "res": "us_sharp", "y": lbl, "X": fs})
                if naip is not None:
                    fn = sample_poly(naip, poly, is_w, s.lat, s.lon, 1.0)
                    if fn is not None:
                        rows.append({"split": sp, "site": s.id, "res": "us_naip", "y": lbl, "X": fn})
    bp = EXP_DIR / "bgt_surfaces.parquet"
    if bp.exists():
        tb = pq.read_table(bp)
        base_f = FEATS[:18]
        mat = np.column_stack([np.asarray(tb[c].to_pylist(), float) for c in base_f])
        lats = tb["lat"].to_pylist()
        lons = tb["lon"].to_pylist()
        sites = tb["site"].to_pylist()
        splits = tb["split"].to_pylist()
        ys = tb["y"].to_pylist()
        for i in range(tb.num_rows):
            x = np.concatenate([mat[i], [float(lats[i]), float(lons[i]), 0.0]])
            rows.append({"split": splits[i], "site": sites[i], "res": "eu_bgt", "y": ys[i], "X": x})
    return rows


def main():
    do_export = "--export" in sys.argv
    rows = load_all()
    print(f"loaded {len(rows)} surface polygons across {len(set(r['site'] for r in rows))} sites", flush=True)
    tr = [r for r in rows if r["split"] in ("train", "val")]
    te = [r for r in rows if r["split"] == "test"]
    Xtr = np.stack([r["X"] for r in tr])
    ytr = np.array([r["y"] for r in tr])
    m = HistGradientBoostingClassifier(max_iter=200, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=1.5, random_state=0).fit(Xtr, ytr)
    common = Counter(ytr).most_common(1)[0][0]
    print(f"classes={list(m.classes_)} train={len(tr)} test={len(te)}", flush=True)
    for res in ("us_sharp", "us_naip", "eu_bgt"):
        sub = [r for r in te if r["res"] == res]
        if not sub:
            continue
        X = np.stack([r["X"] for r in sub])
        y = np.array([r["y"] for r in sub])
        p = m.predict(X)
        acc = float(np.mean(p == y))
        bacc = float(np.mean(y == common))
        print(f"  [test {res:8s}] n={len(y):4d}  acc={acc:5.1%}  vs majority-{common}={bacc:5.1%}", flush=True)
    if do_export:
        doc = export(m, FEATS, MODELS / "surface_prior.json", m.classes_)
        chk = np.abs(eval_doc(doc, Xtr[:200]) - m._raw_predict(Xtr[:200])).max()
        print(f"  exported surface_prior.json: {len(doc['trees'])} trees, {len(FEATS)} feats, max|diff|={chk:.2e}", flush=True)


if __name__ == "__main__":
    main()
