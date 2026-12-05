import concurrent.futures
import json
import math
import os
import pickle
import sys
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
from shapely.geometry import LineString, box
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "yard"))
from data import sites as yard_sites
from env_cache import ClimateStore
from holdout_guard import is_train_clean
from ml_common import (
    DRIVABLE_HW,
    MAJOR_HW,
    UNPAVED_SURFACES,
    eval_doc,
    export_gbdt,
    get_json,
    load_overture_polys,
    load_overture_roads,
    local_proj,
)

EXP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
MODELS = ROOT / "crates" / "area_describer" / "models"
DRAIN_CACHE = EXP_DIR / "drainage_squares_gt.json"
METRICS_OUT = ROOT / "tmp" / "metrics_drainage_fallback.json"

FEATS = [
    "bld_per_km2", "bld_cover_ratio", "road_km_per_km2", "major_road_share",
    "paved_road_share", "abs_lat",
    "clim_mean_temp", "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
]

MIN_ROAD_M = 300.0
MIN_SPACING_M = 10.0
MAX_SPACING_M = 150.0


def fetch_arcgis_count(url, bbox):
    s, w, n, e = bbox
    u = (
        f"{url}/query?where=1%3D1&geometry={w:.6f}%2C{s:.6f}%2C{e:.6f}%2C{n:.6f}"
        f"&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects"
        f"&returnCountOnly=true&f=json"
    )
    j = get_json(u, timeout=25, delay=0.4)
    if isinstance(j, dict) and isinstance(j.get("count"), int):
        return j["count"]
    return None


def feat_row(b_areas, roads_sub, win, sq_m2, lat, lon, clim):
    tot_r = maj_r = pav_r = 0.0
    for ln, is_maj, is_pav in roads_sub:
        seg = ln.intersection(win)
        l = seg.length if not seg.is_empty else 0.0
        if l < 1.0:
            continue
        tot_r += l
        if is_maj:
            maj_r += l
        if is_pav:
            pav_r += l
    if tot_r < MIN_ROAD_M:
        return None
    sq_km2 = sq_m2 / 1e6
    c = clim.get(lat, lon)
    cvec = [
        float(c["mean_temp_c"]), float(c["precip_mm_yr"]), float(c["humidity_pct"]),
        float(c["frost_months"]), 1.0 if c["arid"] else 0.0,
    ] if c else [math.nan] * 5
    return np.array([
        len(b_areas) / sq_km2,
        float(sum(b_areas) / sq_m2),
        (tot_r / 1000.0) / sq_km2,
        maj_r / max(tot_r, 1.0),
        pav_r / max(tot_r, 1.0),
        abs(float(lat)),
        *cvec,
    ], float), tot_r


