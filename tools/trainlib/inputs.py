"""A model's input channels from a dump, as bytes (C x n x n, uint8), the layout every image model
reads. Each `[[input]]` of a model file is one channel:
  raster = [names, first present wins], band, scale: byte = value * scale, clipped to 0..255
  flag = [raster names]: 255 where one of them has data (says a channel is real, not missing)
  claims = [rules], draw = fill | outline | line: a vector plane from claims (width_m for lines and
           outlines, width_attr to take a stated width, e.g. a road's)
  group: the channels dropped together in modality dropout (photo, nir, lidar, ...)
"""
import re

import numpy as np

from . import claims as cl
from . import draw

BYTE = 255


def _num(v):
    """a stated length in metres ("7.5", "24'", "3 m"), or None; feet converted (1 ft = 0.3048 m, exact)"""
    if v is None:
        return None
    s = str(v).split(";")[0].strip()
    m = re.match(r"^-?[0-9]*\.?[0-9]+", s)
    if not m:
        return None
    x = float(m.group(0))
    return x * 0.3048 if s.endswith("'") or s.endswith("ft") else x


def raster_channel(dump, spec):
    for name in spec["raster"]:
        v = dump.band(name, spec["band"])
        if v is not None and np.isfinite(v).any():
            b = np.nan_to_num(v * spec["scale"], nan=0.0)
            return np.clip(np.round(b), 0, BYTE).astype(np.uint8), True
    return np.zeros((dump.n, dump.n), np.uint8), False


def flag_channel(dump, spec):
    for name in spec["flag"]:
        r = dump.rasters.get(name)
        if r is None:
            continue
        v = dump.band(name, r["bands"][0])
        if np.isfinite(v).any():
            return np.where(np.isfinite(v), BYTE, 0).astype(np.uint8), True
    return np.zeros((dump.n, dump.n), np.uint8), False


def vector_channel(dump, spec):
    shapes = []
    for c, rule in cl.select(spec["claims"], dump.claims):
        mode = spec.get("draw", "fill")
        w = _num(c["attrs"].get(spec["width_attr"])) if spec.get("width_attr") else None
        w = w or rule.get("width_m") or spec.get("width_m")
        if mode == "outline" and c["geom"]["type"] == "area":
            s = draw.shape(c["geom"])
            s = s.boundary.buffer(w / 2) if s is not None else None
        elif c["geom"]["type"] == "area":
            s = draw.shape(c["geom"])
        else:
            s = draw.shape(c["geom"], width_m=w, radius_m=rule.get("radius_m") or spec.get("radius_m"))
        shapes.append(s)
    a = draw.burn(shapes, dump.n, dump.half, dump.px, values=[BYTE] * len(shapes))
    return a, bool(shapes)


def channel(dump, spec):
    if "raster" in spec:
        return raster_channel(dump, spec)
    if "flag" in spec:
        return flag_channel(dump, spec)
    return vector_channel(dump, spec)


def build(dump, specs):
    """(C x n x n uint8, [present per channel])"""
    out, present = [], []
    for s in specs:
        a, p = channel(dump, s)
        out.append(a)
        present.append(p)
    return np.stack(out), present


def groups(specs):
    """channel indices per dropout group"""
    g = {}
    for i, s in enumerate(specs):
        g.setdefault(s.get("group", "vector"), []).append(i)
    return g
