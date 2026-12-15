"""Features of any file GDAL reads (GeoPackage, shapefile, GML, FlatGeobuf), local or remote, over a
lon/lat box: `python ogr_features.py '<json>' <out.json>` with {"path", "layer", "box": [w, s, e, n]}.

A remote file is read through GDAL's virtual file systems (/vsicurl/ by HTTP range, /vsizip/ for a
member of a zip), so a national GeoPackage costs only the pages its spatial index points to. The box
is carried into the file's own coordinate system (corners and edge midpoints), the features whose
bounds meet it are read (pyogrio), and each is written back in lon/lat (EPSG:4326) as GeoJSON."""
import json
import math
import os
import sys

# remote reads: no listing of the file's folder; 64 kB range chunks fit SQLite/R-tree B-tree page
# probes without downloading 1 MB per scattered page miss, while keeping a large in-memory cache
os.environ.setdefault("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
os.environ.setdefault("CPL_VSIL_CURL_CHUNK_SIZE", str(64 << 10))
os.environ.setdefault("CPL_VSIL_CURL_CACHE_SIZE", str(256 << 20))
os.environ.setdefault("VSI_CACHE", "TRUE")
os.environ.setdefault("VSI_CACHE_SIZE", str(256 << 20))
os.environ.setdefault("GDAL_HTTP_MULTIRANGE", "YES")
os.environ.setdefault("GDAL_HTTP_MERGE_CONSECUTIVE_RANGES", "YES")
os.environ.setdefault("OGR_SQLITE_PRAGMA", "cache_size=-262144")

import numpy as np
import pyogrio
import shapely
from pyproj import CRS, Transformer

# corners and edge midpoints of the box, so a box carried into a projected system keeps its extent
STEPS = (0.0, 0.5, 1.0)


def clean_val(v):
    """convert numpy scalars and non-finite floats (NaN/Inf) to strict JSON values"""
    if v is None:
        return None
    if hasattr(v, "item"):
        v = v.item()
    if isinstance(v, float) and not math.isfinite(v):
        return None
    return v


def misnamed_rtree(path, layer):
    """a GeoPackage whose spatial index is not named after its table (a table renamed after the
    index was built: GDAL then finds no index and reads the whole file): (table, fid column, index
    table), else None"""
    if ".gpkg" not in path.lower():
        return None
    try:
        _, _, _, f = pyogrio.raw.read(path, sql="SELECT table_name, column_name FROM gpkg_geometry_columns", read_geometry=False)
        _, _, _, m = pyogrio.raw.read(path, sql="SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'rtree_%'", read_geometry=False)
    except Exception:
        return None
    tables = list(zip(f[0], f[1]))
    if layer:
        tables = [t for t in tables if t[0] == layer] or tables
    if len(tables) != 1:
        return None
    table, col = tables[0]
    names = set(m[0])
    if f"rtree_{table}_{col}" in names:
        return None
    idx = [n for n in names if n.endswith(f"_{col}") and f"{n}_node" in names]
    if len(idx) != 1:
        return None
    _, _, _, k = pyogrio.raw.read(path, sql="SELECT name FROM pragma_table_info('" + table.replace("'", "''") + "') WHERE pk = 1", read_geometry=False)
    fid = k[0][0] if len(k[0]) and k[0][0] else "fid"
    return table, fid, idx[0]


def main(arg, out):
    a = json.loads(arg)
    w, s, e, n = a["box"]
    layer = a.get("layer") or None
    info = pyogrio.read_info(a["path"], layer=layer)
    crs = CRS.from_user_input(info["crs"]) if info.get("crs") else CRS.from_epsg(4326)
    there = Transformer.from_crs(CRS.from_epsg(4326), crs, always_xy=True)
    back = Transformer.from_crs(crs, CRS.from_epsg(4326), always_xy=True)
    xs = [w + (e - w) * t for t in STEPS for _ in STEPS]
    ys = [s + (n - s) * u for _ in STEPS for u in STEPS]
    X, Y = there.transform(xs, ys)
    box = (min(X), min(Y), max(X), max(Y))
    rtree = misnamed_rtree(a["path"], layer)
    if rtree:
        table, fid = rtree[0], rtree[1]
        sql = (
            f'SELECT t.* FROM "{table}" t JOIN "{rtree[2]}" r ON t."{fid}" = r.id '
            f'WHERE r.maxx >= {box[0]!r} AND r.minx <= {box[2]!r} AND r.maxy >= {box[1]!r} AND r.miny <= {box[3]!r} '
            f'ORDER BY t."{fid}"'
        )
        meta, fids, geoms, fields = pyogrio.raw.read(a["path"], sql=sql, return_fids=True, datetime_as_string=True)
    else:
        meta, fids, geoms, fields = pyogrio.raw.read(a["path"], layer=layer, bbox=box, return_fids=True, datetime_as_string=True)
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


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
