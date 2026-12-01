import json
import math
import pickle
import sys
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
from shapely.geometry import LineString, Polygon
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import SIZE as YSIZE, sites as yard_sites
from records import attributes

MODELS = ROOT / "crates" / "area_describer" / "models"
PROP_DIR = Path(r"D:\urban_life_data\property\places")
ROOF_MAP = {"flat": "flat", "gable": "gable", "hip": "hip", "half_hip": "hip", "pyramid": "hip", "shed": "shed", "complex": "complex", "mansard": "complex"}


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

PROP_TRAIN = ("tournefeuille_fr", "hiltrup_de", "houten_nl", "uster_ch", "needham_us")
PROP_TEST = ("balma_fr", "paderborn_de", "zeist_nl", "winterthur_ch", "lexington_us")

FEATS = [
    "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
    "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med",
    "dist_road", "lot_area", "lot_cover",
    "roof_r", "roof_g", "roof_b", "is_us",
]


def min_rect_dims(poly):
    r = poly.minimum_rotated_rectangle
    if r is None or r.is_empty or r.geom_type != "Polygon":
        return 0.0, 0.0, 0.0
    c = list(r.exterior.coords)
    ds = sorted([math.hypot(c[i + 1][0] - c[i][0], c[i + 1][1] - c[i][1]) for i in range(4)])
    s, l = ds[0], ds[2]
    return s, l, s * l


def geom_feats(polys, roads, lots, rgb_fn, is_us):
    n = len(polys)
    if n == 0:
        return np.zeros((0, len(FEATS)), float)
    tree = STRtree(polys)
    rtree = STRtree(roads) if roads else None
    ltree = STRtree(lots) if lots else None
    areas = np.array([p.area for p in polys], float)
    perims = np.array([p.length for p in polys], float)
    dims = [min_rect_dims(p) for p in polys]
    shorts = np.array([d[0] for d in dims], float)
    longs = np.array([d[1] for d in dims], float)
    rareas = np.array([d[2] for d in dims], float)
    elongs = longs / np.maximum(shorts, 0.1)
    cents = np.array([[p.centroid.x, p.centroid.y] for p in polys], float)
    adj = [[] for _ in range(n)]
    for i, p in enumerate(polys):
        for j in tree.query(p.buffer(0.5)):
            if j != i and p.distance(polys[j]) < 0.5:
                adj[i].append(j)
    comp = np.zeros(n, int)
    for i in range(n):
        if comp[i]:
            continue
        q, seen = [i], {i}
        while q:
            u = q.pop()
            for v in adj[u]:
                if v not in seen:
                    seen.add(v)
                    q.append(v)
        for u in seen:
            comp[u] = len(seen)
    X = np.full((n, len(FEATS)), np.nan, float)
    for i, p in enumerate(polys):
        ext = p.exterior.coords
        d2 = (cents[:, 0] - cents[i, 0]) ** 2 + (cents[:, 1] - cents[i, 1]) ** 2
        near30 = (d2 > 0) & (d2 <= 30.0 ** 2)
        near60 = (d2 > 0) & (d2 <= 60.0 ** 2)
        dr = np.nan
        if rtree is not None:
            idx = rtree.nearest(p.centroid)
            dr = float(p.centroid.distance(roads[idx]))
        la = lc = np.nan
        if ltree is not None:
            hits = [lots[j].area for j in ltree.query(p.centroid) if lots[j].contains(p.centroid)]
            if hits:
                la = float(min(hits))
                lc = float(areas[i] / max(la, 1.0))
        rgb = rgb_fn(p) if rgb_fn is not None else (np.nan, np.nan, np.nan)
        X[i] = [
            areas[i], perims[i], 4.0 * math.pi * areas[i] / max(perims[i] ** 2, 1e-6),
            elongs[i], max(3, len(ext) - 1), areas[i] / max(rareas[i], 1e-6),
            shorts[i], longs[i], len(adj[i]), comp[i],
            float(near30.sum()),
            float(np.median(areas[near60])) if near60.any() else areas[i],
            float(np.median(elongs[near60])) if near60.any() else elongs[i],
            dr, la, lc, rgb[0], rgb[1], rgb[2], float(is_us),
        ]
    return X


