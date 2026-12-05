import concurrent.futures
import json
import math
import os
import sys
import time
from pathlib import Path

import duckdb
import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq
import requests
from shapely import wkb
from shapely.geometry import LineString, Point, Polygon, shape
from shapely.strtree import STRtree

OUT = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
OUT.mkdir(parents=True, exist_ok=True)
OVERTURE_REL = "2026-11-18.0"

CITIES = [
    ("us_seattle", 47.66, -122.34, "US", "train"),
    ("us_portland", 45.52, -122.65, "US", "train"),
    ("us_sacramento", 38.57, -121.48, "US", "train"),
    ("us_sandiego", 32.78, -117.15, "US", "train"),
    ("us_pasadena", 34.15, -118.14, "US", "test"),
    ("us_fresno", 36.78, -119.79, "US", "train"),
    ("us_phoenix", 33.48, -112.07, "US", "train"),
    ("us_tucson", 32.23, -110.94, "US", "test"),
    ("us_denver", 39.73, -104.96, "US", "train"),
    ("us_saltlake", 40.75, -111.88, "US", "train"),
    ("us_lasvegas", 36.15, -115.22, "US", "train"),
    ("us_austin", 30.28, -97.74, "US", "train"),
    ("us_dallas", 32.82, -96.79, "US", "train"),
    ("us_houston", 29.76, -95.40, "US", "test"),
    ("us_chicago", 41.90, -87.68, "US", "train"),
    ("us_minneapolis", 44.95, -93.27, "US", "train"),
    ("us_columbus", 40.00, -83.01, "US", "train"),
    ("us_indianapolis", 39.80, -86.15, "US", "test"),
    ("us_atlanta", 33.77, -84.38, "US", "train"),
    ("us_raleigh", 35.79, -78.65, "US", "train"),
    ("us_miami", 25.77, -80.23, "US", "train"),
    ("us_tampa", 27.96, -82.47, "US", "train"),
    ("us_philadelphia", 39.96, -75.17, "US", "train"),
    ("us_pittsburgh", 40.45, -79.97, "US", "test"),
    ("us_boston", 42.34, -71.10, "US", "train"),
    ("us_brooklyn", 40.67, -73.96, "US", "train"),
    ("us_dc", 38.92, -77.03, "US", "train"),
    ("ca_toronto", 43.67, -79.40, "CA", "train"),
    ("ca_vancouver", 49.25, -123.12, "CA", "test"),
    ("ca_montreal", 45.52, -73.59, "CA", "train"),
    ("uk_london", 51.52, -0.13, "GB", "train"),
    ("uk_manchester", 53.47, -2.24, "GB", "train"),
    ("uk_bristol", 51.46, -2.59, "GB", "test"),
    ("uk_edinburgh", 55.94, -3.20, "GB", "train"),
    ("fr_lyon", 45.76, 4.85, "FR", "train"),
    ("fr_toulouse", 43.60, 1.44, "FR", "train"),
    ("fr_nantes", 47.22, -1.55, "FR", "train"),
    ("fr_strasbourg", 48.58, 7.75, "FR", "train"),
    ("fr_lille", 50.63, 3.06, "FR", "test"),
    ("fr_marseille", 43.30, 5.38, "FR", "train"),
    ("fr_rennes", 48.11, -1.68, "FR", "train"),
    ("fr_paris_sub", 48.83, 2.27, "FR", "train"),
    ("de_berlin", 52.50, 13.40, "DE", "train"),
    ("de_hamburg", 53.56, 10.00, "DE", "train"),
    ("de_cologne", 50.94, 6.95, "DE", "train"),
    ("de_stuttgart", 48.78, 9.18, "DE", "train"),
    ("de_leipzig", 51.34, 12.38, "DE", "test"),
    ("de_frankfurt", 50.12, 8.68, "DE", "train"),
    ("nl_amsterdam", 52.36, 4.89, "NL", "train"),
    ("nl_rotterdam", 51.92, 4.48, "NL", "train"),
    ("nl_utrecht", 52.09, 5.12, "NL", "test"),
    ("be_ghent", 51.05, 3.72, "BE", "train"),
    ("be_antwerp", 51.21, 4.42, "BE", "train"),
    ("ch_zurich", 47.38, 8.54, "CH", "train"),
    ("ch_bern", 46.95, 7.45, "CH", "test"),
    ("at_vienna", 48.20, 16.37, "AT", "train"),
    ("it_milan", 45.47, 9.19, "IT", "train"),
    ("it_bologna", 44.49, 11.34, "IT", "test"),
    ("es_madrid", 40.42, -3.70, "ES", "train"),
    ("es_valencia", 39.47, -0.37, "ES", "test"),
    ("pl_warsaw", 52.23, 21.01, "PL", "train"),
    ("pl_krakow", 50.06, 19.94, "PL", "test"),
    ("se_stockholm", 59.33, 18.06, "SE", "train"),
    ("fi_helsinki", 60.18, 24.94, "FI", "train"),
    ("au_sydney", -33.88, 151.19, "AU", "train"),
    ("au_melbourne", -37.82, 144.98, "AU", "test"),
    ("nz_auckland", -36.86, 174.76, "NZ", "train"),
    ("jp_tokyo", 35.68, 139.70, "JP", "train"),
    ("jp_osaka", 34.69, 135.50, "JP", "test"),
]

