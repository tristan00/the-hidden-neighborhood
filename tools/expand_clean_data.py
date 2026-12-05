import json
import math
import os
import sys
from pathlib import Path

import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq
import requests
from shapely.geometry import Polygon, shape
from shapely.strtree import STRtree

ROOT = Path(__file__).resolve().parents[1]
OUT = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded" / "v2"
sys.path.insert(0, str(ROOT / "tools"))
from pick_test_places import TEST_PLACES

FORBIDDEN = [(lat, lon, name) for name, _, lat, lon, _ in TEST_PLACES] + [
    (37.27897, -121.97914, "user_campbell_600"),
    (37.28706, -121.94488, "user_campbell_200"),
    (37.67192, -121.75556, "user_livermore_400"),
    (42.4440, -71.2280, "eval_lexington"),
    (52.0870, 5.2400, "eval_zeist"),
    (47.4950, 8.7470, "eval_winterthur"),
    (51.7020, 8.7550, "eval_paderborn"),
    (43.6100, 1.4950, "eval_balma"),
    (41.6850, -69.9650, "eval_chatham"),
    (38.7300, -77.0600, "eval_forthunt"),
    (41.3650, -72.9250, "eval_hamden"),
    (47.6050, -122.0350, "eval_sammamish"),
]


def haversine_km(lat1, lon1, lat2, lon2):
    p1, p2 = math.radians(lat1), math.radians(lat2)
    dp, dl = math.radians(lat2 - lat1), math.radians(lon2 - lon1)
    a = math.sin(dp / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl / 2) ** 2
    return 2 * 6371.0 * math.asin(math.sqrt(min(1.0, a)))


def is_safe(lat, lon, min_km=10.0):
    return all(haversine_km(lat, lon, fl, fo) >= min_km for fl, fo, _ in FORBIDDEN)


def first_digit(code):
    for c in str(code or ""):
        if c.isdigit() and c != "0":
            return c
    return None


BDTOPO_WALL = {"1": "stone", "2": "stone", "3": "stucco", "4": "brick", "5": "stucco", "6": "wood"}
BDTOPO_ROOF = {"1": "clay_tile", "2": "slate", "3": "metal", "4": "bitumen", "5": "wood", "6": "clay_tile"}

FR_CITIES = [
    ("fr_bordeaux", 44.835, -0.580),
    ("fr_montpellier", 43.610, 3.880),
    ("fr_lyon", 45.760, 4.850),
    ("fr_nantes", 47.220, -1.550),
    ("fr_strasbourg", 48.580, 7.750),
    ("fr_marseille", 43.300, 5.380),
    ("fr_rennes", 48.110, -1.680),
    ("fr_dijon", 47.320, 5.040),
]


