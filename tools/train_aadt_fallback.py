import concurrent.futures
import json
import math
import os
import sys
from pathlib import Path
from urllib.parse import quote

import numpy as np
import pyarrow.parquet as pq
from shapely import wkb
from shapely.geometry import LineString, Point
from shapely.strtree import STRtree
from sklearn.ensemble import HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
from holdout_guard import is_train_clean
from ml_common import (
    EU_CC,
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
AADT_CACHE = EXP_DIR / "aadt_ground_truth.json"
METRICS_OUT = ROOT / "tmp" / "metrics_aadt_fallback.json"

FEATS = [
    "cls", "width_m", "oneway", "speed", "paved",
    "junc_deg", "bld_near_40m", "dist_major_m", "is_us", "is_eu",
]

HW_CLS = {
    "motorway": 0.0, "motorway_link": 0.0, "trunk": 0.0, "trunk_link": 0.0,
    "primary": 1.0, "primary_link": 1.0, "secondary": 1.0, "secondary_link": 1.0,
    "tertiary": 2.0, "tertiary_link": 2.0,
    "residential": 3.0, "unclassified": 3.0,
    "living_street": 4.0,
}


def parse_aadt_val(v):
    if v is None:
        return None
    try:
        x = float(v)
    except (TypeError, ValueError):
        return None
    if not math.isfinite(x) or x <= 0.0 or x >= 1_000_000.0:
        return None
    return int(round(x))


def fetch_arcgis_aadt(p, bbox):
    s, w, n, e = bbox
    fields = list(p["fields"])
    nf = p.get("name_field") or ""
    if nf and nf not in fields:
        fields.append(nf)
    url = (
        f"{p['url']}/query?where=1%3D1&geometry={w:.6f}%2C{s:.6f}%2C{e:.6f}%2C{n:.6f}"
        f"&geometryType=esriGeometryEnvelope&inSR=4326&outSR=4326&spatialRel=esriSpatialRelIntersects"
        f"&outFields={quote(','.join(fields))}&resultRecordCount=1000&f=geojson"
    )
    j = get_json(url)
    if not j or not isinstance(j.get("features"), list):
        return []
    out = []
    for f in j["features"]:
        props = f.get("properties") or {}
        aadt = None
        for k in p["fields"]:
            aadt = parse_aadt_val(props.get(k))
            if aadt is not None:
                break
        if aadt is None:
            continue
        geom = f.get("geometry") or {}
        gt = geom.get("type")
        cs = geom.get("coordinates")
        if gt == "Point" and isinstance(cs, list) and len(cs) >= 2:
            out.append({"type": "pt", "coords": [float(cs[0]), float(cs[1])], "aadt": aadt})
        elif gt == "LineString" and isinstance(cs, list) and len(cs) >= 2:
            out.append({"type": "line", "coords": [[float(q[0]), float(q[1])] for q in cs], "aadt": aadt})
        elif gt == "MultiLineString" and isinstance(cs, list):
            for ln in cs:
                if isinstance(ln, list) and len(ln) >= 2:
                    out.append({"type": "line", "coords": [[float(q[0]), float(q[1])] for q in ln], "aadt": aadt})
    return out


def fetch_uk_dft(lat, lon, bbox):
    s, w, n, e = bbox
    pc = get_json(f"https://api.postcodes.io/postcodes?lon={lon:.6f}&lat={lat:.6f}&limit=1")
    res = (pc or {}).get("result") or []
    if not res:
        return []
    ons = ((res[0].get("codes") or {}).get("admin_district"))
    if not ons:
        return []
    las = get_json(f"https://roadtraffic.dft.gov.uk/api/local-authorities?filter[ons_code]={quote(ons)}")
    if not isinstance(las, list) or not las:
        return []
    la_id = las[0].get("id")
    if la_id is None:
        return []
    out = []
    for yr in (2024, 2023):
        v = get_json(f"https://roadtraffic.dft.gov.uk/api/average-annual-daily-flow?filter[local_authority_id]={la_id}&filter[year]={yr}&page[size]=1000")
        rows = (v or {}).get("data") or []
        for r in rows:
            try:
                la = float(r.get("latitude"))
                lo = float(r.get("longitude"))
            except (TypeError, ValueError):
                continue
            aadt = parse_aadt_val(r.get("all_motor_vehicles"))
            if aadt is None:
                continue
            if s - 0.01 <= la <= n + 0.01 and w - 0.015 <= lo <= e + 0.015:
                out.append({"type": "pt", "coords": [lo, la], "aadt": aadt})
        if out:
            break
    return out


def fetch_ch_are(bbox):
    s, w, n, e = bbox
    out = []
    steps = 3
    dlat = (n - s) / steps
    dlon = (e - w) / steps
    for iy in range(steps):
        for ix in range(steps):
            s0, n0 = s + iy * dlat, s + (iy + 1) * dlat
            w0, e0 = w + ix * dlon, w + (ix + 1) * dlon
            url = (
                f"https://api3.geo.admin.ch/rest/services/api/MapServer/identify"
                f"?geometry={w0:.6f},{s0:.6f},{e0:.6f},{n0:.6f}&geometryType=esriGeometryEnvelope"
                f"&layers=all:ch.are.belastung-personenverkehr-strasse&sr=4326&tolerance=0&returnGeometry=true&geometryFormat=geojson"
            )
            j = get_json(url)
            for r in (j or {}).get("results") or []:
                props = r.get("properties") or {}
                aadt = parse_aadt_val(props.get("dtv_fzg") or props.get("dwv_fzg"))
                if aadt is None:
                    continue
                geom = r.get("geometry") or {}
                gt = geom.get("type")
                cs = geom.get("coordinates")
                if gt == "LineString" and isinstance(cs, list) and len(cs) >= 2:
                    out.append({"type": "line", "coords": [[float(q[0]), float(q[1])] for q in cs], "aadt": aadt})
                elif gt == "MultiLineString" and isinstance(cs, list):
                    for ln in cs:
                        if isinstance(ln, list) and len(ln) >= 2:
                            out.append({"type": "line", "coords": [[float(q[0]), float(q[1])] for q in ln], "aadt": aadt})
    return out


def fetch_city_aadt(cid, cc, lat, lon, bbox, providers):
    if cc == "GB":
        return fetch_uk_dft(lat, lon, bbox)
    if cc == "CH":
        return fetch_ch_are(bbox)
    for p in providers:
        c = p["covers"]
        if c[0] <= lat <= c[2] and c[1] <= lon <= c[3]:
            res = fetch_arcgis_aadt(p, bbox)
            if res:
                return res
    return []


def _tangent(ln, pt):
    d = ln.project(pt)
    p0 = ln.interpolate(max(0.0, d - 3.0))
    p1 = ln.interpolate(min(ln.length, d + 3.0))
    dx, dy = p1.x - p0.x, p1.y - p0.y
    n = math.hypot(dx, dy)
    return (dx / n, dy / n) if n > 1e-4 else None


def match_aadt_to_roads(roads, facts, to_xy):
    matched = {}
    fact_lines = []
    fact_pts = []
    for f in facts:
        aadt = int(f["aadt"])
        if f["type"] == "pt":
            x, y = to_xy(f["coords"][0], f["coords"][1])
            fact_pts.append((Point(x, y), aadt))
        else:
            pts = [to_xy(q[0], q[1]) for q in f["coords"]]
            if len(pts) >= 2:
                ln = LineString(pts)
                if ln.length >= 2.0:
                    fact_lines.append((ln, aadt))
    if fact_lines:
        ftree = STRtree([fl[0] for fl in fact_lines])
        for i, r in enumerate(roads):
            ln = r["line"]
            mid = ln.interpolate(0.5, normalized=True)
            tr = _tangent(ln, mid)
            if tr is None:
                continue
            q25 = ln.interpolate(0.25, normalized=True)
            q75 = ln.interpolate(0.75, normalized=True)
            cands = ftree.query(ln.buffer(12.0))
            best = None
            for j in cands:
                fl, aadt = fact_lines[j]
                d = mid.distance(fl)
                if d > 8.0 or max(q25.distance(fl), q75.distance(fl)) > 10.0:
                    continue
                tf = _tangent(fl, mid)
                if tf is None or abs(tr[0] * tf[0] + tr[1] * tf[1]) < 0.85:
                    continue
                if best is None or d < best[0]:
                    best = (d, aadt)
            if best is not None:
                matched[i] = best[1]
    if fact_pts:
        rtree = STRtree([r["line"] for r in roads])
        for pt, aadt in fact_pts:
            cands = rtree.query(pt.buffer(12.0))
            best = None
            for i in cands:
                if i in matched:
                    continue
                d = pt.distance(roads[i]["line"])
                if d > 10.0:
                    continue
                crank = 3 if roads[i]["cls"] <= 1.0 else (2 if roads[i]["cls"] == 2.0 else 1)
                key = (-crank, d)
                if best is None or key < best[0]:
                    best = (key, i)
            if best is not None:
                matched[best[1]] = aadt
    return matched


def build_dataset():
    providers = json.loads((MODELS / "aadt.json").read_text(encoding="utf-8"))
    cache = json.loads(AADT_CACHE.read_text(encoding="utf-8")) if AADT_CACHE.exists() else {}
    rdir = EXP_DIR / "overture_r"
    bdir = EXP_DIR / "overture_b"

    cities = []
    for pf in sorted(rdir.glob("*.parquet")):
        tr = pq.read_table(pf, columns=["cc", "split", "lat", "lon", "geom_wkb"])
        if tr.num_rows == 0:
            continue
        cid = pf.stem
        cc = tr["cc"][0].as_py()
        sp = tr["split"][0].as_py()
        lat0 = float(tr["lat"][0].as_py())
        lon0 = float(tr["lon"][0].as_py())
        covered = (cc in ("GB", "CH")) or any(p["covers"][0] <= lat0 <= p["covers"][2] and p["covers"][1] <= lon0 <= p["covers"][3] for p in providers)
        if not covered:
            continue
        if sp == "train" and not is_train_clean(lat0, lon0):
            continue
        xs, ys = [], []
        for gw in tr["geom_wkb"].to_pylist()[::20]:
            try:
                g = wkb.loads(gw)
                b = g.bounds
                xs.extend([b[0], b[2]])
                ys.extend([b[1], b[3]])
            except Exception:
                pass
        if not xs:
            continue
        bbox = (min(ys), min(xs), max(ys), max(xs))
        cities.append((cid, cc, sp, lat0, lon0, bbox, pf))

    todo = [c for c in cities if c[0] not in cache]
    if todo:
        print(f"fetching open AADT for {len(todo)} cities...", flush=True)
        with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
            futs = {ex.submit(fetch_city_aadt, c[0], c[1], c[3], c[4], c[5], providers): c[0] for c in todo}
            for f in concurrent.futures.as_completed(futs):
                cid = futs[f]
                cache[cid] = f.result()
        AADT_CACHE.write_text(json.dumps(cache, separators=(",", ":")), encoding="utf-8")

    rows = []
    for cid, cc, sp, lat0, lon0, _, pf in cities:
        facts = cache.get(cid) or []
        if not facts:
            continue
        _, _, to_xy = local_proj(lat0, lon0)
        roads = []
        for ln, cls, wm, surf, spv, spu, flg in load_overture_roads(
            pf, to_xy, HW_CLS, min_len=10.0, extra_cols=("width_m", "surface", "speed_v", "speed_u", "flags_s"),
        ):
            spd = math.nan
            if spv is not None:
                v = float(spv) * (1.60934 if spu == "mph" else 1.0)
                if 5.0 <= v <= 140.0:
                    spd = v
            paved = 0.0 if surf in UNPAVED_SURFACES else 1.0
            oneway = 1.0 if (flg and "is_oneway" in flg) else math.nan
            w_val = float(wm) if (wm is not None and 2.5 <= float(wm) <= 40.0) else math.nan
            roads.append({
                "line": ln, "cls": HW_CLS[cls], "width_m": w_val, "speed": spd,
                "oneway": oneway, "paved": paved, "mid": ln.interpolate(0.5, normalized=True),
            })
        if not roads:
            continue
        matched = match_aadt_to_roads(roads, facts, to_xy)
        if not matched:
            continue
        blds = load_overture_polys(bdir / pf.name, to_xy, min_area=20.0, limit=12000)
        rtree = STRtree([r["line"] for r in roads])
        btree = STRtree(blds) if blds else None
        majors = [r["line"] for r in roads if r["cls"] <= 1.0]
        mtree = STRtree(majors) if majors else None
        is_us = 1.0 if cc == "US" else 0.0
        is_eu = 1.0 if cc in EU_CC else 0.0
        for i, aadt in matched.items():
            r = roads[i]
            ln = r["line"]
            mid = r["mid"]
            coords = list(ln.coords)
            p0, p1 = Point(coords[0]), Point(coords[-1])
            deg = sum(1 for j in rtree.query(ln.buffer(5.0)) if j != i and (p0.distance(roads[j]["line"]) < 5.0 or p1.distance(roads[j]["line"]) < 5.0))
            near_b40 = sum(1 for j in btree.query(ln.buffer(40.0)) if ln.distance(blds[j]) <= 40.0) if btree is not None else 0
            bld_dens40 = near_b40 / max(ln.length / 100.0, 0.5)
            if r["cls"] <= 1.0:
                dist_maj = 0.0
            elif mtree is not None:
                mi = mtree.nearest(mid)
                dist_maj = min(500.0, float(mid.distance(majors[mi])))
            else:
                dist_maj = 500.0
            x = np.array([
                r["cls"], r["width_m"], r["oneway"], r["speed"], r["paved"],
                float(deg), float(bld_dens40), float(dist_maj), is_us, is_eu,
            ], float)
            rows.append({"split": sp, "site": cid, "cc": cc, "aadt": int(aadt), "cls": r["cls"], "X": x})
    return rows


def main():
    do_export = "--export" in sys.argv
    rows = build_dataset()
    tr = [r for r in rows if r["split"] == "train"]
    te = [r for r in rows if r["split"] == "test"]
    print(f"AADT angle-aligned roads: total={len(rows)} train={len(tr)} (sites={len(set(r['site'] for r in tr))}) test={len(te)} (sites={len(set(r['site'] for r in te))})", flush=True)
    Xtr0 = np.stack([r["X"] for r in tr])
    ytr0 = np.log1p(np.array([r["aadt"] for r in tr], float))
    Xte = np.stack([r["X"] for r in te])
    yte = np.log1p(np.array([r["aadt"] for r in te], float))

    Xtr_drop = Xtr0.copy()
    Xtr_drop[:, [1, 2, 3]] = np.nan
    Xtr = np.vstack([Xtr0, Xtr_drop])
    ytr = np.concatenate([ytr0, ytr0])
    cols = [j for j in range(Xtr.shape[1]) if len(np.unique(Xtr[np.isfinite(Xtr[:, j]), j])) >= 2]
    used_feats = [FEATS[j] for j in cols]

    m = HistGradientBoostingRegressor(loss="absolute_error", max_iter=150, learning_rate=0.04, max_leaf_nodes=12, min_samples_leaf=30, l2_regularization=6.0, random_state=0).fit(Xtr[:, cols], ytr)
    pred_log = m.predict(Xte[:, cols])
    pred_aadt = np.clip(np.expm1(pred_log), 100.0, 250000.0)
    true_aadt = np.array([r["aadt"] for r in te], float)

    cls_med = {c: float(np.median([math.log1p(r["aadt"]) for r in tr if r["cls"] == c])) for c in set(r["cls"] for r in tr)}
    glob_med = float(np.median(ytr0))
    base_log = np.array([cls_med.get(r["cls"], glob_med) for r in te], float)
    base_aadt = np.expm1(base_log)

    log_mae = float(np.mean(np.abs(pred_log - yte)))
    base_log_mae = float(np.mean(np.abs(base_log - yte)))
    fac2 = float(np.mean((pred_aadt / true_aadt >= 0.5) & (pred_aadt / true_aadt <= 2.0)))
    base_fac2 = float(np.mean((base_aadt / true_aadt >= 0.5) & (base_aadt / true_aadt <= 2.0)))
    city_m, city_b = [], []
    for site in sorted(set(r["site"] for r in te)):
        idx = [i for i, r in enumerate(te) if r["site"] == site]
        sm = float(np.mean(np.abs(pred_log[idx] - yte[idx])))
        sb = float(np.mean(np.abs(base_log[idx] - yte[idx])))
        city_m.append(sm)
        city_b.append(sb)
        print(f"    {site:16s} n={len(idx):4d} logMAE={sm:.3f} vs base={sb:.3f}", flush=True)
    print(f"  out-of-city log1p MAE: micro={log_mae:.3f} (base {base_log_mae:.3f}) | macro_city={np.mean(city_m):.3f} (base {np.mean(city_b):.3f}) | within-2x={fac2:.1%} (base {base_fac2:.1%})", flush=True)

    metrics = {
        "source": "US State DOT ArcGIS (CA/TX/WA/FL/AZ/NC/PA) + UK DfT AADF + Swiss ARE + Overture roads/buildings",
        "train_n": len(tr),
        "train_sites": sorted(set(r["site"] for r in tr)),
        "test_n": len(te),
        "test_sites": sorted(set(r["site"] for r in te)),
        "micro_log1p_mae": round(log_mae, 4),
        "baseline_micro_log1p_mae": round(base_log_mae, 4),
        "macro_city_log1p_mae": round(float(np.mean(city_m)), 4),
        "baseline_macro_city_log1p_mae": round(float(np.mean(city_b)), 4),
        "within_2x_acc": round(fac2, 4),
        "baseline_within_2x_acc": round(base_fac2, 4),
    }
    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")
    if do_export:
        doc = export_gbdt(m, used_feats)
        chk = float(np.abs(eval_doc(doc, Xte[:100, cols])[:, 0] - m.predict(Xte[:100, cols])).max())
        assert chk < 1e-6, chk
        out_p = MODELS / "aadt_prior.json"
        out_p.write_text(json.dumps(doc, separators=(",", ":")), encoding="utf-8")
        print(f"exported {out_p.name}: {len(doc['trees'])} trees, {len(used_feats)} feats, {out_p.stat().st_size // 1024} KB, max|diff|={chk:.2e}", flush=True)


if __name__ == "__main__":
    main()
