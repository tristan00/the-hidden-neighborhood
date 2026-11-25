"""The property objects: one clean JSON per place (SCHEMA.md), written from fuse.py's intermediate.

fuse.py's output (DATA/out/<place>.json) is the working file: every value with where it came from (`src`, `conf`),
for scoring and debugging. This file is the product. It describes each property as a thing (a lot with its boundary,
its main buildings and outbuildings, a yard with its surfaces and features) and says nothing about how any value
was found.

python tools/property/final.py [--place ID]      writes DATA/properties/<place>.json
"""

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, places  # noqa: E402

OUT = DATA / "properties"
SCHEMA = "urban_life.property/1.0"
OUTBUILDING = {"garage", "carport", "shed", "outbuilding"}
BARRIER = {"fence": "fence", "wall": "wall", "hedge": "hedge", "fence_or_wall": "fence_or_wall"}


def use_of(pid, raw):
    """Register use strings and codes -> one small vocabulary."""
    if not raw:
        return None
    u = str(raw).lower()
    if pid == "hiltrup_de" and "_" in u:
        fam, code = u.split("_", 1)
        c = int(code) if code.isdigit() else 0
        if fam == "31001":
            return "residential" if 1000 <= c < 1200 else "mixed" if 1200 <= c < 2000 else "parking" if 2460 <= c <= 2465 else \
                "commercial" if 2000 <= c < 2700 else "agricultural" if 2700 <= c < 3000 else "public"
        return None
    for keys, v in ((("single family", "single-family"), "single_family"), (("two-family", "two family"), "two_family"),
                    (("three-family", "condominium", "apartment", "collective"), "multi_family"),
                    (("sidentiel", "residential"), "residential"), (("mixed",), "mixed"),
                    (("commerc", "retail", "office", "hotel"), "commercial"), (("industri",), "industrial"),
                    (("school", "culture", "hospital", "religi", "sportif", "public"), "public"), (("farm", "agric"), "agricultural"),
                    (("garage",), "parking"), (("annexe", "shed", "shelter"), "accessory")):
        if any(k in u for k in keys):
            return v
    return None


def r1(v):
    return None if v is None else round(float(v), 1)


def ring_of(poly):
    return [[round(x, 2), round(y, 2)] for x, y in poly[0]]


def building(b, pid):
    out = {"id": b["id"].rsplit("/", 1)[1], "footprint": ring_of(b["footprint"]), "area_m2": r1(b["area_m2"]),
           "height_m": {"eaves": r1(b["height_m"]["eave"]), "ridge": r1(b["height_m"]["ridge"])},
           "storeys": b["floors"]["value"],
           "roof": {"shape": b["roof"]["type"], "pitch_deg": b["roof"].get("pitch_deg"),
                    "ridge_bearing_deg": b["roof"].get("ridge_azimuth_deg")}}
    if b["floors"].get("attic"):
        out["attic"] = True
    if b.get("year_built"):
        out["year_built"] = b["year_built"]["value"]
    use = use_of(pid, (b.get("use") or {}).get("value"))
    if use:
        out["use"] = use
    return out


def boundary(edges, road_tree, roads):
    """Lot edges (4 m pieces in ring order) -> runs that share what is on them and who is on the other side."""
    from shapely.geometry import LineString, Point

    runs = []
    for e in edges:
        nb = e["neighbour"]
        mid = Point(np.mean(e["line"], 0))
        if nb is not None:
            faces = "neighbour"
        else:
            near = [roads[j] for j in road_tree.query(mid.buffer(15))] if road_tree is not None else []
            faces = "street" if any(g.distance(mid) < 15 for g in near) else "open"
        bar = BARRIER.get(e["kind"])
        key = (faces, nb, bar)
        if runs and runs[-1]["key"] == key and np.allclose(runs[-1]["line"][-1], e["line"][0], atol=0.05):
            runs[-1]["line"] += e["line"][1:]
            if e["height_m"] is not None:
                runs[-1]["h"].append(e["height_m"])
        else:
            runs.append({"key": key, "line": [list(map(float, q)) for q in e["line"]], "h": [e["height_m"]] if e["height_m"] is not None else []})
    out = []
    for r in runs:
        faces, nb, bar = r["key"]
        line = [[round(x, 2), round(y, 2)] for x, y in r["line"]]
        seg = {"faces": faces, "length_m": r1(LineString(line).length), "line": line,
               "barrier": None if bar is None else {"type": bar, "height_m": r1(np.median(r["h"])) if r["h"] else None}}
        if nb is not None:
            seg["neighbour"] = nb
        out.append(seg)
    return out


