import json
import math
import os
import pickle
import sys
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
import pyarrow.parquet as pq
from shapely import wkb
from shapely.geometry import LineString, Polygon
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import SIZE as YSIZE, sites as yard_sites
from env_cache import CLIMATE_FEATS, ClimateStore
from holdout_guard import is_train_clean
from house import attributes
from ml_common import EU_CC, eval_doc, export_gbdt, load_overture_roads, local_proj

DATA_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data")
PROP_DIR = DATA_DIR / "property" / "places"
EXP_DIR = DATA_DIR / "expanded"
MODELS = ROOT / "crates" / "area_describer" / "models"
METRICS_OUT = ROOT / "tmp" / "metrics_building.json"
CLIM = ClimateStore()

PROP_TRAIN = ("tournefeuille_fr", "hiltrup_de", "houten_nl", "uster_ch", "needham_us")
PROP_TEST = ("balma_fr", "paderborn_de", "zeist_nl", "winterthur_ch", "lexington_us")

BASE_FEATS = [
    "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
    "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med",
    "dist_road", "lot_area", "lot_cover", "roof_r", "roof_g", "roof_b",
    "lat", "lon", "abs_lat", "is_us", "is_eu",
    "cc_ch", "cc_nl", "cc_fr", "cc_de", "cc_gb",
] + CLIMATE_FEATS

CHAIN_FEATS = [
    "obs_height", "obs_ridge", "obs_rise", "obs_storeys",
    "roof_is_flat", "roof_is_gable", "roof_is_hip",
    "nbr_h_med", "nbr_st_med",
    "nbr_roof_flat", "nbr_roof_gable", "nbr_roof_hip",
    "nbr_wall_brick", "nbr_wall_wood", "nbr_wall_stucco",
    "nbr_rm_tile", "nbr_rm_shingle",
]

FEATS = BASE_FEATS + CHAIN_FEATS
N_BASE = len(BASE_FEATS)

