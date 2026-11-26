"""Roof type from the full-density point cloud, for buildings no register gives a roof for.

Per footprint (eroded 0.5 m, so walls and eaves drop out), the roof points' normals (PCA over the 12 nearest points)
give features that do not depend on the region's look:
  - share of flat points, pitch quantiles of the sloped ones;
  - where the slopes face, relative to the footprint's long axis: across it (the two sides of a gable), along it
    (hip ends), diagonal; and the 8-bin azimuth histogram turned so its largest bin comes first;
  - how many plane groups (azimuth bin x 2-D connectivity) hold more than 5 % of the points;
  - the height profile along the long axis: on a gable the ends of the centre strip reach the ridge, on a hip they
    fall to the eaves;
  - the raster features (buildings.features) as a fallback.
A gradient-boosted classifier trains on the registers that give roof types (NRW LoD2 codes in Hiltrup,
swissBUILDINGS3D faces in Uster) and is scored on the other place, i.e. where it has seen nothing (leave one place
out). 3D BAG's flat-or-sloped scores flat vs sloped in Houten.

python tools/property/roofs.py features      places/<id>/roof_feats.pkl (every footprint fuse.py uses: register, Overture)
python tools/property/roofs.py train         runs/roofs_v1/model.pkl, with the leave-one-place-out scores
"""

import argparse
import math
import pickle
import sys
import time
import warnings
from collections import Counter
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, SIZE, places  # noqa: E402
from targets import ROOFS  # noqa: E402

FLAT_DEG = 10.0
RUN = DATA / "runs" / "roofs_v1"
TRUTH = {"hiltrup_de", "uster_ch"}


def _normals(xyz, k=12):
    from scipy.spatial import cKDTree

    t = cKDTree(xyz[:, :2])
    k = min(k, len(xyz))
    _, nn = t.query(xyz[:, :2], k=k)
    P = xyz[nn] - xyz[nn].mean(1, keepdims=True)
    C = np.einsum("nki,nkj->nij", P, P) / k
    w, v = np.linalg.eigh(C)
    n = v[:, :, 0]
    n[n[:, 2] < 0] *= -1
    curv = w[:, 0] / np.maximum(w.sum(1), 1e-9)
    return n, curv