def osm_roads(path, to_local):
    if not path.exists():
        return []
    out = []
    for e in json.load(open(path, encoding="utf-8")).get("elements", []):
        t = e.get("tags") or {}
        g = e.get("geometry") or []
        if t.get("highway") and len(g) > 1 and t["highway"] not in ("footway", "path", "steps", "cycleway"):
            out.append(LineString([to_local(q["lon"], q["lat"]) for q in g]))
    return out


def sample_rgb(img, size, poly):
    c = poly.centroid
    h, w = img.shape[:2]
    px = int(round(c.x / size * w))
    py = int(round((size - c.y) / size * h))
    if not (2 <= px < w - 2 and 2 <= py < h - 2):
        return np.nan, np.nan, np.nan
    patch = img[py - 2:py + 3, px - 2:px + 3, :3].astype(float)
    if patch.sum() < 10:
        return np.nan, np.nan, np.nan
    m = patch.mean((0, 1)) / 255.0
    return float(m[0]), float(m[1]), float(m[2])


def area_coords():
    out = {}
    for ln in (ROOT / "tools" / "lots" / "areas.txt").read_text().splitlines():
        p = ln.split()
        if len(p) >= 4:
            out[p[0]] = (float(p[1]), float(p[2]), float(p[3]))
    return out


def load_property():
    coords = area_coords()
    out = []
    for name in PROP_TRAIN + PROP_TEST:
        d = PROP_DIR / name
        if not (d / "truth.pkl").exists():
            continue
        z = pickle.load(open(d / "truth.pkl", "rb"))
        raw = [(max(getattr(g, "geoms", [g]), key=lambda q: q.area) if g.geom_type != "Polygon" else g, t) for g, t in z["buildings"] if g is not None and not g.is_empty]
        raw = [(g.buffer(0), t) for g, t in raw]
        raw = [(max(getattr(g, "geoms", [g]), key=lambda q: q.area) if g.geom_type != "Polygon" else g, t) for g, t in raw if g.is_valid and not g.is_empty and g.area >= 35.0]
        polys = [g for g, _ in raw]
        lots = [g for g, _ in z.get("lots", []) if g is not None and not g.is_empty] if z.get("lots") else []
        lat0, lon0, size = coords.get(name, (0.0, 0.0, 2000.0))
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        roads = osm_roads(d / "osm.json", lambda lo, la: ((lo - lon0) * kx + size / 2.0, (la - lat0) * ky + size / 2.0)) if lat0 else []
        rgb_fn = None
        lx = Path(r"D:\urban_life_data\lots\areas") / name / "x.npy"
        if lx.exists():
            im = np.moveaxis(np.load(lx, mmap_mode="r")[:3], 0, -1)
            rgb_fn = lambda p, im=im, size=size: sample_rgb(im, size, p)
        X = geom_feats(polys, roads, lots, rgb_fn, is_us=name.endswith("_us"))
        split = "train" if name in PROP_TRAIN else "test"
        for i, (_, t) in enumerate(raw):
            yr = t.get("year")
            try:
                yr = float(yr)
                if not (1750 <= yr <= 2026):
                    yr = np.nan
            except (TypeError, ValueError):
                yr = np.nan
            fl = t.get("floors")
            try:
                fl = float(fl)
                if not (1.0 <= fl <= 15.0):
                    fl = np.nan
            except (TypeError, ValueError):
                fl = np.nan
            ht = t.get("height")
            try:
                ht = float(ht)
                if not (2.0 <= ht <= 40.0):
                    ht = np.nan
            except (TypeError, ValueError):
                ht = np.nan
            rf = ROOF_MAP.get(t.get("roof"))
            out.append({
                "split": split, "site": name, "X": X[i],
                "height": ht, "storeys": fl, "roof_shape": rf,
                "wall": None, "style": None, "roof_material": None, "year": yr,
            })
    return out


