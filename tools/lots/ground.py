import argparse
import io
import json
import pickle
import sys
import time
import warnings
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from shapely.affinity import affine_transform
from shapely.geometry import shape
from shapely.ops import transform

sys.path.insert(0, str(Path(__file__).parent))
import guard
from common import KY, RES, areas, get
from labels import fill, polys

CLASSES = ["carriageway", "parking", "sidewalk", "cycleway", "other_paved", "green", "water", "bare"]
ROOFS = ["flat", "gable", "hip", "shed", "complex"]
NAMES = CLASSES + ROOFS + ["driveway"]
C = {c: 1 << i for i, c in enumerate(NAMES)}
ANY_ROOF = sum(C[r] for r in ROOFS)
SHAPE = {"flat": "flat", "gabled": "gable", "saltbox": "gable", "hipped": "hip", "half_hipped": "hip", "pyramidal": "hip", "skillion": "shed", "gambrel": "complex", "mansard": "complex",
         "gable": "gable", "hip": "hip", "shed": "shed", "half_hip": "hip", "pyramid": "hip", "complex": "complex"}
REGISTER = ["flat", "shed", "gable", "hip", "half_hip", "mansard", "pyramid", "complex"]
ROADWAY = C["carriageway"] | C["parking"] | C["cycleway"]
PAVED = ROADWAY | C["sidewalk"] | C["other_paved"] | C["driveway"]
BGT = "https://api.pdok.nl/lv/bgt/ogc/v1"
WEGDEEL = {"rijbaan lokale weg": C["carriageway"], "rijbaan regionale weg": C["carriageway"], "rijbaan autoweg": C["carriageway"], "rijbaan autosnelweg": C["carriageway"],
           "woonerf": C["carriageway"], "parkeervlak": C["parking"], "voetpad": C["sidewalk"], "voetpad op trap": C["sidewalk"], "voetgangersgebied": C["sidewalk"] | C["other_paved"],
           "fietspad": C["cycleway"], "inrit": C["other_paved"] | C["sidewalk"], "ov-baan": C["carriageway"], "overweg": C["carriageway"]}
TERREIN = {"open verharding": C["other_paved"], "gesloten verharding": C["other_paved"], "half verhard": C["other_paved"] | C["bare"], "onverhard": C["bare"] | C["green"], "zand": C["bare"],
           "groenvoorziening": C["green"], "grasland overig": C["green"], "grasland agrarisch": C["green"], "bouwland": C["green"], "struiken": C["green"]}
AV = {"Strasse_Weg": C["carriageway"] | C["cycleway"] | C["sidewalk"], "Trottoir": C["sidewalk"], "Verkehrsinsel": C["green"] | C["other_paved"] | C["sidewalk"], "Bahn": 255, "uebrige_befestigte": C["other_paved"],
      "Wasserbecken": C["water"], "Gartenanlage": C["green"], "uebrige_humusierte": C["green"], "Acker_Wiese_Weide": C["green"], "Reben": C["green"],
      "uebrige_Intensivkultur": C["green"], "Gewaesser_fliessendes": C["water"], "Gewaesser_stehendes": C["water"], "Geroell_Sand": C["bare"], "uebrige_vegetationslose": C["bare"]}
SURF = {0: PAVED, 1: C["green"], 2: C["water"], 3: C["bare"]}
COSIA = {(166, 170, 183): PAVED, (152, 119, 82): C["green"], (140, 215, 106): C["green"], (222, 207, 85): C["green"], (208, 163, 73): C["green"], (176, 130, 144): C["green"] | C["bare"],
         (181, 195, 53): C["green"], (187, 176, 150): C["bare"], (98, 208, 255): C["water"], (51, 117, 161): C["water"]}
