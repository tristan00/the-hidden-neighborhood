"""Download everything for the lot experiment, per area: parcels (the labels), the aerial photo, elevation (NL, FR)
and Overture vectors. Each area becomes files in DATA/areas/<id>/:

  parcels.pkl   [(shapely polygon in local metres, {attrs})]
  photo.npy     uint8 (PX, PX, 3), 0.5 m, row 0 north
  ndsm.npy      float16 (PX, PX): surface minus terrain, metres; NaN where no data
  vectors.pkl   {"buildings": [(geom, dataset)], "segments": [(geom, subtype, class)], "barriers": [(geom, class)],
                 "land_use": [(geom, subtype, class)]}

python tools/lots/fetch.py [parcels|photo|elev|vectors|all] [--area ID] [--workers N]
"""

import argparse
import logging
import warnings
import io
import json
import pickle
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed

import numpy as np
from PIL import Image
from shapely import wkb as swkb
from shapely.geometry import shape
from shapely.ops import transform

from common import CPX, PX, SIZE, Area, areas, get

# ---------------------------------------------------------------------------------------------------- parcels
PARCELS = {
    "nl": ("wfs", "https://service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0", "kadastralekaart:Perceel", 1000),
    "fr": ("wfs", "https://data.geopf.fr/wfs/ows", "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle", 1000),
    "us": ("arcgis", "https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0", "USE_CODE", 2000),
    "au": ("arcgis", "https://portal.spatial.nsw.gov.au/server/rest/services/NSW_Land_Parcel_Property_Theme/FeatureServer/8", "classsubtype", 2000),
}


def _parcel_pages(region, bbox):
    kind, url, what, page = PARCELS[region]
    s, w, n, e = bbox
    off = 0
    while True:
        if kind == "wfs":
            params = {"SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": what, "OUTPUTFORMAT": "application/json",
                      "SRSNAME": "EPSG:4326", "BBOX": f"{s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326", "COUNT": page, "STARTINDEX": off}
            j = json.loads(get(url, params, check=json.loads))
        else:
            params = {"where": "1=1", "geometry": f"{w:.6},{s:.6},{e:.6},{n:.6}", "geometryType": "esriGeometryEnvelope", "inSR": 4326,
                      "spatialRel": "esriSpatialRelIntersects", "outFields": what, "outSR": 4326, "geometryPrecision": 7,
                      "resultOffset": off, "resultRecordCount": page, "orderByFields": "OBJECTID", "f": "geojson"}
            j = json.loads(get(url + "/query", params, check=json.loads))
            if "error" in j:
                raise RuntimeError(str(j["error"])[:200])
        feats = j.get("features") or []
        yield feats
        more = j.get("exceededTransferLimit") or (j.get("properties") or {}).get("exceededTransferLimit") or (kind == "wfs" and len(feats) >= page)
        if not feats or not more:
            return
        off += len(feats)


def fetch_parcels(a: Area):
    out = a.dir / "parcels.pkl"
    if out.exists():
        return "cached"
    seen, polys = set(), []
    for _, _, bbox in a.chunks():
        for feats in _parcel_pages(a.region, bbox):
            for f in feats:
                if not f.get("geometry"):
                    continue
                g = shape(f["geometry"])
                key = g.wkb
                if key in seen:
                    continue
                seen.add(key)
                g = transform(lambda x, y, z=None: a.to_local(x, y), g)
                if not g.is_valid:
                    g = g.buffer(0)
                polys.append((g, {k: v for k, v in (f.get("properties") or {}).items() if k in ("USE_CODE", "classsubtype")}))
    pickle.dump(polys, open(out, "wb"))
    return f"{len(polys)} parcels"


# ---------------------------------------------------------------------------------------------------- photo
def _img(b):
    im = Image.open(io.BytesIO(b)).convert("RGB")
    if im.size != (CPX, CPX):
        im = im.resize((CPX, CPX), Image.BILINEAR)
    return np.asarray(im)


