import json
import math
import pickle
import sys
from collections import Counter
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
from shapely import wkb
from shapely.geometry import LineString, Polygon
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import SIZE as YSIZE, sites as yard_sites
from house import attributes

PROP_DIR = Path(r"D:\urban_life_data\property\places")
EXP_DIR = Path(r"D:\urban_life_data\expanded")
MODELS = ROOT / "crates" / "area_describer" / "models"

PROP_TRAIN = ("tournefeuille_fr", "hiltrup_de", "houten_nl", "uster_ch", "needham_us")
PROP_TEST = ("balma_fr", "paderborn_de", "zeist_nl", "winterthur_ch", "lexington_us")

BASE_FEATS = [
    "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
    "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med",
    "dist_road", "lot_area", "lot_cover", "roof_r", "roof_g", "roof_b",
    "lat", "lon", "abs_lat", "is_us", "is_eu",
]

CHAIN_FEATS = [
    "obs_height", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip",
    "nbr_h_med", "nbr_st_med",
    "nbr_roof_flat", "nbr_roof_gable", "nbr_roof_hip",
    "nbr_wall_brick", "nbr_wall_wood", "nbr_wall_stucco",
    "nbr_rm_tile", "nbr_rm_shingle",
]

FEATS = BASE_FEATS + CHAIN_FEATS
N_BASE = len(BASE_FEATS)