DC = "https://maps2.dcgis.dc.gov/dcgis/rest/services/DCGIS_DATA/Planimetrics_2023/MapServer"
CT = "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Impervious_Surface_Land_Connecticut_2023/FeatureServer/1"
NYC = "https://services6.arcgis.com/yG5s3afENB5iO9fj/ArcGIS/rest/services"
ARC = {"dc": {"roads": (DC + "/10", "DESCRIPTION"), "walks": (DC + "/11", "DESCRIPTION"), "water": (DC + "/14", "DESCRIPTION")}, "us_ct": {"cover": (CT, "CateTitle")},
       "nyc": {"roadbed": (NYC + "/Roadbed_2022/FeatureServer/20", "OBJECTID"), "sidewalk": (NYC + "/Sidewalk_2022/FeatureServer/22", "OBJECTID")}}
CCAP = "https://gis.eea.mass.gov/imgsvr/rest/services/Hosted/Massachusetts_C_CAP_Land_Cover_High_Res_2016/ImageServer/exportImage"
CCAP_MAP = {2: PAVED, 5: C["green"], 6: C["green"], 7: C["green"], 8: C["green"], 20: C["bare"], 21: C["water"]}
COVER = {"driveway": C["driveway"], "parking": C["parking"], "paved_sport_ground": C["other_paved"], "pavement": C["other_paved"], "road": C["carriageway"], "bridge": C["carriageway"],
         "sidewalk": C["sidewalk"], "swimming_pool": C["water"], "unpaved_sportsground": C["green"] | C["bare"]}


def ogc(a, coll):
    s, w, n, e = a.bbox()
    url, q, out, seen = f"{BGT}/collections/{coll}/items", {"bbox": f"{w:.7f},{s:.7f},{e:.7f},{n:.7f}", "limit": 1000, "f": "json"}, [], set()
    while url:
        j = json.loads(get(url, q, check=json.loads))
        for f in j["features"]:
            if f["id"] in seen or not f.get("geometry"):
                continue
            seen.add(f["id"])
            p = f["properties"]
            out.append((transform(lambda x, y, z=None: a.to_local(x, y), shape(f["geometry"])), p.get("functie") or p.get("fysiek_voorkomen") or p.get("type") or "", p.get("fysiek_voorkomen") or ""))
        nxt = [k["href"] for k in j.get("links", []) if k.get("rel") == "next"]
        url, q = (nxt[0], None) if nxt else (None, None)
    return out


