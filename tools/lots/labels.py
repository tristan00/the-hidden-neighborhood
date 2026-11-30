import argparse
import json
import math
import pickle
import sys
import warnings
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from shapely import STRtree
from shapely.affinity import affine_transform
from shapely.geometry import Polygon

sys.path.insert(0, str(Path(__file__).parent))
from common import KY, RES, areas

MIN_LOT, MAX_LOT, MIN_COMPACT, HOME_M2 = 60.0, 8000.0, 0.10, 30.0


def polys(g):
    return [p for p in (g.geoms if hasattr(g, "geoms") else [g]) if p.geom_type == "Polygon"]


def px(ring, size):
    xy = np.asarray(ring.coords)
    return np.round(np.stack([xy[:, 0] / RES - 0.5, (size - xy[:, 1]) / RES - 0.5], 1) * 16).astype(np.int32)


def fill(size, items):
    n = int(size / RES)
    r = np.zeros((n, n), np.int32)
    for g, v in items:
        for p in polys(g):
            cv2.fillPoly(r, [px(p.exterior, size)], int(v), lineType=cv2.LINE_8, shift=4)
            for h in p.interiors:
                cv2.fillPoly(r, [px(h, size)], 0, lineType=cv2.LINE_8, shift=4)
    return r


def parcels(a):
    full = a.dir / "parcels_full.pkl"
    src = full if full.exists() else (a.place if a.photo == "property" else a.dir) / "parcels.pkl"
    rows = [(g, at) for g, at in pickle.load(open(src, "rb")) if g.geom_type in ("Polygon", "MultiPolygon") and g.area > 1]
    if a.old and src != full:
        h, sx, sy = a.size / 2, KY / 111_320.0, KY / 111_132.0
        rows = [(affine_transform(g, [sx, 0, 0, sy, h - h * sx, h - h * sy]), at) for g, at in rows]
    return rows


def buildings(a):
    out = []
    for o in json.load(open(a.dir / "overture.json")):
        g = Polygon([a.to_local(q[1], q[0]) for q in o["ring"]])
        g = g if g.is_valid else g.buffer(0)
        if not g.is_empty:
            out.append(g)
    return out


def best_shift(score, m, gain):
    base = score(0, 0)
    best = max((score(dx, dy), -abs(dx) - abs(dy), dx, dy) for dy in range(-m, m + 1) for dx in range(-m, m + 1))
    better = best[0] > base * (gain if base > 0 else 2 - gain)
    return (best[2], best[3]) if better else (0, 0)


def labels(a, bld, solid):
    n, m = a.px, 6
    rows = parcels(a)
    line = np.zeros((n, n), np.uint8)
    for g, _ in rows:
        for p in polys(g):
            cv2.polylines(line, [px(p.exterior, a.size)], False, 1, lineType=cv2.LINE_8, shift=4)
    inner = cv2.erode(solid, np.ones((3, 3), np.uint8)).astype(bool)
    ys, xs = np.nonzero(line[m:-m, m:-m])
    dx, dy = best_shift(lambda dx, dy: -float(inner[ys + m + dy, xs + m + dx].sum()), m, 1.1)
    rows = [(affine_transform(g, [1, 0, 0, 1, dx * RES, -dy * RES]), at) for g, at in rows]
    tree = STRtree(bld)
    homes, flag = np.zeros(len(rows)), np.zeros(len(rows), bool)
    for i, (g, at) in enumerate(rows):
        flag[i] = (MIN_LOT <= g.area <= MAX_LOT and 4 * math.pi * g.area / g.length ** 2 >= MIN_COMPACT and str(at.get("classsubtype", "1")) == "1"
                   and str(at.get("parcel_road", "N")) != "Y" and "oad" not in str(at.get("parcel_typ", at.get("parcel_intent", ""))))
        if flag[i]:
            homes[i] = max([bld[j].intersection(g).area for j in tree.query(g)] or [0.0])
    order = sorted(range(len(rows)), key=lambda i: -rows[i][0].area)
    A = fill(a.size, [(rows[i][0], i + 1) for i in order])
    B = fill(a.size, [(rows[i][0], i + 1) for i in reversed(order)])
    f, ar, hm = np.r_[False, flag], np.r_[0.0, [g.area for g, _ in rows]], np.r_[0.0, homes]
    stacked = (A != B) & f[A] & f[B] & (np.maximum(ar[A], ar[B]) < 3 * np.minimum(ar[A], ar[B]))
    stacked = cv2.morphologyEx(stacked.astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8)) > 0
    lot = np.where(f[A] & (hm[A] >= HOME_M2), A, 0)
    vacant = f[A] & (hm[A] < HOME_M2)
    lot[np.bincount(lot.ravel(), minlength=len(rows) + 1)[lot] < 100] = 0
    bare = np.zeros((n, n), np.uint8)
    for g in bld:
        q = g.representative_point()
        c, r = int(q.x / RES), int((a.size - q.y) / RES)
        if g.area >= 60 and 0 <= c < n and 0 <= r < n and A[r, c] == 0:
            bare[r, c] = 1
    unmapped = cv2.dilate(bare, np.ones((121, 121), np.uint8)) > 0
    return lot.astype(np.int32), stacked | vacant | unmapped, (dx * RES, -dy * RES), int(bare.sum())


