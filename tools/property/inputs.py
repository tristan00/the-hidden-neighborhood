"""The model input stack of a place, all on its 0.2 m grid (row 0 north), from the four input sources only:

  in_photo.npy   uint8 (PX, PX, 4)   R, G, B, NIR (NIR 0 and in_meta["nir"] False where there is none)
  in_ndsm.npy    float16 (PX, PX)    surface minus terrain, metres, clipped to [-2, 40]; NaN filled with 0
  in_vec.npy     uint8 (C, PX, PX)   VEC channels: Overture footprints, OSM buildings, road classes, paths, fences/walls,
                                     hedges, pools, trees, residential and green land use
  in_meta.json   which inputs exist

python tools/property/inputs.py [--place ID]
"""

import argparse
import json
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import PX, RES, SIZE, places, to_px  # noqa: E402

VEC = ["fp_overture", "osm_buildings", "major_roads", "minor_roads", "service_roads", "paths", "fences_walls", "hedges",
       "pools", "trees", "residential", "green"]
ROAD_W = {"motorway": 14, "trunk": 12, "primary": 12, "secondary": 10, "tertiary": 9, "residential": 7, "unclassified": 7,
          "living_street": 6, "service": 4, "footway": 2, "path": 2, "cycleway": 2, "pedestrian": 4, "steps": 2, "track": 3, "bridleway": 2}
MAJOR = {"motorway", "trunk", "primary", "secondary", "tertiary", "motorway_link", "trunk_link", "primary_link", "secondary_link"}
MINOR = {"residential", "unclassified", "living_street", "road"}
GREEN = {"grass", "meadow", "park", "garden", "forest", "wood", "scrub", "recreation_ground", "village_green", "allotments", "cemetery"}


def _pts(xy):
    c, r = to_px(np.asarray(xy)[:, 0], np.asarray(xy)[:, 1])
    return np.round(np.stack([c, r], 1) * 8).astype(np.int32)  # 3 fractional bits for cv2's shift


def fill(img, geoms, val=1):
    for g in geoms:
        if g.is_empty:
            continue
        for poly in getattr(g, "geoms", [g]):
            if poly.geom_type != "Polygon":
                continue
            rings = [_pts(poly.exterior.coords)] + [_pts(i.coords) for i in poly.interiors]
            cv2.fillPoly(img, [rings[0]], val, lineType=cv2.LINE_8, shift=3)
            for h in rings[1:]:
                cv2.fillPoly(img, [h], 0, lineType=cv2.LINE_8, shift=3)
    return img


def lines(img, geoms, val, width_m):
    t = max(1, int(round(width_m / RES)))
    for g in geoms:
        for ln in getattr(g, "geoms", [g]):
            if ln.geom_type == "Polygon":
                ln = ln.exterior
            if ln.geom_type not in ("LineString", "LinearRing"):
                continue
            cv2.polylines(img, [_pts(ln.coords)], False, val, thickness=t, lineType=cv2.LINE_8, shift=3)
    return img


def osm_geoms(p):
    """(tags, geometry) of every OSM way with geometry and every tagged node, in local metres."""
    from shapely.geometry import LineString, Point, Polygon

    els = json.load(open(p.dir / "osm.json", encoding="utf-8"))["elements"]
    out = []
    for el in els:
        tags = el.get("tags") or {}
        if not tags:
            continue
        if el["type"] == "node":
            out.append((tags, Point(*p.to_local(el["lon"], el["lat"]))))
        elif el["type"] == "way" and el.get("geometry"):
            xy = [p.to_local(q["lon"], q["lat"]) for q in el["geometry"]]
            closed = len(xy) >= 4 and xy[0] == xy[-1]
            lin = tags.get("highway") or tags.get("barrier")
            try:
                out.append((tags, Polygon(xy).buffer(0) if closed and not lin else LineString(xy)))
            except Exception:  # noqa: BLE001
                pass
        elif el["type"] == "relation" and tags.get("type") == "multipolygon" and el.get("members"):
            from shapely.ops import polygonize, unary_union

            ls = [LineString([p.to_local(q["lon"], q["lat"]) for q in m["geometry"]]) for m in el["members"]
                  if m.get("geometry") and m.get("role") == "outer" and len(m["geometry"]) >= 2]
            if ls:
                out.append((tags, unary_union(list(polygonize(unary_union(ls))))))
    return out


