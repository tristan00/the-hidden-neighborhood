"""Ground-surface truth per place, for the surface model (net.py --task surf), and its scores.

Classes on the 0.2 m grid (tg_surf.npy, 255 = unknown):
  0 paved     (roads, drives, patios, terraces, parking, sidewalks)
  1 pervious  (lawn, garden beds, meadow, crops; leaf-off or winter included)
  2 water     (pools, ponds, streams)
  3 bare      (sand, gravel, unsealed ground, construction)
Buildings, and ground under tree canopy (the sources say "forest" there, not what the ground is), stay unknown.

Sources, each used only where it is complete:
  needham_us  C-CAP 2016 high-resolution land cover, 1 m (MassGIS / NOAA): impervious, developed open space,
              grassland, cultivated, bare, water; class edges +-1 m left unknown (1 m pixels, nine years older)
  uster_ch    AV land cover (LCSF): befestigt (roads, sidewalks, other sealed), humusiert (gardens, meadow),
              Gewaesser, vegetationslos
  tournefeuille_fr  CoSIA 2024-2026 (IGN's 0.2 m land cover, made by its own models from the same orthophotos):
              impervious, permeable, lawn, crops, scrub, bare soil, pools, water; trees and buildings unknown
  houten_nl   BGT terrain parts and road parts (wegdeel, incl. "inrit" driveways); private yards ("erf") unknown
  all         OSM: roads (by width), service roads and driveways, parking, pools and water areas

python tools/property/surface.py targets          writes places/<id>/tg_surf.npy
python tools/property/surface.py score --run surf_v1 [--truth-only]
"""

import argparse
import json
import pickle
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import PX, RES, SIZE, get, places  # noqa: E402
from inputs import fill, lines, osm_geoms  # noqa: E402

SURF = ["paved", "pervious", "water", "bare"]
CCAP = "https://gis.eea.mass.gov/imgsvr/rest/services/Hosted/Massachusetts_C_CAP_Land_Cover_High_Res_2016/ImageServer"
CCAP_MAP = {2: 0, 5: 1, 6: 1, 7: 1, 8: 1, 20: 3, 21: 2}  # 9-12 forest / scrub, 13-18 wetlands: unknown
AV_MAP = {"Strasse_Weg": 0, "Trottoir": 0, "Verkehrsinsel": 0, "Bahn": 0, "uebrige_befestigte": 0, "Wasserbecken": 2,
          "Gartenanlage": 1, "uebrige_humusierte": 1, "Acker_Wiese_Weide": 1, "Reben": 1, "uebrige_Intensivkultur": 1,
          "Gewaesser_fliessendes": 2, "Gewaesser_stehendes": 2, "Geroell_Sand": 3, "uebrige_vegetationslose": 3, "Abbau_Deponie": 3}
BGT_MAP = {"open verharding": 0, "gesloten verharding": 0, "half verhard": 0, "groenvoorziening": 1, "grasland overig": 1,
           "grasland agrarisch": 1, "bouwland": 1, "struiken": 1, "onverhard": 3, "zand": 3, "waterloop": 2, "watervlakte": 2,
           "greppel, droge sloot": 2, "bassin": 2}
ROAD_W = {"motorway": 12, "trunk": 10, "primary": 9, "secondary": 8, "tertiary": 7, "unclassified": 5.5, "residential": 5.5,
          "living_street": 4.5, "service": 3.5, "footway": 1.5, "cycleway": 2, "path": 1.2, "pedestrian": 4}


def _ccap(p):
    from fetch import _tiff, proj, resample

    to3857 = proj(3857)
    s, w, n, e = p.bbox(-20, -20, SIZE + 20, SIZE + 20)
    bx, by = to3857(np.array([w, e]), np.array([s, n]))
    W, H = int(bx[1] - bx[0]), int(by[1] - by[0])  # ~1 m (Web Mercator metres at 42 N are 0.74 m)
    q = {"bbox": f"{bx[0]},{by[0]},{bx[1]},{by[1]}", "bboxSR": 3857, "imageSR": 3857, "size": f"{W},{H}", "format": "tiff",
         "pixelType": "U8", "interpolation": "RSP_NearestNeighbor", "f": "image"}
    a = _tiff(get(CCAP + "/exportImage", q, timeout=300, check=_tiff)).astype(np.uint8)

    def to_src(lon, lat):
        x, y = to3857(lon, lat)
        return (np.asarray(x) - bx[0]) / (bx[1] - bx[0]) * a.shape[1] - 0.5, (by[1] - np.asarray(y)) / (by[1] - by[0]) * a.shape[0] - 0.5

    raw = resample(p, a, to_src, cv2.INTER_NEAREST)
    lut = np.full(256, 255, np.uint8)
    for k, v in CCAP_MAP.items():
        lut[k] = v
    t = lut[raw]
    # 1 m pixels: leave a 1 m band at every class edge unknown.
    edge = cv2.morphologyEx(raw, cv2.MORPH_GRADIENT, np.ones((3, 3), np.uint8)) > 0
    edge = cv2.dilate(edge.astype(np.uint8), np.ones((int(1.0 / RES), int(1.0 / RES)), np.uint8)) > 0
    t[edge] = 255
    return t, raw


