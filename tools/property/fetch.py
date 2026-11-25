"""Download every source for the five places onto their 0.2 m grid (inputs) or as local-metre vectors (inputs and
truth). Files in DATA/places/<id>/:

  photo.npy     uint8 (PX, PX, 3)   RGB
  nir.npy       uint8 (PX, PX)      near-infrared (not in Uster: SWISSIMAGE has none open)
  dsm.npy, dtm.npy  float32 (PX, PX)  surface and terrain, metres (NaN where none)
  overture.pkl  Overture buildings: [(geom, {sources, height, num_floors, roof_shape, ...})]
  osm.json      raw Overpass answer (every way, node and relation in the square)
  parcels.pkl   [(geom, {attrs})]                truth: lot lines (+ US assessor fields)
  truth_*.pkl   register buildings and yard surfaces, see truth.py

python tools/property/fetch.py STEP [--place ID] ; STEP in photo, nir, elev, overture, osm, parcels, registers, all
"""

import argparse
import io
import json
import math
import pickle
import re
import sys
import time
import traceback
import warnings
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from shapely.geometry import shape
from shapely.ops import transform

sys.path.insert(0, str(Path(__file__).parent))
from common import CPX, PX, RES, SIZE, Place, get, places  # noqa: E402

Image.MAX_IMAGE_PIXELS = None


def _is_img(b):
    Image.open(io.BytesIO(b)).verify()


def _img(b, size=CPX, mode="RGB"):
    im = Image.open(io.BytesIO(b)).convert(mode)
    if im.size != (size, size):
        im = im.resize((size, size), Image.BILINEAR)
    return np.asarray(im)


# ---------------------------------------------------------------------------------------------------- grids
def grid_lonlat(p: Place, step=20):
    """lon, lat of every `step`-th output pixel centre (coarse grid; the full one is interpolated)."""
    n = PX // step + 1
    idx = np.minimum(np.arange(n) * step, PX - 1) + 0.5
    xs = idx * RES
    ys = SIZE - idx * RES
    X, Y = np.meshgrid(xs, ys)
    lon = p.lon + (X - SIZE / 2) / p.kx
    lat = p.lat + (Y - SIZE / 2) / p.ky
    return lon, lat


def resample(p: Place, src, to_src, interp=cv2.INTER_LINEAR, step=20):
    """Sample `src` (2-D or H x W x C) onto the place grid. `to_src(lon, lat) -> (col, row)` gives source pixel
    coordinates (floats). Computed on a coarse grid and interpolated, which is exact enough for smooth projections."""
    lon, lat = grid_lonlat(p, step)
    c, r = to_src(lon, lat)
    full = (PX, PX)
    MX = cv2.resize(c.astype(np.float32), full, interpolation=cv2.INTER_LINEAR)
    MY = cv2.resize(r.astype(np.float32), full, interpolation=cv2.INTER_LINEAR)
    border = np.nan if src.dtype.kind == "f" else 0
    return cv2.remap(src, MX, MY, interp, borderMode=cv2.BORDER_CONSTANT, borderValue=border)


def proj(epsg):
    from pyproj import Transformer

    t = Transformer.from_crs(4326, epsg, always_xy=True)
    return lambda lon, lat: t.transform(lon, lat)


# ---------------------------------------------------------------------------------------------------- photo
def wms_chunks(p: Place, url, layer, fmt="image/jpeg", mode="RGB", crs="EPSG:4326", style="", extra=None):
    """The place in 400 m chunks from a WMS 1.3.0 in EPSG:4326 (lat, lon axis order)."""
    ch = 3 if mode == "RGB" else 1
    out = np.zeros((PX, PX, ch) if ch > 1 else (PX, PX), np.uint8)

    def one(job):
        c, r, (x0, y0, x1, y1) = job
        s, w, n, e = p.bbox(x0, y0, x1, y1)
        q = {"SERVICE": "WMS", "VERSION": "1.3.0", "REQUEST": "GetMap", "LAYERS": layer, "STYLES": style, "CRS": crs,
             "BBOX": f"{s:.8},{w:.8},{n:.8},{e:.8}", "WIDTH": CPX, "HEIGHT": CPX, "FORMAT": fmt, **(extra or {})}
        return c, r, _img(get(url, q, tries=5, check=_is_img), CPX, mode)

    with ThreadPoolExecutor(6) as ex:
        for c, r, im in ex.map(one, list(p.chunks())):
            out[r * CPX:(r + 1) * CPX, c * CPX:(c + 1) * CPX] = im
    return out


