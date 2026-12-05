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
from shapely.geometry import LineString, Polygon
from sklearn.ensemble import HistGradientBoostingClassifier

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import SIZE, sites as yard_sites
from env_cache import ClimateStore
from holdout_guard import is_train_clean
from ml_common import eval_doc, export_gbdt
from yardnet import shift_photo

MODELS = ROOT / "crates" / "area_describer" / "models"
DATA_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data")
EXP_DIR = DATA_DIR / "expanded"
PROP_DIR = DATA_DIR / "property" / "places"
METRICS_OUT = ROOT / "tmp" / "metrics_surface.json"

PROP_TRAIN = {
    "needham_us": (42.2830, -71.2400, 1.0),
    "houten_nl": (52.0300, 5.1650, 0.0),
    "uster_ch": (47.3480, 8.7130, 0.0),
    "hiltrup_de": (51.9020, 7.6400, 0.0),
    "tournefeuille_fr": (43.5800, 1.3350, 0.0),
}

CLIM_SUB = ["clim_mean_temp", "clim_min_temp", "clim_precip_yr", "clim_arid"]

FEATS = [
    "mean_r", "mean_g", "mean_b",
    "med_r", "med_g", "med_b",
    "std_r", "std_g", "std_b",
    "lum_mean", "lum_std", "sat_mean",
    "rg_diff", "rb_diff", "grad_mean",
    "area", "mean_width", "is_walk",
    "is_us",
] + CLIM_SUB


def clim_sub(store, lat, lon):
    c = store.get(lat, lon)
    if c is None:
        return [math.nan, math.nan, math.nan, math.nan]
    return [float(c["mean_temp_c"]), float(c["min_temp_c"]), float(c["precip_mm_yr"]), 1.0 if c["arid"] else 0.0]

SURF_MAP = {
    "Asphalt": "asphalt",
    "Concrete": "concrete",
    "Gravel": "gravel",
    "Shell": "gravel",
    "Brickpaver": "paving_stones",
    "Cobblestone": "paving_stones",
    "Dirt": "dirt",
}

OSM_SURF_MAP = {
    "asphalt": "asphalt",
    "concrete": "concrete", "concrete:plates": "concrete", "concrete:lanes": "concrete",
    "paving_stones": "paving_stones", "sett": "paving_stones", "cobblestone": "paving_stones", "unhewn_cobblestone": "paving_stones", "brick": "paving_stones",
    "gravel": "gravel", "fine_gravel": "gravel", "pebblestone": "gravel", "compacted": "gravel", "crushed_limestone": "gravel",
    "dirt": "dirt", "earth": "dirt", "ground": "dirt", "sand": "dirt", "clay": "dirt", "mud": "dirt",
}


def sample_poly(img, size, poly, is_walk, is_us, cvec):
    if poly is None or poly.is_empty or poly.geom_type != "Polygon":
        return None
    area = float(poly.area)
    perim = float(poly.length)
    if area < 4.0 or perim < 1.0:
        return None
    mw = 2.0 * area / perim
    h, w = img.shape[:2]
    mpp = size / w
    minx, miny, maxx, maxy = poly.bounds
    c0 = max(1, int(math.floor(minx / mpp)))
    c1 = min(w - 2, int(math.ceil(maxx / mpp)))
    r0 = max(1, int(math.floor((size - maxy) / mpp)))
    r1 = min(h - 2, int(math.ceil((size - miny) / mpp)))
    if c1 <= c0 + 1 or r1 <= r0 + 1:
        return None
    crop = img[r0:r1 + 1, c0:c1 + 1, :3]
    mask = np.zeros((r1 - r0 + 1, c1 - c0 + 1), np.uint8)
    xy = np.asarray(poly.exterior.coords, np.float32)
    pts = np.stack([np.round(xy[:, 0] / mpp) - c0, np.round((size - xy[:, 1]) / mpp) - r0], 1).astype(np.int32)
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
        float(is_us), *cvec,
    ], float)


