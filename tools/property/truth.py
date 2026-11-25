"""Harmonised truth per place, from the registers (registers.py) and parcels: what the predictions are scored
against and trained on. Never an input at prediction time.

  truth.pkl = {
    "lots":      [(polygon, {"id", "area", "is_lot"})],
    "buildings": [(footprint, {"floors", "floors_src", "roof", "roof_src", "height", "role"})],
    "yard":      [(geom, {"type", "src"})],          types from SCHEMA.md (pool, fence, hedge, wall, shed, patio, ...)
  }

Roof types: NRW gives them (AdV codes); Swiss 3-D roof faces are classified by `roof_from_faces` (its agreement with
NRW's own codes is printed, as a check of the method); 3D BAG says flat or sloped only; the US and France have none
(labelled later). Floors: MA assessor STORIES, GWR gastw, BD TOPO nombre_d_etages, 3D BAG b3_bouwlagen (itself an
estimate from height); none in NRW.

python tools/property/truth.py [--place ID]
"""

import argparse
import json
import math
import pickle
import sys
import warnings
from collections import Counter
from pathlib import Path

import numpy as np
from shapely.geometry import box
from shapely.ops import unary_union
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from common import SIZE, places  # noqa: E402

AREA = box(0, 0, SIZE, SIZE)

GKLAS = {1110: "single-family house", 1121: "two-family house", 1122: "apartment building", 1130: "residential community",
         1211: "hotel", 1220: "office", 1230: "retail", 1241: "station", 1242: "garage", 1251: "industrial", 1252: "storage",
         1261: "culture", 1263: "school", 1264: "hospital", 1265: "sports hall", 1271: "farm building", 1272: "church",
         1274: "other building (shed, shelter)", 1275: "other collective housing"}

NRW_ROOF = {"1000": "flat", "2100": "shed", "2200": "shed", "3100": "gable", "3200": "hip", "3300": "half_hip", "3400": "mansard",
            "3500": "pyramid", "3600": "complex", "3700": "complex", "3800": "complex", "3900": "complex", "4000": "complex", "5000": "complex"}


