import io
import json
import math
import os
import sys
import time
from pathlib import Path

import cv2
import numpy as np
import pyarrow as pa
import pyarrow.parquet as pq
import requests
from PIL import Image
from shapely.geometry import Polygon, shape

OUT = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
OUT.mkdir(parents=True, exist_ok=True)

BGT_CITIES = [
    ("nl_amsterdam", 52.360, 4.890, "train"),
    ("nl_rotterdam", 51.920, 4.480, "train"),
    ("nl_groningen", 53.219, 6.566, "train"),
    ("nl_maastricht", 50.851, 5.691, "train"),
    ("nl_haarlem", 52.381, 4.637, "train"),
    ("nl_arnhem", 51.985, 5.911, "train"),
    ("nl_utrecht", 52.090, 5.120, "test"),
    ("nl_leiden", 52.160, 4.497, "test"),
]

BGT_SURF = {
    "gesloten verharding": "asphalt",
    "open verharding": "paving_stones",
    "half verhard": "gravel",
    "onverhard": "dirt",
}


def sample_poly_feats(img, poly, size, is_walk):
    if poly is None or poly.is_empty or poly.geom_type != "Polygon":
        return None
    area = float(poly.area)
    perim = float(poly.length)
    if area < 4.0 or perim < 1.0:
        return None
    mw = 2.0 * area / perim
    h, w = img.shape[:2]
    mpp = size / w
    minx, miny, maxx, maxy = poly.bounds
    c0 = max(1, int(math.floor(minx / mpp)))
    c1 = min(w - 2, int(math.ceil(maxx / mpp)))
    r0 = max(1, int(math.floor((size - maxy) / mpp)))
    r1 = min(h - 2, int(math.ceil((size - miny) / mpp)))
    if c1 <= c0 + 1 or r1 <= r0 + 1:
        return None
    crop = img[r0:r1 + 1, c0:c1 + 1, :3]
    mask = np.zeros((r1 - r0 + 1, c1 - c0 + 1), np.uint8)
    xy = np.asarray(poly.exterior.coords, np.float32)
    pts = np.stack([np.round(xy[:, 0] / mpp) - c0, np.round((size - xy[:, 1]) / mpp) - r0], 1).astype(np.int32)
    cv2.fillPoly(mask, [pts], 1)
    if mask.shape[0] > 4 and mask.shape[1] > 4:
        er = cv2.erode(mask, np.ones((3, 3), np.uint8))
        if er.sum() >= 12:
            mask = er
    ys, xs = np.nonzero(mask)
    if len(ys) < 9:
        return None
    rgb = crop[ys, xs].astype(np.float32) / 255.0
    lum = rgb.mean(1)
    ok = (lum >= 18.0 / 255.0) & (lum <= 238.0 / 255.0)
    if ok.sum() < 9 or ok.sum() * 2 < len(ys):
        return None
    rgb = rgb[ok]
    lum = lum[ok]
    mx = rgb.max(1)
    mn = rgb.min(1)
    sat = (mx - mn) / np.maximum(mx, 1e-4)
    gray = crop.mean(2).astype(np.float32) / 255.0
    gx = np.abs(gray[:, 2:] - gray[:, :-2])
    gy = np.abs(gray[2:, :] - gray[:-2, :])
    grad = np.zeros_like(gray)
    grad[1:-1, 1:-1] = 0.5 * (gx[1:-1, :] + gy[:, 1:-1])
    gm = float(grad[ys[ok], xs[ok]].mean())
    mr, mg, mb = rgb.mean(0)
    dr, dg, db = np.median(rgb, axis=0)
    sr, sg, sb = rgb.std(0)
    return [
        float(mr), float(mg), float(mb), float(dr), float(dg), float(db),
        float(sr), float(sg), float(sb), float(lum.mean()), float(lum.std()),
        float(sat.mean()), float(mr - mg), float(mr - mb), gm, area, mw, float(is_walk),
    ]


