"""What the area describer gets right on novel places, attribute by attribute, against truth it never read.

The describer (crates/area_describer) writes a stored description, an `area::Area`, for any square. This scores that
description directly, with no game map in between, on the five novel places (common.EVAL), against the registers it
does not read:

  attribute          truth (read by neither)                                   places
  roof shape         swissBUILDINGS3D faces, NRW LoD2 codes, 3D BAG flat/sloped CH, DE, NL
  storeys            GWR                                                       CH
  ridge height       LoD2 / swissBUILDINGS3D / 3D BAG heights                  CH, DE, NL
  yard surface       C-CAP 2016, AV land cover, CoSIA, BGT (per pixel, 0.2 m)  US, CH, FR, NL
  pools              CoSIA pool class                                          FR
  lot-line barriers  BGT fences, walls, hedges; AV walls (recall only)         NL, CH
  carports           BGT "overkapping"                                         NL
  public trees       BGT tree points (recall only)                             NL
Beside it, as a reference, the Python property pipeline (`fuse.py --withhold`, models standing in for the withheld
registers). Scored inside the central 700 m. Yard objects no source maps get counts and a blind spot-check sheet.

python tools/property/compare.py score         DATA/compare/results.json (describes the places first where needed)
python tools/property/compare.py sheet --cls trampoline
"""

import argparse
import json
import math
import pickle
import sys
from collections import Counter, defaultdict
from pathlib import Path

import cv2
import numpy as np
from shapely.geometry import LineString, Point, Polygon, box
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, EVAL, PX, RES, SIZE, places  # noqa: E402

OUT = DATA / "compare"
AREAS = DATA.parent / "areas"
DESCRIBER = Path(__file__).resolve().parents[2] / "target" / "release" / "area_describer.exe"
R_EARTH = 6371008.8
MG_SIZE = 800.0
HALF = 350.0  # scored square: the central 700 m
ROI = box(SIZE / 2 - HALF, SIZE / 2 - HALF, SIZE / 2 + HALF, SIZE / 2 + HALF)
KIND = {"hot_tub": "HotTub", "raised_bed": "RaisedBed", "garden_bed": "GardenBed", "play_set": "PlaySet"}


def to_local(p, size=MG_SIZE):
    """Area metres (from its square's SW corner, equirectangular about the centre) -> property metres."""
    def f(xy):
        a = np.asarray(xy, float).reshape(-1, 2)
        lon = p.lon + np.degrees((a[:, 0] - size / 2) / (R_EARTH * math.cos(math.radians(p.lat))))
        lat = p.lat + np.degrees((a[:, 1] - size / 2) / R_EARTH)
        x, y = p.to_local(lon, lat)
        return np.stack([x, y], 1)
    return f


def poly(pts):
    if len(pts) < 3:
        return None
    g = Polygon(pts).buffer(0)
    return None if g.is_empty else g


def describe(p):
    """The place's stored description (800 m at its centre), made by the describer where there is none."""
    import subprocess

    f = AREAS / f"{p.id}_800.json"
    if not f.exists():
        AREAS.mkdir(parents=True, exist_ok=True)
        subprocess.run([str(DESCRIBER), f"{p.lat:.5f}", f"{p.lon:.5f}", "800", str(f)], check=True)
    return json.load(open(f, encoding="utf-8"))