ROOF_MAP = {
    "flat": "flat", "gabled": "gable", "gable": "gable", "half-hipped": "hip",
    "hipped": "hip", "hip": "hip", "pyramidal": "hip", "skillion": "shed",
    "shed": "shed", "lean_to": "shed", "mansard": "complex", "gambrel": "complex",
    "saltbox": "complex", "dome": "complex", "round": "complex", "sawtooth": "complex",
    "many": "complex", "complex": "complex", "cross_gabled": "complex",
}

WALL_MAP = {
    "brick": "brick", "masonry": "brick", "clinker": "brick", "clay_brick": "brick",
    "stone": "stone", "limestone": "stone", "sandstone": "stone", "granite": "stone",
    "ashlar": "stone", "rubble": "stone", "concrete": "stucco", "cement_block": "stucco",
    "plaster": "stucco", "stucco": "stucco", "render": "stucco", "lime_plaster": "stucco",
    "concrete_block": "stucco", "panel": "stucco", "prefab": "stucco", "glass": "stucco",
    "metal": "wood", "wood": "wood", "timber": "wood", "timber_framing": "wood",
    "vinyl": "wood", "siding": "wood", "clapboard": "wood", "shingle": "wood",
    "log": "wood", "weatherboard": "wood", "fiber_cement": "wood",
}

ROOF_MAT_MAP = {
    "roof_tiles": "clay_tile", "tile": "clay_tile", "clay_tile": "clay_tile",
    "terracotta": "clay_tile", "concrete": "clay_tile", "ceramic": "clay_tile",
    "slate": "slate", "eternit": "slate", "fibre_cement": "slate", "asbestos": "slate",
    "metal": "metal", "zinc": "metal", "copper": "metal", "steel": "metal",
    "tin": "metal", "aluminium": "metal", "sheet_metal": "metal",
    "tar_paper": "bitumen", "bitumen": "bitumen", "asphalt": "bitumen",
    "gravel": "bitumen", "membrane": "bitumen", "epdm": "bitumen", "plastic": "bitumen",
    "shingle": "shingle", "shingles": "shingle", "asphalt_shingle": "shingle",
    "wood": "wood", "thatch": "wood", "wood_shingle": "wood",
}

BDTOPO_WALL = {
    "1": "stone", "2": "stone", "3": "brick", "4": "stucco", "5": "wood",
    "6": "stucco", "7": "stucco", "8": "stucco", "9": "stucco",
}
BDTOPO_ROOF = {
    "1": "clay_tile", "2": "slate", "3": "metal", "4": "bitumen", "5": "wood",
    "6": "clay_tile", "9": "bitumen",
}