def load_prop_osm(clim):
    rows = []
    rng = np.random.default_rng(19)
    for name, (lat0, lon0, is_us) in PROP_TRAIN.items():
        if not is_train_clean(lat0, lon0):
            continue
        d = PROP_DIR / name
        if not (d / "osm.json").exists() or not (d / "photo.npy").exists():
            continue
        cvec = clim_sub(clim, lat0, lon0)
        sharp = np.load(d / "photo.npy", mmap_mode="r")[..., :3]
        h, w = sharp.shape[:2]
        coarse = cv2.resize(np.array(sharp[::3, ::3]), (w // 3, h // 3), interpolation=cv2.INTER_AREA)
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        to_xy = lambda lo, la: ((lo - lon0) * kx + 1000.0, (la - lat0) * ky + 1000.0)
        cands = []
        for e in json.load(open(d / "osm.json", encoding="utf-8")).get("elements", []):
            t = e.get("tags") or {}
            lbl = OSM_SURF_MAP.get((t.get("surface") or "").strip().lower())
            g = e.get("geometry") or []
            if not lbl or len(g) < 2:
                continue
            pts = [to_xy(q["lon"], q["lat"]) for q in g]
            hw = t.get("highway") or ""
            is_walk = 1 if hw in ("footway", "path", "pedestrian", "cycleway", "steps") else 0
            if len(pts) >= 4 and pts[0] == pts[-1]:
                poly = Polygon(pts).buffer(0)
            else:
                rad = 1.0 if is_walk else (1.5 if hw == "service" else 2.2)
                poly = LineString(pts).buffer(rad, cap_style=2)
            if poly is None or poly.is_empty:
                continue
            if poly.geom_type == "MultiPolygon":
                poly = max(poly.geoms, key=lambda q: q.area)
            if poly.geom_type != "Polygon" or not (6.0 <= poly.area <= 8000.0):
                continue
            cands.append((poly, lbl, is_walk))
        if len(cands) > 1500:
            idx = rng.choice(len(cands), 1500, replace=False)
            cands = [cands[i] for i in idx]
        for poly, lbl, is_w in cands:
            fs = sample_poly(sharp, 2000.0, poly, is_w, is_us, cvec)
            if fs is not None:
                rows.append({"split": "train", "site": name + "_osm", "res": "osm_sharp", "y": lbl, "X": fs})
            fc = sample_poly(coarse, 2000.0, poly, is_w, is_us, cvec)
            if fc is not None:
                rows.append({"split": "train", "site": name + "_osm", "res": "osm_coarse", "y": lbl, "X": fc})
    return rows


def load_all():
    clim = ClimateStore()
    rows = []
    for sp in ("train", "val", "test"):
        for s in yard_sites(sp):
            if s.labels != "cape" or not (s.dir / "labels.pkl").exists():
                continue
            if sp in ("train", "val") and not is_train_clean(s.lat, s.lon):
                continue
            cvec = clim_sub(clim, s.lat, s.lon)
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
                fs = sample_poly(sharp, float(SIZE), poly, is_w, 1.0, cvec)
                if fs is not None:
                    rows.append({"split": sp, "site": s.id, "res": "us_sharp", "y": lbl, "X": fs})
                if naip is not None:
                    fn = sample_poly(naip, float(SIZE), poly, is_w, 1.0, cvec)
                    if fn is not None:
                        rows.append({"split": sp, "site": s.id, "res": "us_naip", "y": lbl, "X": fn})
    rows.extend(load_prop_osm(clim))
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
        by_s = {}
        for i in range(tb.num_rows):
            if splits[i] in ("train", "val") and not is_train_clean(lats[i], lons[i]):
                continue
            x = np.concatenate([mat[i], [0.0], clim_sub(clim, lats[i], lons[i])])
            by_s.setdefault(sites[i], []).append({"split": splits[i], "site": sites[i], "res": "eu_bgt", "y": ys[i], "X": x})
        rng = np.random.default_rng(23)
        for lst in by_s.values():
            if len(lst) > 1000:
                idx = rng.choice(len(lst), 1000, replace=False)
                rows.extend(lst[i] for i in idx)
            else:
                rows.extend(lst)
    return rows


def main():
    do_export = "--export" in sys.argv
    rows = load_all()
    print(f"loaded {len(rows)} surface polygons across {len(set(r['site'] for r in rows))} sites", flush=True)
    tr = [r for r in rows if r["split"] in ("train", "val")]
    te = [r for r in rows if r["split"] == "test"]
    Xtr0 = np.stack([r["X"] for r in tr])
    ytr0 = np.array([r["y"] for r in tr])
    clim_nan = float(np.isnan(np.stack([r["X"][-len(CLIM_SUB):] for r in rows])).mean())
    Xd = Xtr0.copy()
    Xd[:, -len(CLIM_SUB):] = np.nan
    Xtr = np.vstack([Xtr0, Xd])
    ytr = np.concatenate([ytr0, ytr0])
    cnt = Counter(ytr0)
    tot = len(ytr0)
    sw0 = np.array([(tot / (len(cnt) * cnt[c])) ** 0.15 for c in ytr0], float)
    sw = np.concatenate([sw0, sw0 * 0.25])
    m = HistGradientBoostingClassifier(max_iter=240, learning_rate=0.05, max_leaf_nodes=31, min_samples_leaf=20, l2_regularization=2.5, random_state=0).fit(Xtr, ytr, sample_weight=sw)
    common = Counter(ytr0).most_common(1)[0][0]
    print(f"classes={list(m.classes_)} train={len(tr)} test={len(te)} clim_nan={clim_nan:.4%}", flush=True)
    metrics = {
        "source": "Cape Cod Planimetrics + Property OSM + NL BGT + NASA POWER Climatology",
        "train_n": len(tr), "test_n": len(te), "climate_nan_rate": clim_nan, "splits": {},
    }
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
        metrics["splits"][res] = {"n": len(y), "acc": round(acc, 4), "baseline_acc": round(bacc, 4)}
    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")
    if do_export:
        doc = export_gbdt(m, FEATS, m.classes_, MODELS / "surface_prior.json")
        chk = np.abs(eval_doc(doc, Xtr0[:200]) - m._raw_predict(Xtr0[:200])).max()
        print(f"  exported surface_prior.json: {len(doc['trees'])} trees, {len(FEATS)} feats, max|diff|={chk:.2e}", flush=True)


if __name__ == "__main__":
    main()
