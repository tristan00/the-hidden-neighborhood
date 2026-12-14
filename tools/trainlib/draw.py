"""Geometry onto the training grid: n x n cells of px metres over [-half, half], row 0 north (the
grid `mapmaker dump` writes). Areas are filled (holes kept), lines and points are buffered by a
width or radius the model file gives with its source."""
import numpy as np
from rasterio import features
from rasterio.transform import from_origin
from shapely.geometry import LineString, Point, Polygon, MultiPolygon, mapping


def transform(half, px):
    return from_origin(-half, half, px, px)


def shape(geom, width_m=None, radius_m=None):
    """a claim's geometry as a shapely shape; lines and points buffered when a size is given"""
    t, c = geom["type"], geom["coords"]
    if t == "area":
        polys = [Polygon(p[0], p[1:]) for p in c if len(p[0]) >= 3]
        s = MultiPolygon([p if p.is_valid else p.buffer(0) for p in polys if not p.is_empty]) if len(polys) != 1 else polys[0]
        return s if s.is_valid else s.buffer(0)
    if t == "line":
        if len(c) < 2:
            return None
        s = LineString(c)
        return s.buffer(width_m / 2, cap_style="flat") if width_m else s
    s = Point(c)
    return s.buffer(radius_m) if radius_m else s


def burn(shapes, n, half, px, values=None, out=None, dtype=np.uint8, all_touched=False):
    """rasterise shapes (with values, else 1) into an n x n array, later shapes over earlier ones"""
    out = np.zeros((n, n), dtype) if out is None else out
    vals = values if values is not None else [1] * len(shapes)
    sv = [(mapping(s), v) for s, v in zip(shapes, vals) if s is not None and not s.is_empty]
    if sv:
        features.rasterize(sv, out=out, transform=transform(half, px), all_touched=all_touched)
    return out
