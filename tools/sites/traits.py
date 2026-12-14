"""The traits step: per chosen site, relief (Terrarium), distance to the ocean coast (Natural Earth) and Koppen
class; cached in traits.json."""
import os, json, math, zipfile
import numpy as np

from .common import D, check_time, cpath, http_get, bulk_path
from .geo import m_per_deg, square_bounds, read_shapes, project
from .draw import draw_result


def terrarium_tile(z, x, y):
    p = cpath("terrarium", str(z), f"{x}_{y}.png")
    if not os.path.exists(p):
        check_time()
        url = D["sources"]["terrarium"]["url"].format(z=z, x=x, y=y)
        b = http_get(url, "terrarium")
        open(p + ".tmp", "wb").write(b)
        os.replace(p + ".tmp", p)
    from PIL import Image
    a = np.asarray(Image.open(p).convert("RGB")).astype(np.float64)
    return a[..., 0] * 256 + a[..., 1] + a[..., 2] / 256 - D["sources"]["terrarium"]["offset_m"]


def relief(lat, lon, half):
    """Elevation range (max - min) and mean of the Terrarium pixels whose centres lie in the square."""
    S = D["sources"]["terrarium"]
    z, px = S["zoom"], S["tile_px"]
    s, w, n, e = square_bounds(lat, lon, half)
    nt = 2 ** z
    def fx(lo):
        return (lo + 180.0) / 360.0 * nt * px
    def fy(la):
        r = math.radians(la)
        return (1 - math.log(math.tan(r) + 1 / math.cos(r)) / math.pi) / 2 * nt * px
    x0, x1 = fx(w), fx(e)
    y0, y1 = fy(n), fy(s)
    vals = []
    for ty in range(int(y0 // px), int(y1 // px) + 1):
        for tx in range(int(x0 // px), int(x1 // px) + 1):
            el = terrarium_tile(z, tx, ty)
            gx = tx * px + np.arange(px) + 0.5
            gy = ty * px + np.arange(px) + 0.5
            mx = (gx >= x0) & (gx <= x1)
            my = (gy >= y0) & (gy <= y1)
            if mx.any() and my.any():
                vals.append(el[np.ix_(my, mx)].ravel())
    v = np.concatenate(vals)
    return float(v.max() - v.min()), float(v.mean()), int(v.size)


_COAST = {}


def coast_distance(lat, lon):
    """Distance (m, azimuthal equidistant around the site) to the nearest Natural Earth ocean coastline. Boxes of
    growing size are searched; a hit is accepted once it is nearer than the box edge, so nothing outside is nearer."""
    from pyproj import CRS, Transformer
    from shapely.geometry import box as sbox, Point
    import shapely
    if "lines" not in _COAST:
        recs = read_shapes(bulk_path("ne_coastline"))
        _COAST["lines"] = [g for r, g in recs if g is not None]
        _COAST["tree"] = shapely.STRtree(_COAST["lines"])
    aeqd = CRS.from_proj4(f"+proj=aeqd +lat_0={lat} +lon_0={lon} +datum=WGS84 +units=m")
    tr = Transformer.from_crs("EPSG:4326", aeqd, always_xy=True)
    for r in D["traits"]["coast_search_deg"]:
        bx = sbox(lon - r, lat - r, lon + r, lat + r)
        best = math.inf
        for i in _COAST["tree"].query(bx):
            gm = _COAST["lines"][i].intersection(bx)
            if not gm.is_empty:
                best = min(best, project(gm, tr).distance(Point(0, 0)))
        mlat, mlon = m_per_deg(min(abs(lat) + r, 89.0))
        if best <= r * min(mlat, mlon):
            return float(best)
    return math.inf


_KG = {}


def koppen(lat, lon):
    if "grid" not in _KG:
        with zipfile.ZipFile(bulk_path("koppen")) as zf:
            name = [n for n in zf.namelist() if n.lower().endswith(".txt")][0]
            lines = zf.read(name).decode("latin-1").splitlines()
        cells = {}
        for ln in lines:
            p = ln.split()
            if len(p) == 3:
                try:
                    cells[(float(p[0]), float(p[1]))] = p[2]
                except ValueError:
                    pass
        _KG["grid"] = cells
        _KG["keys"] = np.array(list(cells.keys()))
        _KG["vals"] = list(cells.values())
    S = D["sources"]["koppen"]
    k = _KG["keys"]
    d = np.hypot(k[:, 0] - lat, (k[:, 1] - lon) * math.cos(math.radians(lat)))
    i = int(np.argmin(d))
    if d[i] > S["search_deg"]:
        return ""
    return _KG["vals"][i]


def step_traits(args):
    state = draw_result()
    half = D["run"]["square_m"] / 2
    out = {}
    p = cpath("traits.json")
    if os.path.exists(p):
        out = json.load(open(p))
    for s in state["sites"]:
        key = f"{s['lat']:.6f},{s['lon']:.6f}"
        if key in out:
            continue
        check_time()
        rl, mean_el, npx = relief(s["lat"], s["lon"], half)
        out[key] = {"relief_m": rl, "elevation_m": mean_el, "relief_px": npx,
                    "coast_m": coast_distance(s["lat"], s["lon"]), "koppen": koppen(s["lat"], s["lon"])}
        if len(out) % 25 == 0:
            json.dump(out, open(p + ".tmp", "w")); os.replace(p + ".tmp", p)
    json.dump(out, open(p + ".tmp", "w")); os.replace(p + ".tmp", p)
    print(f"traits: {len(out)} sites")
