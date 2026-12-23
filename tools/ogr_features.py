import atexit
import json
import math
import os
import sys
import tempfile
import threading

_cookie_fd, _cookie_path = tempfile.mkstemp(prefix="ogr_cookies_", suffix=".txt")
os.close(_cookie_fd)
atexit.register(lambda: os.path.exists(_cookie_path) and os.remove(_cookie_path))

os.environ.setdefault("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
os.environ.setdefault("CPL_VSIL_CURL_CHUNK_SIZE", str(64 << 10))
os.environ.setdefault("CPL_VSIL_CURL_CACHE_SIZE", str(256 << 20))
os.environ.setdefault("VSI_CACHE", "TRUE")
os.environ.setdefault("VSI_CACHE_SIZE", str(256 << 20))
os.environ.setdefault("GDAL_HTTP_MULTIRANGE", "NO")
os.environ.setdefault("GDAL_HTTP_MERGE_CONSECUTIVE_RANGES", "YES")
os.environ.setdefault("GDAL_HTTP_CONNECTTIMEOUT", "5")
os.environ.setdefault("GDAL_HTTP_TIMEOUT", "12")
os.environ.setdefault("GDAL_HTTP_LOW_SPEED_LIMIT", "512")
os.environ.setdefault("GDAL_HTTP_LOW_SPEED_TIME", "5")
os.environ.setdefault("GDAL_HTTP_MAX_RETRY", "0")
os.environ.setdefault("GDAL_HTTP_RETRY_DELAY", "1")
os.environ.setdefault("GDAL_HTTP_COOKIEFILE", _cookie_path)
os.environ.setdefault("GDAL_HTTP_COOKIEJAR", _cookie_path)
os.environ.setdefault("OGR_SQLITE_PRAGMA", "cache_size=-262144")

import numpy as np
import pyogrio
import pyproj
import shapely
from pyproj import CRS, Transformer

if os.environ.get("MAPMAKER_OFFLINE") != "1":
    pyproj.network.set_network_enabled(True)

STEPS = (0.0, 0.5, 1.0)

def clean_val(v):
    if v is None:
        return None
    if hasattr(v, "item"):
        v = v.item()
    if isinstance(v, float) and not math.isfinite(v):
        return None
    return v

def is_remote_error(exc):
    msg = str(exc).lower()
    return any(k in msg for k in ("timeout", "timed out", "curl", "http", "malformed", "low speed", "reset", "resolve", "connect"))

def misnamed_rtree(path, layer):
    if ".gpkg" not in path.lower():
        return None
    remote = path.startswith("/vsicurl/") or "/vsicurl/" in path
    try:
        _, _, _, rows = pyogrio.raw.read(
            path,
            sql=(
                "SELECT 1 AS kind, table_name AS a, column_name AS b FROM gpkg_geometry_columns "
                "UNION ALL "
                "SELECT 2 AS kind, name AS a, '' AS b FROM sqlite_master WHERE type = 'table' AND name LIKE 'rtree_%'"
            ),
            read_geometry=False,
        )
    except Exception as exc:
        if remote and is_remote_error(exc):
            raise
        return None
    tables = [(a, b) for k, a, b in zip(rows[0], rows[1], rows[2]) if k == 1]
    names = {a for k, a, _ in zip(rows[0], rows[1], rows[2]) if k == 2}
    if layer:
        tables = [t for t in tables if t[0] == layer] or tables
    if len(tables) != 1:
        return None
    table, col = tables[0]
    if f"rtree_{table}_{col}" in names:
        return None
    idx = [n for n in names if n.endswith(f"_{col}") and f"{n}_node" in names]
    if len(idx) != 1:
        return None
    try:
        _, _, _, k = pyogrio.raw.read(path, sql="SELECT name FROM pragma_table_info('" + table.replace("'", "''") + "') WHERE pk = 1", read_geometry=False)
    except Exception as exc:
        if remote and is_remote_error(exc):
            raise
        return None
    fid = k[0][0] if len(k[0]) and k[0][0] else "fid"
    return table, fid, idx[0]

def _watchdog():
    sys.stderr.write("ogr_features.py timed out\n")
    sys.stderr.flush()
    os._exit(124)

def main(arg, out):
    a = json.loads(arg)
    path = a["path"]
    if path.startswith("/vsicurl/"):
        os.environ.setdefault("CPL_VSIL_CURL_ALLOWED_EXTENSIONS", ".gpkg,.fgb,.parquet")
    t_env = os.environ.get("OGR_TIMEOUT_S") or "25"
    timer = None
    if t_env:
        try:
            sec = float(t_env)
            if sec > 0:
                timer = threading.Timer(sec, _watchdog)
                timer.daemon = True
                timer.start()
        except ValueError:
            pass
    try:
        w, s, e, n = a["box"]
        layer = a.get("layer") or None
        info = pyogrio.read_info(path, layer=layer)
        crs = CRS.from_user_input(info["crs"]) if info.get("crs") else CRS.from_epsg(4326)
        there = Transformer.from_crs(CRS.from_epsg(4326), crs, always_xy=True)
        back = Transformer.from_crs(crs, CRS.from_epsg(4326), always_xy=True)
        xs = [w + (e - w) * t for t in STEPS for _ in STEPS]
        ys = [s + (n - s) * u for _ in STEPS for u in STEPS]
        X, Y = there.transform(xs, ys)
        box = (min(X), min(Y), max(X), max(Y))
        rtree = misnamed_rtree(path, layer)
        if rtree:
            table, fid, idx = rtree
            sql = (
                f'SELECT t.* FROM "{table}" t JOIN "{idx}" r ON t."{fid}" = r.id '
                f'WHERE r.maxx >= {box[0]!r} AND r.minx <= {box[2]!r} AND r.maxy >= {box[1]!r} AND r.miny <= {box[3]!r} '
                f'ORDER BY t."{fid}"'
            )
            meta, fids, geoms, fields = pyogrio.raw.read(path, sql=sql, return_fids=True, datetime_as_string=True)
        else:
            meta, fids, geoms, fields = pyogrio.raw.read(path, layer=layer, bbox=box, return_fids=True, datetime_as_string=True)
        names = list(meta["fields"])
        feats = []
        for i, wkb in enumerate(geoms):
            if wkb is None:
                continue
            g = shapely.transform(shapely.from_wkb(wkb), lambda c: np.column_stack(back.transform(c[:, 0], c[:, 1])))
            props = {k: clean_val(v) for k, v in zip(names, (col[i] for col in fields))}
            feats.append({"type": "Feature", "id": int(fids[i]), "geometry": shapely.geometry.mapping(g), "properties": props})
        with open(out, "w", encoding="utf-8") as fh:
            json.dump(feats, fh, default=str, allow_nan=False)
        print(len(feats))
    finally:
        if timer is not None:
            timer.cancel()

if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
