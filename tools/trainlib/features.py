"""Feature rows for tabular models (SRC167: training rows harvested from the manifests at sampled
sites, never from named places). One row per object a model file's `objects` rules select (or one
per site when objects = "site"); its features are entries of the catalogue below, its label an
attribute of the object or a rate measured at the site. Features are measured at the place (shape,
lidar, imagery, neighbours, the site's own traits): no country or region feature (BLD43, SRC165).

Catalogue (`[[feature]]` fn = ...):
  geom      measure = area | perimeter | compactness | elongation | vertices
  raster    raster, band, stat = mean | std | p10 | p50 | p90 over the object (lines and points
            buffered by buffer_m)
  ratio     raster, a, b: mean (a - b) / (a + b) over the object (e.g. NDVI from nir and red)
  attr      attr: a number the object's source states (levels, height), parsed
  near      rules, radius_m, stat = count | mean_area: claims around the object's centre
  dist      rules: distance (m) to the nearest such claim
  site      trait: the development site's measured trait (defs/site_list.toml)
  surface   raster, band (a height above ground), measure: the roof surface over the footprint
            (BLD111) — pca_flatness, pca_tilt (the points' least-variance axis), tilt (quantile q of
            the cells' slope, deg), flat_share (cells under flat_deg), azimuth_share (tilted cells
            whose downslope lies within [lo, hi] deg of the footprint's long axis, folded to 0-90),
            end_drop (top quantile q minus the mean of the end `share` along the long axis),
            side_asym (the two long halves' mean difference), centre_rise (the middle `share`
            across the long axis minus the rest)
"""
import json
import math

import numpy as np
from shapely.strtree import STRtree

from . import claims as cl
from . import defs, draw
from .inputs import _num

STATS = {"mean": np.nanmean, "std": np.nanstd, "p10": lambda v: np.nanpercentile(v, 10), "p50": np.nanmedian, "p90": lambda v: np.nanpercentile(v, 90)}


class Ctx:
    """per-site caches: claim shapes per rule set, the site's traits"""

    def __init__(self, dump, site):
        self.dump = dump
        self.site = site
        self._sets = {}

    def shapes(self, rules):
        key = json.dumps(rules, sort_keys=True)
        if key not in self._sets:
            ss = [draw.shape(c["geom"]) for c, _ in cl.select(rules, self.dump.claims)]
            ss = [s for s in ss if s is not None and not s.is_empty]
            self._sets[key] = (ss, STRtree(ss) if ss else None)
        return self._sets[key]


def pixels(dump, shape, buffer_m):
    s = shape if shape.geom_type in ("Polygon", "MultiPolygon") else shape.buffer(buffer_m or dump.px)
    return draw.burn([s], dump.n, dump.half, dump.px, all_touched=True) > 0


def feature(f, c, shape, ctx, cache):
    fn = f["fn"]
    if fn == "geom":
        q = f["measure"]
        if q == "area":
            return shape.area
        if q == "perimeter":
            return shape.length
        if q == "compactness":
            return 4 * math.pi * shape.area / shape.length ** 2 if shape.length else None
        if q == "vertices":
            g = c["geom"]
            return sum(len(r) for p in g["coords"] for r in p) if g["type"] == "area" else len(g["coords"])
        if q == "elongation":
            r = shape.minimum_rotated_rectangle
            xs, ys = r.exterior.coords.xy
            e = sorted(math.dist((xs[i], ys[i]), (xs[i + 1], ys[i + 1])) for i in range(2))
            return e[1] / e[0] if e[0] else None
    if fn in ("raster", "ratio"):
        if "mask" not in cache:
            cache["mask"] = pixels(ctx.dump, shape, f.get("buffer_m"))
        mk = cache["mask"]
        if fn == "raster":
            b = ctx.dump.band(f["raster"], f["band"])
            v = b[mk] if b is not None else np.array([])
            v = v[np.isfinite(v)]
            return float(STATS[f["stat"]](v)) if v.size else None
        a, b = ctx.dump.band(f["raster"], f["a"]), ctx.dump.band(f["raster"], f["b"])
        if a is None or b is None:
            return None
        s = a[mk] + b[mk]
        v = (a[mk] - b[mk])[s > 0] / s[s > 0]
        return float(np.nanmean(v)) if v.size else None
    if fn == "attr":
        return _num(c["attrs"].get(f["attr"]))
    if fn == "near":
        ss, tree = ctx.shapes(f["rules"])
        if tree is None:
            return 0.0
        hits = [ss[i] for i in tree.query(shape.centroid.buffer(f["radius_m"])) if ss[i] is not shape]
        if f["stat"] == "count":
            return float(len(hits))
        return float(np.mean([h.area for h in hits])) if hits else None
    if fn == "dist":
        ss, tree = ctx.shapes(f["rules"])
        if tree is None:
            return None
        return float(shape.distance(ss[tree.nearest(shape)]))
    if fn == "surface":
        return surface(f, shape, ctx, cache)
    if fn == "site":
        v = ctx.site.get(f["trait"])
        return float(v) if isinstance(v, (int, float)) else None
    raise SystemExit(f"unknown feature fn {fn}")