def fetch(a):
    f = a.dir / "ground.pkl"
    if f.exists() or a.photo == "property" or a.id in ("nl_almere_buiten", "nl_zwolle_stadshagen"):
        return "have"
    rows = {}
    if a.parcels == "nl":
        rows = {c: ogc(a, c) for c in ("wegdeel", "ondersteunendwegdeel", "onbegroeidterreindeel", "begroeidterreindeel", "waterdeel")}
    elif a.parcels == "ch":
        rows["lcsf"] = []
        for _, _, (s, w, n, e) in a.chunks():
            off = 0
            while True:
                fs = json.loads(get("https://wfs.geodienste.ch/av_0/deu", {"SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": "LCSF", "SRSNAME": "EPSG:4326",
                                    "BBOX": f"{s:.6f},{w:.6f},{n:.6f},{e:.6f},urn:ogc:def:crs:EPSG::4326", "COUNT": 1000, "STARTINDEX": off, "OUTPUTFORMAT": "application/json; subtype=geojson"},
                                    check=json.loads))["features"]
                rows["lcsf"] += [(transform(lambda x, y, z=None: a.to_local(x, y), shape(q["geometry"])), str(q["properties"].get("Art") or q["properties"].get("art"))) for q in fs if q.get("geometry")]
                if len(fs) < 1000:
                    break
                off += len(fs)
    elif a.parcels == "fr":
        k = int(1000 / RES)
        img = np.zeros((a.px, a.px, 3), np.uint8)
        for c, r, (s, w, n, e) in a.chunks():
            b = get("https://data.geopf.fr/wms-r/wms", {"SERVICE": "WMS", "VERSION": "1.3.0", "REQUEST": "GetMap", "LAYERS": "IGNF_COSIA_2024-2026", "STYLES": "", "CRS": "EPSG:4326",
                    "BBOX": f"{s:.7f},{w:.7f},{n:.7f},{e:.7f}", "WIDTH": k, "HEIGHT": k, "FORMAT": "image/png"}, check=lambda b: Image.open(io.BytesIO(b)).verify())
            img[r * k:(r + 1) * k, c * k:(c + 1) * k] = np.asarray(Image.open(io.BytesIO(b)).convert("RGB"))
        rows["cosia"] = img
    elif a.parcels in ARC:
        for name, (url, field) in ARC[a.parcels].items():
            rows[name] = []
            for _, _, (s, w, n, e) in a.chunks():
                off = 0
                while True:
                    j = json.loads(get(url + "/query", {"where": "1=1", "geometry": f"{w:.6f},{s:.6f},{e:.6f},{n:.6f}", "geometryType": "esriGeometryEnvelope", "inSR": 4326, "outSR": 4326,
                                       "spatialRel": "esriSpatialRelIntersects", "outFields": field, "geometryPrecision": 7, "resultOffset": off, "resultRecordCount": 1000, "f": "geojson"},
                                       check=lambda b: json.loads(b)["features"]))
                    rows[name] += [(transform(lambda x, y, z=None: a.to_local(x, y), shape(q["geometry"])), str((q["properties"] or {}).get(field))) for q in j["features"] if q.get("geometry")]
                    if len(j["features"]) < 1000 and not (j.get("properties") or {}).get("exceededTransferLimit"):
                        break
                    off += len(j["features"])
    elif a.parcels == "us_ma":
        s, w, n, e = a.bbox()
        m = int(a.size)
        b = get(CCAP, {"bbox": f"{w:.7f},{s:.7f},{e:.7f},{n:.7f}", "bboxSR": 4326, "imageSR": 4326, "size": f"{round(m * (e - w) / (n - s))},{m}", "format": "tiff", "pixelType": "U8",
                       "interpolation": "RSP_NearestNeighbor", "f": "image"}, check=lambda b: Image.open(io.BytesIO(b)).verify())
        rows["ccap"] = np.asarray(Image.open(io.BytesIO(b))).astype(np.uint8)
    else:
        return "have"
    pickle.dump(rows, open(f, "wb"))
    return {k: len(v) for k, v in rows.items()}


def outlines(a):
    from shapely.geometry import Polygon

    out = []
    for o in json.load(open(a.dir / "overture.json")):
        g = Polygon([a.to_local(q[1], q[0]) for q in o["ring"]])
        out.append(g if g.is_valid else g.buffer(0))
    return out


def even_odd(g):
    if g.is_valid:
        return g
    out = None
    for p in sorted(polys(g), key=lambda p: -p.area):
        p = p.buffer(0)
        out = p if out is None else out.symmetric_difference(p)
    return out


def paint(t, a, items):
    for mask in sorted({v for _, v in items if v}):
        t[fill(a.size, [(g, 1) for g, v in items if v == mask]) > 0] = mask