def load_yard():
    out = []
    todo = yard_sites("train") + yard_sites("house") + yard_sites("val") + yard_sites("test")
    for s in todo:
        if s.labels not in ("ct", "fairfax", "cape") or not (s.dir / "labels.pkl").exists():
            continue
        z = pickle.load(open(s.dir / "labels.pkl", "rb"))
        if not z.get("record"):
            continue
        key = {"ct": ("cover", lambda p: p["CateTitle"] == "building"), "fairfax": ("imp", lambda p: p["IMPERVIOUS_TYPE"] == "Building"), "cape": ("bld", lambda p: True)}[s.labels]
        bld = [g.buffer(0) for g, p in z[key[0]] if key[1](p) and g is not None and not g.is_empty]
        bld = [max(getattr(g, "geoms", [g]), key=lambda q: q.area) if g.geom_type != "Polygon" else g for g in bld if not g.is_empty and g.area >= 40.0]
        if not bld:
            continue
        tree = STRtree(bld)
        lots = [g.buffer(0) for g, _ in z["record"] if g is not None and not g.is_empty]
        rec_by_b = {}
        for g, r in z["record"]:
            g = g.buffer(0)
            own = [i for i in tree.query(g) if bld[i].centroid.within(g)]
            if not own or len(own) > 3:
                continue
            bi = max(own, key=lambda i: bld[i].area)
            if bld[bi].area <= 700.0:
                rec_by_b[bi] = r
        if not rec_by_b:
            continue
        roads = osm_roads(s.dir / "osm.json", s.to_local)
        rgb_fn = None
        if (s.dir / "naip.npy").exists():
            im = np.load(s.dir / "naip.npy", mmap_mode="r")
            rgb_fn = lambda p, im=im: sample_rgb(im, float(YSIZE), p)
        X = geom_feats(bld, roads, lots, rgb_fn, is_us=True)
        split = "train" if s.split in ("train", "house") else s.split
        for bi, r in rec_by_b.items():
            a = attributes(s, r)
            yr = r.get("YEAR_BUILT") or r.get("YRBLT") or r.get("ayb")
            try:
                yr = float(yr)
                if not (1750 <= yr <= 2026):
                    yr = np.nan
            except (TypeError, ValueError):
                yr = np.nan
            st_raw = r.get("stories") or r.get("STORIES")
            if st_raw is None and r.get("STYLE_DESC"):
                tok = str(r["STYLE_DESC"]).split(" ")[0]
                st_raw = tok + (".5" if "1/2" in str(r["STYLE_DESC"]) else "")
            try:
                fl = float(st_raw)
                if not (1.0 <= fl <= 8.0):
                    fl = np.nan
            except (TypeError, ValueError):
                fl = np.nan
            rf = a["roof"]
            if rf in ("gambrel", "saltbox", "mansard"):
                rf = "complex"
            w = a["wall"]
            if w == "siding":
                w = "wood"
            cov = a["cover"]
            cov_map = {"asphalt": "shingle", "tar": "bitumen", "wood": "wood", "slate": "slate", "metal": "metal", "tile": "clay_tile"}
            out.append({
                "split": split, "site": s.id[:2] + "_" + s.split, "site_raw": s.id, "X": X[bi],
                "height": np.nan, "storeys": fl, "roof_shape": rf,
                "wall": w, "style": a["style"], "roof_material": cov_map.get(cov), "year": yr,
            })
    return out


def augment_missing(X, seed=0):
    rng = np.random.default_rng(seed)
    X1 = X.copy()
    X2 = X.copy()
    X2[:, 16:19] = np.nan
    X3 = X.copy()
    X3[:, 14:16] = np.nan
    X4 = X.copy()
    X4[:, 14:19] = np.nan
    return np.vstack([X1, X2, X3, X4])


def active_cols(X):
    return [j for j in range(X.shape[1]) if len(np.unique(X[np.isfinite(X[:, j]), j])) >= 2]