def load(p):
    """Truth, the property working file, and the description in the shape the scorers read (place metres)."""
    tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
    work = json.load(open(DATA / "out" / f"{p.id}.json", encoding="utf-8"))
    a = describe(p)
    T = to_local(p, float(a["place"]["size_m"]))
    camel = lambda k: KIND.get(k, k.capitalize())  # noqa: E731
    mg = {"buildings": [], "yard_objects": [], "fences": [], "areas": [], "roads": [], "trees": [], "hedge_pts": []}
    def add_building(b):
        mg["buildings"].append({"g": poly(T(b["footprint"])), "roof": b["roof"]["shape"], "storeys": b["storeys"], "storey_count": b["storeys"],
                                "ridge_m": b["ridge_m"], "eave_m": b["eaves_m"]})
    def add_barrier(line, h=None):
        mg["fences"].append({"g": LineString(T(line)) if len(line) >= 2 else None, "source": "Lidar"})
    def add_tree(t):
        mg["trees"].append({"g": Point(T(t["position"])[0]), "source": "Lidar" if t["height_m"] else "Aerial"})
    for pr in a["properties"]:
        for b in pr["buildings"]:
            add_building(b)
        mg["areas"].append({"kind": "Yard", "g": poly(T(pr["lot"]["boundary"]))})
        for f in pr["yard"]["features"]:
            mg["yard_objects"].append({"kind": camel(f["kind"]), "g": poly(T(f["outline"])) if len(f["outline"]) >= 3 else None, "source": "Aerial"})
        for bar in pr["yard"]["barriers"]:
            add_barrier(bar["line"])
        for sd in pr["lot"]["sides"]:
            if sd["barrier"]:
                add_barrier(sd["line"])
        for t in pr["yard"]["trees"]:
            add_tree(t)
    for b in a["buildings"]:
        add_building(b)
    for bar in a["barriers"]:
        add_barrier(bar["line"])
    for t in a["trees"]:
        add_tree(t)
    for g in a["ground"]:
        mg["areas"].append({"kind": {"garden": "Yard"}.get(g["kind"], g["kind"].capitalize()), "g": poly(T(g["outline"]))})
    for s in a["streets"]:
        mg["roads"].append({"g": LineString(T(s["line"])) if len(s["line"]) >= 2 else None, "width": s["width_m"]})
    return tr, work, mg


def best_match(g, cands, tree):
    best, ba = None, 0.0
    for j in tree.query(g):
        c = cands[j]
        a = c.intersection(g).area
        if a > ba:
            best, ba = j, a
    return best if best is not None and ba >= 0.5 * min(g.area, cands[best].area) else None


# ------------------------------------------------------------------------------------------------------- buildings
def buildings(p, tr, work, mg, res):
    reg = [(g.buffer(0), a) for g, a in tr["buildings"] if not g.is_empty and g.area >= 20 and ROI.contains(g.representative_point())]
    pb = [b for pr in work["properties"] for b in pr["buildings"]] + work["unassigned"]["buildings"]
    pg = [Polygon(b["footprint"][0]).buffer(0) for b in pb]
    pt = STRtree(pg)
    mb = [b for b in mg["buildings"] if b["g"] is not None]
    mgg = [b["g"] for b in mb]
    mt = STRtree(mgg)
    roof = defaultdict(Counter)
    storeys = defaultdict(list)
    ridge = defaultdict(list)
    found = Counter()
    for g, a in reg:
        i, j = best_match(g, pg, pt), best_match(g, mgg, mt)
        found["truth"] += 1
        found["property"] += i is not None
        found["describer"] += j is not None
        if i is None or j is None:
            continue
        P, M = pb[i], mb[j]
        r = a.get("roof")
        if r in ("flat", "shed", "gable", "hip", "half_hip", "mansard", "pyramid", "complex", "sloped"):
            mr = M["roof"] or "unknown"
            for name, v in (("property", P["roof"]["type"]), ("describer", mr)):
                roof[name]["n"] += 1
                roof[name]["flat_vs_sloped"] += int((v == "flat") == (r == "flat"))
                roof[name]["recall_" + r] += int(v == r or (r == "sloped" and v != "flat"))
                if r != "sloped":
                    roof[name]["n_typed"] += 1
                    roof[name]["exact"] += int(v == r)
                    four = lambda q: q if q in ("flat", "shed", "gable", "hip") else "other"  # noqa: E731
                    roof[name]["exact_4"] += int(four(v) == four(r))
            roof["truth_classes"][r] += 1
        if a.get("floors") and a.get("floors_src") == "gwr" and M["storeys"] is not None:
            storeys["truth"].append(float(a["floors"]))
            storeys["property"].append(float(P["floors"]["value"]))
            storeys["describer"].append(float(M["storeys"] or M["storey_count"]))
        # Ridge: swissBUILDINGS3D top and NRW LoD2 measuredHeight are ridge heights; 3D BAG's is the 70th percentile
        # of the roof (h_70p), so in NL both are scored on eaves + 0.7 (ridge - eaves). BD TOPO (FR) is left out:
        # the describer reads it.
        if a.get("height") and p.kind in ("uster_ch", "hiltrup_de", "houten_nl"):
            f70 = 0.7 if p.kind == "houten_nl" else 1.0
            pe, pr_ = P["height_m"]["eave"], P["height_m"]["ridge"]
            me, mr_ = M["eave_m"], M["ridge_m"]
            if None in (pe, pr_, me, mr_):
                continue
            ridge["truth"].append(float(a["height"]))
            ridge["property"].append(float(pe + f70 * (pr_ - pe)))
            ridge["describer"].append(float(me + f70 * (mr_ - me)))
    out = {"matched_footprints": dict(found)}
    if roof["property"]["n"]:
        out["roof"] = {k: {kk: (round(vv / v["n_typed"], 3) if kk in ("exact", "exact_4") and v.get("n_typed") else round(vv / v["n"], 3) if kk == "flat_vs_sloped" else vv)
                           for kk, vv in v.items()} for k, v in roof.items() if k != "truth_classes"}
        for k in ("property", "describer"):
            for kk in [q for q in out["roof"][k] if q.startswith("recall_")]:
                out["roof"][k][kk] = round(roof[k][kk] / roof["truth_classes"][kk[7:]], 3)
        out["roof"]["truth_classes"] = dict(roof["truth_classes"])
    if storeys["truth"]:
        t = np.array(storeys["truth"])
        out["storeys"] = {k: {"n": len(t), "exact": round(float(np.mean(np.round(np.array(v)) == t)), 3),
                              "within_1": round(float(np.mean(np.abs(np.array(v) - t) <= 1)), 3), "mae": round(float(np.mean(np.abs(np.array(v) - t))), 2)}
                          for k, v in storeys.items() if k != "truth"}
    if ridge["truth"]:
        t = np.array(ridge["truth"])
        out["ridge_height"] = {k: {"n": len(t), "mae_m": round(float(np.mean(np.abs(np.array(v) - t))), 2),
                                   "bias_m": round(float(np.mean(np.array(v) - t)), 2)} for k, v in ridge.items() if k != "truth"}
    res.update(out)