STAGE_EXTRA = {
    "height": ["obs_storeys", "nbr_h_med"],
    "storeys": ["obs_height", "nbr_st_med"],
    "roof_shape": ["obs_height", "obs_storeys", "nbr_roof_flat", "nbr_roof_gable", "nbr_roof_hip"],
    "roof_material": ["obs_height", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_rm_tile", "nbr_rm_shingle"],
    "wall": ["obs_height", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_wall_brick", "nbr_wall_wood", "nbr_wall_stucco"],
    "style": ["obs_height", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip"],
}

EU_CC = {"GB", "IE", "FR", "DE", "NL", "BE", "LU", "CH", "AT", "IT", "ES", "PT", "PL", "SE", "FI", "NO", "DK", "CZ", "EE"}

ROOF_MAP = {
    "flat": "flat", "gable": "gable", "gabled": "gable", "hip": "hip", "hipped": "hip",
    "half_hipped": "hip", "half-hipped": "hip", "pyramidal": "hip",
    "shed": "shed", "skillion": "shed", "lean_to": "shed",
    "complex": "complex", "mansard": "complex", "gambrel": "complex", "saltbox": "complex",
    "dome": "complex", "round": "complex", "sawtooth": "complex", "cross_gabled": "complex",
}

WALL_MAP = {
    "brick": "brick", "masonry": "brick", "clinker": "brick", "clay_brick": "brick",
    "stone": "stone", "limestone": "stone", "sandstone": "stone", "granite": "stone",
    "plaster": "stucco", "stucco": "stucco", "render": "stucco", "concrete": "stucco",
    "cement_block": "stucco", "glass": "stucco", "panel": "stucco",
    "wood": "wood", "timber": "wood", "timber_framing": "wood", "siding": "wood",
    "vinyl": "wood", "metal": "wood", "plastic": "wood",
}

ROOF_MAT_MAP = {
    "roof_tiles": "clay_tile", "tile": "clay_tile", "clay_tile": "clay_tile", "concrete": "clay_tile",
    "slate": "slate", "eternit": "slate", "fibre_cement": "slate",
    "metal": "metal", "copper": "metal", "zinc": "metal", "steel": "metal",
    "tar_paper": "bitumen", "bitumen": "bitumen", "gravel": "bitumen", "plastic": "bitumen", "asphalt": "bitumen", "glass": "bitumen",
    "shingle": "shingle", "shingles": "shingle",
    "wood": "wood", "grass": "bitumen",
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


def geo_vec(lat, lon, is_us, is_eu):
    return [float(lat), float(lon), abs(float(lat)), float(is_us), float(is_eu)]


def geom_feats(polys, roads, lots, rgb_fn, lat, lon, is_us, is_eu):
    n = len(polys)
    if n == 0:
        return np.zeros((0, N_BASE), float)
    areas = np.array([p.area for p in polys], float)
    perims = np.array([p.length for p in polys], float)
    cents = np.array([(p.centroid.x, p.centroid.y) for p in polys], float)
    shorts = np.zeros(n, float)
    longs = np.zeros(n, float)
    rareas = np.zeros(n, float)
    for i, p in enumerate(polys):
        mr = p.minimum_rotated_rectangle
        if mr.geom_type == "Polygon":
            cs = list(mr.exterior.coords)
            ds = sorted(math.hypot(cs[k + 1][0] - cs[k][0], cs[k + 1][1] - cs[k][1]) for k in range(min(4, len(cs) - 1)))
            if len(ds) >= 4:
                shorts[i], longs[i] = max(0.1, ds[0]), max(0.1, ds[2])
            else:
                shorts[i] = longs[i] = math.sqrt(max(areas[i], 1.0))
            rareas[i] = max(mr.area, 1e-6)
        else:
            shorts[i] = longs[i] = math.sqrt(max(areas[i], 1.0))
            rareas[i] = max(areas[i], 1e-6)
    elongs = longs / np.maximum(shorts, 0.1)
    tree = STRtree(polys)
    rtree = STRtree(roads) if roads else None
    ltree = STRtree(lots) if lots else None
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
    gv = geo_vec(lat, lon, is_us, is_eu)
    X = np.full((n, N_BASE), np.nan, float)
    for i, p in enumerate(polys):
        ext = p.exterior.coords
        d2 = (cents[:, 0] - cents[i, 0]) ** 2 + (cents[:, 1] - cents[i, 1]) ** 2
        near30 = (d2 > 0) & (d2 <= 900.0)
        near60 = (d2 > 0) & (d2 <= 3600.0)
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
            dr, la, lc, rgb[0], rgb[1], rgb[2], *gv,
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
        lat0, lon0, size = coords.get(name, (48.0, 6.0, 2000.0))
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        roads = osm_roads(d / "osm.json", lambda lo, la: ((lo - lon0) * kx + size / 2.0, (la - lat0) * ky + size / 2.0))
        rgb_fn = None
        lx = Path(r"D:\urban_life_data\lots\areas") / name / "x.npy"
        if lx.exists():
            im = np.moveaxis(np.load(lx, mmap_mode="r")[:3], 0, -1)
            rgb_fn = lambda p, im=im, size=size: sample_rgb(im, size, p)
        is_us = name.endswith("_us")
        X = geom_feats(polys, roads, lots, rgb_fn, lat0, lon0, is_us=is_us, is_eu=not is_us)
        split = "train" if name in PROP_TRAIN else "test"
        for i, (p, t) in enumerate(raw):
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
                "split": split, "site": name, "X": X[i], "xy": (p.centroid.x, p.centroid.y),
                "height": ht, "storeys": fl, "roof_shape": rf,
                "wall": None, "style": None, "roof_material": None,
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
        X = geom_feats(bld, roads, lots, rgb_fn, s.lat, s.lon, is_us=True, is_eu=False)
        split = "train" if s.split in ("train", "house") else s.split
        for bi, r in rec_by_b.items():
            a = attributes(s, r)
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
            cov_map = {"asphalt": "shingle", "tar": "bitumen", "wood": "wood", "slate": "slate", "metal": "metal", "tile": "clay_tile"}
            out.append({
                "split": split, "site": s.id[:2] + "_" + s.split, "X": X[bi],
                "xy": (bld[bi].centroid.x, bld[bi].centroid.y),
                "height": np.nan, "storeys": fl, "roof_shape": rf,
                "wall": w, "style": a["style"], "roof_material": cov_map.get(a["cover"]),
            })
    return out


def load_overture():
    out = []
    bdir = EXP_DIR / "overture_b"
    rdir = EXP_DIR / "overture_r"
    if not bdir.exists():
        return out
    rng = np.random.default_rng(7)
    for pf in sorted(bdir.glob("*.parquet")):
        tb = pq.read_table(pf)
        if tb.num_rows == 0:
            continue
        cid = pf.stem
        cc = tb["cc"][0].as_py()
        split = tb["split"][0].as_py()
        lat0 = float(tb["lat"][0].as_py())
        lon0 = float(tb["lon"][0].as_py())
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        roads = []
        rf = rdir / pf.name
        if rf.exists():
            tr = pq.read_table(rf, columns=["class", "geom_wkb"])
            for c, g in zip(tr["class"].to_pylist(), tr["geom_wkb"].to_pylist()):
                if c in ("footway", "path", "steps", "cycleway", "pedestrian"):
                    continue
                try:
                    ln = wkb.loads(g)
                    if ln.geom_type == "LineString":
                        roads.append(LineString([((x - lon0) * kx, (y - lat0) * ky) for x, y in ln.coords]))
                except Exception:
                    pass
        n_raw = tb.num_rows
        hs = tb["height"].to_pylist()
        fls = tb["num_floors"].to_pylist()
        rss = tb["roof_shape"].to_pylist()
        rms = tb["roof_material"].to_pylist()
        fms = tb["facade_material"].to_pylist()
        gws = tb["geom_wkb"].to_pylist()
        keep_rare = [i for i in range(n_raw) if rms[i] is not None or fms[i] is not None or rss[i] is not None]
        keep_rest = [i for i in range(n_raw) if i not in set(keep_rare)]
        if len(keep_rest) > 2200:
            keep_rest = rng.choice(keep_rest, 2200, replace=False).tolist()
        idxs = sorted(set(keep_rare[:3500]) | set(keep_rest))
        polys, meta = [], []
        for i in idxs:
            try:
                sg = wkb.loads(gws[i])
                if sg.geom_type == "MultiPolygon":
                    sg = max(sg.geoms, key=lambda q: q.area)
                if sg.geom_type != "Polygon":
                    continue
                lp = Polygon([((x - lon0) * kx, (y - lat0) * ky) for x, y in sg.exterior.coords]).buffer(0)
                if lp.geom_type == "MultiPolygon":
                    lp = max(lp.geoms, key=lambda q: q.area)
                if not lp.is_valid or not (35.0 <= lp.area <= 20000.0):
                    continue
                polys.append(lp)
                meta.append((hs[i], fls[i], rss[i], rms[i], fms[i]))
            except Exception:
                continue
        if not polys:
            continue
        X = geom_feats(polys, roads, [], None, lat0, lon0, is_us=(cc == "US"), is_eu=(cc in EU_CC))
        for i, (ht, fl, rs, rm, fm) in enumerate(meta):
            h_v = float(ht) if ht is not None and 2.0 <= float(ht) <= 45.0 else np.nan
            f_v = float(fl) if fl is not None and 1.0 <= float(fl) <= 20.0 else np.nan
            rs_v = ROOF_MAP.get((rs or "").lower())
            rm_v = ROOF_MAT_MAP.get((rm or "").lower())
            wm_v = WALL_MAP.get((fm or "").lower())
            if not (np.isfinite(h_v) or np.isfinite(f_v) or rs_v or rm_v or wm_v):
                continue
            out.append({
                "split": split, "site": cid, "X": X[i], "xy": (polys[i].centroid.x, polys[i].centroid.y),
                "height": h_v, "storeys": f_v, "roof_shape": rs_v,
                "wall": wm_v, "style": None, "roof_material": rm_v,
            })
    return out


def load_bdtopo_and_cama():
    out = []
    bp = EXP_DIR / "bdtopo_fr.parquet"
    if bp.exists():
        tb = pq.read_table(bp)
        n = tb.num_rows
        cols_14 = ["area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
                   "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med", "dist_road"]
        mat = np.column_stack([np.asarray(tb[c].to_pylist(), float) for c in cols_14])
        cities = tb["city"].to_pylist()
        splits = tb["split"].to_pylist()
        lats = tb["lat"].to_pylist()
        lons = tb["lon"].to_pylist()
        hts = tb["height"].to_pylist()
        fls = tb["storeys"].to_pylist()
        ws = tb["wall"].to_pylist()
        rms = tb["roof_material"].to_pylist()
        for i in range(n):
            x = np.full(N_BASE, np.nan, float)
            x[:14] = mat[i]
            x[19:24] = geo_vec(lats[i], lons[i], False, True)
            out.append({
                "split": splits[i], "site": cities[i] + "_bd", "X": x, "xy": None,
                "height": float(hts[i]) if hts[i] is not None and np.isfinite(hts[i]) else np.nan,
                "storeys": float(fls[i]) if fls[i] is not None and np.isfinite(fls[i]) else np.nan,
                "roof_shape": None, "wall": ws[i], "style": None, "roof_material": rms[i],
            })
    cp = EXP_DIR / "us_cama_extra.parquet"
    if cp.exists():
        tc = pq.read_table(cp)
        cities = tc["city"].to_pylist()
        splits = tc["split"].to_pylist()
        lats = tc["lat"].to_pylist()
        lons = tc["lon"].to_pylist()
        aols = tc["area_or_lot"].to_pylist()
        fls = tc["storeys"].to_pylist()
        ws = tc["wall"].to_pylist()
        rms = tc["roof_material"].to_pylist()
        for i in range(tc.num_rows):
            x = np.full(N_BASE, np.nan, float)
            if cities[i] == "us_cook_il" and aols[i] is not None and np.isfinite(aols[i]):
                x[0] = float(aols[i])
            elif aols[i] is not None and np.isfinite(aols[i]):
                x[14] = float(aols[i])
            x[19:24] = geo_vec(lats[i], lons[i], True, False)
            out.append({
                "split": splits[i], "site": cities[i], "X": x, "xy": None,
                "height": np.nan,
                "storeys": float(fls[i]) if fls[i] is not None and np.isfinite(fls[i]) else np.nan,
                "roof_shape": None, "wall": ws[i], "style": None, "roof_material": rms[i],
            })
    return out


def attach_chain_feats(rows):
    by = {}
    for idx, r in enumerate(rows):
        by.setdefault(r["site"], []).append(idx)
    for idxs in by.values():
        pts = [rows[i]["xy"] for i in idxs]
        has_xy = not any(p is None for p in pts)
        if has_xy:
            xy = np.array(pts, float)
            hs = np.array([rows[i]["height"] for i in idxs], float)
            sts = np.array([rows[i]["storeys"] for i in idxs], float)
            rfs = [rows[i]["roof_shape"] for i in idxs]
            ws = [rows[i]["wall"] for i in idxs]
            rms = [rows[i]["roof_material"] for i in idxs]
        for k, i in enumerate(idxs):
            r = rows[i]
            c = np.full(len(CHAIN_FEATS), np.nan, float)
            c[0] = r["height"]
            c[1] = r["storeys"]
            if r["roof_shape"] is not None:
                c[2] = float(r["roof_shape"] == "flat")
                c[3] = float(r["roof_shape"] == "gable")
                c[4] = float(r["roof_shape"] == "hip")
            if has_xy:
                d2 = (xy[:, 0] - xy[k, 0]) ** 2 + (xy[:, 1] - xy[k, 1]) ** 2
                near = np.where((d2 > 0) & (d2 <= 3600.0))[0]
                if len(near) > 0:
                    nh = hs[near]
                    nh = nh[np.isfinite(nh)]
                    if len(nh):
                        c[5] = float(np.median(nh))
                    ns = sts[near]
                    ns = ns[np.isfinite(ns)]
                    if len(ns):
                        c[6] = float(np.median(ns))
                    nr = [rfs[j] for j in near if rfs[j] is not None]
                    if nr:
                        c[7] = sum(x == "flat" for x in nr) / len(nr)
                        c[8] = sum(x == "gable" for x in nr) / len(nr)
                        c[9] = sum(x == "hip" for x in nr) / len(nr)
                    nw = [ws[j] for j in near if ws[j] is not None]
                    if nw:
                        c[10] = sum(x == "brick" for x in nw) / len(nw)
                        c[11] = sum(x == "wood" for x in nw) / len(nw)
                        c[12] = sum(x == "stucco" for x in nw) / len(nw)
                    nrm = [rms[j] for j in near if rms[j] is not None]
                    if nrm:
                        c[13] = sum(x == "clay_tile" for x in nrm) / len(nrm)
                        c[14] = sum(x == "shingle" for x in nrm) / len(nrm)
            r["X_full"] = np.concatenate([r["X"], c])


def stage_cols(key):
    idx = {f: i for i, f in enumerate(FEATS)}
    return list(range(N_BASE)) + [idx[f] for f in STAGE_EXTRA[key]]


def augment_stage(X, n_base=N_BASE):
    X1 = X.copy()
    X2 = X.copy()
    X2[:, 14:19] = np.nan
    X2[:, n_base:] = np.nan
    X3 = X.copy()
    X3[:, n_base:] = np.nan
    return np.vstack([X1, X2, X3])


def cap_per_site(rows, limit=2500):
    rng = np.random.default_rng(11)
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


def run_reg(rows, key, out_name):
    tr = cap_per_site([r for r in rows if r["split"] == "train" and np.isfinite(r[key])])
    te = [r for r in rows if r["split"] == "test" and np.isfinite(r[key])]
    scols = stage_cols(key)
    Xraw = np.stack([r["X_full"][scols] for r in tr])
    Xtr = augment_stage(Xraw)
    cols_pos = [k for k in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, k]), k])) >= 2]
    feat_names = [FEATS[scols[k]] for k in cols_pos]
    ytr = np.tile(np.array([r[key] for r in tr], float), 3)
    m = HistGradientBoostingRegressor(max_iter=220, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=2.0, random_state=0).fit(Xtr[:, cols_pos], ytr)
    med = float(np.median([r[key] for r in tr]))
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms_ch, ms_no, bs = [], [], []
    print(f"\n=== {key} (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}) ===", flush=True)
    for _, lst in sorted(by.items()):
        X = np.stack([r["X_full"][scols] for r in lst])
        X0 = X.copy()
        X0[:, N_BASE:] = np.nan
        y = np.array([r[key] for r in lst], float)
        ms_ch.append(float(np.mean(np.abs(m.predict(X[:, cols_pos]) - y))))
        ms_no.append(float(np.mean(np.abs(m.predict(X0[:, cols_pos]) - y))))
        bs.append(float(np.mean(np.abs(med - y))))
    print(f"  out-of-city MAE: chained={np.mean(ms_ch):.3f} | unchained={np.mean(ms_no):.3f} | baseline={np.mean(bs):.3f}", flush=True)
    if out_name:
        doc = export(m, feat_names, MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols_pos])[:, 0] - m.predict(Xtr[:200, cols_pos])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feat_names)} feats, max|diff|={chk:.2e}", flush=True)