def _shift(a, r, c):
    """Move an image by (r, c) pixels (down, right), filling the uncovered edge with 0."""
    out = np.zeros_like(a)
    H, W = a.shape[:2]
    out[max(0, r):H + min(0, r), max(0, c):W + min(0, c)] = a[max(0, -r):H - max(0, r), max(0, -c):W - max(0, c)]
    return out


def build(p):
    import pickle

    meta = {}
    photo = np.load(p.dir / "photo.npy")
    nir_path = p.dir / "nir.npy"
    nir = np.load(nir_path) if nir_path.exists() else np.zeros(photo.shape[:2], np.uint8)
    meta["nir"] = nir_path.exists()
    np.save(p.dir / "in_photo.npy", np.concatenate([photo, nir[..., None]], 2))
    dsm, dtm = np.load(p.dir / "dsm.npy"), np.load(p.dir / "dtm.npy")
    nd = dsm - dtm
    meta["ndsm_valid"] = float(np.isfinite(nd).mean())
    nd = np.nan_to_num(np.clip(nd, -2, 40), nan=0.0)
    np.save(p.dir / "in_ndsm.npy", nd.astype(np.float16))

    ch = np.zeros((len(VEC), PX, PX), np.uint8)
    ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
    fill(ch[0], [g for g, _ in ov])
    for tags, g in osm_geoms(p):
        hw, bar = tags.get("highway"), tags.get("barrier")
        if tags.get("building") and g.geom_type.endswith("Polygon"):
            fill(ch[1], [g])
        elif hw and g.geom_type == "LineString":
            k = 2 if hw in MAJOR else 3 if hw in MINOR else 4 if hw == "service" else 5
            lines(ch[k], [g], 1, ROAD_W.get(hw, 5))
        elif bar in ("fence", "wall", "retaining_wall", "guard_rail", "handrail", "gate"):
            lines(ch[6], [g], 1, 0.4)
        elif bar == "hedge" or tags.get("natural") == "hedge":
            (fill(ch[7], [g]) if g.geom_type.endswith("Polygon") else lines(ch[7], [g], 1, 1.0))
        elif tags.get("leisure") == "swimming_pool" and g.geom_type.endswith("Polygon"):
            fill(ch[8], [g])
        elif tags.get("natural") == "tree" and g.geom_type == "Point":
            cv2.circle(ch[9], tuple(int(v) for v in to_px(g.x, g.y)), int(2 / RES), 1, -1)
        elif tags.get("natural") in ("wood", "tree_row") or tags.get("landuse") == "forest":
            (fill(ch[9], [g]) if g.geom_type.endswith("Polygon") else lines(ch[9], [g], 1, 4))
        if g.geom_type.endswith("Polygon"):
            if tags.get("landuse") == "residential":
                fill(ch[10], [g])
            if tags.get("landuse") in GREEN or tags.get("leisure") in GREEN or tags.get("natural") in GREEN:
                fill(ch[11], [g])
    np.save(p.dir / "in_vec.npy", ch)
    # Line the photo and the elevation up with the footprints (the vector sources and every target are in their
    # frame); Needham's photo sits 3 m east of them.
    from align import measure

    sh = measure(p)
    for name, f in (("photo", "in_photo.npy"), ("ndsm", "in_ndsm.npy")):
        dx, dy = sh[name]
        c, r = int(round(dx / RES)), int(round(-dy / RES))
        if c or r:
            a = np.load(p.dir / f)
            np.save(p.dir / f, _shift(a, r, c))
        meta[f"shift_{name}_m"] = [float(dx), float(dy)]
    meta["vec"] = {n: round(float(ch[i].mean()), 4) for i, n in enumerate(VEC)}
    json.dump(meta, open(p.dir / "in_meta.json", "w"), indent=1)
    return meta


def main():
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        print(p.id, build(p), flush=True)


if __name__ == "__main__":
    main()
