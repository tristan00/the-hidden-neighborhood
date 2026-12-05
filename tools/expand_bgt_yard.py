import io
import math
import os
import sys
from pathlib import Path

import cv2
import numpy as np
import requests
from PIL import Image
from shapely.geometry import LineString, Polygon, shape

sys.path.insert(0, str(Path(__file__).parent / "yard"))
from targets import A, AREAS, LINES, POINTS

OUT = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded" / "bgt_yard"
OUT.mkdir(parents=True, exist_ok=True)

BGT_TILES = [
    ("bgt_amsterdam", 52.352, 4.865, "train"),
    ("bgt_rotterdam", 51.945, 4.495, "train"),
    ("bgt_groningen", 53.205, 6.575, "train"),
    ("bgt_maastricht", 50.842, 5.715, "train"),
    ("bgt_haarlem", 52.392, 4.645, "train"),
    ("bgt_arnhem", 51.995, 5.905, "train"),
    ("bgt_utrecht", 52.078, 5.135, "test"),
    ("bgt_leiden", 52.152, 4.485, "test"),
]

SIZE = 600.0
RES = 0.2
N = int(SIZE / RES)
MARKS = LINES + POINTS
M = len(MARKS)


def fetch_ogc(coll, bbox):
    w0, s0, e0, n0 = bbox
    url = f"https://api.pdok.nl/lv/bgt/ogc/v1/collections/{coll}/items?f=json&bbox={w0:.6f},{s0:.6f},{e0:.6f},{n0:.6f}&limit=1000"
    feats = []
    while url and len(feats) < 8000:
        r = requests.get(url, timeout=30)
        if r.status_code != 200:
            break
        d = r.json()
        feats.extend(d.get("features", []))
        nxt = [l["href"] for l in d.get("links", []) if l.get("rel") == "next"]
        url = nxt[0] if nxt else None
    return [f for f in feats if not (f.get("properties") or {}).get("eind_registratie")]


def fetch_wms(url, layer, bbox, px):
    w0, s0, e0, n0 = bbox
    half = px // 2
    mx, my = 0.5 * (w0 + e0), 0.5 * (s0 + n0)
    out = np.zeros((px, px, 3), np.uint8)
    quads = [
        (0, 0, w0, my, mx, n0),
        (0, half, mx, my, e0, n0),
        (half, 0, w0, s0, mx, my),
        (half, half, mx, s0, e0, my),
    ]
    for r0, c0, qw, qs, qe, qn in quads:
        full = (
            f"{url}?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}"
            f"&CRS=EPSG:4326&BBOX={qs:.6f},{qw:.6f},{qn:.6f},{qe:.6f}&WIDTH={half}&HEIGHT={half}&FORMAT=image/jpeg"
        )
        r = requests.get(full, timeout=60)
        r.raise_for_status()
        out[r0:r0 + half, c0:c0 + half] = np.asarray(Image.open(io.BytesIO(r.content)).convert("RGB"))
    return out


def poly_pts(geom, lon0, lat0, kx, ky, size, n):
    mpp = size / n
    out = []
    polys = list(geom.geoms) if geom.geom_type == "MultiPolygon" else ([geom] if geom.geom_type == "Polygon" else [])
    for p in polys:
        xy = np.array([((x - lon0) * kx + size * 0.5, (y - lat0) * ky + size * 0.5) for x, y, *_ in p.exterior.coords], np.float32)
        pts = np.stack([np.round(xy[:, 0] / mpp), np.round((size - xy[:, 1]) / mpp)], 1).astype(np.int32)
        out.append(pts)
    return out


def line_pts(geom, lon0, lat0, kx, ky, size, n):
    mpp = size / n
    out = []
    lines = list(geom.geoms) if geom.geom_type == "MultiLineString" else ([geom] if geom.geom_type == "LineString" else [])
    for ln in lines:
        xy = np.array([((x - lon0) * kx + size * 0.5, (y - lat0) * ky + size * 0.5) for x, y, *_ in ln.coords], np.float32)
        pts = np.stack([np.round(xy[:, 0] / mpp), np.round((size - xy[:, 1]) / mpp)], 1).astype(np.int32)
        out.append(pts)
    return out


