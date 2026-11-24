"""What stands on each lot line: fence or wall, hedge, or nothing, from the elevation and the photo along the line.

Every lot edge is cut into segments of about 4 m. Along a segment, at every 0.4 m, a profile across the line (+-1.5 m)
is read from the nDSM and the vegetation index:
  ridge     the highest point within 0.6 m of the line, above the profile's low ends: 0.6-3 m counts
  narrow    that ridge is under 1 m wide at half its height (a fence or wall, not a shed or a car)
  green     vegetation at the ridge
Per segment: share of samples with a narrow, not-green ridge (fence/wall), with a green ridge (hedge); the kind is the
larger if it reaches MIN_SHARE, its height the median ridge height. Sources (OSM barriers, AV walls, BGT) are matched
afterwards in fuse.py and win where they exist.

Lidar resolution limits this: 0.5 m surface models catch most walls and hedges and only part of board fences (a 2 cm
board is hit by few lidar points); NRW's 1 m DOM catches fewer still.
"""

import numpy as np
from scipy import ndimage as ndi
from shapely.geometry import LineString

from common import PX, RES, SIZE

SEG = 4.0
MIN_SHARE = 0.45


def _sample(a, x, y):
    c = np.clip(np.round(x / RES - 0.5).astype(int), 0, PX - 1)
    r = np.clip(np.round((SIZE - y) / RES - 0.5).astype(int), 0, PX - 1)
    return a[r, c]


def classify_line(line, nd, veg):
    """(kind, height, shares) for one segment; kind in fence_or_wall, hedge, none."""
    L = line.length
    n = max(2, int(L / 0.4))
    ts = np.linspace(0.2, L - 0.2, n) if L > 0.4 else np.array([L / 2])
    pts = np.array([line.interpolate(t).coords[0] for t in ts])
    if len(pts) < 2:
        return "none", None, (0.0, 0.0)
    d = np.gradient(pts, axis=0)
    d /= np.linalg.norm(d, axis=1, keepdims=True) + 1e-9
    nrm = np.stack([-d[:, 1], d[:, 0]], 1)
    offs = np.arange(-1.5, 1.51, RES)
    X = pts[:, 0:1] + nrm[:, 0:1] * offs[None]
    Y = pts[:, 1:2] + nrm[:, 1:2] * offs[None]
    H = _sample(nd, X, Y).astype(np.float32)
    V = _sample(veg, X, Y)
    mid = np.abs(offs) <= 0.6
    ground = np.minimum(np.median(H[:, :3], 1), np.median(H[:, -3:], 1))
    hm = H[:, mid]
    k = hm.argmax(1)
    top = hm[np.arange(len(hm)), k]
    rel = top - ground
    ridge = (rel >= 0.6) & (rel <= 3.0)
    half = ground[:, None] + rel[:, None] / 2
    width = (H > half).sum(1) * RES
    narrow = width <= 1.0
    green = V[:, mid][np.arange(len(hm)), k]
    fence = ridge & narrow & ~green
    hedge = ridge & green & (width >= 0.4)
    fs, hs = float(fence.mean()), float(hedge.mean())
    if max(fs, hs) < MIN_SHARE:
        return "none", None, (fs, hs)
    kind = "fence_or_wall" if fs >= hs else "hedge"
    sel = fence if kind == "fence_or_wall" else hedge
    return kind, round(float(np.median(rel[sel])), 1), (fs, hs)


def lot_edges(lots, nd, veg):
    """Per lot index, its edges: [{"line", "kind", "height_m", "shares", "neighbour"}], each shared edge once per side."""
    from shapely.strtree import STRtree

    geoms = [l if l.geom_type == "Polygon" else max(l.geoms, key=lambda q: q.area) for l in lots]
    tree = STRtree(geoms)
    out = []
    cache = {}
    for i, g in enumerate(geoms):
        ring = np.asarray(g.exterior.coords)
        edges = []
        for a, b in zip(ring[:-1], ring[1:]):
            seg = LineString([a, b])
            L = seg.length
            if L < 0.5:
                continue
            k = max(1, int(round(L / SEG)))
            for j in range(k):
                part = LineString([seg.interpolate(j / k, normalized=True).coords[0], seg.interpolate((j + 1) / k, normalized=True).coords[0]])
                key = tuple(np.round(sorted([part.coords[0], part.coords[1]]), 1).ravel())
                if key in cache:
                    kind, h, sh = cache[key]
                else:
                    kind, h, sh = classify_line(part, nd, veg)
                    cache[key] = (kind, h, sh)
                mid = part.interpolate(0.5, normalized=True)
                nb = None
                for q in tree.query(mid.buffer(0.3)):
                    if q != i and geoms[q].distance(mid) < 0.3:
                        nb = int(q)
                        break
                edges.append({"line": part, "kind": kind, "height_m": h, "shares": sh, "neighbour": nb})
        out.append(edges)
    return out
