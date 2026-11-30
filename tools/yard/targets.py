import json
import pickle
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
sys.path.insert(0, str(Path(__file__).parents[1] / "lots"))
from data import N, RES, SIZE, sites
from ground import even_odd
from records import HEADS, homes

AREAS = ["street", "driveway", "parking", "walk", "patio", "deck", "steps", "pool", "house", "shed", "garage", "carport", "greenhouse", "lawn", "shrub", "canopy", "grassland", "bare", "water", "wetland", "island", "court", "trampoline", "hottub", "planter", "playset"]
LINES = ["fence", "hedge", "wall", "curb", "crosswalk"]
POINTS = ["tree", "pole", "light", "sign", "inlet", "manhole", "hydrant", "postbox", "solar"]
A = {c: 1 << i for i, c in enumerate(AREAS)}
A["outbuilding"] = A["shed"] | A["garage"] | A["carport"] | A["greenhouse"]
GREEN = A["lawn"] | A["shrub"] | A["canopy"] | A["grassland"] | A["bare"] | A["trampoline"] | A["planter"] | A["playset"]
SMALL_M2 = 45.0
LARGE_M2 = 80.0
AISLE_M2 = 350.0
TAGGED = {"shed": "shed", "garage": "garage", "garages": "garage", "carport": "carport", "greenhouse": "greenhouse"}
HOMES = ("house", "detached", "residential", "semidetached_house", "terrace", "apartments", "bungalow")
SHIFT = 4


def rings(g):
    for p in getattr(g, "geoms", [g]):
        if p.geom_type == "Polygon" and not p.is_empty:
            yield p


def px(c):
    c = np.asarray(c)[:, :2]
    return np.round(np.stack([c[:, 0] / RES - 0.5, (SIZE - c[:, 1]) / RES - 0.5], 1) * (1 << SHIFT)).astype(np.int32)


def paint(t, rows):
    for g, v in rows:
        for p in rings(g if g.is_valid else even_odd(g)):
            m = np.zeros_like(t, np.uint8) if len(p.interiors) else None
            if m is None:
                cv2.fillPoly(t, [px(p.exterior.coords)], int(v), shift=SHIFT)
            else:
                cv2.fillPoly(m, [px(p.exterior.coords)], 1, shift=SHIFT)
                cv2.fillPoly(m, [px(q.coords) for q in p.interiors], 0, shift=SHIFT)
                t[m > 0] = v


def draw(t, rows, width):
    for g in rows:
        for l in getattr(g, "geoms", [g]):
            if l.geom_type == "LineString":
                cv2.polylines(t, [px(l.coords)], False, 1, max(1, round(width / RES)), shift=SHIFT)


def dots(t, rows, r):
    for g in rows:
        for p in getattr(g, "geoms", [g]):
            if p.geom_type == "Point":
                cv2.circle(t, (round(p.x / RES), round((SIZE - p.y) / RES)), max(1, round(r / RES)), 1, -1)


def building(g):
    return A["outbuilding"] if g.area < SMALL_M2 else A["house"] if g.area > LARGE_M2 else A["house"] | A["outbuilding"]


def cape(z):
    t = np.full((N, N), GREEN, np.int32)
    pick = lambda k, f, **m: [(g, A[m[p[f]]]) for g, p in z.get(k, []) if p.get(f) in m]
    named = lambda k, f, m: [(g, A[m[p[f]]]) for g, p in z.get(k, []) if p.get(f) in m]
    paint(t, pick("veg", "VegetationType", Grassland="grassland", Canopy="canopy", Sand="bare"))
    paint(t, pick("land", "SURFTYPE", Lawn="lawn", Shrub="shrub"))
    paint(t, named("water", "WTRTYPE", {"Lake or Pond": "water", "Swamp or Marsh": "wetland", "Stream or River": "water", "Cranberry Bog": "wetland", "Sea or Ocean": "water", "Reservoir": "water"}))
    paint(t, [(g, A["street"]) for g, _ in z.get("road", [])])
    paint(t, named("street", "SURFUSE", {"Street": "street", "Bridge": "street", "Parking Lot": "parking", "Driveway": "driveway", "Walking Path": "walk", "Golf Cart Path": "walk", "Median / Island": "island"}))
    paint(t, [(g, A["walk"]) for g, _ in z.get("walk", [])])
    paint(t, named("poly", "AMENTYPE", {"Patio": "patio", "Deck": "deck", "Steps": "steps", "Pool (In Ground)": "pool", "Pool (Above Ground)": "pool"}))
    paint(t, [(g, building(g)) for g, _ in z.get("bld", [])])
    return t


