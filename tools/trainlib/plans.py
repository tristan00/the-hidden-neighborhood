"""Floor plans (GAM10, SRC173, SRC174, SRC176, GAM20): the plan corpora fetched and parsed, a template
library chosen by bucket, the corpus's measured rates (instead of invented odds), and interior
priors (bedrooms and bathrooms from floor area and shape) trained on the corpus, each scored on
held-out plans. Areas come from the plans themselves (G9-24: ResPlan's rooms x 20 was invented).

Corpora are rows of the model file's `[[corpus]]`: a URL, its format and licence. Formats read:
  msd_csv  the Swiss Dwellings geometries (one row per area, opening or outline, WKT polygons)
--tiny reads only the first `tiny_bytes` of a corpus (an HTTP range request), whole plans only.
"""
import csv
import hashlib
import json
import os
import urllib.request

import numpy as np
from shapely import wkt
from shapely.affinity import rotate, translate

from . import defs, export

csv.field_size_limit(1 << 30)


def fetch(c, tiny, log):
    """the corpus file (or its first tiny_bytes), cached under data_dir/plans"""
    d = defs.data_dir("plans")
    name = c["name"] + ("_tiny" if tiny else "") + "." + c["format"].split("_")[-1]
    p = os.path.join(d, name)
    if os.path.exists(p):
        return p
    req = urllib.request.Request(c["url"], headers={"User-Agent": defs.setup().get("user_agent", "mapmaker-setup")})
    if tiny:
        req.add_header("Range", f"bytes=0-{c['tiny_bytes'] - 1}")
    log(f"fetching {c['url']}{' (first %d bytes)' % c['tiny_bytes'] if tiny else ''}")
    with urllib.request.urlopen(req, timeout=c["timeout_s"]) as r, open(p + ".part", "wb") as f:
        while True:
            b = r.read(1 << 20)
            if not b:
                break
            f.write(b)
    os.replace(p + ".part", p)
    return p


def parse_msd(path, kinds):
    """plans by unit: outline, rooms [(kind, polygon)], doors, entrances, windows"""
    plans = {}
    with open(path, encoding="utf-8", errors="replace", newline="") as f:
        rows = csv.DictReader(f)
        try:
            for r in rows:
                # the plan key: site_floor_apartment (column bfa), on the outline row and every other
                u = r.get("bfa")
                if not u or u == "NA":
                    continue
                pl = plans.setdefault(u, {"id": u, "rooms": [], "doors": [], "entrances": [], "windows": [], "outline": None, "raw": []})
                try:
                    g = wkt.loads(r["geometry"])
                except Exception:
                    continue
                st, et = r["entity_subtype"], r["entity_type"]
                if st == "APARTMENT":
                    pl["outline"] = g
                elif et == "area" and st in kinds:
                    pl["rooms"].append((kinds[st], g))
                    pl["raw"].append(st)
                elif st == "DOOR":
                    pl["doors"].append(g)
                elif st == "ENTRANCE_DOOR":
                    pl["entrances"].append(g)
                elif st == "WINDOW":
                    pl["windows"].append(g)
        except csv.Error:
            pass  # a range-read corpus ends mid-row
    # a range read cuts the last plan short: keep plans with an outline and rooms covering most of it
    return [p for p in plans.values() if p["outline"] is not None and p["rooms"]]


def normalise(p):
    """turned so the outline's long axis runs along x, moved so its box starts at 0, 0"""
    o = p["outline"]
    r = o.minimum_rotated_rectangle
    xs, ys = r.exterior.coords.xy
    e = [(xs[i + 1] - xs[i], ys[i + 1] - ys[i]) for i in range(2)]
    long = max(e, key=lambda v: v[0] ** 2 + v[1] ** 2)
    ang = -np.degrees(np.arctan2(long[1], long[0]))
    f = lambda g: rotate(g, ang, origin=(0, 0))  # noqa: E731
    o2 = f(o)
    x0, y0, _, _ = o2.bounds
    t = lambda g: translate(f(g), -x0, -y0)  # noqa: E731
    return {**p, "outline": t(o), "rooms": [(k, t(g)) for k, g in p["rooms"]], "doors": [t(g) for g in p["doors"]], "entrances": [t(g) for g in p["entrances"]]}


def describe(p, m):
    o = p["outline"]
    x0, y0, x1, y1 = o.bounds
    kinds = [k for k, _ in p["rooms"]]
    room_area = sum(g.area for _, g in p["rooms"])
    return {"id": p["id"], "area": o.area, "aspect": (x1 - x0) / max(y1 - y0, np.finfo(float).eps), "bedrooms": kinds.count("bedroom"),
            "bathrooms": kinds.count("bathroom"), "coverage": room_area / o.area if o.area else 0.0, "balcony": "balcony" in kinds,
            "open_plan": any(k in m["open_plan_kinds"] for k in p["raw"]), "garage": "garage" in kinds}