def _wms13(url, layer, bbox, fmt="image/jpeg", style=""):
    s, w, n, e = bbox
    return get(url, {"SERVICE": "WMS", "VERSION": "1.3.0", "REQUEST": "GetMap", "LAYERS": layer, "STYLES": style, "CRS": "EPSG:4326",
                     "BBOX": f"{s:.7},{w:.7},{n:.7},{e:.7}", "WIDTH": CPX, "HEIGHT": CPX, "FORMAT": fmt})


def _naip(bbox):
    s, w, n, e = bbox
    j = json.loads(get("https://planetarycomputer.microsoft.com/api/stac/v1/search", {"collections": "naip", "bbox": f"{w:.6},{s:.6},{e:.6},{n:.6}", "limit": 100}))
    items = j.get("features") or []
    if not items:
        raise RuntimeError("no NAIP item")
    year = max(i["properties"]["datetime"][:4] for i in items)
    img = np.zeros((CPX, CPX, 3), np.uint8)
    for it in [i for i in items if i["properties"]["datetime"][:4] == year]:
        b = get(f"https://planetarycomputer.microsoft.com/api/data/v1/item/bbox/{w:.7},{s:.7},{e:.7},{n:.7}/{CPX}x{CPX}.jpg",
                {"collection": "naip", "item": it["id"], "assets": "image", "asset_bidx": "image|1,2,3"})
        x = _img(b)
        hole = img.sum(2) < 10
        img[hole] = x[hole]
    return img


def _nsw(bbox):
    """In quarters: the NSW server answers 500 to 2000 px exports under load."""
    s, w, n, e = bbox
    h = CPX // 2
    img = np.zeros((CPX, CPX, 3), np.uint8)
    for qr in range(2):
        for qc in range(2):
            qs, qn = n - (qr + 1) * (n - s) / 2, n - qr * (n - s) / 2
            qw, qe = w + qc * (e - w) / 2, w + (qc + 1) * (e - w) / 2
            wpx = max(1, round(h * (qe - qw) / (qn - qs)))
            b = get("https://maps.six.nsw.gov.au/arcgis/rest/services/public/NSW_Imagery/MapServer/export",
                    {"bbox": f"{qw:.7},{qs:.7},{qe:.7},{qn:.7}", "bboxSR": 4326, "imageSR": 4326, "size": f"{wpx},{h}", "format": "jpg", "f": "image"},
                    tries=6, check=_is_img)
            im = Image.open(io.BytesIO(b)).convert("RGB").resize((h, h), Image.BILINEAR)
            img[qr * h:(qr + 1) * h, qc * h:(qc + 1) * h] = np.asarray(im)
    return img


def _is_img(b):
    Image.open(io.BytesIO(b)).verify()


PHOTO = {
    "nl": lambda bb: _img(_wms13("https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", "Actueel_orthoHR", bb)),
    "fr": lambda bb: _img(_wms13("https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS", bb)),
    "us": _naip,
    "au": _nsw,
}


