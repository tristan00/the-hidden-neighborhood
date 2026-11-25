"""Per-building measurements and the floors model.

features(poly, ctx) -> dict of height, shape and roof features of one footprint, from the place's nDSM (input) and
the scene model's roof probabilities. The floors model (gradient boosting on those features) trains on register
storeys in the train halves of the places that have them (MA assessor, Swiss GWR, BD TOPO; not 3D BAG's estimate)
and is scored on the test quadrants.

python tools/property/buildings.py train --scene scene_v1
"""

import argparse
import math
import pickle
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, RES, SIZE, places, split_of, to_px  # noqa: E402
from targets import ROOFS  # noqa: E402

FLOOR_SRC = {"ma_assessor", "gwr", "bdtopo"}
FEATS = ["area", "compact", "h10", "h25", "h50", "h75", "h90", "h98", "slope50", "flat_share", "is_us"] + [f"p_{r}" for r in ROOFS]


class Ctx:
    """A place's rasters needed for building features (memory-mapped)."""

    def __init__(self, p, scene=None):
        self.p = p
        self.nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
        self.roof = np.load(DATA / "runs" / scene / f"{p.id}_roof.npy", mmap_mode="r") if scene else None
        self.is_us = p.kind.endswith("_us")


def _mask(poly, pad=2):
    """Footprint raster in a small window: (mask, r0, c0)."""
    x0, y0, x1, y1 = poly.bounds
    c0 = max(0, int(x0 / RES) - pad)
    r0 = max(0, int((SIZE - y1) / RES) - pad)
    c1 = min(PX, int(x1 / RES) + pad + 1)
    r1 = min(PX, int((SIZE - y0) / RES) + pad + 1)
    m = np.zeros((max(1, r1 - r0), max(1, c1 - c0)), np.uint8)
    for g in getattr(poly, "geoms", [poly]):
        if g.geom_type != "Polygon":
            continue
        xy = np.asarray(g.exterior.coords)
        c, r = to_px(xy[:, 0], xy[:, 1])
        cv2.fillPoly(m, [np.round(np.stack([(c - c0) * 8, (r - r0) * 8], 1)).astype(np.int32)], 1, shift=3)
    return m, r0, c0