def cloud_feats(poly, cl):
    """Roof features of one footprint from the stored cloud (clouds.Cloud), or None when too few points."""
    from shapely import contains_xy

    g = poly.buffer(-0.5)
    if g.is_empty or g.area < 6:
        g = poly
    x0, y0, x1, y1 = g.bounds
    xy, h, c, rn, nr = cl.window(x0, y0, x1, y1)
    if len(h) < 30:
        return None
    k = contains_xy(g, xy[:, 0], xy[:, 1]) & (h > 1.0) & (c != 2)
    xy, h, nr = xy[k], h[k], nr[k]
    if len(h) < 30:
        return None
    # The top layer only: points more than 1 m under their 0.5 m cell's highest (walls, lower annexes under eaves).
    ci = ((xy[:, 1] - y0) / 0.5).astype(np.int64) * 100000 + ((xy[:, 0] - x0) / 0.5).astype(np.int64)
    _, inv = np.unique(ci, return_inverse=True)
    top = np.full(inv.max() + 1, -1e9)
    np.maximum.at(top, inv, h)
    k = h >= top[inv] - 1.0
    xy, h, nr = xy[k], h[k], nr[k]
    if len(h) < 30:
        return None
    xyz = np.column_stack([xy.astype(np.float64), h.astype(np.float64)])
    n, curv = _normals(xyz)
    planar = curv < 0.02
    if planar.sum() < 20:
        planar = curv < 0.05
    f = {"n_pts": float(len(h)), "density": len(h) / g.area, "planar_share": float(planar.mean()),
         "multi_return": float(np.mean(nr > 1))}
    n, xyz = n[planar], xyz[planar]
    if len(xyz) < 10:
        return None
    tilt = np.degrees(np.arccos(np.clip(n[:, 2], -1, 1)))
    sl = tilt >= FLAT_DEG
    f["flat_share_pc"] = float(1 - sl.mean())
    q = np.percentile(tilt[sl], [25, 50, 75]) if sl.sum() >= 10 else np.zeros(3)
    f.update(tilt25=q[0], tilt50=q[1], tilt75=q[2])
    # Long axis of the footprint.
    mrr = np.asarray(poly.minimum_rotated_rectangle.exterior.coords)[:4]
    e1, e2 = mrr[1] - mrr[0], mrr[2] - mrr[1]
    L, W = (e1, e2) if np.hypot(*e1) >= np.hypot(*e2) else (e2, e1)
    f["elong"] = float(np.hypot(*L) / max(0.1, np.hypot(*W)))
    ax = math.atan2(L[1], L[0])
    az = np.arctan2(n[sl, 1], n[sl, 0])  # direction the slope faces (downhill), radians
    rel = np.degrees((az - ax) % (2 * np.pi))
    b8 = np.bincount(((rel + 22.5) % 360 // 45).astype(int), minlength=8).astype(float)
    tot = max(1.0, b8.sum())
    f["across"] = (b8[2] + b8[6]) / tot   # faces perpendicular to the long axis: gable sides
    f["along"] = (b8[0] + b8[4]) / tot    # faces along the long axis: hip ends
    f["diag"] = (b8[1] + b8[3] + b8[5] + b8[7]) / tot
    f["across_bal"] = min(b8[2], b8[6]) / max(1.0, max(b8[2], b8[6]))  # both sides (gable) vs one (shed)
    f["along_bal"] = min(b8[0], b8[4]) / max(1.0, max(b8[0], b8[4]))
    a8 = np.bincount(((np.degrees(az) % 360 + 22.5) % 360 // 45).astype(int), minlength=8).astype(float)
    k0 = int(a8.argmax())
    rot = np.roll(a8, -k0) / tot
    f.update({f"az{i}": float(rot[i]) for i in range(8)})
    # Plane groups: azimuth bin x connectivity on a 0.5 m grid.
    from scipy import ndimage as ndi

    groups = 0
    if sl.sum() >= 10:
        P = xyz[sl]
        gx, gy = ((P[:, 0] - x0) / 0.5).astype(int), ((P[:, 1] - y0) / 0.5).astype(int)
        H, Wd = gy.max() + 1, gx.max() + 1
        bins = ((np.degrees(az) % 360 + 22.5) % 360 // 45).astype(int)
        sizes = []
        for b in range(8):
            m = np.zeros((H, Wd), bool)
            m[gy[bins == b], gx[bins == b]] = True
            lab, nl = ndi.label(ndi.binary_closing(m) & m | m)
            if nl:
                sizes += list(ndi.sum(m, lab, range(1, nl + 1)))
        tot_c = sum(sizes)
        groups = sum(1 for z_ in sizes if z_ >= max(4, 0.05 * tot_c))
    f["groups"] = float(groups)
    # Height profile along the long axis (centre strip across the width).
    c0 = mrr.mean(0)
    u_ = L / np.hypot(*L)
    v_ = np.array([-u_[1], u_[0]])
    d = xyz[:, :2] - c0
    u, v = d @ u_, d @ v_
    hl, hw = np.hypot(*L) / 2, np.hypot(*W) / 2
    strip = np.abs(v) < 0.25 * hw
    z = xyz[:, 2]
    lo, hi = np.percentile(z, 5), np.percentile(z, 98)
    f["relief"] = float(hi - lo)
    if strip.sum() >= 10 and hi - lo > 0.5:
        mid = strip & (np.abs(u) < 0.3 * hl)
        ends = strip & (np.abs(u) > 0.75 * hl)
        zm = np.percentile(z[mid], 90) if mid.sum() >= 3 else hi
        ze = np.percentile(z[ends], 90) if ends.sum() >= 3 else lo
        f["end_drop"] = float((zm - ze) / (hi - lo))
    else:
        f["end_drop"] = 0.0
    # Across the width: a gable's centre is high and its sides low; a shed's one side is high.
    acr = np.abs(u) < 0.5 * hl
    if acr.sum() >= 10 and hi - lo > 0.5:
        left, right, cen = acr & (v < -0.6 * hw), acr & (v > 0.6 * hw), acr & (np.abs(v) < 0.2 * hw)
        zl = np.percentile(z[left], 50) if left.sum() >= 3 else lo
        zr = np.percentile(z[right], 50) if right.sum() >= 3 else lo
        zc = np.percentile(z[cen], 50) if cen.sum() >= 3 else lo
        f["side_asym"] = float(abs(zl - zr) / (hi - lo))
        f["centre_rise"] = float((zc - (zl + zr) / 2) / (hi - lo))
    else:
        f["side_asym"] = f["centre_rise"] = 0.0
    return f


CF = ["n_pts", "density", "planar_share", "multi_return", "flat_share_pc", "tilt25", "tilt50", "tilt75", "elong", "across",
      "along", "diag", "across_bal", "along_bal"] + [f"az{i}" for i in range(8)] + ["groups", "relief", "end_drop", "side_asym", "centre_rise"]
RF = ["area", "compact", "h50", "h90", "h98", "slope50", "flat_share"]


def features(only=None):
    from buildings import Ctx, features as rfeat
    from clouds import Cloud
    from shapely.geometry import box

    AREA = box(0, 0, SIZE, SIZE)
    for p in places(only):
        if not (p.dir / "cloud_off.npy").exists():
            print(p.id, "no cloud yet")
            continue
        t0 = time.time()
        cl = Cloud(p)
        ctx = Ctx(p)
        tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
        rows = []
        for g, a in tr["buildings"]:
            g = g.buffer(0)
            if g.is_empty or g.area < 8 or not g.intersects(AREA):
                continue
            cf = cloud_feats(g, cl)
            rf = rfeat(g, ctx)
            c = g.representative_point()
            rows.append({"x": c.x, "y": c.y, "roof": a.get("roof"), "cf": cf, "rf": {k: rf[k] for k in RF}, "roof_lidar": rf["roof_lidar"]})
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        from shapely.strtree import STRtree

        rt = STRtree([g for g, _ in tr["buildings"]])
        for g, a in ov:
            g = g.buffer(0)
            if g.is_empty or g.area < 8 or not g.intersects(AREA):
                continue
            if any(tr["buildings"][j][0].intersection(g).area > 0.3 * g.area for j in rt.query(g)):
                continue
            c = g.representative_point()
            rows.append({"x": c.x, "y": c.y, "roof": None, "cf": cloud_feats(g, cl), "rf": {k: v for k, v in rfeat(g, ctx).items() if k in RF}, "overture": True})
        pickle.dump(rows, open(p.dir / "roof_feats.pkl", "wb"))
        print(p.id, len(rows), "footprints", sum(r["cf"] is not None for r in rows), "with cloud features", f"{time.time() - t0:.0f}s", flush=True)


def vec(r):
    cf = r["cf"] or {}
    return [cf.get(k, np.nan) for k in CF] + [r["rf"].get(k, np.nan) for k in RF]


def train():
    from sklearn.ensemble import HistGradientBoostingClassifier

    data = {}
    for p in places():
        f = p.dir / "roof_feats.pkl"
        if f.exists():
            data[p.id] = pickle.load(open(f, "rb"))
    RUN.mkdir(parents=True, exist_ok=True)

    def fit(ids):
        X, y = [], []
        for pid in ids:
            for r in data[pid]:
                if r["roof"] in ROOFS:
                    X.append(vec(r))
                    y.append(ROOFS.index(r["roof"]))
        m = HistGradientBoostingClassifier(max_iter=400, learning_rate=0.05, max_leaf_nodes=31, class_weight="balanced", random_state=0)
        return m.fit(np.array(X), np.array(y))

    def score(m, pid):
        rows = [r for r in data[pid] if r["roof"] in ROOFS]
        X = np.array([vec(r) for r in rows])
        y = np.array([ROOFS.index(r["roof"]) for r in rows])
        pr = m.classes_[m.predict_proba(X).argmax(1)]
        rule = np.array([ROOFS.index(r["roof_lidar"]) if r["roof_lidar"] in ROOFS else -1 for r in rows])
        conf = Counter(zip([ROOFS[i] for i in y], [ROOFS[i] for i in pr]))
        print(f"  {pid}: n={len(y)} exact {np.mean(pr == y):.0%} (lidar rule {np.mean(rule == y):.0%}); flat vs sloped "
              f"{np.mean((pr == 0) == (y == 0)):.0%} (rule {np.mean((rule == 0) == (y == 0)):.0%})")
        for c in ("flat", "shed", "gable", "hip", "complex"):
            row = {k[1]: v for k, v in conf.items() if k[0] == c}
            tot = sum(row.values())
            if tot:
                print(f"    {c:8s} n={tot:5d} -> " + ", ".join(f"{k} {v / tot:.0%}" for k, v in sorted(row.items(), key=lambda kv: -kv[1])[:4]))

    have = [pid for pid in TRUTH if pid in data]
    if len(have) == 2:
        for test in have:
            print(f"train on {[q for q in have if q != test]}, test on {test} (never seen):")
            score(fit([q for q in have if q != test]), test)
    m = fit(have)
    if "houten_nl" in data:
        rows = [r for r in data["houten_nl"] if r["roof"] in ("flat", "sloped")]
        X = np.array([vec(r) for r in rows])
        pr = m.classes_[m.predict_proba(X).argmax(1)]
        y = np.array([r["roof"] == "flat" for r in rows])
        rule = np.array([r["roof_lidar"] == "flat" for r in rows])
        print(f"houten_nl (3D BAG flat or sloped, never seen): flat vs sloped {np.mean((pr == 0) == y):.0%} (lidar rule {np.mean(rule == y):.0%}), n={len(y)}")
    pickle.dump({"model": m, "cf": CF, "rf": RF}, open(RUN / "model.pkl", "wb"))
    for pid, rows in data.items():
        if pid in TRUTH:
            continue
        X = np.array([vec(r) for r in rows if r["cf"] is not None])
        if len(X):
            pr = m.classes_[m.predict_proba(X).argmax(1)]
            print(f"{pid}: predicted", dict(Counter(ROOFS[i] for i in pr).most_common()))


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["features", "train"])
    ap.add_argument("--place")
    a = ap.parse_args()
    {"features": lambda: features(a.place), "train": train}[a.step]()