def geom_context(polys, roads, lat0, lon0):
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
    rtree = STRtree(roads) if roads else None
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
        ext = p.exterior.coords
        d2 = (cents[:, 0] - cents[i, 0]) ** 2 + (cents[:, 1] - cents[i, 1]) ** 2
        near30 = (d2 > 0) & (d2 <= 900.0)
        near60 = (d2 > 0) & (d2 <= 3600.0)
        dr = np.nan
        if rtree is not None:
            idx = rtree.nearest(p.centroid)
            dr = float(p.centroid.distance(roads[idx]))
        X[i] = [
            areas[i], perims[i], 4.0 * math.pi * areas[i] / max(perims[i] ** 2, 1e-6),
            elongs[i], max(3, len(ext) - 1), areas[i] / max(rareas[i], 1e-6),
            shorts[i], longs[i], len(adj[i]), comp[i],
            float(near30.sum()),
            float(np.median(areas[near60])) if near60.any() else areas[i],
            float(np.median(elongs[near60])) if near60.any() else elongs[i],
            dr,
        ]
    return X


def load_stac_index(theme, typ):
    cache = OUT / f"stac_{theme}_{typ}.json"
    if cache.exists():
        return json.loads(cache.read_text(encoding="utf-8"))
    cat = requests.get(f"https://stac.overturemaps.org/{OVERTURE_REL}/{theme}/{typ}/collection.json", timeout=30).json()
    hrefs = [l["href"] for l in cat.get("links", []) if l.get("rel") == "item"]
    sess = requests.Session()
    def one(h):
        d = sess.get(h, timeout=20).json()
        return {"bbox": d.get("bbox"), "url": (d.get("assets") or {}).get("aws", {}).get("href")}
    items = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=24) as ex:
        for res in ex.map(one, hrefs):
            if res["bbox"] and res["url"]:
                items.append(res)
    cache.write_text(json.dumps(items), encoding="utf-8")
    print(f"stac {theme}/{typ}: {len(items)} files indexed", flush=True)
    return items


def matching_urls(items, x0, y0, x1, y1):
    out = []
    for it in items:
        b = it["bbox"]
        if b[0] <= x1 and b[2] >= x0 and b[1] <= y1 and b[3] >= y0:
            out.append(it["url"])
    return out