def build_tile(name, lat0, lon0, split):
    d = OUT / name
    d.mkdir(parents=True, exist_ok=True)
    pf = d / "yard_pack_sharp.npy"
    mf = d / "yard_pack_sharp_meta.npz"
    if pf.exists() and mf.exists():
        print(f"{name}: cached", flush=True)
        return
    ky = 111320.0
    kx = ky * math.cos(math.radians(lat0))
    dlon = (SIZE * 0.5) / kx
    dlat = (SIZE * 0.5) / ky
    bbox = (lon0 - dlon, lat0 - dlat, lon0 + dlon, lat0 + dlat)
    rgb = fetch_wms("https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", "Actueel_orthoHR", bbox, N)
    cir = fetch_wms("https://service.pdok.nl/hwh/luchtfotocir/wms/v1_0", "Actueel_ortho25IR", bbox, N)
    nir = cir[..., 0]
    t_raw = np.zeros((N, N), np.int32)
    bld_mask = np.zeros((N, N), np.uint8)
    rd_mask = np.zeros((N, N), np.uint8)
    marks = np.zeros((M, N, N), np.uint8)
    for f in fetch_ogc("begroeidterreindeel", bbox):
        fv = ((f.get("properties") or {}).get("fysiek_voorkomen") or "").lower()
        bit = A["shrub"] if any(k in fv for k in ("struik", "heester", "haag")) else (A["canopy"] if "bos" in fv else A["lawn"])
        for pts in poly_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.fillPoly(t_raw, [pts], int(bit))
    for f in fetch_ogc("onbegroeidterreindeel", bbox):
        fv = ((f.get("properties") or {}).get("fysiek_voorkomen") or "").lower()
        bit = A["bare"] if any(k in fv for k in ("zand", "onverhard")) else (A["patio"] | A["walk"] | A["driveway"] | A["lawn"])
        for pts in poly_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.fillPoly(t_raw, [pts], int(bit))
    for f in fetch_ogc("waterdeel", bbox):
        for pts in poly_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.fillPoly(t_raw, [pts], int(A["water"]))
    for f in fetch_ogc("wegdeel", bbox):
        fn = ((f.get("properties") or {}).get("functie") or "").lower()
        if "voetpad" in fn or "voetganger" in fn or "fietspad" in fn:
            bit = A["walk"]
            is_rd = False
        elif "parkeer" in fn:
            bit = A["parking"]
            is_rd = False
        elif "inrit" in fn or "oprit" in fn:
            bit = A["driveway"]
            is_rd = False
        else:
            bit = A["street"]
            is_rd = True
        for pts in poly_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.fillPoly(t_raw, [pts], int(bit))
            if is_rd:
                cv2.fillPoly(rd_mask, [pts], 1)
    for f in fetch_ogc("pand", bbox):
        g = shape(f["geometry"])
        for pts in poly_pts(g, lon0, lat0, kx, ky, SIZE, N):
            area_px = cv2.contourArea(pts)
            bit = A["outbuilding"] if area_px * RES * RES < 35.0 else A["house"]
            cv2.fillPoly(t_raw, [pts], int(bit))
            cv2.fillPoly(bld_mask, [pts], 1)
    for f in fetch_ogc("scheiding_lijn", bbox):
        tp = ((f.get("properties") or {}).get("type") or "").lower()
        mi = LINES.index("wall") if "muur" in tp else LINES.index("fence")
        for pts in line_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.polylines(marks[mi], [pts], False, 1, thickness=3)
    for f in fetch_ogc("vegetatieobject_lijn", bbox):
        mi = LINES.index("hedge")
        for pts in line_pts(shape(f["geometry"]), lon0, lat0, kx, ky, SIZE, N):
            cv2.polylines(marks[mi], [pts], False, 1, thickness=4)
    t_raw = np.where(rgb.sum(-1) == 0, 0, t_raw)
    values, t = np.unique(t_raw, return_inverse=True)
    out = np.empty((N, N, 9), np.uint8)
    out[..., :3] = rgb
    out[..., 3] = nir
    out[..., 4] = 0
    out[..., 5] = bld_mask | (rd_mask << 1)
    out[..., 6] = t.reshape(N, N)
    mp = np.packbits(marks, axis=0)
    out[..., 7:9] = np.moveaxis(mp, 0, -1)
    fg_bits = A["driveway"] | A["walk"] | A["parking"] | A["outbuilding"]
    fg = (t_raw[::15, ::15] > 0) & ((t_raw[::15, ::15] & ~fg_bits) == 0)
    pts = np.argwhere(fg).astype(np.uint16) * 15
    np.save(pf, out)
    np.savez(mf, values=values, nir=255, fg=pts, known=np.array(["fence", "wall", "hedge"], dtype=str), split=split)
    print(f"{name} ({split}): packed {N}x{N} vals={len(values)} fg={len(pts)}", flush=True)


def main():
    for name, lat0, lon0, split in BGT_TILES:
        try:
            build_tile(name, lat0, lon0, split)
        except Exception as e:
            print(f"{name} err: {e}", flush=True)


if __name__ == "__main__":
    main()