def load_overture_us_drains(clim):
    assets = json.loads((MODELS / "assets.json").read_text(encoding="utf-8"))
    cache = json.loads(DRAIN_CACHE.read_text(encoding="utf-8")) if DRAIN_CACHE.exists() else {}
    rdir = EXP_DIR / "overture_r"
    bdir = EXP_DIR / "overture_b"

    squares = []
    jobs = []
    for pf in sorted(rdir.glob("*.parquet")):
        tr = pq.read_table(pf, columns=["cc", "split", "lat", "lon"])
        if tr.num_rows == 0:
            continue
        cid = pf.stem
        cc = tr["cc"][0].as_py()
        if cc != "US":
            continue
        sp = tr["split"][0].as_py()
        lat0 = float(tr["lat"][0].as_py())
        lon0 = float(tr["lon"][0].as_py())
        if sp == "train" and not is_train_clean(lat0, lon0):
            continue
        d_layers = [a for a in assets if a.get("kind") == "drain" and a["bbox"][0] <= lat0 <= a["bbox"][2] and a["bbox"][1] <= lon0 <= a["bbox"][3]]
        if not d_layers:
            continue
        kx, ky, to_xy = local_proj(lat0, lon0)
        roads = [
            (ln, cls in MAJOR_HW, surf not in UNPAVED_SURFACES)
            for ln, cls, surf in load_overture_roads(pf, to_xy, extra_cols=("surface",))
        ]
        blds = [
            (p.centroid, p.area)
            for p in load_overture_polys(bdir / pf.name, to_xy, min_area=35.0, max_area=25000.0)
        ]
        if not roads:
            continue
        rtree = STRtree([r[0] for r in roads])
        btree = STRtree([b[0] for b in blds]) if blds else None
        xs = [r[0].centroid.x for r in roads]
        ys = [r[0].centroid.y for r in roads]
        x0, x1 = np.percentile(xs, 12), np.percentile(xs, 88)
        y0, y1 = np.percentile(ys, 12), np.percentile(ys, 88)
        gx = np.linspace(x0, x1, 4) if x1 - x0 >= 800.0 else [0.5 * (x0 + x1)]
        gy = np.linspace(y0, y1, 4) if y1 - y0 >= 800.0 else [0.5 * (y0 + y1)]
        for ix, cx in enumerate(gx):
            for iy, cy in enumerate(gy):
                la = lat0 + cy / ky
                lo = lon0 + cx / kx
                if sp == "train" and not is_train_clean(la, lo):
                    continue
                win = box(cx - 250.0, cy - 250.0, cx + 250.0, cy + 250.0)
                sub_r = [roads[j] for j in rtree.query(win) if roads[j][0].intersects(win)]
                sub_ba = [blds[j][1] for j in btree.query(win) if win.contains(blds[j][0])] if btree is not None else []
                fr = feat_row(sub_ba, sub_r, win, 500.0 * 500.0, la, lo, clim)
                if fr is None:
                    continue
                x, tot_r = fr
                sq_bbox = (lat0 + (cy - 250.0) / ky, lon0 + (cx - 250.0) / kx, lat0 + (cy + 250.0) / ky, lon0 + (cx + 250.0) / kx)
                sid = f"{cid}_{ix}_{iy}"
                squares.append((sid, cid, sp, x, tot_r))
                if f"{sid}:drain" not in cache:
                    jobs.append((f"{sid}:drain", d_layers[0]["url"], sq_bbox))

    if jobs:
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as ex:
            futs = {ex.submit(fetch_arcgis_count, url, sb): key for key, url, sb in jobs}
            for f in concurrent.futures.as_completed(futs):
                cache[futs[f]] = f.result()
        DRAIN_CACHE.write_text(json.dumps(cache, separators=(",", ":")), encoding="utf-8")

    drain_rows = []
    for sid, cid, sp, x, tot_r in squares:
        nd = cache.get(f"{sid}:drain")
        if isinstance(nd, int) and nd >= 4:
            sp_m = (2.0 * tot_r) / nd
            if MIN_SPACING_M <= sp_m <= MAX_SPACING_M:
                drain_rows.append({"split": sp, "site": cid, "spacing": sp_m, "X": x})
    return drain_rows


def load_cape_drains(clim):
    drain_rows = []
    for s in yard_sites():
        if s.labels != "cape" or not (s.dir / "labels.pkl").exists() or not (s.dir / "osm.json").exists():
            continue
        sp = "train" if s.split in ("train", "val") else "test"
        if sp == "train" and not is_train_clean(s.lat, s.lon):
            continue
        z = pickle.load(open(s.dir / "labels.pkl", "rb"))
        inlets = [g.centroid for g, _ in z.get("inlet", []) + z.get("drain", []) if g is not None and not g.is_empty]
        blds = [(g.centroid, g.area) for g, _ in z.get("bld", []) if g is not None and not g.is_empty and g.area >= 35.0]
        osm = json.load(open(s.dir / "osm.json", encoding="utf-8"))
        roads = []
        for e in osm.get("elements", []):
            t = e.get("tags") or {}
            hw = t.get("highway")
            g = e.get("geometry") or []
            if hw in DRIVABLE_HW and len(g) >= 2:
                ln = LineString([s.to_local(q["lon"], q["lat"]) for q in g])
                if ln.length >= 5.0:
                    paved = t.get("surface") not in UNPAVED_SURFACES
                    roads.append((ln, hw in MAJOR_HW, paved))
        if not roads or not inlets:
            continue
        rtree = STRtree([r[0] for r in roads])
        btree = STRtree([b[0] for b in blds]) if blds else None
        dtree = STRtree(inlets)
        for cx in (250.0, 750.0):
            for cy in (250.0, 750.0):
                win = box(cx - 250.0, cy - 250.0, cx + 250.0, cy + 250.0)
                sub_r = [roads[j] for j in rtree.query(win) if roads[j][0].intersects(win)]
                sub_ba = [blds[j][1] for j in btree.query(win) if win.contains(blds[j][0])] if btree is not None else []
                fr = feat_row(sub_ba, sub_r, win, 500.0 * 500.0, s.lat, s.lon, clim)
                if fr is None:
                    continue
                x, tot_r = fr
                nd = sum(1 for j in dtree.query(win) if win.contains(inlets[j]))
                if nd >= 4:
                    sp_m = (2.0 * tot_r) / nd
                    if MIN_SPACING_M <= sp_m <= MAX_SPACING_M:
                        drain_rows.append({"split": sp, "site": s.id, "spacing": sp_m, "X": x})
    return drain_rows


