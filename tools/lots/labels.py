"""Parcels to lot labels, and the vector sources to input rasters, per area.

Labels (DATA/areas/<id>/labels.npz):
  cls     uint8 (PX, PX): 0 not a lot, 1 inside a lot, 2 lot boundary (the 2 px either side of a line between two lots,
          or between a lot and not-a-lot), 255 ignore (stacked parcels: condo units drawn over each other)
  lot     int32 (PX, PX): lot number, 0 where no lot
  shift   (dx, dy) metres applied to the parcels to register them on the building footprints

What counts as a lot: a parcel of 60-5000 m2 that is not road-shaped (compactness 4*pi*A/P^2 >= 0.12). Bigger
parcels (fields, parks, estates, school grounds) and road parcels are "not a lot". In NSW only standard lots
(class subtype 1) can be lots; road, easement and other parcels are not.

Inputs (DATA/areas/<id>/in_<source>.npy, uint8 (C, PX, PX)):
  footprints  1 channel: every Overture building (OSM, Microsoft, Google, Esri)
  osm         9 channels from OSM (through Overture's OSM-derived themes): OSM buildings, major roads, minor roads,
              service roads, foot and cycle paths, fences and walls, hedges, residential land use, grass/garden/park
The photo (photo.npy) and elevation (ndsm.npy) come from fetch.py as they are.

python tools/lots/labels.py [--area ID]
"""

import argparse
import math
import pickle
import sys
import time
import warnings
from concurrent.futures import ProcessPoolExecutor

import cv2
import numpy as np

from common import PX, RES, SIZE, areas

MIN_LOT, MAX_LOT, MIN_COMPACT = 60.0, 5000.0, 0.12


def _rings(g):
    """Exterior rings of a (multi)polygon, as int32 pixel arrays (cv2 shift=2 subpixel)."""
    polys = g.geoms if g.geom_type == "MultiPolygon" else [g] if g.geom_type == "Polygon" else []
    out = []
    for p in polys:
        xy = np.asarray(p.exterior.coords)
        px = np.stack([xy[:, 0] / RES, (SIZE - xy[:, 1]) / RES], 1)
        out.append(np.round(px * 4).astype(np.int32))
    return out


def _fill(shape, geoms_values, dtype=np.int32):
    r = np.zeros(shape, dtype)
    for g, v in geoms_values:
        rings = _rings(g)
        if rings:
            cv2.fillPoly(r, rings, int(v), lineType=cv2.LINE_8, shift=2)
    return r


def _lines(r, geoms, value, width_m):
    t = max(1, int(round(width_m / RES)))
    for g in geoms:
        parts = g.geoms if hasattr(g, "geoms") else [g]
        for p in parts:
            if p.geom_type == "Polygon":
                p = p.exterior
            if p.geom_type not in ("LineString", "LinearRing"):
                continue
            xy = np.asarray(p.coords)
            px = np.round(np.stack([xy[:, 0] / RES, (SIZE - xy[:, 1]) / RES], 1) * 4).astype(np.int32)
            cv2.polylines(r, [px], False, value, thickness=t, lineType=cv2.LINE_8, shift=2)
    return r


def is_lot(region, g, attrs):
    if region == "au" and str(attrs.get("classsubtype")) != "1":
        return False
    a, p = g.area, g.length
    return MIN_LOT <= a <= MAX_LOT and p > 0 and 4 * math.pi * a / (p * p) >= MIN_COMPACT


def register(parcels, buildings):
    """Shift (dx, dy) pixels putting the fewest parcel-line pixels inside buildings, searched over +-3 m."""
    lines = _lines(np.zeros((PX, PX), np.uint8), [g for g, _ in parcels], 1, RES)
    inside = _lines(_fill((PX, PX), [(g, 1) for g in buildings], np.uint8), buildings, 0, 1.5)  # shared walls are not inside
    m = 6
    L = lines[m:-m, m:-m].astype(bool)
    base = None
    best = (None, 0, 0)
    for dy in range(-m, m + 1):
        for dx in range(-m, m + 1):
            B = inside[m + dy:PX - m + dy, m + dx:PX - m + dx].astype(bool)
            c = np.count_nonzero(L & B)
            if dx == 0 and dy == 0:
                base = c
            if best[0] is None or c < best[0]:
                best = (c, dx, dy)
    c, dx, dy = best
    if base and c > 0.9 * base:  # not clearly better than leaving them be
        return 0, 0, base, c
    return dx, dy, base, c


def _shift_search(score, m):
    best = None
    for dy in range(-m, m + 1):
        for dx in range(-m, m + 1):
            v = score(dx, dy)
            if best is None or v > best[0]:
                best = (v, dx, dy)
    return best