def fetch_bgt_surfaces():
    out_p = OUT / "bgt_surfaces.parquet"
    if out_p.exists():
        print("bgt_surfaces cached", flush=True)
        return
    size = 500.0
    px = 2000
    rows = []
    for cid, lat0, lon0, split in BGT_CITIES:
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        dlon = (size * 0.5) / kx
        dlat = (size * 0.5) / ky
        w0, s0, e0, n0 = lon0 - dlon, lat0 - dlat, lon0 + dlon, lat0 + dlat
        wms = (
            "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0?"
            f"SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS=Actueel_orthoHR"
            f"&CRS=EPSG:4326&BBOX={s0:.6f},{w0:.6f},{n0:.6f},{e0:.6f}&WIDTH={px}&HEIGHT={px}&FORMAT=image/jpeg"
        )
        try:
            r = requests.get(wms, timeout=45)
            r.raise_for_status()
            img = np.asarray(Image.open(io.BytesIO(r.content)).convert("RGB"))
        except Exception as e:
            print(f"bgt wms {cid} err: {e}", flush=True)
            continue
        url = f"https://api.pdok.nl/lv/bgt/ogc/v1/collections/wegdeel/items?f=json&bbox={w0:.6f},{s0:.6f},{e0:.6f},{n0:.6f}&limit=1000"
        feats = []
        while url and len(feats) < 4000:
            try:
                d = requests.get(url, timeout=30).json()
            except Exception:
                break
            feats.extend(d.get("features", []))
            nxt = [l["href"] for l in d.get("links", []) if l.get("rel") == "next"]
            url = nxt[0] if nxt else None
        cnt = 0
        for f in feats:
            p = f.get("properties") or {}
            if p.get("eind_registratie"):
                continue
            lbl = BGT_SURF.get((p.get("fysiek_voorkomen") or "").lower())
            if not lbl:
                continue
            fn = (p.get("functie") or "").lower()
            is_walk = 1 if ("voetpad" in fn or "voetgangersgebied" in fn) else 0
            try:
                sg = shape(f["geometry"])
                if sg.geom_type == "MultiPolygon":
                    sg = max(sg.geoms, key=lambda q: q.area)
                if sg.geom_type != "Polygon":
                    continue
                coords = [((x - lon0) * kx + size * 0.5, (y - lat0) * ky + size * 0.5) for x, y, *_ in sg.exterior.coords]
                lp = Polygon(coords).buffer(0)
                if lp.geom_type == "MultiPolygon":
                    lp = max(lp.geoms, key=lambda q: q.area)
                fs = sample_poly_feats(img, lp, size, is_walk)
                if fs is not None:
                    rows.append((cid, split, "NL", lat0, lon0, lbl, *fs))
                    cnt += 1
            except Exception:
                continue
        print(f"bgt_surfaces {cid}: {cnt} polys", flush=True)
    if rows:
        fnames = [
            "mean_r", "mean_g", "mean_b", "med_r", "med_g", "med_b",
            "std_r", "std_g", "std_b", "lum_mean", "lum_std", "sat_mean",
            "rg_diff", "rb_diff", "grad_mean", "area", "mean_width", "is_walk",
        ]
        cols = ["site", "split", "cc", "lat", "lon", "y"] + fnames
        pq.write_table(pa.table({c: [r[j] for r in rows] for j, c in enumerate(cols)}), out_p)
        print(f"saved bgt_surfaces: {len(rows)} rows", flush=True)


