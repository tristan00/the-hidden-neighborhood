# Rasterize lidar point tiles (LAZ) over a Web Mercator box.
# usage: ept_raster.py <list of laz paths> <out> <params json>
#        a list line "copc<TAB>path<TAB>xmin ymin xmax ymax" reads only that box (in the points' own
#        coordinates) of a cloud-optimised point cloud (COPC) file
#        a list line "las<TAB>path<TAB>member<TAB>xmin ymin xmax ymax" reads the points in that box of
#        a whole LAS/LAZ tile, a chunk at a time; a zipped tile is read from its member (empty: every
#        .las/.laz member); a zipped LAZ member is unpacked once next to the zip (LAZ needs seeking)
#        ept_raster.py --box <json {wkt, lonlat [w,s,e,n], proj_dir}>: prints {"box": the lon/lat box in the
#        WKT's coordinates [w,s,e,n], "unit_m": metres in one of its horizontal units}
# params: merc [w,s,e,n], wkt (the points' coordinate system, null for Web Mercator; heights are in
#   its vertical unit, else its horizontal one), width, height, ground [classes], noise [classes], above (m), low_min (m), mid [lo, hi] (m),
#   profile [edges] (m), vegetation [classes],
#   fill_cells: a cell no return fell in takes the nearest cell's values within this many cells (dsm, multi, first, low),
#   proj_dir (also in --box): a folder of PROJ grid files the transformation needs (null: none),
#   bands: the names of the bands to write, in order
# out: float32 bands named in `bands`, each width*height, row 0 north, of:
#   dtm     mean ground elevation (holes filled from the nearest ground cell)
#   dsm     highest return (holes from the dtm)
#   height  dsm - dtm
#   multi   share of returns above `above` that are not the only return of their pulse
#   first   share of returns above `above` that are first returns
#   count   returns above `above`
#   density all returns per cell
#   low     lowest return above `low_min` over the ground (0 where none): under a crown, its base
#   mid     returns between `mid` [lo, hi] metres over the ground (fences and walls, even under crowns)
#   ground  ground-class returns (what a barrier lets through to the ground beneath it)
#   mid_veg share of the `mid` returns classified as vegetation (`vegetation` [classes]); NaN over the
#           whole raster when no return is (a survey that does not classify vegetation)
#   prof0.. returns between successive `profile` edges (metres over the ground): a barrier's vertical
#           profile (a solid plinth under sparse railing bars, a wall's top, a fence's boards)
import sys, json, os, shutil, zipfile
import numpy as np


def proj_grids(d):
    """PROJ looks for grid files in `d` too (a transformation without its grid is metres off)"""
    if d:
        import pyproj
        pyproj.datadir.append_data_dir(d)


if sys.argv[1] == "--box":
    from pyproj import CRS, Transformer
    a = json.loads(sys.argv[2])
    proj_grids(a.get("proj_dir"))
    crs = CRS.from_user_input(a["wkt"])
    horiz = crs.sub_crs_list[0] if crs.is_compound else crs
    t = Transformer.from_crs(4326, horiz, always_xy=True)
    w, s, e, n = a["lonlat"]
    # the box's edges, densely: a projected box's edges bow
    k = np.linspace(0.0, 1.0, 33)
    lon = np.concatenate([w + (e - w) * k, np.full_like(k, e), w + (e - w) * k, np.full_like(k, w)])
    lat = np.concatenate([np.full_like(k, s), s + (n - s) * k, np.full_like(k, n), s + (n - s) * k])
    x, y = t.transform(lon, lat)
    print(json.dumps({"box": [float(np.min(x)), float(np.min(y)), float(np.max(x)), float(np.max(y))], "unit_m": horiz.axis_info[0].unit_conversion_factor}))
    sys.exit(0)

import laspy
from scipy import ndimage

paths = [l.strip() for l in open(sys.argv[1]) if l.strip()]
out = sys.argv[2]
p = json.loads(sys.argv[3])
w, s, e, n = p["merc"]
W, H = p["width"], p["height"]
ground = np.array(p["ground"])
noise = np.array(p["noise"])
above = p["above"]
low_min = p["low_min"]

to_merc, zscale = None, 1.0
if p.get("wkt"):
    from pyproj import CRS, Transformer
    proj_grids(p.get("proj_dir"))
    crs = CRS.from_user_input(p["wkt"])
    horiz = crs.sub_crs_list[0] if crs.is_compound else crs
    to_merc = Transformer.from_crs(horiz, 3857, always_xy=True)
    vert = crs.sub_crs_list[1] if crs.is_compound else horiz
    zscale = vert.axis_info[-1].unit_conversion_factor

# points read at a time from a whole tile: bounds memory, does not change the result
CHUNK = 2_000_000


def las_sources(path, member):
    """the LAS/LAZ streams of a tile file: the file itself, or members of a zip"""
    if not zipfile.is_zipfile(path):
        yield open(path, "rb")
        return
    with zipfile.ZipFile(path) as z:
        names = [member] if member else [i for i in z.namelist() if i.lower().endswith((".las", ".laz"))]
        if not names:
            sys.exit(f"{path}: the zip holds no .las/.laz member")
        for name in names:
            if name.lower().endswith(".laz"):
                unpacked = f"{path}.{os.path.basename(name)}"
                if not os.path.exists(unpacked):
                    with z.open(name) as src, open(unpacked + ".part", "wb") as dst:
                        shutil.copyfileobj(src, dst, 1 << 24)
                    os.replace(unpacked + ".part", unpacked)
                yield open(unpacked, "rb")
            else:
                yield z.open(name)