def truth(a):
    n = a.px
    t = np.zeros((n, n), np.uint16)
    if a.photo == "property":
        s = np.load(a.place / "tg_surf.npy", mmap_mode="r")
        s = cv2.resize(np.ascontiguousarray(s), (n, n), interpolation=cv2.INTER_NEAREST)
        for k, v in SURF.items():
            t[s == k] = v
        h, sx, sy = a.size / 2, KY / 111_320.0, KY / 111_132.0
        M = [sx, 0, 0, sy, h - h * sx, h - h * sy]
        rows = []
        if (a.place / "bgt_wegdeel.pkl").exists():
            rows += [(affine_transform(g, M), WEGDEEL.get(at["kind"] or "", 0)) for g, at in pickle.load(open(a.place / "bgt_wegdeel.pkl", "rb"))]
        if (a.place / "reg_yard.pkl").exists():
            for g, at in pickle.load(open(a.place / "reg_yard.pkl", "rb")):
                v = AV.get(at["kind"], 0) if at["src"] == "av:LCSF" else TERREIN.get(at["kind"], 0) if at["src"] in ("bgt:onbegroeidterreindeel", "bgt:begroeidterreindeel") else 0
                if at["src"] == "bgt:waterdeel" and at["kind"] in ("waterloop", "watervlakte"):
                    v = C["water"]
                rows.append((affine_transform(g, M), v))
        paint(t, a, rows)
    elif (a.dir / "ground.pkl").exists():
        z = pickle.load(open(a.dir / "ground.pkl", "rb"))
        if "wegdeel" in z:
            paint(t, a, [(g, TERREIN.get(k, 0)) for g, k, _ in z["onbegroeidterreindeel"] + z["begroeidterreindeel"]] + [(g, C["water"]) for g, k, _ in z["waterdeel"] if k in ("waterloop", "watervlakte")])
            paint(t, a, [(g, C["green"] if "groen" in f or "berm" in k else 0) for g, k, f in z["ondersteunendwegdeel"]])
            paint(t, a, [(g, WEGDEEL.get(k, 0)) for g, k, _ in z["wegdeel"]])
        elif "lcsf" in z:
            paint(t, a, [(g, AV.get(k, 0)) for g, k in z["lcsf"]])
        elif "roads" in z:
            kind = {"Road": C["carriageway"], "Intersection": C["carriageway"], "Crosswalk": C["carriageway"], "Parking Lot": C["parking"] | C["other_paved"], "Paved Drive": C["other_paved"] | C["driveway"],
                    "Alley": C["other_paved"] | C["carriageway"], "Sidewalk": C["sidewalk"], "Paved Median Island": C["sidewalk"] | C["other_paved"], "Paved Traffic Island": C["sidewalk"] | C["other_paved"],
                    "Unpaved Traffic Island": C["green"] | C["bare"], "Unpaved Median Island": C["green"] | C["bare"]}
            paint(t, a, [(g, C["water"]) for g, _ in z["water"]] + [(g, kind.get(k, 0)) for g, k in z["walks"] + z["roads"]])
        elif "roadbed" in z:
            paint(t, a, [(g, C["carriageway"]) for g, _ in z["roadbed"]] + [(g, C["sidewalk"]) for g, _ in z["sidewalk"]])
        elif "cover" in z:
            t[:] = C["green"] | C["bare"] | C["water"]
            paint(t, a, [(even_odd(g), COVER.get(k, 0)) for g, k in z["cover"]])
            _, lab = cv2.connectedComponents(fill(a.size, [(even_odd(g), 1) for g, k in z["cover"] if k == "pavement"]).astype(np.uint8))
            street = np.unique(lab[np.asarray(np.load(a.dir / "x.npy", mmap_mode="r")[10]) > 0])
            t[np.isin(lab, street[street > 0]) & (t == C["other_paved"])] = C["carriageway"]
            t[(t == C["sidewalk"]) & (np.load(a.dir / "y.npz")["lot"] > 0)] = C["other_paved"]
            t[fill(a.size, [(g, 1) for g, k in z["cover"] if k == "building"]) > 0] = 0
        elif "ccap" in z:
            raw = cv2.resize(z["ccap"], (n, n), interpolation=cv2.INTER_NEAREST)
            lut = np.zeros(256, np.uint16)
            for k, v in CCAP_MAP.items():
                lut[k] = v
            t = lut[raw]
            t[cv2.morphologyEx(raw, cv2.MORPH_GRADIENT, np.ones((5, 5), np.uint8)) > 0] = 0
        elif "cosia" in z:
            pal, val = np.array(list(COSIA), np.int16), np.array(list(COSIA.values()), np.uint16)
            px = z["cosia"].reshape(-1, 3).astype(np.int16)
            for i in range(0, len(px), 4_000_000):
                d = np.abs(px[i:i + 4_000_000, None] - pal[None]).sum(2)
                j = d.argmin(1)
                t.reshape(-1)[i:i + 4_000_000] = np.where(d.min(1) <= 12, val[j], 0)
    items = [(g, SHAPE.get(o["roof"])) for g, o in zip(outlines(a), json.load(open(a.dir / "overture.json")))]
    x = np.load(a.dir / "x.npy", mmap_mode="r")
    road = np.asarray(x[10]) > 0
    t[road & (t == PAVED)] = C["carriageway"] | C["parking"]
    t[road & (t == AV["Strasse_Weg"])] = C["carriageway"]
    b = fill(a.size, [(g, 1) for g, _ in items if not g.is_empty]) > 0
    t[cv2.dilate(b.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0] = 0
    t[b] = ANY_ROOF
    reg = np.zeros((n, n), np.uint16)
    if (a.place / "tg_roof.npy").exists():
        r = np.ascontiguousarray(np.load(a.place / "tg_roof.npy", mmap_mode="r"))
        h, sx, sy = a.size / 2, 111_320.0 / KY, 111_132.0 / KY
        r = cv2.warpAffine(r, np.float32([[sx * 2.5, 0, (h - h * sx) / 0.2], [0, sy * 2.5, (h - h * sy) / 0.2]]), (n, n), flags=cv2.INTER_NEAREST | cv2.WARP_INVERSE_MAP, borderValue=255)
        for i, k in enumerate(REGISTER):
            reg[r == i] = C[SHAPE[k]]
        reg[r == 254] = ANY_ROOF & ~C["flat"]
    t[b & (reg > 0)] = reg[b & (reg > 0)]
    for k in ROOFS:
        m = (fill(a.size, [(g, 1) for g, q in items if q == k and not g.is_empty]) > 0) & (reg == 0)
        t[m] = C[k]
    high = (np.asarray(x[4]) > 30) & (np.asarray(x[7]) > 0)
    return t, high & ((t & ANY_ROOF) == 0)


def one(a):
    warnings.filterwarnings("ignore")
    try:
        tagged = sum(bool(SHAPE.get(o["roof"])) for o in json.load(open(a.dir / "overture.json")))
        if a.photo != "property" and not (a.dir / "ground.pkl").exists() and tagged < 60:
            return ""
        t, high = truth(a)
        np.savez_compressed(a.dir / "g.npz", t=t, high=high)
        return a.id + " " + " ".join(f"{c} {((t == v)).mean():.1%}" for c, v in C.items()) + f" partial {((t > 0) & ((t & ANY_ROOF) == 0) & ((t & (t - 1)) > 0)).mean():.0%} tagged roofs {tagged}"
    except Exception as e:
        return f"{a.id} FAILED {type(e).__name__} {e}"


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["fetch", "truth"])
    args = ap.parse_args()
    if args.step == "fetch":
        for a in sorted(areas(), key=lambda a: a.parcels == "nl"):
            t0 = time.time()
            if guard.clear(a.lat, a.lon, a.size / 2):
                try:
                    msg = fetch(a)
                except Exception as e:
                    msg = f"FAILED {type(e).__name__}: {str(e)[:140]}"
                if msg != "have":
                    if a.parcels in ARC and (a.dir / "ground.pkl").exists():
                        from collections import Counter

                        msg = {k: Counter(q for _, q in v).most_common(9) for k, v in pickle.load(open(a.dir / "ground.pkl", "rb")).items()}
                    print(a.id, msg, f"{time.time() - t0:.0f}s", flush=True)
    else:
        with ProcessPoolExecutor(6) as ex:
            for m in ex.map(one, [a for a in areas() if (a.dir / "x.npy").exists()]):
                if m:
                    print(m, flush=True)