COSIA = {  # IGN CoSIA legend colour -> SURF class (255 = unknown)
    (166, 170, 183): 0, (152, 119, 82): 1, (140, 215, 106): 1, (222, 207, 85): 1, (208, 163, 73): 1, (176, 130, 144): 1,
    (181, 195, 53): 1, (187, 176, 150): 3, (98, 208, 255): 2, (51, 117, 161): 2,
    (206, 112, 121): 255, (18, 100, 33): 255, (76, 145, 41): 255, (185, 226, 212): 255, (228, 142, 77): 255, (34, 34, 34): 255}


def _cosia(p):
    from fetch import wms_chunks
    from inputs import _shift

    img = wms_chunks(p, "https://data.geopf.fr/wms-r/wms", "IGNF_COSIA_2024-2026", fmt="image/png")
    pal = np.array(list(COSIA), np.int16)
    val = np.array(list(COSIA.values()), np.uint8)
    flat = img.reshape(-1, 3).astype(np.int16)
    out = np.full(len(flat), 255, np.uint8)
    pools = np.zeros(len(flat), bool)
    for i0 in range(0, len(flat), 5_000_000):
        q = flat[i0:i0 + 5_000_000]
        d = np.abs(q[:, None, :] - pal[None]).sum(2)
        j = d.argmin(1)
        ok = d[np.arange(len(q)), j] <= 12  # anti-aliased colours at class edges
        out[i0:i0 + 5_000_000][ok] = val[j[ok]]
        pools[i0:i0 + 5_000_000] = ok & (j == list(COSIA).index((98, 208, 255)))
    out, pools = out.reshape(PX, PX), pools.reshape(PX, PX)
    # CoSIA follows the orthophoto: move it onto the footprints as inputs.py moves the photo.
    sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
    r, c = int(round(-sdy / RES)), int(round(sdx / RES))
    out = _shift(out, r, c)
    out[out == 0] = 0
    return out, _shift(pools.astype(np.uint8), r, c)


def targets(p):
    t = np.full((PX, PX), 255, np.uint8)
    if p.kind == "needham_us":
        t, raw = _ccap(p)
        np.save(p.dir / "ccap.npy", raw)
    if p.kind == "tournefeuille_fr":
        t, pools = _cosia(p)
        np.save(p.dir / "cosia_pools.npy", pools)
    reg = pickle.load(open(p.dir / "reg_yard.pkl", "rb")) if (p.dir / "reg_yard.pkl").exists() else []
    if p.kind == "uster_ch":
        for k, v in AV_MAP.items():
            fill(t, [g for g, a in reg if a["src"] == "av:LCSF" and a["kind"] == k], v)
    if p.kind == "houten_nl":
        from registers import _ogc_items

        wd = _ogc_items(p, "https://api.pdok.nl/lv/bgt/ogc/v1", "wegdeel")
        paved = [g for g, a in wd if (a.get("fysiek_voorkomen") or "") != "onverhard"]
        fill(t, paved, 0)
        fill(t, [g for g, a in wd if (a.get("fysiek_voorkomen") or "") == "onverhard"], 3)
        for g, a in reg:
            v = BGT_MAP.get(a["kind"])
            if v is not None and a["src"] in ("bgt:onbegroeidterreindeel", "bgt:begroeidterreindeel", "bgt:waterdeel", "bgt:overigbouwwerk"):
                fill(t, [g], v)
        pickle.dump([(g, {"kind": a.get("functie"), "surface": a.get("fysiek_voorkomen")}) for g, a in wd], open(p.dir / "bgt_wegdeel.pkl", "wb"))
    # OSM, where nothing above says otherwise.
    osm = osm_geoms(p)
    o = np.full((PX, PX), 255, np.uint8)
    for tags, g in osm:
        hw = tags.get("highway")
        if hw in ROAD_W and g.geom_type == "LineString" and tags.get("area") != "yes" and tags.get("tunnel") != "yes":
            w = ROAD_W[hw] if hw != "service" else (3.0 if tags.get("service") == "driveway" else 3.5)
            if tags.get("surface") in ("unpaved", "gravel", "dirt", "grass", "ground", "fine_gravel"):
                continue
            lines(o, [g], 0, w * 0.8)  # a little narrower than the carriageway: centrelines wander
        if g.geom_type in ("Polygon", "MultiPolygon"):
            if tags.get("amenity") == "parking" or tags.get("area:highway") or (tags.get("highway") == "pedestrian" and tags.get("area") == "yes"):
                fill(o, [g], 0)
            if tags.get("leisure") == "swimming_pool" or tags.get("natural") == "water":
                fill(o, [g], 2)
    k = t == 255
    t[k] = o[k]
    # Buildings unknown; ground under canopy unknown (photo shows the crown, not the ground).
    tb = np.load(p.dir / "tg_build.npy")
    t[tb == 1] = 255
    nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
    t[(np.asarray(nd) > 2.5) & (t != 2)] = 255
    np.save(p.dir / "tg_surf.npy", t)
    cnt = np.bincount(t.ravel(), minlength=256)
    print(p.id, {c: f"{cnt[i] / t.size:.1%}" for i, c in enumerate(SURF)}, "unknown", f"{cnt[255] / t.size:.1%}", flush=True)