def geom_feats_14(polys):
    n = len(polys)
    if n == 0:
        return np.zeros((0, 14), float)
    areas = np.array([p.area for p in polys], float)
    perims = np.array([p.length for p in polys], float)
    cents = np.array([(p.centroid.x, p.centroid.y) for p in polys], float)
    shorts = np.zeros(n, float)
    longs = np.zeros(n, float)
    rareas = np.zeros(n, float)
    for i, p in enumerate(polys):
        mr = p.minimum_rotated_rectangle
        if mr.geom_type == "Polygon":
            cs = list(mr.exterior.coords)
            ds = sorted(math.hypot(cs[k + 1][0] - cs[k][0], cs[k + 1][1] - cs[k][1]) for k in range(min(4, len(cs) - 1)))
            if len(ds) >= 4:
                shorts[i], longs[i] = max(0.1, ds[0]), max(0.1, ds[2])
            else:
                shorts[i] = longs[i] = math.sqrt(max(areas[i], 1.0))
            rareas[i] = max(mr.area, 1e-6)
        else:
            shorts[i] = longs[i] = math.sqrt(max(areas[i], 1.0))
            rareas[i] = max(areas[i], 1e-6)
    elongs = longs / np.maximum(shorts, 0.1)
    tree = STRtree(polys)
    adj = [[] for _ in range(n)]
    for i, p in enumerate(polys):
        for j in tree.query(p.buffer(0.5)):
            if j != i and p.distance(polys[j]) < 0.5:
                adj[i].append(j)
    comp = np.zeros(n, int)
    for i in range(n):
        if comp[i]:
            continue
        q, seen = [i], {i}
        while q:
            u = q.pop()
            for v in adj[u]:
                if v not in seen:
                    seen.add(v)
                    q.append(v)
        for u in seen:
            comp[u] = len(seen)
    X = np.full((n, 14), np.nan, float)
    for i, p in enumerate(polys):
        d2 = (cents[:, 0] - cents[i, 0]) ** 2 + (cents[:, 1] - cents[i, 1]) ** 2
        near30 = (d2 > 0) & (d2 <= 900.0)
        near60 = (d2 > 0) & (d2 <= 3600.0)
        X[i] = [
            areas[i], perims[i], 4.0 * math.pi * areas[i] / max(perims[i] ** 2, 1e-6),
            elongs[i], max(3, len(p.exterior.coords) - 1), areas[i] / max(rareas[i], 1e-6),
            shorts[i], longs[i], len(adj[i]), comp[i], float(near30.sum()),
            float(np.median(areas[near60])) if near60.any() else areas[i],
            float(np.median(elongs[near60])) if near60.any() else elongs[i],
            np.nan,
        ]
    return X


def fetch_bdtopo_clean():
    out_p = OUT / "bdtopo_fr_clean.parquet"
    if out_p.exists():
        print("bdtopo_fr_clean cached", flush=True)
        return
    rows = []
    for cid, lat0, lon0 in FR_CITIES:
        if not is_safe(lat0, lon0):
            print(f"skip unsafe {cid}", flush=True)
            continue
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        dlat, dlon = 500.0 / ky, 500.0 / kx
        url = (
            "https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature"
            f"&TYPENAMES=BDTOPO_V3:batiment&BBOX={lat0 - dlat:.6f},{lon0 - dlon:.6f},{lat0 + dlat:.6f},{lon0 + dlon:.6f},urn:ogc:def:crs:EPSG::4326"
            "&outputFormat=application/json&COUNT=3500"
        )
        try:
            r = requests.get(url, timeout=60)
            r.raise_for_status()
            feats = r.json().get("features", [])
        except Exception as e:
            print(f"bdtopo {cid} err: {e}", flush=True)
            continue
        polys, attrs = [], []
        for f in feats:
            try:
                sg = shape(f["geometry"])
                if sg.geom_type == "MultiPolygon":
                    sg = max(sg.geoms, key=lambda q: q.area)
                if sg.geom_type != "Polygon":
                    continue
                lp = Polygon([((x - lon0) * kx, (y - lat0) * ky) for x, y, *_ in sg.exterior.coords]).buffer(0)
                if lp.geom_type == "MultiPolygon":
                    lp = max(lp.geoms, key=lambda q: q.area)
                if not lp.is_valid or not (35.0 <= lp.area <= 20000.0):
                    continue
                p = f.get("properties") or {}
                h = p.get("hauteur")
                eaves = float(h) if h is not None and 2.0 <= float(h) <= 45.0 else np.nan
                st = p.get("nombre_d_etages")
                fl = float(st) if st is not None and 1.0 <= float(st) <= 20.0 else np.nan
                wm = BDTOPO_WALL.get(first_digit(p.get("materiaux_des_murs")))
                rm = BDTOPO_ROOF.get(first_digit(p.get("materiaux_de_la_toiture")))
                if not (np.isfinite(eaves) or np.isfinite(fl) or wm or rm):
                    continue
                polys.append(lp)
                attrs.append((eaves, fl, wm, rm))
            except Exception:
                continue
        if not polys:
            continue
        X = geom_feats_14(polys)
        for i, (eaves, fl, wm, rm) in enumerate(attrs):
            rows.append((cid, "FR", "train", lat0, lon0, *X[i].tolist(), eaves, fl, wm, rm))
        print(f"bdtopo_clean {cid}: {len(polys)} rows", flush=True)
    if rows:
        f14 = ["area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side", "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med", "dist_road"]
        cols = ["city", "cc", "split", "lat", "lon"] + f14 + ["eaves_m", "storeys", "wall", "roof_material"]
        pq.write_table(pa.table({c: [r[j] for r in rows] for j, c in enumerate(cols)}), out_p)
        print(f"saved bdtopo_fr_clean: {len(rows)} rows", flush=True)