def main():
    do_export = "--export" in sys.argv
    clim = ClimateStore()
    drain_rows = load_overture_us_drains(clim) + load_cape_drains(clim)
    all_X = np.stack([r["X"] for r in drain_rows])
    nan_rate = float(np.isnan(all_X).mean())

    tr = [r for r in drain_rows if r["split"] == "train"]
    te = [r for r in drain_rows if r["split"] == "test"]
    Xtr0 = np.stack([r["X"] for r in tr])
    ytr0 = np.log(np.array([r["spacing"] for r in tr], float))
    Xd = Xtr0.copy()
    Xd[:, -5:] = np.nan
    Xtr = np.vstack([Xtr0, Xd])
    ytr = np.concatenate([ytr0, ytr0])
    sc = {}
    for r in tr:
        sc[r["site"]] = sc.get(r["site"], 0) + 1
    sw0 = np.array([min(1.0, 6.0 / sc[r["site"]]) for r in tr], float)
    sw = np.concatenate([sw0, sw0 * 0.25])
    Xte = np.stack([r["X"] for r in te])
    yte = np.array([r["spacing"] for r in te], float)
    cols = [j for j in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, j]), j])) >= 2]
    used_feats = [FEATS[j] for j in cols]
    m = HistGradientBoostingRegressor(loss="absolute_error", max_iter=100, learning_rate=0.04, max_leaf_nodes=10, min_samples_leaf=6, l2_regularization=4.0, random_state=0).fit(Xtr[:, cols], ytr, sample_weight=sw)
    pred = np.clip(np.exp(m.predict(Xte[:, cols])), MIN_SPACING_M, MAX_SPACING_M)
    rule_base = np.full(len(te), 70.0, float)
    med_base = float(np.median([r["spacing"] for r in tr]))
    mae = float(np.mean(np.abs(pred - yte)))
    rmae = float(np.mean(np.abs(rule_base - yte)))
    mmae = float(np.mean(np.abs(med_base - yte)))
    beats_both = mae < rmae and mae < mmae
    print(f"drainage US drain_spacing: train={len(tr)}(sites={len(set(r['site'] for r in tr))}) test={len(te)}(sites={len(set(r['site'] for r in te))}) MAE={mae:.2f}m vs rule={rmae:.2f}m vs med={mmae:.2f}m nan={nan_rate:.4%} beats_both={beats_both}", flush=True)

    doc = None
    if beats_both:
        doc = export_gbdt(m, used_feats)
        chk = float(np.abs(eval_doc(doc, Xte[:, cols])[:, 0] - m.predict(Xte[:, cols])).max())
        assert chk < 1e-6, chk

    metrics = {
        "source": "US Municipal ArcGIS storm-drain layers (assets.json: Boston, Seattle, Tampa, Pasadena) + Cape Cod Planimetrics 2025 + Overture + NASA POWER",
        "scope": "US only (country == US)",
        "min_road_m": MIN_ROAD_M,
        "clamp_bounds_m": [MIN_SPACING_M, MAX_SPACING_M],
        "feature_nan_rate": nan_rate,
        "targets": {
            "drain_spacing": {
                "train_n": len(tr),
                "train_sites": sorted(set(r["site"] for r in tr)),
                "test_n": len(te),
                "test_sites": sorted(set(r["site"] for r in te)),
                "mae_m": round(mae, 2),
                "baseline_rule_mae_m": round(rmae, 2),
                "baseline_median_mae_m": round(mmae, 2),
                "exported": beats_both,
            },
        },
    }
    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")
    if do_export and doc is not None:
        out_p = MODELS / "drainage_fallback.json"
        out_p.write_text(json.dumps(doc, separators=(",", ":")), encoding="utf-8")
        print(f"exported {out_p.name}: {out_p.stat().st_size // 1024} KB", flush=True)


if __name__ == "__main__":
    main()
