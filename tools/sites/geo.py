"""Geometry: metres per degree, square bounds around a point, Natural Earth shapes, projections."""
import os, io, zipfile, tomllib
import numpy as np

from .common import ROOT

with open(os.path.join(ROOT, "defs", "geodesy.toml"), "rb") as _f:
    GEO = tomllib.load(_f)


def m_per_deg(lat):
    """WGS84 metres per degree of latitude and of longitude (series of defs/geodesy.toml)."""
    p = np.radians(lat)
    a, b = GEO["lat"], GEO["lon"]
    mlat = a[0] + a[1] * np.cos(2 * p) + a[2] * np.cos(4 * p)
    mlon = b[0] * np.cos(p) + b[1] * np.cos(3 * p) + b[2] * np.cos(5 * p)
    return mlat, mlon


def square_bounds(lat, lon, half):
    """(s, w, n, e) of the square of half-side `half` metres centred on lat, lon."""
    mlat, mlon = m_per_deg(lat)
    return lat - half / mlat, lon - half / mlon, lat + half / mlat, lon + half / mlon


def offset(lat, lon, dx, dy):
    mlat, mlon = m_per_deg(lat)
    return lat + dy / mlat, lon + dx / mlon


def read_shapes(zpath):
    import shapefile
    from shapely.geometry import shape
    with zipfile.ZipFile(zpath) as zf:
        base = [n for n in zf.namelist() if n.endswith(".shp")][0][:-4]
        r = shapefile.Reader(shp=io.BytesIO(zf.read(base + ".shp")), dbf=io.BytesIO(zf.read(base + ".dbf")),
                             shx=io.BytesIO(zf.read(base + ".shx")), encoding="utf-8")
        names = [f[0] for f in r.fields[1:]]
        out = []
        for sr in r.iterShapeRecords():
            rec = dict(zip(names, sr.record))
            g = sr.shape.__geo_interface__
            out.append((rec, shape(g) if g.get("coordinates") else None))
    return out


def moll_transformer(crs, inverse=False):
    from pyproj import Transformer
    if inverse:
        return Transformer.from_crs(crs, "EPSG:4326", always_xy=True)
    return Transformer.from_crs("EPSG:4326", crs, always_xy=True)


def project(geom, tr):
    import shapely
    def f(xy):
        x, y = tr.transform(xy[:, 0], xy[:, 1])
        return np.column_stack([x, y])
    return shapely.transform(geom, f)