# ---------------------------------------------------------------------------------------------------- roofs from 3-D faces
def roof_from_faces(faces, flat_deg=10.0):
    """Classify a roof from its 3-D faces (arrays of x, y, z): area-weighted slopes and azimuths of the faces."""
    rows = []
    for f in faces:
        if len(f) < 3:
            continue
        c = f.mean(0)
        nrm = np.zeros(3)
        for i in range(len(f)):  # Newell's method
            a, b = f[i] - c, f[(i + 1) % len(f)] - c
            nrm += np.cross(a, b)
        area = np.linalg.norm(nrm) / 2
        if area < 0.5:
            continue
        nz = abs(nrm[2]) / (np.linalg.norm(nrm) + 1e-9)
        slope = math.degrees(math.acos(min(1.0, nz)))
        n2 = nrm if nrm[2] >= 0 else -nrm
        az = math.degrees(math.atan2(n2[0], n2[1])) % 360
        rows.append((area, slope, az))
    if not rows:
        return "unknown"
    A = np.array(rows)
    tot = A[:, 0].sum()
    sloped = A[A[:, 1] >= flat_deg]
    if sloped[:, 0].sum() < 0.25 * tot:
        return "flat"
    # Azimuth groups of the sloped faces, 45 degree bins merged by area.
    bins = Counter()
    for a, s, z in sloped:
        bins[int(((z + 22.5) % 360) // 45)] += a
    main = [k for k, v in bins.items() if v >= 0.08 * sloped[:, 0].sum()]
    n_dir = len(main)
    # Two slope bands on one azimuth: mansard / gambrel.
    steep = sloped[sloped[:, 1] >= 55][:, 0].sum()
    if n_dir <= 4 and 0.25 * sloped[:, 0].sum() < steep < 0.75 * sloped[:, 0].sum():
        return "mansard"
    if n_dir == 1:
        return "shed"
    if n_dir == 2:
        a, b = main
        return "gable" if abs(((a - b) % 8)) == 4 else "complex"
    if n_dir in (3, 4):
        opp = sum(1 for a in main for b in main if (a - b) % 8 == 4) // 2
        if n_dir == 4 and opp == 2:
            # Hip if the end faces are big; half-hip if they are small.
            areas = sorted(bins[k] for k in main)
            return "hip" if areas[1] >= 0.25 * areas[-1] else "half_hip"
        if n_dir == 3 and opp >= 1:
            return "complex"
    return "complex"


# ---------------------------------------------------------------------------------------------------- per place
def _f(v):
    try:
        return float(v)
    except (TypeError, ValueError):
        return None


def _lots(parcels):
    out = []
    for i, (g, a) in enumerate(parcels):
        if g.geom_type not in ("Polygon", "MultiPolygon") or g.is_empty:
            continue
        g = g.intersection(AREA)
        if g.is_empty or g.area < 5:
            continue
        comp = 4 * math.pi * g.area / max(1e-9, g.length ** 2)
        out.append((g, {"id": i, "area": g.area, "is_lot": bool(40 <= g.area <= 8000 and comp >= 0.1), "attrs": a}))
    return out


def _attach_points(polys, points, key):
    """For each footprint, the attributes of the register points inside it (or within 3 m)."""
    if not points:
        return {}
    tree = STRtree([pt for pt, _ in points])
    res = {}
    for i, g in enumerate(polys):
        hits = [points[j][1] for j in tree.query(g.buffer(3))]
        if hits:
            res[i] = hits
    return res


def _terrain(dtm, g):
    """Median terrain height (m) on a footprint's outline, from the place's terrain model."""
    from common import PX, RES

    xy = np.asarray(g.exterior.coords if g.geom_type == "Polygon" else max(g.geoms, key=lambda q: q.area).exterior.coords)
    c = np.clip((xy[:, 0] / RES).astype(int), 0, PX - 1)
    r = np.clip(((SIZE - xy[:, 1]) / RES).astype(int), 0, PX - 1)
    v = np.asarray(dtm[r, c], np.float32)
    v = v[np.isfinite(v)]
    return float(np.median(v)) if v.size else None


def place_truth(p):
    reg = pickle.load(open(p.dir / "reg_buildings.pkl", "rb"))
    yard_reg = pickle.load(open(p.dir / "reg_yard.pkl", "rb"))
    parcels = pickle.load(open(p.dir / "parcels.pkl", "rb"))
    lots = _lots(parcels)
    B = []  # (footprint, attrs)

    def add(g, **a):
        if g.is_empty or not g.intersects(AREA):
            return
        base = {"floors": None, "floors_src": None, "roof": None, "roof_src": None, "height": None, "role": None,
                "year": None, "year_src": None, "use": None, "use_src": None}
        base.update(a)
        B.append((g, base))

    if p.kind == "needham_us":
        # Assessor storeys and style go to the largest structure on a parcel with one residential use.
        fps = [g for g, a in reg]
        tree = STRtree(fps)
        main = {}
        for g, a in lots:
            at = a["attrs"]
            hits = [j for j in tree.query(g) if fps[j].intersection(g).area > 0.5 * fps[j].area]
            if hits:
                j = max(hits, key=lambda j: fps[j].area)
                st = _f(at.get("STORIES"))
                if st and str(at.get("USE_CODE", ""))[:3] in ("101", "102", "104", "105", "109", "013", "031"):
                    main[j] = (st, at.get("STYLE"), at.get("YEAR_BUILT"), at.get("USE_DESC"))
        for j, g in enumerate(fps):
            st = main.get(j)
            add(g, floors=st[0] if st else None, floors_src="ma_assessor" if st else None, style=st[1] if st else None,
                role="main" if st else None, year=(st[2] or None) if st else None, year_src="ma_assessor" if st and st[2] else None,
                use=st[3] if st else None, use_src="ma_assessor" if st else None)
    elif p.kind == "houten_nl":
        by = {}
        for g, a in reg:
            by.setdefault(a.get("identificatie"), []).append((g, a))
        for k, parts in by.items():
            g = unary_union([q for q, _ in parts]).buffer(0)
            a = max(parts, key=lambda t: t[0].area)[1]
            types = {x.get("b3_dak_type") for _, x in parts}
            roof = "flat" if types <= {"horizontal", "multiple horizontal"} else ("sloped" if "slanted" in types else None)
            h = _f(a.get("b3_h_70p"))
            add(g, floors=_f(a.get("b3_bouwlagen")), floors_src="3dbag_estimate", roof=roof, roof_src="3dbag",
                height=(h - _f(a.get("b3_h_maaiveld"))) if h is not None and a.get("b3_h_maaiveld") is not None else None,
                year=a.get("oorspronkelijkbouwjaar"), year_src="bag" if a.get("oorspronkelijkbouwjaar") else None)
    elif p.kind == "uster_ch":
        dtm = np.load(p.dir / "dtm.npy", mmap_mode="r")
        fps = [g for g, a in reg if a["src"] == "av"]
        pts = [(g, a) for g, a in reg if a["src"] == "gwr"]
        sb = [(g, a) for g, a in reg if a["src"] == "swissbuildings3d" and not a.get("has_parts")]
        gw = _attach_points(fps, pts, "gwr")
        sbt = STRtree([g for g, _ in sb]) if sb else None
        for i, g in enumerate(fps):
            hits = gw.get(i, [])
            st = max((h.get("gastw") or 0 for h in hits), default=0) or None
            roof, faces, height = None, [], None
            if sbt is not None:
                cand = [sb[j] for j in sbt.query(g) if sb[j][0].intersection(g).area > 0.5 * min(sb[j][0].area, g.area)]
                for q, a in cand:
                    faces += a.get("roof_faces") or []
                if faces:
                    roof = roof_from_faces(faces)
                    zs = np.concatenate(faces)[:, 2]
                    # Height above the terrain model at the footprint: the 3-D model's ground surfaces sit at the
                    # lowest terrain point or a basement, which reads about 3 m too high.
                    gz = _terrain(dtm, g)
                    if gz is not None:
                        height = float(zs.max() - gz)
            add(g, floors=st, floors_src="gwr" if st else None, roof=roof, roof_src="swissbuildings3d_faces" if roof else None,
                height=height, gklas=[h.get("gklas") for h in hits],
                year=max((h.get("gbauj") or 0 for h in hits), default=0) or None, year_src="gwr" if any(h.get("gbauj") for h in hits) else None,
                use=GKLAS.get(max((h.get("gklas") or 0 for h in hits), default=0)), use_src="gwr" if hits else None)
    elif p.kind == "hiltrup_de":
        lod = [(g, a) for g, a in reg if a["src"] == "nrw_lod2" and not a.get("has_parts")]
        agree = Counter()
        for g, a in lod:
            roof = NRW_ROOF.get(a.get("roofType"))
            derived = roof_from_faces(a.get("roof_faces") or [])
            agree[(roof, derived)] += 1
            add(g, roof=roof, roof_src="nrw_lod2" if roof else None, height=_f(a.get("measuredHeight")), roof_derived=derived,
                function=a.get("function"), use=a.get("function"), use_src="nrw_lod2" if a.get("function") else None)
        tab = Counter()
        for (r, d), n in agree.items():
            tab[r] += n
        ok = sum(n for (r, d), n in agree.items() if r == d and r)
        print(f"  roof_from_faces vs NRW roofType: {ok}/{sum(n for (r, _), n in agree.items() if r)} agree;",
              ", ".join(f"{r}: {sum(n for (rr, d), n in agree.items() if rr == r and d == r)}/{tab[r]}" for r in sorted(tab, key=str)))
    elif p.kind == "tournefeuille_fr":
        for g, a in reg:
            add(g, floors=_f(a.get("nombre_d_etages")), floors_src="bdtopo" if a.get("nombre_d_etages") else None,
                height=_f(a.get("hauteur")), use=a.get("usage_1"), use_src="bdtopo" if a.get("usage_1") else None,
                roof_material=a.get("materiaux_de_la_toiture"))

    yard = _yard(p, yard_reg)
    return {"lots": lots, "buildings": B, "yard": yard}


YARD_MAP = {
    # Swiss AV land cover (LCSF) and single objects (SOSF / SOLI / SOPT)
    "Wasserbecken": "pool", "Mauer": "wall", "Unterstand": "carport_or_canopy",  # AV: a roof without walls (carports, shelters)
    "Gartenanlage": "garden", "uebrige_befestigte": "paved",
    "Strasse_Weg": "road", "Trottoir": "paved", "Zaun": "fence",
    # BGT
    "overkapping": "carport_or_canopy", "muur": "wall", "hek": "fence", "erf": "yard", "groenvoorziening": "planted",
    "open verharding": "paved", "gesloten verharding": "paved", "half verhard": "paved", "bassin": "pool", "haag": "hedge",
    # BD TOPO
    "hedge": "hedge", "Piscine": "pool",
}

OSM_MAP = [("leisure", "swimming_pool", "pool"), ("barrier", "fence", "fence"), ("barrier", "wall", "wall"), ("barrier", "hedge", "hedge"),
           ("barrier", "retaining_wall", "wall"), ("building", "shed", "shed"), ("building", "garage", "garage"), ("building", "carport", "carport_or_canopy"),
           ("building", "greenhouse", "greenhouse"), ("natural", "tree", "tree"), ("leisure", "playground", "play_set"), ("amenity", "parking", "paved"),
           ("leisure", "garden", "garden"), ("man_made", "pergola", "carport_or_canopy"), ("leisure", "trampoline", "trampoline"),
           ("leisure", "outdoor_seating", "patio"), ("highway", "service", "road")]


def _yard(p, yard_reg):
    from shapely.geometry import LineString, Point, Polygon

    out = []
    for g, a in yard_reg:
        t = YARD_MAP.get(a.get("kind"))
        if t and not g.is_empty and g.intersects(AREA):
            out.append((g, {"type": t, "src": a["src"]}))
    osm = json.load(open(p.dir / "osm.json", encoding="utf-8"))["elements"]
    for el in osm:
        tags = el.get("tags") or {}
        hit = [t for k, v, t in OSM_MAP if tags.get(k) == v]
        if not hit:
            continue
        try:
            if el["type"] == "node":
                g = Point(*p.to_local(el["lon"], el["lat"]))
            elif el["type"] == "way" and el.get("geometry"):
                xy = [p.to_local(q["lon"], q["lat"]) for q in el["geometry"]]
                g = Polygon(xy) if len(xy) >= 4 and xy[0] == xy[-1] and hit[0] not in ("fence", "wall", "hedge") else LineString(xy)
            else:
                continue
        except Exception:  # noqa: BLE001
            continue
        if g.intersects(AREA):
            out.append((g, {"type": hit[0], "src": "osm"}))
    return out


def main():
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        t = place_truth(p)
        pickle.dump(t, open(p.dir / "truth.pkl", "wb"))
        B = t["buildings"]
        print(f"{p.id:18s} lots {sum(1 for _, x in t['lots'] if x['is_lot'])}/{len(t['lots'])}  buildings {len(B)}  "
              f"floors {sum(1 for _, x in B if x['floors'])}  roofs {dict(Counter(x['roof'] for _, x in B if x['roof']).most_common())}")
        print(f"{'':18s} floors {dict(sorted(Counter(x['floors'] for _, x in B if x['floors']).items()))}")
        print(f"{'':18s} yard {dict(Counter((x['type']) for _, x in t['yard']).most_common())}")


if __name__ == "__main__":
    main()