def run_reg(rows, key, out_name):
    tr = [r for r in rows if r["split"] == "train" and np.isfinite(r[key])]
    te = [r for r in rows if r["split"] == "test" and np.isfinite(r[key])]
    Xtr = augment_missing(np.stack([r["X"] for r in tr]))
    cols = active_cols(Xtr)
    ytr = np.tile(np.array([r[key] for r in tr], float), 4)
    m = HistGradientBoostingRegressor(max_iter=150, learning_rate=0.06, max_leaf_nodes=23, l2_regularization=1.0, random_state=0).fit(Xtr[:, cols], ytr)
    med = float(np.median(ytr))
    print(f"\n=== {key} (train={len(tr)}, test={len(te)}) ===", flush=True)
    for mode, mask_cols in (("all_avail", ()), ("no_photo", (16, 17, 18)), ("vectors_only", (14, 15, 16, 17, 18))):
        by = {}
        for r in te:
            by.setdefault(r["site"], []).append(r)
        ms, bs = [], []
        lines = []
        for s, lst in sorted(by.items()):
            X = np.stack([r["X"] for r in lst]).copy()
            if mask_cols:
                X[:, list(mask_cols)] = np.nan
            y = np.array([r[key] for r in lst], float)
            p = m.predict(X[:, cols])
            s_med = float(np.median(y))
            mae_m = float(np.mean(np.abs(p - y)))
            mae_g = float(np.mean(np.abs(med - y)))
            mae_l = float(np.mean(np.abs(s_med - y)))
            ms.append(mae_m)
            bs.append(mae_g)
            lines.append(f"    {s:18s} n={len(y):5d}  MAE={mae_m:5.2f}  vs global-med={mae_g:5.2f}  local-med={mae_l:5.2f}")
        print(f"  [{mode:12s}] mean MAE={np.mean(ms):.2f} vs global-med={np.mean(bs):.2f}", flush=True)
        for ln in lines:
            print(ln, flush=True)
    if out_name:
        doc = export(m, [FEATS[j] for j in cols], MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols])[:, 0] - m.predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, max|diff|={chk:.2e}", flush=True)


def run_cls(rows, key, out_name):
    tr = [r for r in rows if r["split"] == "train" and r[key] is not None]
    te = [r for r in rows if r["split"] == "test" and r[key] is not None]
    Xtr = augment_missing(np.stack([r["X"] for r in tr]))
    cols = active_cols(Xtr)
    ytr = np.tile(np.array([r[key] for r in tr]), 4)
    m = HistGradientBoostingClassifier(max_iter=150, learning_rate=0.06, max_leaf_nodes=23, l2_regularization=1.0, random_state=0).fit(Xtr[:, cols], ytr)
    common = Counter(ytr).most_common(1)[0][0]
    print(f"\n=== {key} (train={len(tr)}, test={len(te)}, classes={list(m.classes_)}) ===", flush=True)
    for mode, mask_cols in (("all_avail", ()), ("no_photo", (16, 17, 18)), ("vectors_only", (14, 15, 16, 17, 18))):
        by = {}
        for r in te:
            by.setdefault(r["site"], []).append(r)
        ms, bs = [], []
        lines = []
        for s, lst in sorted(by.items()):
            X = np.stack([r["X"] for r in lst]).copy()
            if mask_cols:
                X[:, list(mask_cols)] = np.nan
            y = np.array([r[key] for r in lst])
            p = m.predict(X[:, cols])
            acc = float(np.mean(p == y))
            g_acc = float(np.mean(y == common))
            l_com = Counter(y).most_common(1)[0][0]
            l_acc = float(np.mean(y == l_com))
            ms.append(acc)
            bs.append(g_acc)
            lines.append(f"    {s:18s} n={len(y):5d}  acc={acc:5.1%}  vs global-{common}={g_acc:5.1%}  local-{l_com}={l_acc:5.1%}")
        print(f"  [{mode:12s}] mean acc={np.mean(ms):.1%} vs global={np.mean(bs):.1%}", flush=True)
        for ln in lines:
            print(ln, flush=True)
    if out_name:
        doc = export(m, [FEATS[j] for j in cols], MODELS / out_name, m.classes_)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols]) - m._raw_predict(Xtr[:200, cols])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, max|diff|={chk:.2e}", flush=True)


def main():
    do_export = "--export" in sys.argv
    rows = load_property() + load_yard()
    print(f"loaded {len(rows)} buildings", flush=True)
    run_reg(rows, "height", "height_prior.json" if do_export else None)
    run_reg(rows, "storeys", "storeys_prior.json" if do_export else None)
    run_cls(rows, "roof_shape", "roof_prior.json" if do_export else None)
    run_cls(rows, "wall", "wall_prior.json" if do_export else None)
    run_cls(rows, "style", "style_prior.json" if do_export else None)
    run_cls(rows, "roof_material", "roof_material_prior.json" if do_export else None)


if __name__ == "__main__":
    main()
