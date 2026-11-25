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


def lot_edges(lots, nd, veg, cloud=None):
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
                    if cloud is not None:
                        # The point cloud, searching +-1.6 m for the barrier (parcel lines are often off the fence):
                        # finds 65-73 % of source-mapped barriers, the nDSM rule 11-31 %.
                        bf = barrier_near(part, cloud, veg)
                        kind = barrier_kind(bf)
                        h = round(bf["peak_h"], 1) if kind != "none" else None
                        sh = (round(bf["peak_share"], 2), round(bf["peak_narrow"], 2)) if bf else (0.0, 0.0)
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


# ---------------------------------------------------------------------------------------------------- point clouds
# The raw cloud sees what the surface model loses: a board fence is hit along its top and, by oblique beams, on its
# sides, so a line of points 0.6-2.5 m high sits on the lot line with ground on both sides.
ON, OFF = 0.3, (0.6, 1.6)
CF = ["struct_share", "on_h50", "on_h90", "on_per_m", "on_multi", "on_hstd", "broad_share", "density", "veg_on", "veg_off",
      "grad_on", "fs_dsm", "hs_dsm"]


def cloud_feats(line, cl, nd, veg, gray):
    """Features of one lot-line segment from the cloud (clouds.Cloud), the nDSM rule and the photo."""
    a, b = np.asarray(line.coords[0]), np.asarray(line.coords[-1])
    L = float(np.hypot(*(b - a)))
    if L < 0.5:
        return None
    u = (b - a) / L
    v = np.array([-u[1], u[0]])
    x0, y0 = np.minimum(a, b) - OFF[1]
    x1, y1 = np.maximum(a, b) + OFF[1]
    xy, h, c, rn, nr = cl.window(x0, y0, x1, y1)
    d = xy - a
    t, s = d @ u, d @ v
    k = (t >= 0) & (t <= L) & (np.abs(s) <= OFF[1])
    t, s, h, nr = t[k], s[k], h[k], nr[k]
    on = np.abs(s) <= ON
    offm = (np.abs(s) > OFF[0])
    nb = max(1, int(L / 0.5))
    bi = np.minimum((t / L * nb).astype(int), nb - 1)
    onmax = np.zeros(nb)
    np.maximum.at(onmax, bi[on & (h < 4)], h[on & (h < 4)])
    offl, offr = np.zeros(nb), np.zeros(nb)
    for arr, m in ((offl, offm & (s < 0)), (offr, offm & (s > 0))):
        np.maximum.at(arr, bi[m & (h < 6)], h[m & (h < 6)])
    struct = (onmax >= 0.6) & (onmax <= 3.0) & (onmax - np.minimum(offl, offr) > 0.4)
    broad = (offl > 0.6) & (offr > 0.6)
    oh = h[on & (h >= 0.4) & (h <= 3.0)]
    f = {"struct_share": float(struct.mean()), "on_h50": float(np.median(oh)) if len(oh) else 0.0,
         "on_h90": float(np.percentile(oh, 90)) if len(oh) else 0.0, "on_per_m": len(oh) / L,
         "on_multi": float(np.mean(nr[on & (h >= 0.4) & (h <= 3.0)] > 1)) if len(oh) else 0.0,
         "on_hstd": float(oh.std()) if len(oh) > 2 else 0.0, "broad_share": float(broad.mean()),
         "density": len(h) / (L * 2 * OFF[1])}
    # Photo along and beside the line: vegetation, and the across-line brightness step (fence shadows, wall tops).
    n = max(2, int(L / 0.4))
    ts = np.linspace(0.2, max(0.21, L - 0.2), n)
    P = a[None] + ts[:, None] * u[None]
    offs = np.array([-1.2, -0.6, -0.2, 0.0, 0.2, 0.6, 1.2])
    X, Y = P[:, 0:1] + v[0] * offs[None], P[:, 1:2] + v[1] * offs[None]
    V = _sample(veg, X, Y).astype(np.float32)
    G = _sample(gray, X, Y).astype(np.float32)
    f["veg_on"] = float(V[:, 2:5].mean())
    f["veg_off"] = float(np.r_[V[:, :2].ravel(), V[:, 5:].ravel()].mean())
    f["grad_on"] = float(np.abs(G[:, 4] - G[:, 2]).mean() - 0.5 * (np.abs(G[:, 1] - G[:, 0]).mean() + np.abs(G[:, 6] - G[:, 5]).mean()))
    _, _, (fs, hs) = classify_line(line, nd, veg)
    f["fs_dsm"], f["hs_dsm"] = fs, hs
    return f