# ------------------------------------------------------------------------------------------------------- surfaces
def mg_surface(p, mg):
    """The description as ground surface on the 0.2 m grid (a lot is lawn but for its features): 0 paved, 1 pervious,
    2 water, 255 nothing said / building."""
    from inputs import fill, lines

    s = np.full((PX, PX), 255, np.uint8)
    for kinds, v in ((("Yard", "Park", "Field"), 1), (("Paved",), 0), (("Water",), 2)):
        fill(s, [a["g"] for a in mg["areas"] if a["kind"] in kinds and a["g"] is not None], v)
    for w in mg["roads"]:
        if w["g"] is not None:
            lines(s, [w["g"]], 0, w["width"])
    for kinds, v in ((("Driveway", "Patio"), 0), (("GardenBed", "RaisedBed", "Shrub"), 1), (("Pool", "HotTub"), 2)):
        fill(s, [y["g"] for y in mg["yard_objects"] if y["kind"] in kinds and y["g"] is not None], v)
    b = np.zeros((PX, PX), np.uint8)
    fill(b, [x["g"] for x in mg["buildings"] if x["g"] is not None], 1)
    s[b > 0] = 255
    return s


def surfaces(p, tr, work, mg, res):
    from inputs import fill

    if p.kind == "hiltrup_de":  # NRW truth is OSM paving only, no pervious: it would reward saying "paved"
        return
    t = np.load(p.dir / "tg_surf.npy")
    cov = np.load(p.dir / "cover.npy")
    prop = np.full((PX, PX), 255, np.uint8)
    prop[(cov == 0) | (cov == 1) | (cov == 2)] = 1  # ground under a crown counts as pervious, as a lawn does
    prop[cov == 3] = 2
    prop[cov == 4] = 0
    prop[cov == 5] = 3
    m = mg_surface(p, mg)
    lots = np.zeros((PX, PX), np.uint8)
    fill(lots, [g for g, a in tr["lots"] if not g.is_empty and g.area < 5000], 1)
    roi = np.zeros((PX, PX), bool)
    a0, a1 = int((SIZE / 2 - HALF) / RES), int((SIZE / 2 + HALF) / RES)
    roi[a0:a1, a0:a1] = True
    k = roi & (lots > 0) & (t != 255) & (t != 3)
    out = {"pixels": int(k.sum())}
    for name, pr in (("property", prop), ("describer", m)):
        said = k & (pr != 255)
        d = {"says_something": round(float(said.sum() / max(1, k.sum())), 3),
             "accuracy_where_said": round(float((pr[said] == t[said]).mean()), 3) if said.any() else None,
             "accuracy_all (silence = wrong)": round(float((pr[k] == t[k]).mean()), 3)}
        for i, c in enumerate(("paved", "pervious", "water")):
            a_, b_ = (t == i) & k, (pr == i) & k
            u = (a_ | b_).sum()
            d[f"iou_{c}"] = round(float((a_ & b_).sum() / u), 3) if u else None
        out[name] = d
    res["yard_surface"] = out