STAGE_EXTRA = {
    "eaves": ["obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_h_med"],
    "rise": ["obs_height", "obs_storeys", "roof_is_gable", "roof_is_hip", "nbr_h_med"],
    "storeys": ["obs_height", "obs_ridge", "obs_rise", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_h_med", "nbr_st_med"],
    "roof_shape": ["obs_height", "obs_storeys", "nbr_roof_flat", "nbr_roof_gable", "nbr_roof_hip"] + CLIMATE_FEATS,
    "roof_material": ["obs_height", "obs_ridge", "obs_rise", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_rm_tile", "nbr_rm_shingle"] + CLIMATE_FEATS,
    "wall": ["obs_height", "obs_ridge", "obs_rise", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip", "nbr_wall_brick", "nbr_wall_wood", "nbr_wall_stucco"],
    "style": ["obs_height", "obs_ridge", "obs_rise", "obs_storeys", "roof_is_flat", "roof_is_gable", "roof_is_hip"] + CLIMATE_FEATS,
}

N_GEO_BASE = N_BASE - len(CLIMATE_FEATS)

ROOF_MAP = {
    "flat": "flat", "gable": "gable", "gabled": "gable", "hip": "hip", "hipped": "hip",
    "half_hipped": "hip", "half-hipped": "hip", "pyramidal": "hip", "half_hip": "hip", "pyramid": "hip",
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

NEEDHAM_STYLE_MAP = {
    "CL": "colonial", "GR": "colonial", "CP": "cape", "RR": "raised_ranch", "RN": "ranch",
    "SL": "split", "2F": "multi_family", "DX": "multi_family", "TH": "townhouse",
    "CO": "contemporary", "CN": "contemporary", "BN": "bungalow",
    "OS": "conventional", "VT": "conventional", "C2": "conventional",
}


def geo_vec(lat, lon, is_us, is_eu, cc=""):
    cc = (cc or "").upper()
    return [
        float(lat), float(lon), abs(float(lat)), float(is_us), float(is_eu),
        float(cc == "CH"), float(cc == "NL"), float(cc == "FR"), float(cc == "DE"), float(cc == "GB"),
        *CLIM.vec(lat, lon),
    ]


def geom_feats(polys, roads, lots, rgb_fn, lat, lon, is_us, is_eu, cc=""):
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
    gv = geo_vec(lat, lon, is_us, is_eu, cc)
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


def sample_ndsm_heights(dsm, dtm, size, poly, is_flat=False):
    H, W = dsm.shape[:2]
    mpp = size / W
    minx, miny, maxx, maxy = poly.bounds
    c0, c1 = max(0, int(minx / mpp)), min(W, int(maxx / mpp) + 1)
    r0, r1 = max(0, int((size - maxy) / mpp)), min(H, int((size - miny) / mpp) + 1)
    if c1 <= c0 + 1 or r1 <= r0 + 1:
        return np.nan, np.nan
    mask = np.zeros((r1 - r0, c1 - c0), np.uint8)
    xy = np.asarray(poly.exterior.coords, np.float32)
    pts = np.stack([np.round(xy[:, 0] / mpp) - c0, np.round((size - xy[:, 1]) / mpp) - r0], 1).astype(np.int32)
    cv2.fillPoly(mask, [pts], 1)
    k = 5 if mpp <= 0.35 else 3
    if mask.shape[0] > k and mask.shape[1] > k:
        er = cv2.erode(mask, np.ones((k, k), np.uint8))
        if er.sum() >= (20 if mpp <= 0.35 else 4):
            mask = er
    ys, xs = np.nonzero(mask)
    if len(ys) < (12 if mpp <= 0.35 else 3):
        return np.nan, np.nan
    patch = dsm[r0:r1, c0:c1][ys, xs].astype(np.float32)
    if dtm is not None:
        patch = patch - dtm[r0:r1, c0:c1][ys, xs].astype(np.float32)
    v = patch[np.isfinite(patch) & (patch > 1.5) & (patch < 50.0)]
    if len(v) < (10 if mpp <= 0.35 else 3):
        return np.nan, np.nan
    if is_flat:
        h = float(np.percentile(v, 70))
        return h, h
    eave = float(np.percentile(v, 25))
    ridge = float(np.percentile(v, 95))
    if ridge < eave:
        ridge = eave
    return eave, ridge


def area_coords():
    out = {}
    for ln in (ROOT / "tools" / "lots" / "areas.txt").read_text().splitlines():
        p = ln.split()
        if len(p) >= 4:
            out[p[0]] = (float(p[1]), float(p[2]), float(p[3]))
    return out


def parse_ign_rm(raw):
    if not raw:
        return None
    s = str(raw).strip().lower()
    fd = next((c for c in s if c.isdigit() and c != "0"), None)
    return {"1": "clay_tile", "2": "slate", "3": "metal", "4": "bitumen"}.get(fd)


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
        lat0, lon0, size = coords.get(name, (42.283, -71.240, 2000.0) if name == "needham_us" else (42.444, -71.228, 2000.0) if name == "lexington_us" else (48.0, 6.0, 2000.0))
        split = "train" if name in PROP_TRAIN else "test"
        if split == "train" and not is_train_clean(lat0, lon0):
            continue
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        roads = osm_roads(d / "osm.json", lambda lo, la: ((lo - lon0) * kx + size / 2.0, (la - lat0) * ky + size / 2.0))
        rgb_fn = None
        if (d / "photo.npy").exists():
            im = np.load(d / "photo.npy", mmap_mode="r")
            rgb_fn = lambda p, im=im, size=size: sample_rgb(im, size, p)
        dsm = np.load(d / "dsm.npy", mmap_mode="r") if (d / "dsm.npy").exists() else None
        dtm = np.load(d / "dtm.npy", mmap_mode="r") if (d / "dtm.npy").exists() else None
        cc = name.split("_")[-1].upper()
        is_us = cc == "US"
        X = geom_feats(polys, roads, lots, rgb_fn, lat0, lon0, is_us=is_us, is_eu=not is_us, cc=cc)
        for i, (p, t) in enumerate(raw):
            fl = t.get("floors")
            try:
                fl = float(fl)
                if not (1.0 <= fl <= 15.0):
                    fl = np.nan
            except (TypeError, ValueError):
                fl = np.nan
            rf = ROOF_MAP.get(t.get("roof"))
            eave_m, ridge_m = (np.nan, np.nan)
            if dsm is not None and dtm is not None:
                eave_m, ridge_m = sample_ndsm_heights(dsm, dtm, size, p, is_flat=(rf == "flat"))
            ht = t.get("height")
            try:
                ht = float(ht)
                if not (2.0 <= ht <= 40.0):
                    ht = np.nan
            except (TypeError, ValueError):
                ht = np.nan
            if name in ("tournefeuille_fr", "balma_fr") and np.isfinite(ht):
                eave_m = ht
                if np.isfinite(ridge_m) and ridge_m < eave_m:
                    ridge_m = eave_m
            elif name in ("hiltrup_de", "paderborn_de", "uster_ch", "winterthur_ch") and np.isfinite(ht):
                ridge_m = ht
                if rf == "flat":
                    eave_m = ht
                elif np.isfinite(eave_m) and eave_m > ridge_m:
                    eave_m = max(2.2, ridge_m - 0.5)
            rise_m = (0.0 if rf == "flat" else max(0.0, ridge_m - eave_m)) if (np.isfinite(eave_m) and np.isfinite(ridge_m)) else np.nan
            rm_v = parse_ign_rm(t.get("roof_material"))
            sty_v = NEEDHAM_STYLE_MAP.get(str(t.get("style") or "").strip().upper()) if name == "needham_us" else None
            out.append({
                "split": split, "site": name, "X": X[i], "xy": (p.centroid.x, p.centroid.y),
                "eaves": eave_m, "ridge": ridge_m, "rise": rise_m, "storeys": fl,
                "roof_shape": rf, "wall": None, "style": sty_v, "roof_material": rm_v,
            })
    return out


def load_yard():
    out = []
    todo = yard_sites("train") + yard_sites("house") + yard_sites("val") + yard_sites("test")
    for s in todo:
        if s.labels not in ("ct", "fairfax", "cape", "king") or not (s.dir / "labels.pkl").exists():
            continue
        split = "train" if s.split in ("train", "house") else s.split
        if split == "train" and not is_train_clean(s.lat, s.lon):
            continue
        z = pickle.load(open(s.dir / "labels.pkl", "rb"))
        if not z.get("record"):
            continue
        key = {
            "ct": ("cover", lambda p: p["CateTitle"] == "building"),
            "fairfax": ("imp", lambda p: p["IMPERVIOUS_TYPE"] == "Building"),
            "cape": ("bld", lambda p: True),
            "king": ("bld", lambda p: True),
        }[s.labels]
        if key[0] not in z:
            continue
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
        hag = np.load(s.dir / "hag.npy", mmap_mode="r") if (s.dir / "hag.npy").exists() else None
        X = geom_feats(bld, roads, lots, rgb_fn, s.lat, s.lon, is_us=True, is_eu=False, cc="US")
        for bi, r in rec_by_b.items():
            a = attributes(s, r)
            st_raw = r.get("stories") or r.get("STORIES") or r.get("Stories")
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
            eave_m, ridge_m = (np.nan, np.nan)
            if hag is not None:
                eave_m, ridge_m = sample_ndsm_heights(hag, None, float(YSIZE), bld[bi], is_flat=(rf == "flat"))
            rise_m = (0.0 if rf == "flat" else max(0.0, ridge_m - eave_m)) if (np.isfinite(eave_m) and np.isfinite(ridge_m)) else np.nan
            out.append({
                "split": split, "site": s.id, "X": X[bi],
                "xy": (bld[bi].centroid.x, bld[bi].centroid.y),
                "eaves": eave_m, "ridge": ridge_m, "rise": rise_m, "storeys": fl,
                "roof_shape": rf, "wall": w, "style": a["style"], "roof_material": cov_map.get(a["cover"]),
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
        if split == "train" and not is_train_clean(lat0, lon0):
            continue
        _, _, to_xy = local_proj(lat0, lon0)
        roads = [
            ln for ln, _ in load_overture_roads(
                rdir / pf.name,
                to_xy,
                hw_filter=None,
                min_len=0.0,
                exclude_hw=("footway", "path", "steps", "cycleway", "pedestrian"),
            )
        ]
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
                lp = Polygon([to_xy(x, y) for x, y in sg.exterior.coords]).buffer(0)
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
        X = geom_feats(polys, roads, [], None, lat0, lon0, is_us=(cc == "US"), is_eu=(cc in EU_CC), cc=cc)
        for i, (ht, fl, rs, rm, fm) in enumerate(meta):
            h_v = float(ht) if ht is not None and 2.0 <= float(ht) <= 45.0 else np.nan
            f_v = float(fl) if fl is not None and 1.0 <= float(fl) <= 20.0 else np.nan
            rs_v = ROOF_MAP.get((rs or "").lower())
            rm_v = ROOF_MAT_MAP.get((rm or "").lower())
            wm_v = WALL_MAP.get((fm or "").lower())
            if not (np.isfinite(h_v) or np.isfinite(f_v) or rs_v or rm_v or wm_v):
                continue
            eave_v = h_v if rs_v == "flat" else np.nan
            ridge_v = h_v if np.isfinite(h_v) else np.nan
            out.append({
                "split": split, "site": cid, "X": X[i], "xy": (polys[i].centroid.x, polys[i].centroid.y),
                "eaves": eave_v, "ridge": ridge_v, "rise": np.nan, "storeys": f_v,
                "roof_shape": rs_v, "wall": wm_v, "style": None, "roof_material": rm_v,
            })
    return out


def load_bdtopo_and_cama():
    out = []
    bp = EXP_DIR / "v2" / "bdtopo_fr_clean.parquet"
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
        hts = tb["eaves_m"].to_pylist()
        fls = tb["storeys"].to_pylist()
        ws = tb["wall"].to_pylist()
        rms = tb["roof_material"].to_pylist()
        for i in range(n):
            if splits[i] == "train" and not is_train_clean(lats[i], lons[i]):
                continue
            x = np.full(N_BASE, np.nan, float)
            x[:14] = mat[i]
            x[19:N_BASE] = geo_vec(lats[i], lons[i], False, True, "FR")
            out.append({
                "split": splits[i], "site": cities[i] + "_bd", "X": x, "xy": None,
                "eaves": float(hts[i]) if hts[i] is not None and np.isfinite(hts[i]) else np.nan,
                "ridge": np.nan, "rise": np.nan,
                "storeys": float(fls[i]) if fls[i] is not None and np.isfinite(fls[i]) else np.nan,
                "roof_shape": None, "wall": ws[i], "style": None, "roof_material": rms[i],
            })
    for cp in (EXP_DIR / "us_cama_extra.parquet", EXP_DIR / "v2" / "us_cama_diverse.parquet"):
        if not cp.exists():
            continue
        tc = pq.read_table(cp)
        cities = tc["city"].to_pylist()
        splits = tc["split"].to_pylist()
        lats = tc["lat"].to_pylist()
        lons = tc["lon"].to_pylist()
        aols = tc["area_or_lot"].to_pylist() if "area_or_lot" in tc.column_names else tc["area"].to_pylist()
        fls = tc["storeys"].to_pylist()
        ws = tc["wall"].to_pylist()
        rms = tc["roof_material"].to_pylist()
        for i in range(tc.num_rows):
            if splits[i] == "train" and not is_train_clean(lats[i], lons[i]):
                continue
            x = np.full(N_BASE, np.nan, float)
            if cities[i] in ("us_cook_il", "us_sf_ca") and aols[i] is not None and np.isfinite(aols[i]):
                x[0] = float(aols[i])
            elif aols[i] is not None and np.isfinite(aols[i]):
                x[14] = float(aols[i])
            x[19:N_BASE] = geo_vec(lats[i], lons[i], True, False, "US")
            out.append({
                "split": splits[i], "site": cities[i], "X": x, "xy": None,
                "eaves": np.nan, "ridge": np.nan, "rise": np.nan,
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
            hs = np.array([rows[i]["eaves"] for i in idxs], float)
            sts = np.array([rows[i]["storeys"] for i in idxs], float)
            rfs = [rows[i]["roof_shape"] for i in idxs]
            ws = [rows[i]["wall"] for i in idxs]
            rms = [rows[i]["roof_material"] for i in idxs]
        for k, i in enumerate(idxs):
            r = rows[i]
            c = np.full(len(CHAIN_FEATS), np.nan, float)
            c[0] = r["eaves"]
            c[1] = r["ridge"]
            c[2] = r["rise"]
            c[3] = r["storeys"]
            if r["roof_shape"] is not None:
                c[4] = float(r["roof_shape"] == "flat")
                c[5] = float(r["roof_shape"] == "gable")
                c[6] = float(r["roof_shape"] == "hip")
            if has_xy:
                d2 = (xy[:, 0] - xy[k, 0]) ** 2 + (xy[:, 1] - xy[k, 1]) ** 2
                near = np.where((d2 > 0) & (d2 <= 3600.0))[0]
                if len(near) > 0:
                    nh = hs[near]
                    nh = nh[np.isfinite(nh)]
                    if len(nh):
                        c[7] = float(np.median(nh))
                    ns = sts[near]
                    ns = ns[np.isfinite(ns)]
                    if len(ns):
                        c[8] = float(np.median(ns))
                    nr = [rfs[j] for j in near if rfs[j] is not None]
                    if nr:
                        c[9] = sum(x == "flat" for x in nr) / len(nr)
                        c[10] = sum(x == "gable" for x in nr) / len(nr)
                        c[11] = sum(x == "hip" for x in nr) / len(nr)
                    nw = [ws[j] for j in near if ws[j] is not None]
                    if nw:
                        c[12] = sum(x == "brick" for x in nw) / len(nw)
                        c[13] = sum(x == "wood" for x in nw) / len(nw)
                        c[14] = sum(x == "stucco" for x in nw) / len(nw)
                    nrm = [rms[j] for j in near if rms[j] is not None]
                    if nrm:
                        c[15] = sum(x == "clay_tile" for x in nrm) / len(nrm)
                        c[16] = sum(x == "shingle" for x in nrm) / len(nrm)
            r["X_full"] = np.concatenate([r["X"], c])


def stage_cols(key):
    idx = {f: i for i, f in enumerate(FEATS)}
    return list(range(N_GEO_BASE)) + [idx[f] for f in STAGE_EXTRA[key]]


def augment_stage(X, scols):
    names = [FEATS[i] for i in scols]
    nbr_cols = [k for k, n in enumerate(names) if n.startswith("nbr_")]
    obs_cols = [k for k, n in enumerate(names) if n.startswith("obs_") or n.startswith("roof_is_")]
    clim_cols = [k for k, n in enumerate(names) if n.startswith("clim_")]
    chain_cols = [k for k, n in enumerate(names) if n in CHAIN_FEATS]
    X1 = X.copy()
    X2 = X.copy()
    if nbr_cols:
        X2[:, nbr_cols] = np.nan
    X3 = X.copy()
    if obs_cols:
        X3[:, obs_cols] = np.nan
    X4 = X.copy()
    X4[:, 14:19] = np.nan
    if chain_cols:
        X4[:, chain_cols] = np.nan
    if clim_cols:
        X5 = X4.copy()
        X5[:, clim_cols] = np.nan
        return np.vstack([X1, X2, X3, X4, X5]), [1.0, 1.0, 1.0, 1.0, 0.15]
    return np.vstack([X1, X2, X3, X4]), [1.0, 1.0, 1.0, 1.0]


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


def run_reg(rows, key, out_name, l2=2.5, min_leaf=20, min_target=None, lidar_boost=1.0):
    tr = cap_per_site([r for r in rows if r["split"] == "train" and np.isfinite(r[key]) and (min_target is None or r[key] >= min_target)])
    te = [r for r in rows if r["split"] == "test" and np.isfinite(r[key]) and (min_target is None or r[key] >= min_target)]
    scols = stage_cols(key)
    Xraw = np.stack([r["X_full"][scols] for r in tr])
    Xtr, w_reps = augment_stage(Xraw, scols)
    cols_pos = [k for k in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, k]), k])) >= 2]
    feat_names = [FEATS[scols[k]] for k in cols_pos]
    ytr = np.tile(np.array([r[key] for r in tr], float), len(w_reps))
    w0 = np.array([lidar_boost if (lidar_boost > 1.0 and np.isfinite(r["eaves"]) and np.isfinite(r["ridge"])) else 1.0 for r in tr], float)
    sw = np.concatenate([w0 * rw for rw in w_reps])
    m = HistGradientBoostingRegressor(max_iter=260, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=min_leaf, l2_regularization=l2, random_state=0).fit(Xtr[:, cols_pos], ytr, sample_weight=sw)
    med = float(np.median([r[key] for r in tr]))
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms_ch, ms_no, bs = [], [], []
    chain_cols = [k for k, c in enumerate(scols) if FEATS[c] in CHAIN_FEATS]
    print(f"\n=== {key} (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}) ===", flush=True)
    for _, lst in sorted(by.items()):
        X = np.stack([r["X_full"][scols] for r in lst])
        X0 = X.copy()
        if chain_cols:
            X0[:, chain_cols] = np.nan
        y = np.array([r[key] for r in lst], float)
        ms_ch.append(float(np.mean(np.abs(m.predict(X[:, cols_pos]) - y))))
        ms_no.append(float(np.mean(np.abs(m.predict(X0[:, cols_pos]) - y))))
        bs.append(float(np.mean(np.abs(med - y))))
    print(f"  out-of-city MAE: chained={np.mean(ms_ch):.3f} | unchained={np.mean(ms_no):.3f} | baseline={np.mean(bs):.3f}", flush=True)
    if out_name:
        doc = export_gbdt(m, feat_names, path=MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols_pos])[:, 0] - m.predict(Xtr[:200, cols_pos])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feat_names)} feats, max|diff|={chk:.2e}", flush=True)
    return {
        "train_n": len(tr), "train_sites": len(set(r["site"] for r in tr)),
        "test_n": len(te), "test_sites": len(by),
        "chained_mae": round(float(np.mean(ms_ch)), 4),
        "unchained_mae": round(float(np.mean(ms_no)), 4),
        "baseline_mae": round(float(np.mean(bs)), 4),
    }