def fetch_overture_city(city_tuple, b_idx, r_idx):
    cid, lat0, lon0, cc, split = city_tuple
    out_b = OUT / "overture_b" / f"{cid}.parquet"
    out_r = OUT / "overture_r" / f"{cid}.parquet"
    out_b.parent.mkdir(parents=True, exist_ok=True)
    out_r.parent.mkdir(parents=True, exist_ok=True)
    if out_b.exists() and out_r.exists():
        return cid, "cached"
    ky = 111320.0
    kx = ky * math.cos(math.radians(lat0))
    dlon = 1500.0 / kx
    dlat = 1500.0 / ky
    x0, x1 = lon0 - dlon, lon0 + dlon
    y0, y1 = lat0 - dlat, lat0 + dlat
    con = duckdb.connect()
    con.execute("LOAD httpfs; LOAD spatial; SET s3_region='us-west-2';")
    if not out_r.exists():
        urls = matching_urls(r_idx, x0 - 0.005, y0 - 0.005, x1 + 0.005, y1 + 0.005)
        if urls:
            ulist = "[" + ",".join(f"'{u}'" for u in urls) + "]"
            rq = f"""
            SELECT
                class, subclass,
                width_rules[1].value AS width_m,
                road_surface[1].value AS surface,
                speed_limits[1].max_speed.value AS speed_v,
                speed_limits[1].max_speed.unit AS speed_u,
                CAST(road_flags AS VARCHAR) AS flags_s,
                ST_AsWKB(geometry) AS geom_wkb
            FROM read_parquet({ulist})
            WHERE bbox.xmin >= {x0 - 0.005} AND bbox.xmax <= {x1 + 0.005}
              AND bbox.ymin >= {y0 - 0.005} AND bbox.ymax <= {y1 + 0.005}
              AND subtype = 'road'
            """
            rrows = con.execute(rq).fetchall()
        else:
            rrows = []
        pq.write_table(pa.table({
            "city": [cid] * len(rrows), "cc": [cc] * len(rrows), "split": [split] * len(rrows),
            "lat": [lat0] * len(rrows), "lon": [lon0] * len(rrows),
            "class": [r[0] for r in rrows], "subclass": [r[1] for r in rrows],
            "width_m": [r[2] for r in rrows], "surface": [r[3] for r in rrows],
            "speed_v": [r[4] for r in rrows], "speed_u": [r[5] for r in rrows],
            "flags_s": [r[6] for r in rrows], "geom_wkb": [bytes(r[7]) for r in rrows],
        }), out_r)
    if not out_b.exists():
        urls = matching_urls(b_idx, x0, y0, x1, y1)
        if urls:
            ulist = "[" + ",".join(f"'{u}'" for u in urls) + "]"
            bq = f"""
            SELECT
                height, num_floors, roof_shape, roof_material, facade_material, subtype, class,
                ST_AsWKB(geometry) AS geom_wkb
            FROM read_parquet({ulist})
            WHERE bbox.xmin >= {x0} AND bbox.xmax <= {x1}
              AND bbox.ymin >= {y0} AND bbox.ymax <= {y1}
              AND (height IS NOT NULL OR num_floors IS NOT NULL OR roof_shape IS NOT NULL
                   OR roof_material IS NOT NULL OR facade_material IS NOT NULL)
            """
            brows = con.execute(bq).fetchall()
        else:
            brows = []
        pq.write_table(pa.table({
            "city": [cid] * len(brows), "cc": [cc] * len(brows), "split": [split] * len(brows),
            "lat": [lat0] * len(brows), "lon": [lon0] * len(brows),
            "height": [r[0] for r in brows], "num_floors": [r[1] for r in brows],
            "roof_shape": [r[2] for r in brows], "roof_material": [r[3] for r in brows],
            "facade_material": [r[4] for r in brows], "subtype": [r[5] for r in brows],
            "class": [r[6] for r in brows], "geom_wkb": [bytes(r[7]) for r in brows],
        }), out_b)
    return cid, f"b={len(brows) if not out_b.exists() else 'ok'}"


def fetch_bdtopo_fr():
    out_p = OUT / "bdtopo_fr.parquet"
    if out_p.exists():
        print("bdtopo_fr cached", flush=True)
        return
    fr_cities = [c for c in CITIES if c[3] == "FR"]
    rows = []
    for cid, lat0, lon0, cc, split in fr_cities:
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        dlon = 800.0 / kx
        dlat = 800.0 / ky
        bbox = f"{lon0 - dlon:.5f},{lat0 - dlat:.5f},{lon0 + dlon:.5f},{lat0 + dlat:.5f},EPSG:4326"
        url = f"https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=BDTOPO_V3:batiment&OUTPUTFORMAT=application/json&COUNT=4000&BBOX={bbox}"
        try:
            r = requests.get(url, timeout=45)
            feats = r.json().get("features", [])
        except Exception as e:
            print(f"bdtopo {cid} err: {e}", flush=True)
            continue
        polys, props = [], []
        for f in feats:
            g = f.get("geometry")
            p = f.get("properties") or {}
            if not g:
                continue
            try:
                sg = shape(g)
                if sg.geom_type == "MultiPolygon":
                    sg = max(sg.geoms, key=lambda q: q.area)
                if sg.geom_type != "Polygon":
                    continue
                coords = [((x - lon0) * kx, (y - lat0) * ky) for x, y, *_ in sg.exterior.coords]
                lp = Polygon(coords).buffer(0)
                if lp.geom_type == "MultiPolygon":
                    lp = max(lp.geoms, key=lambda q: q.area)
                if lp.is_valid and 35.0 <= lp.area <= 20000.0:
                    polys.append(lp)
                    props.append(p)
            except Exception:
                continue
        if not polys:
            continue
        X = geom_context(polys, [], lat0, lon0)
        for i, p in enumerate(props):
            ht = p.get("hauteur")
            fl = p.get("nombre_d_etages")
            mw = str(p.get("materiaux_des_murs") or "").strip()
            mr = str(p.get("materiaux_de_la_toiture") or "").strip()
            w = BDTOPO_WALL.get(mw[:1]) if mw else None
            rm = BDTOPO_ROOF.get(mr[:1]) if mr else None
            if ht is not None and not (2.0 <= float(ht) <= 45.0):
                ht = None
            if fl is not None and not (1.0 <= float(fl) <= 20.0):
                fl = None
            if ht is None and fl is None and w is None and rm is None:
                continue
            rows.append((
                cid, cc, split, lat0, lon0,
                *[float(v) for v in X[i]],
                float(ht) if ht is not None else np.nan,
                float(fl) if fl is not None else np.nan,
                None, w, rm, None,
            ))
        print(f"bdtopo {cid}: {len(polys)} blds", flush=True)
    if rows:
        cols = ["city", "cc", "split", "lat", "lon",
                "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
                "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med", "dist_road",
                "height", "storeys", "roof_shape", "wall", "roof_material", "style"]
        pq.write_table(pa.table({c: [r[j] for r in rows] for j, c in enumerate(cols)}), out_p)
        print(f"saved bdtopo_fr: {len(rows)} rows", flush=True)