def xyz_tiles(p: Place, url, z, mode="RGB"):
    """The place from a Web Mercator tile cache ({z}/{y}/{x}), mosaicked and resampled onto the grid."""
    n = 2 ** z
    mx = lambda lon: (lon + 180) / 360 * n * 256
    my = lambda lat: (1 - np.arcsinh(np.tan(np.radians(lat))) / math.pi) / 2 * n * 256
    s, w, nn, e = p.bbox()
    x0, x1 = int(mx(w) // 256), int(mx(e) // 256)
    y0, y1 = int(my(nn) // 256), int(my(s) // 256)
    ch = 3 if mode == "RGB" else 1
    mosaic = np.zeros(((y1 - y0 + 1) * 256, (x1 - x0 + 1) * 256, ch), np.uint8)

    def one(t):
        tx, ty = t
        b = get(url.format(z=z, y=ty, x=tx), tries=6, check=_is_img)
        im = np.asarray(Image.open(io.BytesIO(b)).convert(mode))
        return tx, ty, im.reshape(256, 256, ch)

    jobs = [(tx, ty) for ty in range(y0, y1 + 1) for tx in range(x0, x1 + 1)]
    print(f"  {len(jobs)} tiles at z{z}", flush=True)
    with ThreadPoolExecutor(12) as ex:
        for tx, ty, im in ex.map(one, jobs):
            mosaic[(ty - y0) * 256:(ty - y0 + 1) * 256, (tx - x0) * 256:(tx - x0 + 1) * 256] = im
    # Float64 before subtracting the mosaic origin: global pixel numbers at z20 are too big for float32.
    to_src = lambda lon, lat: (mx(lon.astype(np.float64)) - x0 * 256, my(lat.astype(np.float64)) - y0 * 256)
    out = resample(p, mosaic if ch > 1 else mosaic[..., 0], to_src, cv2.INTER_AREA if False else cv2.INTER_LINEAR)
    return out


MASS = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/{}/MapServer/tile/{{z}}/{{y}}/{{x}}"
PHOTO = {
    "needham_us": lambda p: xyz_tiles(p, MASS.format("Massachusetts_Aerial_Imagery_2025"), 20),
    "houten_nl": lambda p: wms_chunks(p, "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", "Actueel_orthoHR"),
    "uster_ch": lambda p: wms_chunks(p, "https://wms.geo.admin.ch/", "ch.swisstopo.swissimage"),
    "hiltrup_de": lambda p: wms_chunks(p, "https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_rgb"),
    "tournefeuille_fr": lambda p: wms_chunks(p, "https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS"),
}
# Near-infrared as the first band of a colour-infrared image (NIR, red, green).
NIR = {
    "needham_us": lambda p: xyz_tiles(p, MASS.format("Massachusetts_Aerial_Imagery_2025_CIR"), 19)[..., 0],
    "houten_nl": lambda p: wms_chunks(p, "https://service.pdok.nl/hwh/luchtfotocir/wms/v1_0", "Actueel_orthoHRIR")[..., 0],
    "hiltrup_de": lambda p: wms_chunks(p, "https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_cir")[..., 0],
    "tournefeuille_fr": lambda p: wms_chunks(p, "https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS.IRC")[..., 0],
}


def fetch_photo(p):
    out = p.dir / "photo.npy"
    if out.exists():
        return "cached"
    img = PHOTO[p.kind](p)
    np.save(out, img)
    return f"mean {img.mean():.0f}, empty {(img.sum(2) == 0).mean():.1%}"


def fetch_nir(p):
    if p.kind not in NIR:
        return "no source"
    out = p.dir / "nir.npy"
    if out.exists():
        return "cached"
    v = NIR[p.kind](p)
    np.save(out, v)
    return f"mean {v.mean():.0f}"


# ---------------------------------------------------------------------------------------------------- elevation
def _tiff(b):
    import tifffile

    if b[:4] not in (b"II*\x00", b"MM\x00*", b"II+\x00"):
        raise RuntimeError(f"not a TIFF: {b[:120]!r}")
    v = tifffile.imread(io.BytesIO(b)).astype(np.float32)
    if v.ndim == 3:
        v = v[..., 0] if v.shape[-1] < v.shape[0] else v[0]
    v[(v < -1000) | (v > 10000)] = np.nan
    return v


def _geotiff(b):
    """(array, (x0, y0, dx, dy)) from a GeoTIFF's tie point and pixel scale: x = x0 + col * dx, y = y0 - row * dy."""
    import tifffile

    with tifffile.TiffFile(io.BytesIO(b)) as t:
        pg = t.pages[0]
        tie = pg.tags["ModelTiepointTag"].value
        sc = pg.tags["ModelPixelScaleTag"].value
        v = pg.asarray().astype(np.float32)
    if v.ndim == 3:
        v = v[..., 0]
    v[(v < -1000) | (v > 10000)] = np.nan
    return v, (tie[3] - tie[0] * sc[0], tie[4] + tie[1] * sc[1], sc[0], sc[1])


def mosaic_tiles(p, tiles, epsg):
    """Resample projected GeoTIFF tiles [(array, (x0, y0, dx, dy))] (same pixel size) onto the place grid."""
    dx, dy = tiles[0][1][2], tiles[0][1][3]
    X0 = min(t[1][0] for t in tiles)
    Y0 = max(t[1][1] for t in tiles)
    X1 = max(t[1][0] + t[0].shape[1] * dx for t in tiles)
    Y1 = min(t[1][1] - t[0].shape[0] * dy for t in tiles)
    W, H = int(round((X1 - X0) / dx)), int(round((Y0 - Y1) / dy))
    m = np.full((H, W), np.nan, np.float32)
    for v, (x0, y0, _, _) in tiles:
        c0, r0 = int(round((x0 - X0) / dx)), int(round((Y0 - y0) / dy))
        m[r0:r0 + v.shape[0], c0:c0 + v.shape[1]] = v
    f = proj(epsg)

    def to_src(lon, lat):
        x, y = f(lon, lat)
        return (np.asarray(x) - X0) / dx - 0.5, (Y0 - np.asarray(y)) / dy - 0.5

    return resample(p, m, to_src)


def _wms_elev(p, url, layer, crs="EPSG:4326", style="", px=800, **kw):
    """Elevation as float GeoTIFF chunks from a WMS (0.5 m: 800 px per 400 m), upsampled onto the grid."""
    out = np.full((PX, PX), np.nan, np.float32)

    def one(job):
        c, r, (x0, y0, x1, y1) = job
        s, w, n, e = p.bbox(x0, y0, x1, y1)
        q = {"SERVICE": "WMS", "VERSION": "1.3.0", "REQUEST": "GetMap", "LAYERS": layer, "STYLES": style, "CRS": crs,
             "BBOX": f"{s:.8},{w:.8},{n:.8},{e:.8}", "WIDTH": px, "HEIGHT": px, "FORMAT": "image/geotiff"}
        v = _tiff(get(url, q, tries=5, check=_tiff))
        return c, r, cv2.resize(v, (CPX, CPX), interpolation=cv2.INTER_LINEAR)

    with ThreadPoolExecutor(4) as ex:
        for c, r, v in ex.map(one, list(p.chunks())):
            out[r * CPX:(r + 1) * CPX, c * CPX:(c + 1) * CPX] = v
    return out


def _ahn(p, cov):
    out = np.full((PX, PX), np.nan, np.float32)

    def one(job):
        c, r, (x0, y0, x1, y1) = job
        s, w, n, e = p.bbox(x0, y0, x1, y1)
        url = ("https://service.pdok.nl/rws/ahn/wcs/v1_0?SERVICE=WCS&VERSION=2.0.1&REQUEST=GetCoverage&COVERAGEID=" + cov +
               f"&FORMAT=image/tiff&SUBSET=x({w:.8},{e:.8})&SUBSET=y({s:.8},{n:.8})&SUBSETTINGCRS=http://www.opengis.net/def/crs/EPSG/0/4326"
               "&OUTPUTCRS=http://www.opengis.net/def/crs/EPSG/0/3857")
        v = _tiff(get(url, tries=5, check=_tiff))
        return c, r, cv2.resize(v, (CPX, CPX), interpolation=cv2.INTER_LINEAR)

    with ThreadPoolExecutor(4) as ex:
        for c, r, v in ex.map(one, list(p.chunks())):
            out[r * CPX:(r + 1) * CPX, c * CPX:(c + 1) * CPX] = v
    return out


def _swiss(p, coll, gsd="0.5"):
    s, w, n, e = p.bbox()
    j = json.loads(get(f"https://data.geo.admin.ch/api/stac/v0.9/collections/{coll}/items", {"bbox": f"{w},{s},{e},{n}", "limit": 100}))
    newest = {}
    for f in j["features"]:
        tile = f["id"].rsplit("_", 1)[1]
        year = int(f["id"].split("_")[1])
        if tile not in newest or year > newest[tile][0]:
            href = [a["href"] for k, a in f["assets"].items() if k.endswith(".tif") and f"_{gsd}_" in k][0]
            newest[tile] = (year, href)
    tiles = [_geotiff(get(h, timeout=300)) for _, h in newest.values()]
    return mosaic_tiles(p, tiles, 2056)


def _nrw_list(folder):
    x = get(f"https://www.opengeodata.nrw.de/produkte/geobasis/hm/{folder}/{folder}/").decode("utf-8")
    return re.findall(r'file name="([^"]+\.tif)"', x)


def _nrw(p, folder):
    f = proj(25832)
    s, w, n, e = p.bbox()
    xs, ys = f(np.array([w, e, w, e]), np.array([s, s, n, n]))
    kx = range(int(min(xs) // 1000), int(max(xs) // 1000) + 1)
    ky = range(int(min(ys) // 1000), int(max(ys) // 1000) + 1)
    names = _nrw_list(folder)
    tiles = []
    for X in kx:
        for Y in ky:
            m = [nm for nm in names if f"_32_{X}_{Y}_1_" in nm]
            if m:
                tiles.append(_geotiff(get(f"https://www.opengeodata.nrw.de/produkte/geobasis/hm/{folder}/{folder}/{sorted(m)[-1]}", timeout=300)))
    return mosaic_tiles(p, tiles, 25832)


def _ept(p):
    """3DEP point cloud (EPT) to a 0.5 m DSM (highest first/only return) and DTM (ground class, gaps filled), both
    resampled onto the place grid."""
    import laspy

    from shapely.geometry import Point

    idx = json.loads(get("https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson", timeout=300))
    pt = Point(p.lon, p.lat)
    res = sorted([f["properties"] for f in idx["features"] if shape(f["geometry"]).contains(pt)], key=lambda r: r["name"][-4:])[-1]
    base = res["url"].rsplit("/", 1)[0]
    ept = json.loads(get(res["url"]))
    to3857 = proj(3857)
    s, w, n, e = p.bbox()
    bx, by = to3857(np.array([w, e]), np.array([s, n]))
    B = (bx[0] - 5, by[0] - 5, bx[1] + 5, by[1] + 5)
    root = ept["bounds"]

    def nb(key):
        d, x, y, z = map(int, key.split("-"))
        k = 2 ** d
        sx = (root[3] - root[0]) / k
        sy = (root[4] - root[1]) / k
        return root[0] + x * sx, root[1] + y * sy, root[0] + (x + 1) * sx, root[1] + (y + 1) * sy

    def hits(key):
        a = nb(key)
        return a[0] < B[2] and a[2] > B[0] and a[1] < B[3] and a[3] > B[1]

    hier = {}

    def load_h(key):
        # Only hierarchy pages whose node overlaps the place: the state-wide index has thousands of pages.
        h = json.loads(get(f"{base}/ept-hierarchy/{key}.json"))
        for k2, v in h.items():
            if not hits(k2):
                continue
            if v == -1:
                load_h(k2)
            else:
                hier[k2] = v

    load_h("0-0-0-0")
    keys = [k for k, v in hier.items() if v > 0 and hits(k)]
    print(f"  {res['name']}: {len(keys)} nodes", flush=True)
    G = 0.5
    W = int((B[2] - B[0]) / G) + 1
    H = int((B[3] - B[1]) / G) + 1
    dsm = np.full(H * W, -np.inf, np.float32)
    gsum = np.zeros(H * W, np.float32)
    gcnt = np.zeros(H * W, np.float32)

    def one(k):
        las = laspy.read(io.BytesIO(get(f"{base}/ept-data/{k}.laz", timeout=300)))
        x, y, z = np.asarray(las.x), np.asarray(las.y), np.asarray(las.z, np.float32)
        cls = np.asarray(las.classification)
        keep = (x >= B[0]) & (x < B[2]) & (y >= B[1]) & (y < B[3]) & (cls != 7) & (cls != 18)
        return x[keep], y[keep], z[keep], cls[keep]

    with ThreadPoolExecutor(12) as ex:
        for x, y, z, cls in ex.map(one, keys):
            i = ((B[3] - y) / G).astype(np.int64) * W + ((x - B[0]) / G).astype(np.int64)
            np.maximum.at(dsm, i, z)
            g = cls == 2
            np.add.at(gsum, i[g], z[g])
            np.add.at(gcnt, i[g], 1)
    dsm = dsm.reshape(H, W)
    dsm[~np.isfinite(dsm)] = np.nan
    dtm = np.where(gcnt > 0, gsum / np.maximum(gcnt, 1), np.nan).reshape(H, W)
    dsm, dtm = _fill(dsm, 3), _fill(dtm, None)

    def to_src(lon, lat):
        x, y = to3857(lon, lat)
        return (np.asarray(x) - B[0]) / G - 0.5, (B[3] - np.asarray(y)) / G - 0.5

    return resample(p, dsm, to_src), resample(p, dtm, to_src)


def _fill(v, max_px):
    """Fill NaN from the nearest valid cell (all of them, or only gaps up to `max_px` cells from data)."""
    from scipy.ndimage import distance_transform_edt

    gap = ~np.isfinite(v)
    if not gap.any() or gap.all():
        return v
    d, idx = distance_transform_edt(gap, return_indices=True)
    out = v[tuple(idx)]
    if max_px is not None:
        out[d > max_px] = np.nan
    return out


ELEV = {
    "needham_us": _ept,
    "houten_nl": lambda p: (_ahn(p, "dsm_05m"), _ahn(p, "dtm_05m")),
    "uster_ch": lambda p: (_swiss(p, "ch.swisstopo.swisssurface3d-raster"), _swiss(p, "ch.swisstopo.swissalti3d")),
    "hiltrup_de": lambda p: (_nrw(p, "dom1_tiff"), _nrw(p, "dgm1_tiff")),
    "tournefeuille_fr": lambda p: (
        _wms_elev(p, "https://data.geopf.fr/wms-r/wms", "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES.MNS", style="normal"),
        _wms_elev(p, "https://data.geopf.fr/wms-r/wms", "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES", style="normal")),
}


def fetch_elev(p):
    if (p.dir / "dsm.npy").exists():
        return "cached"
    dsm, dtm = ELEV[p.kind](p)
    dtm = _fill(dtm, None)  # terrain models leave buildings and water empty
    np.save(p.dir / "dsm.npy", dsm.astype(np.float32))
    np.save(p.dir / "dtm.npy", dtm.astype(np.float32))
    nd = dsm - dtm
    return f"valid {np.isfinite(nd).mean():.0%}, nDSM p50 {np.nanmedian(nd):.1f} p95 {np.nanpercentile(nd, 95):.1f} m"


# ---------------------------------------------------------------------------------------------------- Overture, OSM
_ov = {}


def fetch_overture(p):
    out = p.dir / "overture.pkl"
    if out.exists():
        return "cached"
    import duckdb
    from shapely import wkb as swkb

    if "files" not in _ov:
        rel = json.loads(get("https://stac.overturemaps.org/catalog.json"))["latest"]
        d = duckdb.connect()
        d.sql("INSTALL httpfs; LOAD httpfs; SET s3_region='us-west-2';")
        _ov["files"] = d.sql(f"SELECT collection, bbox, assets.aws.alternate.s3.href FROM read_parquet('https://stac.overturemaps.org/{rel}/collections.parquet')").fetchall()
        _ov["db"], _ov["rel"] = d, rel
    s, w, n, e = p.bbox(-20, -20, SIZE + 20, SIZE + 20)
    files = [h for c, b, h in _ov["files"] if c == "building" and b["xmin"] <= e and b["xmax"] >= w and b["ymin"] <= n and b["ymax"] >= s]
    rows = _ov["db"].execute(
        f"SELECT geometry, sources[1].dataset, height, num_floors, roof_shape, roof_height, subtype, class, has_parts "
        f"FROM read_parquet({files!r}) WHERE bbox.xmin < {e} AND bbox.xmax > {w} AND bbox.ymin < {n} AND bbox.ymax > {s}").fetchall()
    loc = lambda g: transform(lambda x, y, z=None: p.to_local(x, y), g)
    keys = ["dataset", "height", "num_floors", "roof_shape", "roof_height", "subtype", "class", "has_parts"]
    res = [(loc(swkb.loads(bytes(r[0]))), dict(zip(keys, r[1:]))) for r in rows]
    pickle.dump({"release": _ov["rel"], "buildings": res}, open(out, "wb"))
    return f"{len(res)} buildings ({sum(1 for _, a in res if a['dataset'] == 'OpenStreetMap')} OSM)"


def fetch_osm(p):
    out = p.dir / "osm.json"
    if out.exists():
        return "cached"
    s, w, n, e = p.bbox(-20, -20, SIZE + 20, SIZE + 20)
    q = f"[out:json][timeout:300];(nwr({s:.6},{w:.6},{n:.6},{e:.6}););out body geom;"
    for url in ("https://overpass-api.de/api/interpreter", "https://overpass.kumi.systems/api/interpreter"):
        try:
            b = get(url, {"data": q}, timeout=360, tries=3, check=lambda b: json.loads(b)["elements"])
            break
        except Exception as ex:  # noqa: BLE001
            last = ex
    else:
        raise last
    out.write_bytes(b)
    return f"{len(json.loads(b)['elements'])} elements"


# ---------------------------------------------------------------------------------------------------- parcels (truth)
def _wfs_json(url, typename, p, page=1000, srs="EPSG:4326", extra=None):
    """Every feature of a WFS 2.0 layer in the place (4326, lat-lon order), paged, in local metres."""
    feats = []
    for c, r, (x0, y0, x1, y1) in p.chunks(1000):
        s, w, n, e = p.bbox(x0, y0, x1, y1)
        off = 0
        while True:
            q = {"SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": typename, "OUTPUTFORMAT": "application/json",
                 "SRSNAME": srs, "BBOX": f"{s:.7},{w:.7},{n:.7},{e:.7},urn:ogc:def:crs:EPSG::4326", "COUNT": page, "STARTINDEX": off, **(extra or {})}
            j = json.loads(get(url, q, check=json.loads, timeout=180))
            fs = j.get("features") or []
            feats += fs
            if not fs:  # servers may answer a little under COUNT on a full page, so only an empty page ends it
                break
            off += len(fs)
    return _dedupe_local(p, feats)


def _dedupe_local(p, feats, f=None):
    seen, out = set(), []
    for ft in feats:
        if not ft.get("geometry"):
            continue
        g = shape(ft["geometry"])
        if g.wkb in seen:
            continue
        seen.add(g.wkb)
        if f is not None:
            g = transform(lambda x, y, z=None: f(x, y), g)
        g = transform(lambda x, y, z=None: p.to_local(x, y), g)
        if not g.is_valid:
            g = g.buffer(0)
        out.append((g, ft.get("properties") or {}))
    return out


def _arcgis(url, p, fields="*", page=2000):
    feats = []
    for c, r, (x0, y0, x1, y1) in p.chunks(1000):
        s, w, n, e = p.bbox(x0, y0, x1, y1)
        off = 0
        while True:
            q = {"where": "1=1", "geometry": f"{w:.7},{s:.7},{e:.7},{n:.7}", "geometryType": "esriGeometryEnvelope", "inSR": 4326,
                 "spatialRel": "esriSpatialRelIntersects", "outFields": fields, "outSR": 4326, "geometryPrecision": 7,
                 "resultOffset": off, "resultRecordCount": page, "f": "geojson"}
            j = json.loads(get(url + "/query", q, check=json.loads, timeout=180))
            if "error" in j:
                raise RuntimeError(str(j["error"])[:300])
            fs = j.get("features") or []
            feats += fs
            if not fs or not (j.get("exceededTransferLimit") or (j.get("properties") or {}).get("exceededTransferLimit")):
                break
            off += len(fs)
    return _dedupe_local(p, feats)


def _gml_wfs(url, typename, p, epsg, page=2000):
    """A WFS that answers GML only (Swiss AV, NRW ALKIS): parsed with lxml, polygons and lines, attributes as text."""
    from lxml import etree
    from shapely.geometry import LineString, Polygon

    f = proj(epsg)
    from pyproj import Transformer

    back = Transformer.from_crs(epsg, 4326, always_xy=True)
    s, w, n, e = p.bbox()
    xs, ys = f(np.array([w, e, w, e]), np.array([s, s, n, n]))
    X0, Y0, X1, Y1 = min(xs), min(ys), max(xs), max(ys)
    out, seen = [], set()
    step = 1000
    for gx in np.arange(X0, X1, step):
        for gy in np.arange(Y0, Y1, step):
            off = 0
            while True:
                q = {"SERVICE": "WFS", "VERSION": "2.0.0", "REQUEST": "GetFeature", "TYPENAMES": typename, "COUNT": page, "STARTINDEX": off,
                     "BBOX": f"{gx:.1f},{gy:.1f},{min(gx + step, X1):.1f},{min(gy + step, Y1):.1f},urn:ogc:def:crs:EPSG::{epsg}"}
                root = etree.fromstring(get(url, q, timeout=240, check=lambda b: etree.fromstring(b)))
                members = root.findall("{http://www.opengis.net/wfs/2.0}member")
                for m in members:
                    feat = m[0]
                    attrs, geoms = {}, []
                    for el in feat.iter():
                        tag = etree.QName(el).localname
                        if tag == "posList":
                            v = np.array(el.text.split(), float).reshape(-1, 2)
                            geoms.append((etree.QName(el.getparent().getparent()).localname, v))
                        elif len(el) == 0 and el.text and el.text.strip() and "opengis.net/gml" not in el.tag:
                            attrs[tag] = el.text.strip()
                    gid = feat.get("{http://www.opengis.net/gml/3.2}id")
                    if gid in seen or not geoms:
                        continue
                    seen.add(gid)
                    rings = [v for kind, v in geoms]
                    lon, lat = back.transform(rings[0][:, 0], rings[0][:, 1])
                    xy = np.c_[p.to_local(np.asarray(lon), np.asarray(lat))]
                    xy = np.stack(p.to_local(np.asarray(lon), np.asarray(lat)), 1)
                    holes = []
                    for v in rings[1:]:
                        lo, la = back.transform(v[:, 0], v[:, 1])
                        holes.append(np.stack(p.to_local(np.asarray(lo), np.asarray(la)), 1))
                    if len(xy) >= 4 and np.allclose(xy[0], xy[-1]):
                        g = Polygon(xy, holes)
                        if not g.is_valid:
                            g = g.buffer(0)
                    else:
                        g = LineString(xy)
                    out.append((g, attrs))
                if not members:
                    break
                off += len(members)
    return out


PARCELS = {
    # Building fields only: never owner names or sales.
    "needham_us": lambda p: _arcgis("https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0", p,
                                    "LOC_ID,POLY_TYPE,USE_CODE,USE_DESC,YEAR_BUILT,BLD_AREA,RES_AREA,UNITS,STYLE,NUM_ROOMS,STORIES,LOT_SIZE,LOT_UNITS,ZONING,SITE_ADDR"),
    "houten_nl": lambda p: _wfs_json("https://service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0", "kadastralekaart:Perceel", p),
    "uster_ch": lambda p: _gml_wfs("https://geodienste.ch/db/av_0/deu", "ms:RESF", p, 2056),
    "hiltrup_de": lambda p: _gml_wfs("https://www.wfs.nrw.de/geobasis/wfs_nw_alkis_vereinfacht", "ave:Flurstueck", p, 25832),
    "tournefeuille_fr": lambda p: _wfs_json("https://data.geopf.fr/wfs/ows", "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle", p),
}


def fetch_parcels(p):
    out = p.dir / "parcels.pkl"
    if out.exists():
        return "cached"
    res = PARCELS[p.kind](p)
    pickle.dump(res, open(out, "wb"))
    polys = [g for g, _ in res if g.geom_type in ("Polygon", "MultiPolygon")]
    return f"{len(res)} parcels, median {np.median([g.area for g in polys]):.0f} m2"


# ---------------------------------------------------------------------------------------------------- main
STEPS = {"photo": fetch_photo, "nir": fetch_nir, "elev": fetch_elev, "overture": fetch_overture, "osm": fetch_osm, "parcels": fetch_parcels}


def main():
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=list(STEPS) + ["all"])
    ap.add_argument("--place")
    a = ap.parse_args()
    steps = list(STEPS) if a.step == "all" else [a.step]
    for st in steps:
        for p in places(a.place):
            t0 = time.time()
            try:
                msg = STEPS[st](p)
            except Exception as ex:  # noqa: BLE001
                msg = f"FAILED {type(ex).__name__}: {str(ex)[:300]}"
                traceback.print_exc()
            print(f"{st:9s} {p.id:18s} {time.time() - t0:6.1f}s  {msg}", flush=True)


if __name__ == "__main__":
    main()
