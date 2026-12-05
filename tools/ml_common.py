import json
import math
import time

import numpy as np
import pyarrow.parquet as pq
import requests
from shapely import wkb
from shapely.geometry import LineString, Polygon

EU_CC = {
    "GB", "IE", "FR", "DE", "NL", "BE", "LU", "CH", "AT",
    "IT", "ES", "PT", "PL", "SE", "FI", "NO", "DK", "CZ", "EE",
}
MAJOR_HW = {
    "motorway", "motorway_link", "trunk", "trunk_link",
    "primary", "primary_link", "secondary", "secondary_link",
    "tertiary", "tertiary_link",
}
DRIVABLE_HW = MAJOR_HW | {"residential", "unclassified", "living_street"}
UNPAVED_SURFACES = ("unpaved", "gravel", "dirt", "ground", "grass", "sand")


def _fmt_float(v, sig):
    f = float(v)
    if sig is None or f == 0.0:
        return f
    return float(f"{f:.{sig}g}")


def export_gbdt(m, feats, classes=None, path=None, sig=None):
    trees = []
    for it in m._predictors:
        per = []
        for pr in it:
            n = pr.nodes
            leaf = n["is_leaf"].astype(bool)
            per.append({
                "f": np.where(leaf, -1, n["feature_idx"]).astype(int).tolist(),
                "t": [
                    _fmt_float(np.clip(v, -1e30, 1e30), sig) if not np.isnan(v) else 0.0
                    for v in n["num_threshold"]
                ],
                "m": n["missing_go_to_left"].astype(int).tolist(),
                "l": n["left"].astype(int).tolist(),
                "r": n["right"].astype(int).tolist(),
                "v": [_fmt_float(v, sig) for v in n["value"]],
            })
        trees.append(per)
    base = [_fmt_float(v, sig) for v in np.asarray(m._baseline_prediction, float).ravel()]
    doc = {
        "features": feats,
        "classes": [str(c) for c in classes] if classes is not None else [],
        "baseline": base,
        "trees": trees,
    }
    if path is not None:
        path.write_text(json.dumps(doc, separators=(",", ":")), encoding="utf-8")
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


def get_json(url, headers=None, tries=3, timeout=30, delay=0.5):
    hdr = {"User-Agent": "hidden-neighborhood-ml/1.0"}
    if headers:
        hdr.update(headers)
    for attempt in range(tries):
        try:
            r = requests.get(url, headers=hdr, timeout=timeout)
            if r.status_code == 200:
                return r.json()
        except Exception:
            pass
        time.sleep(delay * (attempt + 1))
    return None


def local_proj(lat0, lon0):
    ky = 111320.0
    kx = ky * math.cos(math.radians(lat0))
    return kx, ky, lambda lo, la: ((lo - lon0) * kx, (la - lat0) * ky)


def load_overture_polys(path, to_xy, min_area=20.0, max_area=None, fix=False, limit=None):
    if not path.exists():
        return []
    tb = pq.read_table(path, columns=["geom_wkb"])
    wkbs = tb["geom_wkb"].to_pylist()
    if limit is not None:
        wkbs = wkbs[:limit]
    polys = []
    for gw in wkbs:
        try:
            g = wkb.loads(gw)
            if g.geom_type == "MultiPolygon":
                g = max(g.geoms, key=lambda q: q.area)
            if g.geom_type != "Polygon":
                continue
            p = Polygon([to_xy(x, y) for x, y in g.exterior.coords])
            if fix:
                p = p.buffer(0)
                if p.geom_type == "MultiPolygon":
                    p = max(p.geoms, key=lambda q: q.area)
            if p.is_valid and p.area >= min_area and (max_area is None or p.area <= max_area):
                polys.append(p)
        except Exception:
            pass
    return polys


def load_overture_roads(path, to_xy, hw_filter=DRIVABLE_HW, min_len=5.0, extra_cols=(), exclude_hw=None):
    if not path.exists():
        return []
    cols = ["class", "geom_wkb", *extra_cols]
    tr = pq.read_table(path, columns=cols)
    lists = [tr[c].to_pylist() for c in cols]
    roads = []
    for row in zip(*lists):
        cls, gw, *rest = row
        if hw_filter is not None and cls not in hw_filter:
            continue
        if exclude_hw is not None and cls in exclude_hw:
            continue
        try:
            g = wkb.loads(gw)
            if g.geom_type != "LineString":
                continue
            ln = LineString([to_xy(x, y) for x, y in g.coords])
        except Exception:
            continue
        if ln.length >= min_len:
            roads.append((ln, cls, *rest))
    return roads