def run_clf(rows, key, out_name):
    tr = cap_per_site([r for r in rows if r["split"] == "train" and r[key] is not None])
    te = [r for r in rows if r["split"] == "test" and r[key] is not None]
    scols = stage_cols(key)
    Xraw = np.stack([r["X_full"][scols] for r in tr])
    Xtr = augment_stage(Xraw)
    cols_pos = [k for k in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, k]), k])) >= 2]
    feat_names = [FEATS[scols[k]] for k in cols_pos]
    ytr = np.tile(np.array([r[key] for r in tr]), 3)
    m = HistGradientBoostingClassifier(max_iter=220, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=2.0, random_state=0).fit(Xtr[:, cols_pos], ytr)
    common = Counter(ytr).most_common(1)[0][0]
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms_ch, ms_no, bs = [], [], []
    print(f"\n=== {key} (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}, classes={list(m.classes_)}) ===", flush=True)
    for _, lst in sorted(by.items()):
        if len(lst) < 10:
            continue
        X = np.stack([r["X_full"][scols] for r in lst])
        X0 = X.copy()
        X0[:, N_BASE:] = np.nan
        y = np.array([r[key] for r in lst])
        ms_ch.append(float(np.mean(m.predict(X[:, cols_pos]) == y)))
        ms_no.append(float(np.mean(m.predict(X0[:, cols_pos]) == y)))
        bs.append(float(np.mean(y == common)))
    print(f"  out-of-city acc: chained={np.mean(ms_ch):.1%} | unchained={np.mean(ms_no):.1%} | baseline-{common}={np.mean(bs):.1%}", flush=True)
    if out_name:
        doc = export(m, feat_names, MODELS / out_name, m.classes_)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols_pos]) - m._raw_predict(Xtr[:200, cols_pos])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feat_names)} feats, max|diff|={chk:.2e}", flush=True)


def main():
    do_export = "--export" in sys.argv
    p_rows = load_property()
    y_rows = load_yard()
    o_rows = load_overture()
    e_rows = load_bdtopo_and_cama()
    rows = p_rows + y_rows + o_rows + e_rows
    attach_chain_feats(rows)
    print(f"loaded total={len(rows)} (prop={len(p_rows)}, yard={len(y_rows)}, overture={len(o_rows)}, bdtopo+cama={len(e_rows)})", flush=True)
    run_reg(rows, "height", "height_prior.json" if do_export else None)
    run_reg(rows, "storeys", "storeys_prior.json" if do_export else None)
    run_clf(rows, "roof_shape", "roof_prior.json" if do_export else None)
    run_clf(rows, "roof_material", "roof_material_prior.json" if do_export else None)
    run_clf(rows, "wall", "wall_prior.json" if do_export else None)
    run_clf(rows, "style", "style_prior.json" if do_export else None)


if __name__ == "__main__":
    main()