def features(poly, ctx):
    m, r0, c0 = _mask(poly)
    H, W = m.shape
    inner = cv2.erode(m, np.ones((5, 5), np.uint8)) if m.sum() > 60 else m
    sel = inner > 0
    nd = np.asarray(ctx.nd[r0:r0 + H, c0:c0 + W], np.float32)
    v = nd[sel] if sel.any() else np.array([0.0])
    q = np.percentile(v, [10, 25, 50, 75, 90, 98])
    gy, gx = np.gradient(cv2.GaussianBlur(nd, (0, 0), 1.0), RES)
    slope = np.degrees(np.arctan(np.hypot(gx, gy)))[sel] if sel.any() else np.array([0.0])
    f = dict(area=poly.area, compact=4 * math.pi * poly.area / max(1e-6, poly.length ** 2),
             h10=q[0], h25=q[1], h50=q[2], h75=q[3], h90=q[4], h98=q[5], slope50=float(np.median(slope)),
             flat_share=float(np.mean(slope < 8)), is_us=float(ctx.is_us))
    # Eaves and ridge from the roof itself: footprints that sit partly off the roof in the nDSM pull the plain
    # percentiles down to the ground (Needham 7 % of main buildings had eaves under 1.5 m).
    roofv = v[v > 1.5]
    f["roof_h25"], f["roof_h98"] = (float(np.percentile(roofv, 25)), float(np.percentile(roofv, 98))) if len(roofv) >= 10 else (q[1], q[5])
    if ctx.roof is not None:
        rp = np.asarray(ctx.roof[:, r0:r0 + H, c0:c0 + W], np.float32)[:, sel].mean(1) / 255 if sel.any() else np.zeros(len(ROOFS))
        f.update({f"p_{r}": float(rp[i]) for i, r in enumerate(ROOFS)})
    else:
        f.update({f"p_{r}": 0.0 for r in ROOFS})
    f["roof_lidar"] = roof_from_lidar(slope, gx[sel] if sel.any() else np.zeros(1), gy[sel] if sel.any() else np.zeros(1))
    # Pitch and ridge direction: median slope of the sloped part, and the azimuth the slopes face (folded mod 180).
    sl = slope > 12
    if sl.sum() > 10:
        az = (np.degrees(np.arctan2(-gx[sel][sl], gy[sel][sl])) % 180)
        hist = np.bincount((az // 10).astype(int) % 18, minlength=18)
        f["pitch"] = float(np.median(slope[sl]))
        f["ridge_az"] = float((hist.argmax() * 10 + 5 + 90) % 180)
    else:
        f["pitch"], f["ridge_az"] = 0.0, None
    return f


def roof_from_lidar(slope, gx, gy, flat_deg=12.0):
    """Roof type from the surface model inside a footprint: share of sloped cells, then the directions the slopes
    face in 45 degree bins (the same rules as truth.roof_from_faces, on cells instead of faces)."""
    if slope.size < 20:
        return "unknown"
    sl = slope >= flat_deg
    if sl.mean() < 0.3:
        return "flat"
    az = (np.degrees(np.arctan2(-gx[sl], -gy[sl])) + 360) % 360  # downhill direction
    bins = np.bincount(((az + 22.5) % 360 // 45).astype(int), minlength=8).astype(float)
    tot = bins.sum()
    main = [k for k in range(8) if bins[k] >= 0.12 * tot]
    if len(main) == 1 or (len(main) == 2 and abs(main[0] - main[1]) in (1, 7)):
        return "shed"
    if len(main) == 2:
        return "gable" if (main[0] - main[1]) % 8 == 4 else "complex"
    if len(main) == 3:
        # two opposite plus a weak third: a gable with an annex or dormer
        opp = any((a - b) % 8 == 4 for a in main for b in main)
        return "gable" if opp and sorted(bins[main])[0] < 0.2 * tot else "complex"
    if len(main) == 4:
        opp = sum(1 for a in main for b in main if (a - b) % 8 == 4) // 2
        if opp == 2:
            ends = sorted(bins[main])
            return "hip" if ends[0] >= 0.35 * ends[-1] else "half_hip"
    return "complex"


def train(scene):
    from sklearn.ensemble import HistGradientBoostingRegressor

    X, y, split, pl = [], [], [], []
    for p in places():
        t = pickle.load(open(p.dir / "truth.pkl", "rb"))
        ctx = Ctx(p, scene)
        for g, a in t["buildings"]:
            if a.get("floors_src") not in FLOOR_SRC or not a.get("floors") or g.area < 25:
                continue
            c = g.representative_point()
            if not (0 < c.x < SIZE and 0 < c.y < SIZE):
                continue
            f = features(g, ctx)
            X.append([f[k] for k in FEATS])
            y.append(float(a["floors"]))
            split.append(split_of(c.x, c.y))
            pl.append(p.id)
    X, y, split, pl = np.array(X), np.array(y), np.array(split), np.array(pl)
    tr = split == "train"
    m = HistGradientBoostingRegressor(max_iter=300, learning_rate=0.05, max_leaf_nodes=31).fit(X[tr], y[tr])
    pickle.dump({"model": m, "feats": FEATS}, open(DATA / "runs" / scene / "floors.pkl", "wb"))
    te = split == "test"
    pred = m.predict(X)
    for name in sorted(set(pl)):
        k = te & (pl == name)
        if k.any():
            e = np.abs(pred[k] - y[k])
            print(f"floors {name:18s} test n={k.sum():4d}  MAE {e.mean():.2f}  within 0.5: {np.mean(e <= 0.5):.0%}  "
                  f"rounded exact: {np.mean(np.round(pred[k] * 2) / 2 == y[k]):.0%}")
    return m


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["train"])
    ap.add_argument("--scene", required=True)
    a = ap.parse_args()
    train(a.scene)