# ------------------------------------------------------------------------------------------------------- pools
def pools(p, tr, work, mg, res):
    f = p.dir / "cosia_pools.npy"
    if not f.exists():
        return
    from export import polys_from_labels
    from scipy import ndimage as ndi

    lab, _ = ndi.label(cv2.morphologyEx(np.load(f), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8)))
    truth = [g for g in polys_from_labels(lab, RES, int(4 / RES ** 2), 0.2).values() if ROI.contains(g.representative_point())]
    pp = [Polygon(o["polygon"][0]) for pr in work["properties"] for o in pr["yard"]["objects"] if o["type"] in ("pool", "hot_tub") and "polygon" in o]
    mp = [y["g"] for y in mg["yard_objects"] if y["kind"] in ("Pool", "HotTub") and y["g"] is not None]
    out = {"truth": len(truth)}
    tt = STRtree(truth) if truth else None
    for name, P in (("property", pp), ("describer", mp)):
        P = [g for g in P if ROI.contains(g.representative_point())]
        hit = [g for g in P if tt is not None and any(truth[j].intersects(g) for j in tt.query(g))]
        pt_ = STRtree(P) if P else None
        found = sum(1 for g in truth if pt_ is not None and any(P[j].intersects(g) for j in pt_.query(g)))
        out[name] = {"predicted": len(P), "precision": round(len(hit) / len(P), 3) if P else None, "recall": round(found / max(1, len(truth)), 3)}
    res["pools"] = out


# ------------------------------------------------------------------------------------------------------- barriers
def barriers(p, tr, work, mg, res):
    reg = pickle.load(open(p.dir / "reg_yard.pkl", "rb")) if (p.dir / "reg_yard.pkl").exists() else []
    if p.kind == "houten_nl":
        truth = [g for g, a in reg if a["src"] in ("bgt:scheiding_lijn",) and a["kind"] in ("hek", "muur")]
        truth += [g for g, a in reg if a["src"] == "bgt:vegetatieobject_lijn"]
        # Walls mapped as thin polygons (Zeist has no fence or hedge lines): their outline, both faces within reach
        truth += [g for g, a in reg if a["src"] == "bgt:scheiding_vlak" and a["kind"] == "muur" and g.geom_type == "Polygon" and g.area < 60]
    elif p.kind == "uster_ch":
        truth = [g for g, a in reg if a["kind"] == "Mauer" and a["src"] in ("av:SOLI", "av:SOSF")]
    else:
        return
    lines_ = []
    for g in truth:
        g = g.exterior if g.geom_type == "Polygon" else g
        g = g.intersection(ROI)
        if not g.is_empty and g.length > 0:
            lines_.append(g)
    total = sum(g.length for g in lines_)
    if total < 50:
        res["barriers"] = {"truth_m": round(total, 1), "note": "too little truth"}
        return
    pl = [LineString(e["line"]) for pr in work["properties"] for e in pr["lot"]["edges"] if e["kind"] != "none"]
    pl += [LineString(o["line"]) for pr in work["properties"] for o in pr["yard"]["objects"] if o["type"] in ("fence", "wall", "hedge") and "line" in o]
    ml = [f["g"] for f in mg["fences"] if f["g"] is not None]
    ml += [q.buffer(1.0) for q in mg["hedge_pts"]]
    out = {"truth_m": round(total, 1)}
    every = [LineString(e["line"]) for pr in work["properties"] for e in pr["lot"]["edges"]]  # baseline: a barrier on every lot line
    for name, P in (("property", pl), ("describer", ml), ("every_lot_line", every)):
        P = [g for g in P if g.intersects(ROI)]
        if not P:
            out[name] = {"recall": 0.0, "predicted_m": 0.0}
            continue
        U = STRtree(P)
        cov = 0.0
        for g in lines_:
            near = [P[j].buffer(1.5) for j in U.query(g.buffer(1.5))]
            if near:
                from shapely.ops import unary_union

                cov += g.intersection(unary_union(near)).length
        out[name] = {"recall": round(cov / total, 3), "predicted_m": round(sum(g.intersection(ROI).length for g in P if g.geom_type != "Polygon"), 1)}
    res["barriers"] = out