def surface(f, shape, ctx, cache):
    """the roof surface measures over the footprint (see the catalogue above)"""
    key = ("surf", f["raster"], f["band"])
    if key not in cache:
        cache[key] = None
        h = ctx.dump.band(f["raster"], f["band"])
        if "mask" not in cache:
            cache["mask"] = pixels(ctx.dump, shape, f.get("buffer_m"))
        mk = cache["mask"]
        if h is not None and mk.sum() >= 3:
            px, half = ctx.dump.px, ctx.dump.half
            gy, gx = np.gradient(h, px)
            # rows run north to south (draw.transform), so northing is minus the row gradient
            gy = -gy
            j, i = np.nonzero(mk & np.isfinite(h))
            if len(j) >= 3:
                x, y, z = -half + (i + 0.5) * px, half - (j + 0.5) * px, h[j, i]
                r = shape.minimum_rotated_rectangle
                xs, ys = r.exterior.coords.xy
                e = [(xs[k + 1] - xs[k], ys[k + 1] - ys[k]) for k in range(2)]
                ax = max(e, key=lambda v: math.hypot(*v))
                ux = np.array(ax) / (math.hypot(*ax) or 1.0)
                u = (x - x.mean()) * ux[0] + (y - y.mean()) * ux[1]
                v = -(x - x.mean()) * ux[1] + (y - y.mean()) * ux[0]
                sx, sy = gx[j, i], gy[j, i]
                cache[key] = {"z": z, "u": u, "v": v, "tilt": np.degrees(np.arctan(np.hypot(sx, sy))),
                              "rel": np.degrees(np.abs(np.arctan2(sx * ux[1] - sy * ux[0], sx * ux[0] + sy * ux[1]))),
                              "pts": np.stack([x, y, z], 1)}
    m = cache[key]
    if m is None:
        return None
    q = f["measure"]
    ok = np.isfinite(m["tilt"])
    if q in ("pca_flatness", "pca_tilt"):
        pts = m["pts"][np.isfinite(m["pts"]).all(1)]
        if len(pts) < 3:
            return None
        w, vec = np.linalg.eigh(np.cov((pts - pts.mean(0)).T))
        if q == "pca_flatness":
            return float(w[0] / w.sum()) if w.sum() > 0 else None
        return float(np.degrees(np.arccos(min(1.0, abs(vec[2, 0])))))
    if q == "tilt":
        return float(np.quantile(m["tilt"][ok], f["q"])) if ok.any() else None
    if q == "flat_share":
        return float(np.mean(m["tilt"][ok] < f["flat_deg"])) if ok.any() else None
    if q == "azimuth_share":
        t = ok & (m["tilt"] >= f["flat_deg"])
        if not t.any():
            return 0.0
        rel = np.minimum(m["rel"][t], 180.0 - m["rel"][t])
        return float(np.mean((rel >= f["lo"]) & (rel < f["hi"])))
    z, u, v = m["z"], m["u"], m["v"]
    if q == "end_drop":
        span = u.max() - u.min()
        ends = (u <= u.min() + span * f["share"]) | (u >= u.max() - span * f["share"])
        return float(np.nanquantile(z, f["q"]) - np.nanmean(z[ends])) if ends.any() else None
    if q == "side_asym":
        a, b = z[v < 0], z[v >= 0]
        return float(abs(np.nanmean(a) - np.nanmean(b))) if len(a) and len(b) else None
    if q == "centre_rise":
        w = v.max() - v.min()
        mid = np.abs(v) <= w * f["share"] / 2
        return float(np.nanmean(z[mid]) - np.nanmean(z[~mid])) if mid.any() and (~mid).any() else None
    raise SystemExit(f"unknown surface measure {q}")