def register_rasters(a, buildings):
    """Shift the photo and the elevation onto the footprints (the frame the labels are registered to): the photo by
    where its brightness edges best meet the footprint outlines, the elevation by where it is above 2.5 m inside the
    footprints. Searched over +-4 m. Writes photo_r.npy and ndsm_r.npy; returns the shifts in metres."""
    fp = _fill((PX, PX), [(g, 1) for g in buildings], np.uint8)
    edge = cv2.morphologyEx(fp, cv2.MORPH_GRADIENT, np.ones((3, 3), np.uint8)) > 0
    m = 8
    er, ec = np.nonzero(edge[m:-m, m:-m])
    er, ec = er + m, ec + m
    out = {}
    ph = np.load(a.dir / "photo.npy")
    g = cv2.cvtColor(ph, cv2.COLOR_RGB2GRAY).astype(np.float32)
    mag = cv2.magnitude(cv2.Sobel(g, cv2.CV_32F, 1, 0, ksize=3), cv2.Sobel(g, cv2.CV_32F, 0, 1, ksize=3))
    v0 = mag[er, ec].mean()
    v, dx, dy = _shift_search(lambda dx, dy: mag[er + dy, ec + dx].mean(), m)
    if v < 1.03 * v0:
        dx = dy = 0
    np.save(a.dir / "photo_r.npy", np.roll(ph, (-dy, -dx), (0, 1)))
    out["photo_shift_m"] = (-dx * RES, dy * RES)
    if (a.dir / "ndsm.npy").exists():
        nd = np.load(a.dir / "ndsm.npy").astype(np.float32)
        high = np.nan_to_num(nd, nan=0.0) > 2.5
        ir, ic = np.nonzero(fp[m:-m:3, m:-m:3])
        ir, ic = ir * 3 + m, ic * 3 + m
        v0 = high[ir, ic].mean()
        v, dx, dy = _shift_search(lambda dx, dy: high[ir + dy, ic + dx].mean(), m)
        if v < 1.02 * v0:
            dx = dy = 0
        np.save(a.dir / "ndsm_r.npy", np.roll(nd, (-dy, -dx), (0, 1)).astype(np.float16))
        out["ndsm_shift_m"] = (-dx * RES, dy * RES)
    return out


def build_labels(a):
    warnings.filterwarnings("ignore")
    parcels = pickle.load(open(a.dir / "parcels.pkl", "rb"))
    vec = pickle.load(open(a.dir / "vectors.pkl", "rb"))
    parcels = [(g, at) for g, at in parcels if g.geom_type in ("Polygon", "MultiPolygon") and g.area > 1]
    buildings = [g for g, *_ in vec["buildings"] if g.geom_type in ("Polygon", "MultiPolygon")]
    # Lines and fills share one transform, so a shift found here is a real offset of the parcel layer.
    dx, dy, base, after = register(parcels, buildings)
    # Rasterise: largest first, so a parcel nested in another wins; a second pass smallest first finds stacked ones.
    order = sorted(range(len(parcels)), key=lambda i: -parcels[i][0].area)
    gs = [parcels[i][0] for i in order]
    lot_flag = np.array([is_lot(a.region, parcels[i][0], parcels[i][1]) for i in order], bool)
    area = np.array([g.area for g in gs])
    A = _fill((PX, PX), [(g, k + 1) for k, g in enumerate(gs)])
    B = _fill((PX, PX), [(gs[k], k + 1) for k in reversed(range(len(gs)))])
    if dx or dy:
        A = np.roll(A, (dy, dx), (0, 1))
        B = np.roll(B, (dy, dx), (0, 1))
    flag = np.concatenate([[False], lot_flag])
    ar = np.concatenate([[0.0], area])
    stacked = (A != B) & (A > 0) & (B > 0) & flag[A] & flag[B] & (np.maximum(ar[A], ar[B]) < 3 * np.minimum(ar[A], ar[B]))
    # Neighbours both claim the pixels on their shared line; only a real overlap (wider than a line) is stacked.
    stacked = cv2.morphologyEx(stacked.astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8)).astype(bool)
    lot = np.where(flag[A], A, 0).astype(np.int32)
    cls = (lot > 0).astype(np.uint8)
    # Boundary: a pixel whose right or lower neighbour is in another lot (or lot vs not-lot); both sides marked.
    edge = np.zeros_like(cls, bool)
    for ax in (0, 1):
        d = np.diff(lot, axis=ax) != 0
        if ax == 0:
            edge[:-1] |= d
            edge[1:] |= d
        else:
            edge[:, :-1] |= d
            edge[:, 1:] |= d
    cls[edge] = 2
    cls[stacked] = 255
    np.savez_compressed(a.dir / "labels.npz", cls=cls, lot=lot, shift=np.array([dx * RES, -dy * RES]))
    n_lots = len(np.unique(lot)) - 1
    rs = register_rasters(a, buildings)
    return (f"{rs} {len(parcels)} parcels, {n_lots} lots, lot px {np.mean(cls == 1) + np.mean(cls == 2):.0%}, ignore {np.mean(cls == 255):.1%}, "
            f"shift ({dx * RES:+.1f}, {-dy * RES:+.1f}) m, lines in buildings {base}->{after}")