def images(a, solid):
    n = a.px
    rgbn, nd = None, None
    if a.photo == "property":
        ph = np.load(a.place / "in_photo.npy", mmap_mode="r")
        rgbn = np.dstack([cv2.resize(np.ascontiguousarray(ph[..., i]), (n, n), interpolation=cv2.INTER_AREA) for i in range(4)])
        nd = cv2.resize(np.load(a.place / "in_ndsm.npy").astype(np.float32), (n, n), interpolation=cv2.INTER_AREA)
    else:
        if (a.dir / "rgbn.npy").exists():
            rgbn = np.load(a.dir / "rgbn.npy")
        if a.old and a.photo != "-" and (rgbn is None or a.photo != "naip"):
            rgbn = np.dstack([np.load(a.dir / "photo.npy"), rgbn[..., 3] if rgbn is not None else np.zeros((n, n), np.uint8)])
        if (a.dir / "ndsm.npy").exists():
            nd = np.load(a.dir / "ndsm.npy").astype(np.float32)
        elif (a.dir / "hag.npy").exists():
            nd = cv2.resize(np.load(a.dir / "hag.npy").astype(np.float32), (n, n), interpolation=cv2.INTER_LINEAR)
    if a.old:
        h, sx, sy = n / 2, 111_320.0 / KY, 111_132.0 / KY
        M = np.float32([[sx, 0, h - h * sx], [0, sy, h - h * sy]])

        def warp(x):
            return cv2.warpAffine(x, M, (n, n), flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP)

        fresh = a.photo == "naip" and (a.dir / "rgbn.npy").exists()
        rgbn = rgbn if rgbn is None or fresh else warp(rgbn)
        nd = warp(np.nan_to_num(nd)) if nd is not None and not (a.dir / "hag.npy").exists() else nd
    m = 8
    er, ec = np.nonzero(cv2.morphologyEx(solid, cv2.MORPH_GRADIENT, np.ones((3, 3), np.uint8))[m:-m, m:-m])
    er, ec = er[::3] + m, ec[::3] + m
    shifts = {}
    if rgbn is not None:
        g = cv2.cvtColor(np.ascontiguousarray(rgbn[..., :3]), cv2.COLOR_RGB2GRAY).astype(np.float32)
        mag = cv2.magnitude(cv2.Sobel(g, cv2.CV_32F, 1, 0), cv2.Sobel(g, cv2.CV_32F, 0, 1))
        dx, dy = best_shift(lambda dx, dy: float(mag[er + dy, ec + dx].mean()), m, 1.03)
        rgbn = np.roll(rgbn, (-dy, -dx), (0, 1))
        shifts["photo"] = (dx, dy)
    if nd is not None:
        nd = np.nan_to_num(nd, nan=0.0)
        high = nd > 2.5
        ir, ic = np.nonzero(solid[m:-m:3, m:-m:3])
        ir, ic = ir * 3 + m, ic * 3 + m
        dx, dy = best_shift(lambda dx, dy: float(high[ir + dy, ic + dx].mean()), m, 1.02)
        nd = np.roll(nd, (-dy, -dx), (0, 1))
        shifts["ndsm"] = (dx, dy)
    x = np.zeros((8, n, n), np.uint8)
    if rgbn is not None:
        x[:4] = np.moveaxis(rgbn, 2, 0)
        x[5] = 255
        x[6] = 255 if rgbn[..., 3].any() else 0
    if nd is not None:
        x[4] = np.clip(np.round(np.clip(nd, 0, None) * 10), 0, 255).astype(np.uint8)
        x[7] = 255
    return x, shifts


def one(a):
    warnings.filterwarnings("ignore")
    if ((a.dir / "y.npz").exists() or a.parcels == "nyc") and (a.dir / "x.npy").exists():
        return ""
    try:
        bld = buildings(a)
        solid = fill(a.size, [(g, 1) for g in bld]).astype(np.uint8)
        lots = a.parcels != "nyc"
        lot, void, off, bare = labels(a, bld, solid) if lots else (np.zeros((a.px, a.px), np.int32), np.zeros((a.px, a.px), bool), 0, 0)
        x, sh = images(a, solid)
        vec = np.fromfile(a.dir / "vec.bin", np.uint8).reshape(-1, a.px, a.px)
        np.save(a.dir / "x.npy", np.concatenate([x, vec]))
        if lots:
            np.savez_compressed(a.dir / "y.npz", lot=lot, void=void)
        return (f"{a.id:22s} lots {len(np.unique(lot)) - 1:6d} unmapped {bare} cover {(lot > 0).mean():.0%} void {void.mean():.1%} parcels {off} {sh} "
                f"photo {x[5].any()} nir {x[6].any()} ndsm {x[7].any()}")
    except Exception as e:
        return f"{a.id} FAILED {type(e).__name__}: {e}"


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--area")
    args = ap.parse_args()
    todo = [a for a in areas(None, args.area) if (a.dir / "vec.bin").exists()]
    with ProcessPoolExecutor(8) as ex:
        for msg in ex.map(one, todo):
            if msg:
                print(msg, flush=True)