# ------------------------------------------------------------------------------------------------------- carports, objects
def carports(p, tr, work, mg, res):
    if p.kind != "houten_nl":
        return
    reg = pickle.load(open(p.dir / "reg_yard.pkl", "rb"))
    truth = [g for g, a in reg if a["kind"] == "overkapping" and ROI.contains(g.representative_point())]
    pc = [Polygon(b["footprint"][0]) for pr in work["properties"] for b in pr["buildings"] if b["role"] == "carport"]
    pc += [Polygon(o["polygon"][0]) for pr in work["properties"] for o in pr["yard"]["objects"] if o["type"] == "carport" and "polygon" in o]
    pc = [g.buffer(0) for g in pc if ROI.contains(g.representative_point())]
    tt = STRtree(truth) if truth else None
    hit = sum(1 for g in pc if tt is not None and any(truth[j].intersects(g) for j in tt.query(g)))
    pt_ = STRtree(pc) if pc else None
    found = sum(1 for g in truth if pt_ is not None and any(pc[j].intersects(g) for j in pt_.query(g)))
    res["carports"] = {"truth": len(truth), "property": {"predicted": len(pc), "precision": round(hit / len(pc), 3) if pc else None, "recall": round(found / max(1, len(truth)), 3)},
                       "describer": {"predicted": 0, "note": "the describer has no carport kind (OSM carports become garages)"}}


def trees(p, tr, work, mg, res):
    """BGT tree points (NL; mostly public trees, so recall only): a tree is found when a claimed trunk is within 3 m."""
    if p.kind != "houten_nl":
        return
    reg = pickle.load(open(p.dir / "reg_yard.pkl", "rb"))
    truth = [g.centroid for g, a in reg if a["src"] == "bgt:vegetatieobject_punt" and ROI.contains(g.centroid)]
    pt = [Point(o["point"]) for pr in work["properties"] for o in pr["yard"]["objects"] if o["type"] == "tree" and "point" in o]
    pt += [Point(o["point"]) for o in work["unassigned"].get("objects", []) if o["type"] == "tree" and "point" in o]
    mt = [t["g"] for t in mg["trees"]]
    out = {"truth": len(truth)}
    for name, P in (("property", pt), ("describer", mt)):
        P = [g for g in P if ROI.buffer(5).contains(g)]
        U = STRtree(P) if P else None
        found = sum(1 for g in truth if U is not None and len(U.query(g.buffer(3.0), predicate="intersects")))
        out[name] = {"claimed": len(P), "recall": round(found / max(1, len(truth)), 3)}
    res["trees_public"] = out


def objects(p, tr, work, mg, res):
    """Counts per 100 lots in the scored square (no truth): what each one claims."""
    P = Counter(o["type"] for pr in work["properties"] for o in pr["yard"]["objects"]
                if ROI.contains(Point(o["point"]) if "point" in o else (Polygon(o["polygon"][0]).representative_point() if "polygon" in o else LineString(o["line"]).interpolate(0.5, normalized=True))))
    M = Counter(y["kind"] for y in mg["yard_objects"] if y["g"] is not None and ROI.contains(y["g"].representative_point()))
    nlots = sum(1 for pr in work["properties"] if pr["buildings"] and ROI.contains(Polygon(pr["lot"]["polygon"][0]).representative_point()))
    pairs = [("pool", "Pool"), ("hot_tub", "HotTub"), ("trampoline", "Trampoline"), ("play_set", "PlaySet"), ("raised_bed", "RaisedBed"),
             ("greenhouse", "Greenhouse"), ("deck", "Deck"), ("patio", "Patio"), ("driveway", "Driveway"), ("car", "Car"), ("tree", None)]
    res["objects_per_100_lots"] = {"lots": nlots, **{a: {"property": round(100 * P[a] / max(1, nlots), 1),
                                                          "describer": round(100 * (M[b] if b else sum(1 for t in mg["trees"] if ROI.contains(t["g"]))) / max(1, nlots), 1)}
                                                      for a, b in pairs}}


def score():
    OUT.mkdir(parents=True, exist_ok=True)
    allr = {}
    for p in places(",".join(EVAL)):
        if not (DATA / "out" / f"{p.id}.json").exists():
            print(p.id, "missing outputs")
            continue
        tr, work, mg = load(p)
        res = {"kind": p.kind}
        for f in (buildings, surfaces, pools, barriers, carports, trees, objects):
            try:
                f(p, tr, work, mg, res)
            except Exception as e:  # noqa: BLE001
                res[f.__name__ + "_error"] = repr(e)[:200]
        allr[p.id] = res
        print(p.id, json.dumps(res, indent=1), flush=True)
    json.dump(allr, open(OUT / "results.json", "w"), indent=1)