def label_of(m, c):
    L = m["label"]
    v = c["attrs"].get(L["attr"])
    if v is None or v == "":
        return None
    if L["type"] == "number":
        return _num(v)
    v = str(v).lower()
    table = L.get("values")
    if table is None:
        return v
    for cls, pats in table.items():
        if v in [p.lower() for p in pats]:
            return cls
    return None


def site_label(L, ctx):
    """the site's label: a count of `count` claims per `per` length (km); or a share, the summed
    `part` attributes ([attr, weight]; those a table lacks count none) over the summed `whole`
    attribute of the `from` claims"""
    if "part" in L:
        num = den = 0.0
        for c, _ in cl.select(L["from"], ctx.dump.claims):
            a = c["attrs"]
            w = _num(a.get(L["whole"]))
            # tables name their categories apart (3 or more cars, or 3 and 4 or more): a part a table
            # does not have is none of its households; a table with none of the parts says nothing
            parts = [(_num(a.get(k)), wt) for k, wt in L["part"]]
            if w is None or w <= 0 or all(v is None for v, _ in parts):
                continue
            num += sum(v * wt for v, wt in parts if v is not None)
            den += w
        return (num / den, None) if den > 0 else (None, "no area table answers here")
    from .targets import answered
    if not answered(ctx.dump, L["complete"]):
        return None, "no complete source of the counted kind here"
    n = len(cl.select(L["count"], ctx.dump.claims))
    ss, _ = ctx.shapes(L["per"])
    km = sum(s.length for s in ss) / L["per_unit_m"]
    if km <= 0:
        return None, "nothing to count per"
    return n / km, None


def site_rows(m, ctx):
    """one row for the site: its label (site_label), the features of its whole square"""
    y, why = site_label(m["label"], ctx)
    if y is None:
        return [], why
    from shapely.geometry import box
    sq = box(-ctx.dump.half, -ctx.dump.half, ctx.dump.half, ctx.dump.half)
    f = {x["name"]: feature(x, {"attrs": {}, "geom": {"type": "area", "coords": [[list(sq.exterior.coords)]]}}, sq, ctx, {}) for x in m["feature"]}
    return [{"label": y, "features": f}], None


def rows(m, dump, base):
    site_id = base.replace("\\", "/").split("/")[-1]
    site = next((s for s in defs.sites() if s["id"] == site_id), {})
    ctx = Ctx(dump, site)
    if m["objects"] == "site":
        out, why = site_rows(m, ctx)
    else:
        out, why = [], None
        for c, _ in cl.select(m["objects"], dump.claims):
            y = label_of(m, c)
            if y is None:
                continue
            s = draw.shape(c["geom"])
            if s is None or s.is_empty:
                continue
            cache = {}
            out.append({"label": y, "features": {f["name"]: feature(f, c, s, ctx, cache) for f in m["feature"]}, "source": c["source"]})
    if not out:
        return {"ok": False, "why": why or f"no object with a stated {m['label'].get('attr', 'label')}"}
    with open(base + ".jsonl", "w") as fh:
        for r in out:
            fh.write(json.dumps(r) + "\n")
    labels = [r["label"] for r in out]
    stat = {"rows": len(out)}
    if m["label"]["type"] != "number":
        stat["classes"] = {k: labels.count(k) for k in sorted(set(labels))}
    return {"ok": True, **stat}