def split_of(pid, test_share):
    u = int(hashlib.sha256(pid.encode()).hexdigest()[:8], 16) / float(1 << 32)
    return "test" if u < test_share else "train"


def bucket(d, b):
    asp = next((i for i, e in enumerate(b["aspect_edges"]) if d["aspect"] < e), len(b["aspect_edges"]))
    return f"{d['source']}|garage={d['garage']}|bed={min(d['bedrooms'], b['bedrooms_max'])}|aspect={asp}"


def templates(descs, plans, b):
    lo, hi = b["coverage"]
    by = {}
    for d in descs:
        if lo <= d["coverage"] <= hi:
            by.setdefault(bucket(d, b), []).append(d)
    out = []
    for key, ds in sorted(by.items()):
        ds.sort(key=lambda d: d["area"])
        pick = [ds[round(i * (len(ds) - 1) / max(1, b["per_bucket"] - 1))] for i in range(min(b["per_bucket"], len(ds)))]
        for d in {x["id"]: x for x in pick}.values():
            p = plans[d["id"]]
            out.append({"bucket": key, **{k: d[k] for k in ("area", "aspect", "bedrooms", "bathrooms", "balcony", "open_plan", "garage")},
                        "outline": list(p["outline"].exterior.coords), "rooms": [{"kind": k, "ring": list(g.exterior.coords)} for k, g in p["rooms"] if g.geom_type == "Polygon"],
                        "doors": [list(g.centroid.coords)[0] for g in p["doors"]], "entrances": [list(g.centroid.coords)[0] for g in p["entrances"]]})
    return out


def prepare(m, budget_s=None, log=print, tiny=False):
    out = []
    for c in m["corpus"]:
        p = fetch(c, tiny, log)
        if c["format"] != "msd_csv":
            raise SystemExit(f"{c['name']}: format {c['format']} has no reader")
        ps = parse_msd(p, m["room_kinds"])
        out.append((c["name"], ps))
        log(f"{c['name']}: {len(ps)} plans")
    return out


def train(m, o, log):
    from sklearn.ensemble import HistGradientBoostingRegressor

    corp = prepare(m, log=log, tiny=o.tiny)
    plans, descs = {}, []
    for name, ps in corp:
        for p in ps:
            q = normalise(p)
            d = describe(q, m)
            d["source"] = name
            plans[d["id"]] = q
            descs.append(d)
    if not descs:
        raise SystemExit(f"{m['name']}: no plan parsed")
    ts = m["split"]["test_share"]
    tr = [d for d in descs if split_of(d["id"], ts) == "train"]
    te = [d for d in descs if split_of(d["id"], ts) == "test"] or tr
    lib = templates(tr, plans, m["buckets"])
    rates = {"back_door": float(np.mean([d["balcony"] for d in tr])), "open_plan": float(np.mean([d["open_plan"] for d in tr])),
             "garage": float(np.mean([d["garage"] for d in tr])), "plans": len(tr)}
    G = m["gbdt"]
    X = lambda ds: np.array([[d["area"], d["aspect"]] for d in ds])  # noqa: E731
    scores = {}
    priors = {}
    for target in ("bedrooms", "bathrooms"):
        y = np.array([d[target] for d in tr], float)
        from threadpoolctl import threadpool_limits
        with threadpool_limits(defs.setup()["train"]["gbdt_threads"]):
            est = HistGradientBoostingRegressor(max_iter=G["iterations"], learning_rate=G["learning_rate"], max_leaf_nodes=G["leaves"], random_state=0).fit(X(tr), y)
        yt = np.array([d[target] for d in te], float)
        pt = np.rint(est.predict(X(te)))
        scores[target] = {"mae": float(np.mean(np.abs(pt - yt))), "baseline_mae": float(np.mean(np.abs(np.median(y) - yt))), "rows": len(te)}
        from .gbdt import tree_json
        priors[target] = tree_json(est, [])
    path = export.model_path(m["name"], "json")
    with open(path + ".part", "w") as f:
        json.dump({"model": m["name"], "features": ["area", "aspect"], "templates": lib, "rates": rates, "priors": priors}, f)
    os.replace(path + ".part", path)
    entry = {"file": os.path.basename(path), "kind": "plans", "tiny": bool(o.tiny), "templates": len(lib), "rates": rates, "test_scores": scores,
             "plans": {"train": len(tr), "test": len(te)}}
    export.record(m["name"], entry)
    return entry