OSM_CH = ["osm_buildings", "major_roads", "minor_roads", "service_roads", "paths", "fences_walls", "hedges", "residential", "green"]
ROAD_W = {"motorway": 14, "trunk": 12, "primary": 12, "secondary": 10, "tertiary": 9, "residential": 7, "unclassified": 7,
          "living_street": 6, "service": 4, "footway": 2, "path": 2, "cycleway": 2, "pedestrian": 4, "steps": 2, "track": 3, "bridleway": 2}
MAJOR = {"motorway", "trunk", "primary", "secondary", "tertiary"}
MINOR = {"residential", "unclassified", "living_street", "unknown"}
SERVICE = {"service", "track", "pedestrian"}
PATHS = {"footway", "path", "cycleway", "steps", "bridleway"}
GREEN = {"grass", "garden", "park", "flowerbed", "meadow", "village_green", "recreation_ground", "playground", "allotments"}


def build_inputs(a):
    warnings.filterwarnings("ignore")
    vec = pickle.load(open(a.dir / "vectors.pkl", "rb"))
    polys = lambda rows: [r[0] for r in rows if r[0].geom_type in ("Polygon", "MultiPolygon")]
    fp = _fill((PX, PX), [(g, 1) for g in polys(vec["buildings"])], np.uint8)
    np.save(a.dir / "in_footprints.npy", fp[None])
    osm_b = [r for r in vec["buildings"] if r[1] == "OpenStreetMap"]
    ch = np.zeros((len(OSM_CH), PX, PX), np.uint8)
    ch[0] = _fill((PX, PX), [(g, 1) for g in polys(osm_b)], np.uint8)
    for g, sub, klass in vec["segments"]:
        if sub != "road":
            continue
        k = 1 if klass in MAJOR else 2 if klass in MINOR else 3 if klass in SERVICE else 4 if klass in PATHS else None
        if k is not None:
            _lines(ch[k], [g], 1, ROAD_W.get(klass, 6))
    for g, klass in vec["barriers"]:
        if klass in ("fence", "wall", "retaining_wall", "city_wall", "guard_rail", "handrail"):
            _lines(ch[5], [g], 1, 1.0)
        elif klass == "hedge":
            if g.geom_type in ("Polygon", "MultiPolygon"):
                ch[6] |= _fill((PX, PX), [(g, 1)], np.uint8)
            else:
                _lines(ch[6], [g], 1, 1.5)
    ch[7] = _fill((PX, PX), [(g, 1) for g, sub, klass in vec["land_use"] if klass == "residential" and g.geom_type in ("Polygon", "MultiPolygon")], np.uint8)
    ch[8] = _fill((PX, PX), [(g, 1) for g, sub, klass in vec["land_use"] if (klass in GREEN or sub in ("park", "recreation")) and g.geom_type in ("Polygon", "MultiPolygon")], np.uint8)
    np.save(a.dir / "in_osm.npy", ch)
    return "inputs: footprints {:.0%}; osm ".format(fp.mean()) + ", ".join(f"{n} {ch[i].mean():.1%}" for i, n in enumerate(OSM_CH))


def one(a):
    t = time.time()
    try:
        msg = build_labels(a) + " | " + build_inputs(a)
    except Exception as e:  # noqa: BLE001
        msg = f"FAILED {type(e).__name__}: {e}"
    return f"{time.time() - t:5.0f}s {a.id:28s} {msg}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--area")
    args = ap.parse_args()
    todo = [a for a in areas() if args.area is None or a.id == args.area or a.region == args.area]
    todo = [a for a in todo if (a.dir / "parcels.pkl").exists() and (a.dir / "vectors.pkl").exists()]
    with ProcessPoolExecutor(min(8, len(todo) or 1)) as ex:
        for msg in ex.map(one, todo):
            print(msg, flush=True)


if __name__ == "__main__":
    sys.path.insert(0, str(__import__("pathlib").Path(__file__).parent))
    main()