def fetch_us_property_samples():
    from huggingface_hub import hf_hub_download
    out_p = OUT / "us_real_estate_sample.parquet"
    if out_p.exists():
        print("us_real_estate_sample cached", flush=True)
        return
    states = [
        ("OR", "train"), ("WA", "train"), ("CA", "train"), ("AZ", "train"),
        ("CO", "train"), ("TX", "train"), ("IL", "train"), ("MN", "train"),
        ("OH", "train"), ("GA", "train"), ("FL", "train"), ("NC", "train"),
        ("PA", "train"), ("NY", "train"), ("MA", "train"),
        ("UT", "test"), ("NV", "test"), ("WI", "test"), ("VA", "test"), ("TN", "test"),
    ]
    import duckdb
    con = duckdb.connect()
    parts = []
    for st, sp in states:
        try:
            p = hf_hub_download("realestatedataset/us-property-records", f"state={st}.parquet", repo_type="dataset")
            excl = "AND NOT (lat BETWEEN 37.15 AND 37.45 AND lng BETWEEN -122.15 AND -121.75)" if st == "CA" else ""
            q = f"""
            SELECT
                state, '{sp}' AS split, city, lat, lng, property_type,
                beds, baths, sqft, lot_sqft, year_built,
                COALESCE(garage, FALSE) AS has_garage,
                COALESCE(basement, FALSE) AS has_basement,
                COALESCE(pool, FALSE) AS has_pool,
                COALESCE(fireplace, FALSE) AS has_fireplace
            FROM read_parquet('{p}')
            WHERE lat IS NOT NULL AND lng IS NOT NULL
              AND sqft BETWEEN 300 AND 12000
              AND beds BETWEEN 0 AND 10
              AND property_type IN ('single_family', 'townhouse', 'condo', 'multi_family', 'apartment')
              {excl}
            USING SAMPLE 15000 ROWS (reservoir, 42)
            """
            tbl = con.execute(q).fetch_arrow_table()
            parts.append(tbl)
            print(f"us_prop {st} ({sp}): {tbl.num_rows} rows", flush=True)
        except Exception as e:
            print(f"us_prop {st} err: {e}", flush=True)
    if parts:
        full = pa.concat_tables(parts)
        pq.write_table(full, out_p)
        print(f"saved us_real_estate_sample: {full.num_rows} rows across {len(parts)} states", flush=True)


def parse_wall(s):
    s = (s or "").lower()
    if any(k in s for k in ("brick", "br ", "masonry", "cb", "block")):
        return "brick"
    if any(k in s for k in ("stone", "st ", "granite", "limestone")):
        return "stone"
    if any(k in s for k in ("stucco", "plaster", "eifs", "concrete", "conc", "cement", "adobe")):
        return "stucco"
    if any(k in s for k in ("wood", "frame", "siding", "vinyl", "alum", "clap", "shingle", "cedar", "hardie", "fiber", "metal", "steel")):
        return "wood"
    return None


def parse_roof_mat(s):
    s = (s or "").lower()
    if any(k in s for k in ("shingle", "comp", "asphalt", "arch")):
        return "shingle"
    if any(k in s for k in ("tile", "clay", "terra", "conc", "mission", "barrel")):
        return "clay_tile"
    if any(k in s for k in ("metal", "steel", "tin", "alum", "copper", "seam")):
        return "metal"
    if any(k in s for k in ("slate", "asbest")):
        return "slate"
    if any(k in s for k in ("tar", "gravel", "built", "flat", "roll", "epdm", "tpo", "membr", "bitum", "rubber")):
        return "bitumen"
    if any(k in s for k in ("wood", "shake", "cedar")):
        return "wood"
    return None