def run_clf(rows, key, out_name, balance_pow=0.0, l2=3.0, min_leaf=20):
    tr = cap_per_site([r for r in rows if r["split"] == "train" and r[key] is not None])
    te = [r for r in rows if r["split"] == "test" and r[key] is not None]
    scols = stage_cols(key)
    Xraw = np.stack([r["X_full"][scols] for r in tr])
    Xtr, w_reps = augment_stage(Xraw, scols)
    cols_pos = [k for k in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, k]), k])) >= 2]
    feat_names = [FEATS[scols[k]] for k in cols_pos]
    y0 = np.array([r[key] for r in tr])
    ytr = np.tile(y0, len(w_reps))
    if balance_pow > 0.0:
        cnt = Counter(y0)
        tot = len(y0)
        w0 = np.array([(tot / (len(cnt) * cnt[c])) ** balance_pow for c in y0], float)
    else:
        w0 = np.ones(len(tr), float)
    sw = np.concatenate([w0 * rw for rw in w_reps])
    m = HistGradientBoostingClassifier(max_iter=260, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=min_leaf, l2_regularization=l2, random_state=0).fit(Xtr[:, cols_pos], ytr, sample_weight=sw)
    common = Counter(y0).most_common(1)[0][0]
    by = {}
    for r in te:
        by.setdefault(r["site"], []).append(r)
    ms_ch, ms_no, bs = [], [], []
    chain_cols = [k for k, c in enumerate(scols) if FEATS[c] in CHAIN_FEATS]
    print(f"\n=== {key} (train={len(tr)} sites={len(set(r['site'] for r in tr))}, test={len(te)} sites={len(by)}, classes={list(m.classes_)}) ===", flush=True)
    for _, lst in sorted(by.items()):
        if len(lst) < 10:
            continue
        X = np.stack([r["X_full"][scols] for r in lst])
        X0 = X.copy()
        if chain_cols:
            X0[:, chain_cols] = np.nan
        y = np.array([r[key] for r in lst])
        ms_ch.append(float(np.mean(m.predict(X[:, cols_pos]) == y)))
        ms_no.append(float(np.mean(m.predict(X0[:, cols_pos]) == y)))
        bs.append(float(np.mean(y == common)))
    print(f"  out-of-city acc: chained={np.mean(ms_ch):.1%} | unchained={np.mean(ms_no):.1%} | baseline-{common}={np.mean(bs):.1%}", flush=True)
    if out_name:
        doc = export_gbdt(m, feat_names, m.classes_, MODELS / out_name)
        chk = np.abs(eval_doc(doc, Xtr[:200, cols_pos]) - m._raw_predict(Xtr[:200, cols_pos])).max()
        print(f"  exported {out_name}: {len(doc['trees'])} trees, {len(feat_names)} feats, max|diff|={chk:.2e}", flush=True)
    return {
        "train_n": len(tr), "train_sites": len(set(r["site"] for r in tr)),
        "test_n": len(te), "test_sites": len(by),
        "chained_acc": round(float(np.mean(ms_ch)), 4),
        "unchained_acc": round(float(np.mean(ms_no)), 4),
        "baseline_acc": round(float(np.mean(bs)), 4),
    }