def records(f):
    """the point records of one list line, in parts"""
    parts = f.split("\t")
    if parts[0] == "copc":
        x0, y0, x1, y1 = map(float, parts[2].split())
        with laspy.CopcReader.open(parts[1]) as r:
            yield r.query(bounds=laspy.copc.Bounds(mins=np.array([x0, y0]), maxs=np.array([x1, y1])))
    elif parts[0] == "las":
        x0, y0, x1, y1 = map(float, parts[3].split())
        for src in las_sources(parts[1], parts[2]):
            with src, laspy.open(src) as r:
                h = r.header
                if h.maxs[0] < x0 or h.mins[0] > x1 or h.maxs[1] < y0 or h.mins[1] > y1:
                    continue
                for c in r.chunk_iterator(CHUNK):
                    cx, cy = np.asarray(c.x), np.asarray(c.y)
                    k = (cx >= x0) & (cx <= x1) & (cy >= y0) & (cy <= y1)
                    if k.any():
                        yield c[k]
    else:
        yield laspy.read(f)


xs, ys, zs, cl, rn, nr = [], [], [], [], [], []
for f in paths:
    for las in records(f):
        x, y = np.asarray(las.x), np.asarray(las.y)
        if to_merc is not None:
            x, y = to_merc.transform(x, y)
        k = (x >= w) & (x < e) & (y >= s) & (y < n)
        if not k.any():
            continue
        xs.append(x[k]); ys.append(y[k]); zs.append(np.asarray(las.z)[k] * zscale)
        cl.append(np.asarray(las.classification)[k]); rn.append(np.asarray(las.return_number)[k]); nr.append(np.asarray(las.number_of_returns)[k])
if not xs:
    sys.exit("no points in the box")
x = np.concatenate(xs); y = np.concatenate(ys); z = np.concatenate(zs)
c = np.concatenate(cl); r = np.concatenate(rn); m = np.concatenate(nr)
keep = ~np.isin(c, noise)
x, y, z, c, r, m = x[keep], y[keep], z[keep], c[keep], r[keep], m[keep]
col = np.clip(((x - w) / (e - w) * W).astype(np.int64), 0, W - 1)
row = np.clip(((n - y) / (n - s) * H).astype(np.int64), 0, H - 1)
idx = row * W + col
N = W * H

g = np.isin(c, ground)
gs = np.bincount(idx[g], weights=z[g], minlength=N)
gc = np.bincount(idx[g], minlength=N)
dtm = np.full(N, np.nan)
dtm[gc > 0] = gs[gc > 0] / gc[gc > 0]
dtm = dtm.reshape(H, W)
hole = np.isnan(dtm)
if hole.all():
    sys.exit("no ground returns in the box")
_, (iy, ix) = ndimage.distance_transform_edt(hole, return_indices=True)
dtm = dtm[iy, ix]

dsm = np.full(N, -np.inf)
np.maximum.at(dsm, idx, z)
dsm = dsm.reshape(H, W)
dsm = np.where(np.isfinite(dsm), dsm, dtm)
dsm = np.maximum(dsm, dtm)
height = dsm - dtm

ag = (z - dtm.reshape(-1)[idx]) > above
cnt = np.bincount(idx[ag], minlength=N).astype(np.float64)
mul = np.bincount(idx[ag & (m > 1)], minlength=N)
fst = np.bincount(idx[ag & (r == 1)], minlength=N)
with np.errstate(invalid="ignore", divide="ignore"):
    multi = np.where(cnt > 0, mul / cnt, 0.0)
    first = np.where(cnt > 0, fst / cnt, 0.0)
dens = np.bincount(idx, minlength=N).astype(np.float64)
hz = z - dtm.reshape(-1)[idx]
lo = np.full(N, np.inf)
k = hz > low_min
np.minimum.at(lo, idx[k], hz[k])
low = np.where(np.isfinite(lo), lo, 0.0)
mlo, mhi = p["mid"]
km = (hz >= mlo) & (hz <= mhi)
mid = np.bincount(idx[km], minlength=N).astype(np.float64)
gnd = np.bincount(idx[g], minlength=N).astype(np.float64)
veg = np.isin(c, np.array(p.get("vegetation") or [], dtype=c.dtype))
if veg.any():
    with np.errstate(invalid="ignore", divide="ignore"):
        mid_veg = np.where(mid > 0, np.bincount(idx[km & veg], minlength=N) / mid, 0.0)
else:
    mid_veg = np.full(N, np.nan)
edges = p.get("profile") or []
prof = [np.bincount(idx[(hz >= a) & (hz < b)], minlength=N).astype(np.float64) for a, b in zip(edges[:-1], edges[1:])]

# cells between scan lines got no return: they take the nearest cell with returns, within fill_cells
empty = (dens == 0).reshape(H, W)
if empty.any() and not empty.all() and p["fill_cells"] > 0:
    dist, (fy, fx) = ndimage.distance_transform_edt(empty, return_indices=True)
    near = (empty & (dist <= p["fill_cells"])).reshape(-1)
    src = (fy * W + fx).reshape(-1)
    dsm = dsm.reshape(-1); dsm[near] = np.maximum(dsm[src[near]], dtm.reshape(-1)[near]); dsm = dsm.reshape(H, W)
    height = dsm - dtm
    for b in (multi, first, low):
        b[near] = b[src[near]]

named = {"dtm": dtm.reshape(-1), "dsm": dsm.reshape(-1), "height": height.reshape(-1), "multi": multi, "first": first, "count": cnt, "density": dens, "low": low, "mid": mid, "ground": gnd, "mid_veg": mid_veg}
named.update({"prof%d" % i: b for i, b in enumerate(prof)})
# the bands the manifest names, in its order
np.concatenate([named[b].astype(np.float32) for b in p["bands"]]).tofile(out)
print(len(x))