def fetch_us_cama_extra():
    out_p = OUT / "us_cama_extra.parquet"
    if out_p.exists():
        print("us_cama_extra cached", flush=True)
        return
    rows = []
    try:
        url = "https://datacatalog.cookcountyil.gov/resource/x54s-btds.json?$limit=15000&$where=year='2025' AND char_ext_wall IS NOT NULL"
        r = requests.get(url, timeout=45)
        if r.status_code == 200:
            data = r.json()
            wall_code = {"1": "wood", "2": "brick", "3": "brick", "4": "stucco"}
            roof_code = {"1": "shingle", "2": "bitumen", "3": "slate", "4": "wood", "5": "clay_tile", "6": "bitumen"}
            for d in data:
                w = wall_code.get(str(d.get("char_ext_wall", "")).strip()) or parse_wall(str(d.get("char_ext_wall", "")))
                rm = roof_code.get(str(d.get("char_roof_cnst", "")).strip()) or parse_roof_mat(str(d.get("char_roof_cnst", "")))
                try:
                    sf = float(d.get("char_bldg_sf") or 0)
                except Exception:
                    sf = 0.0
                if sf < 400 or sf > 15000:
                    continue
                area_m2 = sf * 0.092903
                fl = np.nan
                try:
                    t = str(d.get("char_type_resd") or "")
                    if "1" in t:
                        fl = 1.0
                    elif "2" in t:
                        fl = 2.0
                    elif "3" in t:
                        fl = 3.0
                except Exception:
                    pass
                rows.append(("us_cook_il", "US", "train", 41.88, -87.68, area_m2 / max(fl if np.isfinite(fl) else 1.5, 1.0), fl, w, rm))
            print(f"cook_il: {len(rows)} rows", flush=True)
    except Exception as e:
        print(f"cook_il err: {e}", flush=True)
    counties = json.loads((Path(__file__).resolve().parents[1] / "crates/area_describer/models/counties.json").read_text())
    targets = [c for c in counties if (c.get("wall") or c.get("roof")) and c["id"] != "ca_city_of_sunnyvale"]
    for c in targets:
        cid = c["id"]
        lat0 = 0.5 * (c["bbox"][0] + c["bbox"][2])
        lon0 = 0.5 * (c["bbox"][1] + c["bbox"][3])
        sp = "test" if cid in ("co_broomfield", "sc_lexington") else "train"
        flds = [x for x in [c.get("wall"), c.get("roof"), c.get("storeys")] if x]
        try:
            r = requests.get(
                c["url"].rstrip("/") + "/query",
                params={"where": "1=1", "outFields": ",".join(flds), "returnGeometry": "true", "outSR": "4326", "resultRecordCount": "2000", "f": "json"},
                timeout=30,
            )
            feats = r.json().get("features", [])
        except Exception as e:
            print(f"county {cid} err: {e}", flush=True)
            continue
        added = 0
        ky = 111320.0
        kx = ky * math.cos(math.radians(lat0))
        for f in feats:
            a = f.get("attributes") or {}
            w = parse_wall(str(a.get(c["wall"]))) if c.get("wall") else None
            rm = parse_roof_mat(str(a.get(c["roof"]))) if c.get("roof") else None
            fl = np.nan
            if c.get("storeys"):
                try:
                    v = float(a.get(c["storeys"]))
                    if 1.0 <= v <= 10.0:
                        fl = v
                except Exception:
                    pass
            if not (w or rm or np.isfinite(fl)):
                continue
            lot_area = np.nan
            g = f.get("geometry") or {}
            rings = g.get("rings")
            if rings and len(rings[0]) >= 3:
                try:
                    lp = Polygon([((p[0] - lon0) * kx, (p[1] - lat0) * ky) for p in rings[0]])
                    if 50.0 <= lp.area <= 100000.0:
                        lot_area = float(lp.area)
                except Exception:
                    pass
            rows.append((cid, "US", sp, lat0, lon0, lot_area, fl, w, rm))
            added += 1
        print(f"county {cid}: {added} rows", flush=True)
    if rows:
        cols = ["city", "cc", "split", "lat", "lon", "area_or_lot", "storeys", "wall", "roof_material"]
        pq.write_table(pa.table({c: [r[j] for r in rows] for j, c in enumerate(cols)}), out_p)
        print(f"saved us_cama_extra: {len(rows)} rows", flush=True)


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else "all"
    if mode in ("all", "bgt"):
        fetch_bgt_surfaces()
    if mode in ("all", "usprop"):
        fetch_us_property_samples()
    if mode in ("all", "cama"):
        fetch_us_cama_extra()


if __name__ == "__main__":
    main()