def fairfax(z):
    t = np.full((N, N), GREEN | A["water"] | A["steps"] | A["outbuilding"] | A["court"], np.int32)
    sub = {"Paved Driveway": "driveway", "Unpaved Driveway": "driveway", "Paved Shared Drive": "driveway", "Unpaved Shared Drive": "driveway", "Paved Parking Lot": "parking", "Unpaved Parking Lot": "parking", "Paved Private Road": "street",
           "Deck": "deck", "Patio": "patio", "Pool": "pool", "Apron": "patio", "Pathway": "walk", "Basketball Court": "court", "Tennis Court": "court"}
    kind = {"Roadway or Bridge": "street", "Sidewalk": "walk", "Community Pool": "pool"}
    rows = [(g, A[sub.get(p.get("IMPERVIOUS_SUBTYPE")) or kind[p["IMPERVIOUS_TYPE"]]]) for g, p in z["imp"] if sub.get(p.get("IMPERVIOUS_SUBTYPE")) or p["IMPERVIOUS_TYPE"] in kind]
    paint(t, [r for r in rows if r[1] in (A["street"], A["parking"])])
    paint(t, [r for r in rows if r[1] not in (A["street"], A["parking"])])
    paint(t, [(g, building(g)) for g, p in z["imp"] if p["IMPERVIOUS_TYPE"] == "Building"])
    return t


def ct(z):
    t = np.full((N, N), GREEN | A["water"] | A["wetland"] | A["deck"] | A["steps"], np.int32)
    name = {"pavement": A["street"], "road": A["street"], "bridge": A["street"], "parking": A["parking"], "driveway": A["driveway"], "sidewalk": A["walk"], "swimming_pool": A["pool"], "paved_sport_ground": A["court"]}
    for k in ("pavement", "road", "bridge", "parking", "driveway", "sidewalk", "paved_sport_ground", "swimming_pool"):
        paint(t, [(g, A["patio"] | A["court"] | A["parking"] if k == "pavement" and g.area <= 900 else A["driveway"] | A["parking"] | A["street"] if k == "driveway" and g.area > AISLE_M2 else name[k]) for g, p in z["cover"] if p["CateTitle"] == k])
    paint(t, [(g, building(g)) for g, p in z["cover"] if p["CateTitle"] == "building"])
    return t


def king(z):
    t = np.zeros((N, N), np.int32)
    name = {"op_sp_dev": A["lawn"] | A["bare"] | A["grassland"] | A["shrub"], "forest": A["canopy"], "wild_grass": A["grassland"], "bareland": A["bare"], "shrub": A["shrub"], "planting_strip": A["shrub"] | A["lawn"], "pavement": A["street"],
            "compacted_surface": A["driveway"] | A["parking"] | A["bare"], "parking": A["parking"], "driveway": A["driveway"], "unpaved_driveway": A["driveway"], "sidewalk": A["walk"], "concrete_patio": A["patio"], "deck": A["deck"],
            "swimming_pool": A["pool"], "above_ground_swim": A["pool"], "sport_ground": A["court"], "water": A["water"]}
    for k, v in name.items():
        paint(t, [(g, v) for g, p in z["cover"] if p["Category"] == k])
    paint(t, [(g, building(g)) for g, p in z["cover"] if p["Category"] == "building"])
    return t