def parse_wall(s):
    s = (s or "").lower()
    if any(k in s for k in ("stucco", "plaster", "eifs", "adobe", "concrete", "conc", "cement", "cb", "cbs", "block")):
        return "stucco"
    if any(k in s for k in ("brick", "br ", "masonry")):
        return "brick"
    if any(k in s for k in ("stone", "granite", "limestone", "rock")):
        return "stone"
    if any(k in s for k in ("wood", "frame", "siding", "vinyl", "alum", "clap", "shingle", "cedar", "hardie", "fiber", "metal", "steel", "log", "composition")):
        return "wood"
    return None


def parse_roof(s):
    s = (s or "").lower()
    if any(k in s for k in ("tile", "clay", "terra", "mission", "barrel", "spanish", "conc")):
        return "clay_tile"
    if any(k in s for k in ("shingle", "comp", "asphalt", "arch", "fiberglass")):
        return "shingle"
    if any(k in s for k in ("metal", "steel", "tin", "alum", "copper", "seam")):
        return "metal"
    if any(k in s for k in ("slate", "asbest")):
        return "slate"
    if any(k in s for k in ("tar", "gravel", "built", "flat", "roll", "epdm", "tpo", "membr", "bitum", "rubber", "foam")):
        return "bitumen"
    if any(k in s for k in ("wood", "shake", "cedar")):
        return "wood"
    return None


def parse_style(s):
    s = (s or "").lower()
    for keys, val in [
        (("raised ranch", "bi-level", "bilevel"), "raised_ranch"),
        (("split", "tri-level", "multi level"), "split"),
        (("ranch", "1 story", "one story", "rambler"), "ranch"),
        (("cape",), "cape"),
        (("colonial", "col."), "colonial"),
        (("contemp", "modern", "mediterranean", "spanish"), "contemporary"),
        (("townh", "row", "attached", "condo"), "townhouse"),
        (("multi", "duplex", "triplex", "apart"), "multi_family"),
        (("bungalow", "craftsman", "cottage"), "bungalow"),
        (("conventional", "traditional", "tudor", "victorian"), "conventional"),
    ]:
        if any(k in s for k in keys):
            return val
    return None