def fetch_osm_global():
    out_b = OUT / "osm_blds.parquet"
    out_s = OUT / "osm_streets.parquet"
    if out_b.exists() and out_s.exists():
        print("osm global cached", flush=True)
        return
    subset = [
        c for c in CITIES
        if c[0] in {
            "us_seattle", "us_portland", "us_sacramento", "us_sandiego", "us_pasadena",
            "us_phoenix", "us_tucson", "us_denver", "us_austin", "us_dallas", "us_houston",
            "us_chicago", "us_minneapolis", "us_columbus", "us_atlanta", "us_raleigh",
            "us_miami", "us_boston", "us_dc", "ca_toronto", "ca_vancouver",
            "uk_london", "uk_manchester", "uk_bristol", "fr_lyon", "fr_toulouse", "fr_lille",
            "de_berlin", "de_hamburg", "de_cologne", "de_stuttgart", "de_leipzig",
            "nl_amsterdam", "nl_utrecht", "ch_zurich", "ch_bern", "at_vienna",
            "it_milan", "it_bologna", "es_madrid", "es_valencia", "pl_warsaw", "pl_krakow",
            "se_stockholm", "fi_helsinki", "au_sydney", "au_melbourne", "jp_tokyo", "jp_osaka",
        }
    ]
    b_rows, s_rows = [], []
    endpoints = ["https://overpass-api.de/api/interpreter", "https://overpass.kumi.systems/api/interpreter"]
    for idx, (cid, lat0, lon0, cc, split) in enumerate(subset):
        cache = OUT / "osm_raw" / f"{cid}.json"
        cache.parent.mkdir(parents=True, exist_ok=True)
        if cache.exists():
            data = json.loads(cache.read_text(encoding="utf-8"))
        else:
            ky = 111320.0
            kx = ky * math.cos(math.radians(lat0))
            dlon = 1200.0 / kx
            dlat = 1200.0 / ky
            bb = f"{lat0 - dlat:.5f},{lon0 - dlon:.5f},{lat0 + dlat:.5f},{lon0 + dlon:.5f}"
            q = (
                f"[out:json][timeout:35];("
                f"way[\"building\"][\"building:material\"]({bb});"
                f"way[\"building\"][\"roof:material\"]({bb});"
                f"way[\"building\"][\"roof:shape\"]({bb});"
                f"way[\"highway\"~\"^(motorway|trunk|primary|secondary|tertiary|residential|unclassified|living_street)$\"]({bb});"
                f"way[\"highway\"~\"^(footway|path|cycleway|pedestrian)$\"]({bb});"
                f");out tags geom;"
            )
            data = None
            for ep in endpoints:
                try:
                    r = requests.post(ep, data={"data": q}, timeout=45, headers={"User-Agent": "hidden_neighborhood_research/1.0"})
                    if r.status_code == 200 and r.text.lstrip().startswith("{"):
                        data = r.json()
                        cache.write_text(r.text, encoding="utf-8")
                        break
                except Exception:
                    pass
                time.sleep(1.5)
            time.sleep(0.8)
            if not data:
                print(f"osm {cid} failed", flush=True)
                continue
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        to_xy = lambda lo, la: ((lo - lon0) * kx, (la - lat0) * ky)
        b_polys, b_tags, roads, foots = [], [], [], []
        for e in data.get("elements", []):
            t = e.get("tags") or {}
            g = e.get("geometry") or []
            if len(g) < 2:
                continue
            pts = [to_xy(q["lon"], q["lat"]) for q in g]
            if t.get("building") and len(pts) >= 4:
                p = Polygon(pts).buffer(0)
                if p.geom_type == "MultiPolygon":
                    p = max(p.geoms, key=lambda q: q.area)
                if p.is_valid and 35.0 <= p.area <= 20000.0:
                    b_polys.append(p)
                    b_tags.append(t)
            elif t.get("highway") in ("motorway", "trunk", "primary", "secondary", "tertiary", "residential", "unclassified", "living_street"):
                ln = LineString(pts)
                if ln.length >= 20.0:
                    roads.append((ln, t))
            elif t.get("highway") in ("footway", "path", "cycleway", "pedestrian"):
                ln = LineString(pts)
                if ln.length >= 10.0:
                    foots.append((ln, t))
        if b_polys:
            X = geom_context(b_polys, [r[0] for r in roads], lat0, lon0)
            for i, t in enumerate(b_tags):
                wm = WALL_MAP.get((t.get("building:material") or t.get("building:facade:material") or "").lower().split(";")[0].strip())
                rm = ROOF_MAT_MAP.get((t.get("roof:material") or "").lower().split(";")[0].strip())
                rs = ROOF_MAP.get((t.get("roof:shape") or "").lower().split(";")[0].strip())
                ht = np.nan
                try:
                    v = float(str(t.get("height", "")).split()[0].replace("m", ""))
                    if 2.0 <= v <= 60.0:
                        ht = v
                except Exception:
                    pass
                fl = np.nan
                try:
                    v = float(str(t.get("building:levels", "")).split()[0])
                    if 1.0 <= v <= 20.0:
                        fl = v
                except Exception:
                    pass
                if wm or rm or rs or np.isfinite(ht) or np.isfinite(fl):
                    b_rows.append((cid, cc, split, lat0, lon0, *[float(v) for v in X[i]], ht, fl, rs, wm, rm, None))
        if roads:
            rtree = STRtree([r[0] for r in roads])
            ftree = STRtree([f[0] for f in foots]) if foots else None
            btree = STRtree(b_polys) if b_polys else None
            for i, (ln, t) in enumerate(roads):
                w_val = np.nan
                if t.get("width"):
                    try:
                        v = float(str(t["width"]).split()[0].replace("m", "").replace(",", "."))
                        if 2.5 <= v <= 35.0:
                            w_val = v
                    except Exception:
                        pass
                sw_tag = (t.get("sidewalk") or "").lower()
                sw_l = (t.get("sidewalk:left") or t.get("sidewalk:both") or "").lower()
                sw_r = (t.get("sidewalk:right") or t.get("sidewalk:both") or "").lower()
                has_sw = -1
                if sw_tag in ("both", "left", "right", "yes", "separate"):
                    has_sw = 1
                elif sw_tag in ("no", "none"):
                    has_sw = 0
                elif sw_l in ("yes", "separate") or sw_r in ("yes", "separate"):
                    has_sw = 1
                elif sw_l in ("no", "none") and sw_r in ("no", "none"):
                    has_sw = 0
                if not np.isfinite(w_val) and has_sw < 0:
                    continue
                coords = list(ln.coords)
                p0, p1 = Point(coords[0]), Point(coords[-1])
                deg = sum(1 for j in rtree.query(ln.buffer(5.0)) if j != i and (p0.distance(roads[j][0]) < 5.0 or p1.distance(roads[j][0]) < 5.0))
                sep_foot = 0.0
                if ftree is not None:
                    for j in ftree.query(ln.buffer(10.0)):
                        if ln.distance(foots[j][0]) <= 10.0 and foots[j][0].length >= 12.0:
                            sep_foot = 1.0
                            break
                bld_cnt = 0
                if btree is not None:
                    bld_cnt = sum(1 for j in btree.query(ln.buffer(45.0)) if ln.distance(b_polys[j]) <= 40.0)
                bld_dens = bld_cnt / max(ln.length / 100.0, 0.5)
                lanes = np.nan
                try:
                    v = float(str(t.get("lanes", "")).split(";")[0])
                    if 1 <= v <= 12:
                        lanes = v
                except Exception:
                    pass
                ow = t.get("oneway")
                oneway = 1.0 if ow in ("yes", "1", "true", "-1") else (0.0 if ow == "no" else np.nan)
                spd = np.nan
                try:
                    raw = str(t.get("maxspeed", ""))
                    v = float(raw.split()[0])
                    if "mph" in raw.lower():
                        v *= 1.60934
                    if 5 <= v <= 140:
                        spd = v
                except Exception:
                    pass
                lt = t.get("lit")
                lit = 1.0 if lt in ("yes", "24/7", "automatic") else (0.0 if lt in ("no", "disused") else np.nan)
                unp = 1.0 if t.get("surface") in ("unpaved", "gravel", "dirt", "ground", "grass", "sand") else 0.0
                s_rows.append((cid, cc, split, lat0, lon0, t["highway"], ln.length, deg, sep_foot, bld_dens, lanes, oneway, spd, lit, unp, w_val, has_sw))
        if (idx + 1) % 10 == 0:
            print(f"osm {idx+1}/{len(subset)} blds={len(b_rows)} streets={len(s_rows)}", flush=True)
    if b_rows:
        cols = ["city", "cc", "split", "lat", "lon",
                "area", "perim", "compact", "elong", "n_verts", "rect_fill", "short_side", "long_side",
                "shared_walls", "row_len", "near_30m", "near_area_med", "near_elong_med", "dist_road",
                "height", "storeys", "roof_shape", "wall", "roof_material", "style"]
        pq.write_table(pa.table({c: [r[j] for r in b_rows] for j, c in enumerate(cols)}), out_b)
    if s_rows:
        scols = ["city", "cc", "split", "lat", "lon", "highway", "road_len", "junc_deg", "has_sep_foot", "bld_density",
                 "lanes", "oneway", "speed", "lit", "unpaved", "width_m", "has_sw"]
        pq.write_table(pa.table({c: [r[j] for r in s_rows] for j, c in enumerate(scols)}), out_s)
    print(f"saved osm: blds={len(b_rows)} streets={len(s_rows)}", flush=True)


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "all"
    if mode in ("all", "overture"):
        con = duckdb.connect()
        con.execute("INSTALL httpfs; INSTALL spatial;")
        b_idx = load_stac_index("buildings", "building")
        r_idx = load_stac_index("transportation", "segment")
        with concurrent.futures.ThreadPoolExecutor(max_workers=8) as ex:
            futs = [ex.submit(fetch_overture_city, c, b_idx, r_idx) for c in CITIES]
            done = 0
            for f in concurrent.futures.as_completed(futs):
                done += 1
                try:
                    cid, st = f.result()
                    if done % 5 == 0 or done == len(CITIES):
                        print(f"overture {done}/{len(CITIES)} ({cid}: {st})", flush=True)
                except Exception as e:
                    print(f"overture err: {e}", flush=True)
    if mode in ("all", "bdtopo"):
        fetch_bdtopo_fr()
    if mode in ("all", "osm"):
        fetch_osm_global()


if __name__ == "__main__":
    main()