def score(run, rule=False):
    """Per-class IoU of the surface model (or the old photo rule) against tg_surf on each place's test quadrant, and
    on yards only (ground inside lots, outside buildings: where the property JSON uses it)."""
    from common import DATA, split_of  # noqa: F401

    for p in places():
        t = np.load(p.dir / "tg_surf.npy")
        h = PX // 2
        sl = (slice(h, PX), slice(h, PX))  # south-east quadrant
        tt = t[sl]
        if rule:
            pr = rule_surface(p)[sl]
        else:
            prob = np.load(DATA / "runs" / run / f"{p.id}_surf.npy", mmap_mode="r")
            pr = np.asarray(prob[:, sl[0], sl[1]]).argmax(0).astype(np.uint8)
        k = tt != 255
        if k.sum() < 1000:
            print(f"{p.id:18s} no truth")
            continue
        z = tg_lots(p)[sl] > 0
        out = []
        for name, m in (("all", k), ("yards", k & z)):
            ious = []
            for i, c in enumerate(SURF):
                a, b = (tt == i) & m, (pr == i) & m
                u = (a | b).sum()
                ious.append(f"{c} {((a & b).sum() / u if u else float('nan')):.2f}")
            acc = (tt[m] == pr[m]).mean() if m.any() else float("nan")
            out.append(f"{name}: acc {acc:.2f} " + " ".join(ious))
        print(f"{p.id:18s}", " | ".join(out), flush=True)


def tg_lots(p):
    z = np.load(p.dir / "tg_lot.npz")
    ids = z["ids"]
    return cv2.resize(ids.astype(np.float32), (PX, PX), interpolation=cv2.INTER_NEAREST)


def rule_surface(p):
    """The v0.2 photo + height rule (fuse.py) as a surface map, for comparison."""
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    nd = np.asarray(np.load(p.dir / "in_ndsm.npy", mmap_mode="r"), np.float32)
    meta = json.load(open(p.dir / "in_meta.json"))
    r, g, b, nir = (np.asarray(ph[..., i], np.float32) for i in range(4))
    veg = ((nir - r) / (nir + r + 1e-3) > 0.15) if meta["nir"] else ((2 * g - r - b) / (r + g + b + 1e-3) > 0.04)
    hsv = cv2.cvtColor(np.ascontiguousarray(np.asarray(ph[..., :3])), cv2.COLOR_RGB2HSV_FULL)
    gl = cv2.cvtColor(np.ascontiguousarray(np.asarray(ph[..., :3])), cv2.COLOR_RGB2GRAY).astype(np.float32)
    sd = np.sqrt(np.maximum(0, cv2.blur(gl * gl, (7, 7)) - cv2.blur(gl, (7, 7)) ** 2))
    grey = (hsv[..., 1] < 0.10 * 255) & (sd < 12)
    out = np.full((PX, PX), 3, np.uint8)
    out[~veg & grey] = 0
    out[veg] = 1
    return out


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["targets", "score"])
    ap.add_argument("--place")
    ap.add_argument("--run")
    ap.add_argument("--rule", action="store_true")
    a = ap.parse_args()
    if a.step == "targets":
        for p in places(a.place):
            targets(p)
    else:
        score(a.run, a.rule)