def fetch_us_diverse_cama():
    out_p = OUT / "us_cama_diverse.parquet"
    if out_p.exists():
        print("us_cama_diverse cached", flush=True)
        return
    rows = []
    sources = [
        ("us_sf_ca", 37.76, -122.44, "soda", "https://data.sfgov.org/resource/wv5m-vpq2.json", "$limit=5000&$where=number_of_stories IS NOT NULL AND property_area IS NOT NULL", "property_area", "number_of_stories", None, None, None),
        ("us_miami_fl", 25.78, -80.22, "arcgis", "https://gisweb.miamidade.gov/arcgis/rest/services/LandManagement/MD_PA_PropertySearch/MapServer/0/query", "LIVING_SQ_FT > 500", "LIVING_SQ_FT", "NO_OF_FLOORS", None, None, None),
        ("us_phoenix_az", 33.48, -112.07, "arcgis", "https://gis.mcassessor.maricopa.gov/arcgis/rest/services/Parcels/MapServer/0/query", "CONST_YEAR > 1920", "LIVING_SPACE", "STORIES", "EXTERIOR_WALLS", "ROOF_TYPE", None),
        ("us_tampa_fl", 27.96, -82.47, "arcgis", "https://maps.hillsboroughcounty.org/arcgis/rest/services/InfoLayers/Parcels/MapServer/0/query", "1=1", "HEATED_AREA", "STORIES", "EXTERIOR_WALL", "ROOF_COVER", "STYLE"),
        ("us_charlotte_nc", 35.22, -80.84, "arcgis", "https://gis.charlottenc.gov/arcgis/rest/services/CountyData/Parcels/MapServer/0/query", "1=1", "heatedarea", "storyheight", "extwall", "roofcover", "bldgtype"),
        ("us_raleigh_nc", 35.80, -78.64, "arcgis", "https://maps.wakegov.com/arcgis/rest/services/Property/Parcels/MapServer/0/query", "HEATEDAREA > 500", "HEATEDAREA", "STORY_HEIGHT", "EXTWALL", "ROOF_COVER", "DESIGN_STYLE"),
        ("us_austin_tx", 30.32, -97.74, "arcgis", "https://gis.traviscountytx.gov/server1/rest/services/Boundaries_and_Jurisdictions/TCAD_Parcels/MapServer/0/query", "1=1", None, None, None, None, None),
    ]
    for cid, lat0, lon0, kind, url, flt, f_sf, f_st, f_w, f_r, f_sty in sources:
        if not is_safe(lat0, lon0):
            print(f"skip unsafe {cid}", flush=True)
            continue
        try:
            if kind == "soda":
                r = requests.get(f"{url}?{flt}", timeout=30)
                data = r.json() if r.status_code == 200 else []
                feats = [{"attributes": d} for d in data if isinstance(d, dict)]
            else:
                flds = ",".join(x for x in (f_sf, f_st, f_w, f_r, f_sty) if x) or "*"
                r = requests.get(url, params={"where": flt, "outFields": flds, "returnGeometry": "false", "resultRecordCount": "3000", "f": "json"}, timeout=30)
                feats = r.json().get("features", []) if r.status_code == 200 else []
        except Exception as e:
            print(f"cama {cid} err: {e}", flush=True)
            continue
        added = 0
        for f in feats:
            a = f.get("attributes") or {}
            sf = np.nan
            if f_sf and a.get(f_sf) is not None:
                try:
                    v = float(a[f_sf])
                    if 400.0 <= v <= 15000.0:
                        sf = v * 0.092903
                except Exception:
                    pass
            fl = np.nan
            if f_st and a.get(f_st) is not None:
                try:
                    v = float(str(a[f_st]).strip().split()[0])
                    if 1.0 <= v <= 12.0:
                        fl = v
                except Exception:
                    pass
            w = parse_wall(a.get(f_w)) if f_w else None
            rm = parse_roof(a.get(f_r)) if f_r else None
            sty = parse_style(a.get(f_sty)) if f_sty else None
            if not (np.isfinite(fl) or w or rm or sty):
                continue
            area = sf / max(fl if np.isfinite(fl) else 1.5, 1.0) if np.isfinite(sf) else np.nan
            rows.append((cid, "US", "train", lat0, lon0, area, fl, w, rm, sty))
            added += 1
        print(f"cama {cid}: {added} rows", flush=True)
    if rows:
        cols = ["city", "cc", "split", "lat", "lon", "area", "storeys", "wall", "roof_material", "style"]
        pq.write_table(pa.table({c: [r[j] for r in rows] for j, c in enumerate(cols)}), out_p)
        print(f"saved us_cama_diverse: {len(rows)} rows", flush=True)


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    fetch_bdtopo_clean()
    fetch_us_diverse_cama()


if __name__ == "__main__":
    main()