def _nsw_tiles(a: Area):
    """The whole area from the NSW imagery tile cache (Web Mercator zoom 18, about 0.5 m here), fetched in parallel and
    resampled onto the area's grid. The export endpoint answers too slowly for 3 km squares."""
    import math

    import cv2

    z = 18
    n = 2 ** z
    mx = lambda lon: (lon + 180) / 360 * n * 256
    my = lambda lat: (1 - math.asinh(math.tan(math.radians(lat))) / math.pi) / 2 * n * 256
    s, w, nn, e = a.bbox()
    x0, x1 = int(mx(w) // 256), int(mx(e) // 256)
    y0, y1 = int(my(nn) // 256), int(my(s) // 256)
    mosaic = np.zeros(((y1 - y0 + 1) * 256, (x1 - x0 + 1) * 256, 3), np.uint8)
    url = "https://maps.six.nsw.gov.au/arcgis/rest/services/public/NSW_Imagery/MapServer/tile/{}/{}/{}"

    def one(tx, ty):
        b = get(url.format(z, ty, tx), tries=6, check=_is_img)
        return tx, ty, np.asarray(Image.open(io.BytesIO(b)).convert("RGB"))

    with ThreadPoolExecutor(8) as ex:
        for tx, ty, im in ex.map(lambda t: one(*t), [(tx, ty) for ty in range(y0, y1 + 1) for tx in range(x0, x1 + 1)]):
            mosaic[(ty - y0) * 256:(ty - y0 + 1) * 256, (tx - x0) * 256:(tx - x0 + 1) * 256] = im
    # Output pixel centres -> lat/lon -> mosaic pixel.
    cols = (np.arange(PX) + 0.5) * (SIZE / PX)
    rows = SIZE - (np.arange(PX) + 0.5) * (SIZE / PX)
    lon = a.lon + (cols - SIZE / 2) / a.kx
    lat = a.lat + (rows - SIZE / 2) / a.ky
    # Offsets taken in float64: global pixel numbers at zoom 18 (~6.7e7) are too big for float32.
    mapx = (np.array([mx(v) for v in lon], np.float64) - x0 * 256).astype(np.float32)
    mapy = (np.array([my(v) for v in lat], np.float64) - y0 * 256).astype(np.float32)
    MX = np.broadcast_to(mapx[None, :], (PX, PX)).astype(np.float32)
    MY = np.broadcast_to(mapy[:, None], (PX, PX)).astype(np.float32)
    return cv2.remap(mosaic, MX, MY, cv2.INTER_LINEAR)


def fetch_photo(a: Area):
    out = a.dir / "photo.npy"
    if out.exists():
        return "cached"
    if a.region == "au":
        img = _nsw_tiles(a)
        np.save(out, img)
        return f"photo mean {img.mean():.0f} (tiles)"
    img = np.zeros((PX, PX, 3), np.uint8)
    for c, r, bb in a.chunks():
        img[r * CPX:(r + 1) * CPX, c * CPX:(c + 1) * CPX] = PHOTO[a.region](bb)
    np.save(out, img)
    return f"photo mean {img.mean():.0f}"


# ---------------------------------------------------------------------------------------------------- elevation
def _tiff(b):
    import tifffile

    if not b[:4] in (b"II*\x00", b"MM\x00*"):
        raise RuntimeError(f"not a TIFF: {b[:120]!r}")
    v = tifffile.imread(io.BytesIO(b)).astype(np.float32)
    if v.ndim == 3:
        v = v[..., 0] if v.shape[-1] < v.shape[0] else v[0]
    v[(v < -1000) | (v > 10000)] = np.nan
    if v.shape != (CPX, CPX):
        v = np.asarray(Image.fromarray(v).resize((CPX, CPX), Image.BILINEAR))
    return v


def _ahn(cov, bbox):
    s, w, n, e = bbox
    url = ("https://service.pdok.nl/rws/ahn/wcs/v1_0?SERVICE=WCS&VERSION=2.0.1&REQUEST=GetCoverage&COVERAGEID=" + cov +
           f"&FORMAT=image/tiff&SUBSET=x({w:.7},{e:.7})&SUBSET=y({s:.7},{n:.7})&SUBSETTINGCRS=http://www.opengis.net/def/crs/EPSG/0/4326"
           "&OUTPUTCRS=http://www.opengis.net/def/crs/EPSG/0/3857")
    return _tiff(get(url))


ELEV = {
    "nl": lambda bb: (_ahn("dsm_05m", bb), _ahn("dtm_05m", bb)),
    "fr": lambda bb: (_tiff(_wms13("https://data.geopf.fr/wms-r/wms", "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES.MNS", bb, "image/geotiff", "normal")),
                      _tiff(_wms13("https://data.geopf.fr/wms-r/wms", "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES", bb, "image/geotiff", "normal"))),
}


def fetch_elev(a: Area):
    if a.region not in ELEV:
        return "no source"
    out = a.dir / "ndsm.npy"
    if out.exists():
        return "cached"
    nd = np.full((PX, PX), np.nan, np.float32)
    for c, r, bb in a.chunks():
        dsm, dtm = ELEV[a.region](bb)
        gap = ~np.isfinite(dtm)  # AHN's terrain model leaves buildings and water empty: fill from the nearest ground
        if gap.any() and not gap.all():
            from scipy.ndimage import distance_transform_edt

            idx = distance_transform_edt(gap, return_distances=False, return_indices=True)
            dtm = dtm[tuple(idx)]
        nd[r * CPX:(r + 1) * CPX, c * CPX:(c + 1) * CPX] = dsm - dtm
    np.save(out, nd.astype(np.float16))
    return f"ndsm valid {np.isfinite(nd).mean():.0%}, mean {np.nanmean(nd):.1f} m"


# ---------------------------------------------------------------------------------------------------- vectors (Overture)
_ov = {}


def _overture():
    import threading

    import duckdb

    if "files" not in _ov:
        rel = json.loads(get("https://stac.overturemaps.org/catalog.json"))["latest"]
        d = duckdb.connect()
        d.sql("INSTALL httpfs; LOAD httpfs; SET s3_region='us-west-2'; SET enable_http_metadata_cache=true;")
        _ov["rel"] = rel
        _ov["files"] = d.sql(f"SELECT collection, bbox, assets.aws.alternate.s3.href FROM read_parquet('https://stac.overturemaps.org/{rel}/collections.parquet')").fetchall()
        _ov["db"] = d
        _ov["lock"] = threading.Lock()
    return _ov


def fetch_vectors(a: Area):
    out = a.dir / "vectors.pkl"
    if out.exists():
        return "cached"
    ov = _overture()
    s, w, n, e = a.bbox(-50, -50, SIZE + 50, SIZE + 50)
    queries = {
        "buildings": ("building", "sources[1].dataset", ""),
        "segments": ("segment", "subtype, class", ""),
        "barriers": ("infrastructure", "class", "AND subtype = 'barrier'"),
        "land_use": ("land_use", "subtype, class", ""),
    }
    res = {}
    loc = lambda g: transform(lambda x, y, z=None: a.to_local(x, y), g)
    for key, (coll, cols, extra) in queries.items():
        files = [h for c, b, h in ov["files"] if c == coll and b["xmin"] <= e and b["xmax"] >= w and b["ymin"] <= n and b["ymax"] >= s]
        if not files:
            res[key] = []
            continue
        with ov["lock"]:
            cur = ov["db"].cursor()
        rows = cur.execute(f"SELECT geometry, {cols} FROM read_parquet({files!r}) WHERE bbox.xmin < {e} AND bbox.xmax > {w} AND bbox.ymin < {n} AND bbox.ymax > {s} {extra}").fetchall()
        res[key] = [(loc(swkb.loads(bytes(g))),) + tuple(rest) for g, *rest in rows]
    pickle.dump(res, open(out, "wb"))
    return ", ".join(f"{k} {len(v)}" for k, v in res.items())


STEPS = {"parcels": fetch_parcels, "photo": fetch_photo, "elev": fetch_elev, "vectors": fetch_vectors}


def main():
    warnings.filterwarnings("ignore", category=DeprecationWarning)
    logging.getLogger("tifffile").setLevel(logging.ERROR)
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=list(STEPS) + ["all"])
    ap.add_argument("--area")
    ap.add_argument("--workers", type=int, default=6)
    args = ap.parse_args()
    todo = [a for a in areas() if args.area is None or a.id == args.area or a.region == args.area]
    steps = list(STEPS) if args.step == "all" else [args.step]
    jobs = [(st, a) for st in steps for a in todo]
    t0 = time.time()
    with ThreadPoolExecutor(args.workers) as ex:
        futs = {ex.submit(STEPS[st], a): (st, a) for st, a in jobs}
        for f in as_completed(futs):
            st, a = futs[f]
            try:
                msg = f.result()
            except Exception as e:  # noqa: BLE001 - report and carry on with the other areas
                msg = f"FAILED {type(e).__name__}: {str(e)[:200]}"
            print(f"{time.time() - t0:6.0f}s {st:8s} {a.id:28s} {msg}", flush=True)


if __name__ == "__main__":
    sys.path.insert(0, str(__import__("pathlib").Path(__file__).parent))
    main()