def main():
    do_export = "--export" in sys.argv
    p_rows = load_property()
    y_rows = load_yard()
    o_rows = load_overture()
    e_rows = load_bdtopo_and_cama()
    rows = p_rows + y_rows + o_rows + e_rows
    attach_chain_feats(rows)
    clim_nan = float(np.isnan(np.stack([r["X"][N_BASE - len(CLIMATE_FEATS):N_BASE] for r in rows])).mean())
    print(f"loaded total={len(rows)} (prop={len(p_rows)}, yard={len(y_rows)}, overture={len(o_rows)}, bdtopo+cama={len(e_rows)}) clim_nan={clim_nan:.4%}", flush=True)
    res = {
        "source": "Property (US/NL/CH/DE/FR) + Yard CAMA + Overture + BD TOPO + US CAMA + NASA POWER Climatology",
        "total_rows": len(rows),
        "climate_nan_rate": clim_nan,
        "targets": {},
    }
    res["targets"]["eaves"] = run_reg(rows, "eaves", "height_prior.json" if do_export else None)
    res["targets"]["rise"] = run_reg(rows, "rise", "rise_prior.json" if do_export else None, min_target=0.3)
    res["targets"]["storeys"] = run_reg(rows, "storeys", "storeys_prior.json" if do_export else None, l2=2.0, min_leaf=15, lidar_boost=3.0)
    res["targets"]["roof_shape"] = run_clf(rows, "roof_shape", "roof_prior.json" if do_export else None, l2=7.5, min_leaf=35)
    res["targets"]["roof_material"] = run_clf(rows, "roof_material", "roof_material_prior.json" if do_export else None, l2=7.5, min_leaf=35)
    res["targets"]["wall"] = run_clf(rows, "wall", "wall_prior.json" if do_export else None, balance_pow=0.25, l2=3.5)
    res["targets"]["style"] = run_clf(rows, "style", "style_prior.json" if do_export else None, l2=10.0, min_leaf=35)
    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(res, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