PAIRS = {"trampoline": "Trampoline", "deck": "Deck", "raised_bed": "RaisedBed", "play_set": "PlaySet", "patio": "Patio",
         "hot_tub": "HotTub", "greenhouse": "Greenhouse", "driveway": "Driveway"}


def sheet(cls, n=12, seed=0):
    """Blind spot check of one yard-object class: up to n claims from each system across the novel places, shuffled,
    each a 16 m crop of the photo with the claimed outline; DATA/compare/sheet_<cls>.jpg and a key (which system).
    Fill in DATA/compare/judged_<cls>.json as {"<number>": 1 or 0} and `score` adds the precision."""
    import random

    from label import photo_crop

    rng = random.Random(seed)
    claims = []
    for p in places(",".join(EVAL)):
        if not (DATA / "out" / f"{p.id}.json").exists():
            continue
        tr, work, mg = load(p)
        P = [Polygon(o["polygon"][0]) for pr in work["properties"] for o in pr["yard"]["objects"] if o["type"] == cls and "polygon" in o]
        M = [y["g"] for y in mg["yard_objects"] if y["kind"] == PAIRS[cls] and y["g"] is not None and y["source"] != "Generated"]
        claims += [("property", p, g) for g in P if ROI.contains(g.representative_point())]
        claims += [("describer", p, g) for g in M if ROI.contains(g.representative_point())]
    pick = []
    for name in ("property", "describer"):
        c = [x for x in claims if x[0] == name]
        pick += rng.sample(c, min(n, len(c)))
    rng.shuffle(pick)
    tile, cols = 220, 6
    rows = max(1, (len(pick) + cols - 1) // cols)
    img = np.full((rows * (tile + 4), cols * (tile + 4), 3), 255, np.uint8)
    key = {}
    for i, (name, p, g) in enumerate(pick):
        sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
        c = g.centroid
        h = max(8.0, 0.8 * max(g.bounds[2] - g.bounds[0], g.bounds[3] - g.bounds[1]))
        crop = np.array(photo_crop(p, c.x - h - sdx, c.y - h - sdy, c.x + h - sdx, c.y + h - sdy, 0.1))
        crop = cv2.resize(crop, (tile, tile), interpolation=cv2.INTER_AREA)
        k = tile / (2 * h)
        ring_ = np.array([[(x - (c.x - h)) * k, ((c.y + h) - y) * k] for x, y in np.asarray(g.exterior.coords)], np.int32)
        cv2.polylines(crop, [ring_], True, (255, 0, 255), 1, cv2.LINE_AA)
        r_, c_ = divmod(i, cols)
        img[r_ * (tile + 4):r_ * (tile + 4) + tile, c_ * (tile + 4):c_ * (tile + 4) + tile] = crop
        for col, th in (((0, 0, 0), 3), ((255, 255, 0), 1)):
            cv2.putText(img, str(i), (c_ * (tile + 4) + 4, r_ * (tile + 4) + 18), cv2.FONT_HERSHEY_SIMPLEX, 0.6, col, th, cv2.LINE_AA)
        key[i] = {"system": name, "place": p.id, "centre": [round(c.x, 1), round(c.y, 1)]}
    OUT.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(OUT / f"sheet_{cls}.jpg"), cv2.cvtColor(img, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])
    json.dump(key, open(OUT / f"key_{cls}.json", "w"), indent=1)
    print(OUT / f"sheet_{cls}.jpg", Counter(k_["system"] for k_ in key.values()), "claims in all:", Counter(x[0] for x in claims))


def judged():
    """Precision per system from the judged sheets."""
    out = {}
    for f in OUT.glob("judged_*.json"):
        cls = f.stem.split("_", 1)[1]
        key = json.load(open(OUT / f"key_{cls}.json"))
        j = json.load(open(f))
        c = defaultdict(lambda: [0, 0])
        for i, ok in j.items():
            c[key[i]["system"]][0] += int(ok)
            c[key[i]["system"]][1] += 1
        out[cls] = {k: f"{a}/{b} = {a / b:.0%}" for k, (a, b) in c.items()}
    return out


if __name__ == "__main__":
    import warnings

    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["score", "sheet", "judged"])
    ap.add_argument("--cls")
    a = ap.parse_args()
    if a.step == "score":
        score()
    elif a.step == "sheet":
        sheet(a.cls)
    else:
        print(json.dumps(judged(), indent=1))