def yard(y):
    area = y["area_m2"]
    cv = y["cover"]
    surf = {"lawn": cv["lawn"], "planting": cv["planted"], "tree_cover": cv["tree_canopy"], "paving": cv["paved"],
            "water": cv["water"], "bare": cv["bare"]}
    objs = y["objects"]

    def polys(t):
        return [{"outline": ring_of(o["polygon"]), "area_m2": r1(o["area_m2"])} for o in objs if o["type"] == t and "polygon" in o]

    drive = polys("driveway")
    out = {
        "area_m2": r1(area),
        "surface_m2": {k: r1(v * area) for k, v in surf.items()},
        "driveway": {"area_m2": r1(sum(d["area_m2"] for d in drive)), "parts": [d["outline"] for d in drive]} if drive else None,
        "patios": polys("patio"),
        "decks": polys("deck"),
        "pools": polys("pool"),
        "hot_tubs": polys("hot_tub"),
        "play": {"trampolines": polys("trampoline"), "play_sets": polys("play_set")},
        "garden": {"raised_beds": polys("raised_bed"), "greenhouses": polys("greenhouse")},
        "carports": polys("carport"),
        "inner_barriers": [{"type": o["type"], "line": [[round(x, 2), round(y_, 2)] for x, y_ in o["line"]], "length_m": r1(o["length_m"])}
                           for o in objs if o["type"] in ("fence", "wall", "hedge") and "line" in o],
        "trees": [{"position": [round(o["point"][0], 2), round(o["point"][1], 2)], "height_m": o.get("height_m"), "crown_m": o.get("crown_m")}
                  for o in objs if o["type"] == "tree" and "point" in o],
        "parked_cars": sum(1 for o in objs if o["type"] == "car"),
    }
    return out


def export(p):
    from shapely.geometry import Polygon
    from shapely.strtree import STRtree

    from inputs import osm_geoms

    doc = json.load(open(DATA / "out" / f"{p.id}.json", encoding="utf-8"))
    roads = [g for t, g in osm_geoms(p) if t.get("highway") and t.get("highway") not in ("footway", "path", "cycleway", "steps") and g.geom_type == "LineString"]
    rt = STRtree(roads) if roads else None
    props = []
    for pr in doc["properties"]:
        lot = pr["lot"]
        bs = pr["buildings"]
        main = [building(b, p.kind) for b in bs if b["role"] == "main"]
        outb = []
        for b in bs:
            if b["role"] in OUTBUILDING:
                o = building(b, p.kind)
                o["kind"] = "other" if b["role"] == "outbuilding" else b["role"]
                outb.append(o)
        sides = boundary(lot.get("edges", []), rt, roads)
        props.append({
            "id": pr["id"].split("/", 1)[1],
            "lot": {"boundary": ring_of(lot["polygon"]), "area_m2": r1(lot["area_m2"]),
                    "street_frontage_m": r1(sum(s["length_m"] for s in sides if s["faces"] == "street")),
                    "edge_of_map": lot["clipped"], "sides": [{k: (v.split("/", 1)[1] if k == "neighbour" else v) for k, v in s.items()} for s in sides]},
            "buildings": {"main": main, "outbuildings": outb},
            "yard": yard(pr["yard"]),
        })
    place = doc["place"]
    out = {"schema": SCHEMA,
           "place": {"id": p.id, "origin": {"lat": place["origin"][0], "lon": place["origin"][1]}, "size_m": place["size_m"],
                     "units": "metres east (x) and north (y) of origin; areas m2; angles degrees clockwise from north", "made": place["made"]},
           "properties": props}
    OUT.mkdir(parents=True, exist_ok=True)
    json.dump(out, open(OUT / f"{p.id}.json", "w", encoding="utf-8"), separators=(",", ":"), ensure_ascii=False)
    print(p.id, len(props), "properties", f"{(OUT / f'{p.id}.json').stat().st_size / 1e6:.0f} MB")


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        export(p)