def barrier_near(line, cl, veg, reach=1.6, step=0.25):
    """The best barrier candidate within +-reach of a lot-line segment (parcel lines are often 0.5-1.5 m off the real
    fence): for each lateral offset (step m wide strips), the share of 0.5 m bins along the segment whose highest
    point stands 0.6-3 m above ground. The peak strip must stand out from the strips 1 m beside it (a barrier is
    narrow; a shed, car or tree is broad). Returns a dict (peak share, offset, narrowness, height, multi-return share,
    vegetation) or None."""
    a, b = np.asarray(line.coords[0]), np.asarray(line.coords[-1])
    L = float(np.hypot(*(b - a)))
    if L < 1.0:
        return None
    u = (b - a) / L
    v = np.array([-u[1], u[0]])
    lo, hi = np.minimum(a, b) - reach - 1.2, np.maximum(a, b) + reach + 1.2
    xy, h, c, rn, nr = cl.window(lo[0], lo[1], hi[0], hi[1])
    d = xy - a
    t, s = d @ u, d @ v
    W = reach + 1.0
    k = (t >= 0) & (t <= L) & (np.abs(s) <= W) & (h < 6)
    t, s, h, nr = t[k], s[k], h[k], nr[k]
    nb = max(2, int(L / 0.5))
    ns = int(2 * W / step) + 1
    bi = np.minimum((t / L * nb).astype(int), nb - 1)
    si = np.clip(((s + W) / step).astype(int), 0, ns - 1)
    mx = np.zeros((ns, nb))
    np.maximum.at(mx, (si, bi), h)
    up = (mx >= 0.6) & (mx <= 3.0)
    share = up.mean(1)
    offs = -W + (np.arange(ns) + 0.5) * step
    inner = np.abs(offs) <= reach
    j = int(np.argmax(np.where(inner, share, -1)))
    side = [q for q in (j - int(1.0 / step), j + int(1.0 / step)) if 0 <= q < ns]
    narrow = share[j] - min(share[q] for q in side) if side else 0.0
    sel = (si == j) & (h >= 0.4) & (h <= 3.0)
    hh = mx[j][up[j]]
    vv = _sample(veg, (a[0] + u[0] * np.linspace(0, L, 8) + v[0] * offs[j]), (a[1] + u[1] * np.linspace(0, L, 8) + v[1] * offs[j]))
    return {"peak_share": float(share[j]), "peak_off": float(offs[j]), "peak_narrow": float(narrow),
            "peak_h": float(np.median(hh)) if len(hh) else 0.0, "peak_multi": float(np.mean(nr[sel] > 1)) if sel.any() else 0.0,
            "peak_veg": float(np.mean(vv)), "peak_pts": float(sel.sum() / L)}


def barrier_kind(f, min_share=0.5, min_narrow=0.25):
    """fence_or_wall, hedge or none from barrier_near's dict (thresholds from the spot-check sheet)."""
    if f is None or f["peak_share"] < min_share or f["peak_narrow"] < min_narrow:
        return "none"
    # Multi-returns do not tell them apart (mesh fences scatter like hedges: Hiltrup source fences 0.87); vegetation
    # along the line does, where the photo is leaf-on (Houten source hedges 1.0 vs fences 0.38).
    return "hedge" if f["peak_veg"] >= 0.75 else "fence_or_wall"