def marks(s, z):
    lines, points = np.zeros((len(LINES), N, N), np.uint8), np.zeros((len(POINTS), N, N), np.uint8)
    known = []
    if s.labels in ("cape", "easton"):
        f = "AMENTYPE" if s.labels == "cape" else "Type"
        for i, names in enumerate((("Fence",), ("Hedge", "Hedges"), ("Retaining Wall", "Stone Wall", "Wall (Other)"))):
            if s.labels == "cape" or i < 2:
                draw(lines[i], [g for g, p in z["line"] if p[f] in names], 0.6)
                known.append(LINES[i])
    if s.labels == "cape":
        draw(lines[3], [g for g, p in z.get("edge", []) if p["SURFUSE"] in ("Curb", "Curb Cut")], 0.4)
        draw(lines[4], [g for g, p in z.get("paint", []) if p["MARKTYPE"] == "Crosswalk"], 0.6)
        use = lambda *k: [g for g, p in z.get("pole", []) if p["POLEUSE"] in k]
        for i, (rows, r) in enumerate(((z.get("tree", []), 1.5), (use("Utility Pole w/o Light", "Utility Pole w/ Light"), 1.0), (use("Street Light"), 1.0), (use("Sign"), 0.8), (z.get("inlet", []), 0.8), (z.get("manhole", []), 0.8),
                                       (z.get("hydrant", []), 0.8), ([q for q in z.get("item", []) if q[1]["FURNTYPE"] == "Post Box"], 0.8))):
            dots(points[i], [q[0] if isinstance(q, tuple) else q for q in rows], r)
        t = np.zeros((N, N), np.int32)
        paint(t, [(g, 1) for g, p in z.get("site", []) if p["FCODE"] == "Solar Facility"])
        points[8] = t
        known += LINES[3:] + POINTS
    return lines, points, known


def one(s):
    try:
        z = pickle.load(open(s.dir / "labels.pkl", "rb"))
        t = {"cape": cape, "fairfax": fairfax, "ct": ct, "king": king}[s.labels](z) if s.labels not in ("easton", "osm") else np.zeros((N, N), np.int32)
        tagged = [(g, p["building"]) for g, p in z.get("osm", []) if not g.is_empty]
        if s.labels in ("easton", "osm"):
            paint(t, [(g, A["house"]) for g, b in tagged if b in HOMES])
        paint(t, [(g, A[TAGGED[b]]) for g, b in tagged if b in TAGGED])
        house, attr = np.zeros((N, N), np.int32), [[-1] * len(HEADS)]
        for g, v in homes(s, z, even_odd):
            paint(house, [(g, len(attr))])
            attr.append(v)
        l, p, known = marks(s, z)
        b = np.zeros((N, N), np.uint8)
        roads = np.zeros((N, N), np.uint8)
        if (s.dir / "overture.json").exists():
            from shapely.geometry import Polygon

            fp = [Polygon([s.to_local(q[1], q[0]) for q in o["ring"]]) for o in json.load(open(s.dir / "overture.json")) if len(o["ring"]) >= 3]
            paint(b, [(g, 1) for g in fp])
        if (s.dir / "osm.json").exists():
            from shapely.geometry import LineString

            for w in json.load(open(s.dir / "osm.json"))["elements"]:
                g = w.get("geometry") or []
                if (w.get("tags") or {}).get("highway") and len(g) > 1 and w["tags"]["highway"] not in ("footway", "path", "steps", "cycleway"):
                    draw(roads, [LineString([s.to_local(q["lon"], q["lat"]) for q in g])], 4.0)
        np.savez_compressed(s.dir / "y.npz", t=t, lines=np.packbits(l, axis=0), points=np.packbits(p[:8], axis=0), solar=p[8], building=b, road=roads, house=house.astype(np.uint16), attr=np.array(attr, np.int8), known=np.array(known))
        share = {c: f"{(t == v).mean():.1%}" for c, v in A.items() if (t == v).mean() > 0.0005}
        return f"{s.id} {share} marks {dict((k, int(l[i].sum())) for i, k in enumerate(LINES) if l[i].any())} {dict((k, int(p[i].sum())) for i, k in enumerate(POINTS) if p[i].any())}"
    except Exception as e:
        return f"{s.id} FAILED {type(e).__name__} {e}"


if __name__ == "__main__":
    todo = [s for s in sites(None, sys.argv[1] if len(sys.argv) > 1 else None) if (s.dir / "labels.pkl").exists()]
    with ProcessPoolExecutor(6) as ex:
        for m in ex.map(one, todo):
            print(m, flush=True)
