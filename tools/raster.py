# Point clouds (EPT, COPC, LAS/LAZ tiles) and ECW images to rasters over a Web Mercator box.
# usage: raster.py <list of laz paths> <out> <params json> [--points <npz>]
#        a list line "copc<TAB>path<TAB>xmin ymin xmax ymax" reads only that box (in the points' own
#        coordinates) of a cloud-optimised point cloud (COPC) file
#        a list line "las<TAB>path<TAB>member<TAB>xmin ymin xmax ymax" reads the points in that box of
#        a whole LAS/LAZ tile, a chunk at a time; a zipped tile is read from its member (empty: every
#        .las/.laz member); a zipped LAZ member is unpacked once next to the zip (LAZ needs seeking)
#        raster.py --box <json {wkt, lonlat [w,s,e,n], proj_dir}>: prints {"box": the lon/lat box in the
#        WKT's coordinates [w,s,e,n], "unit_m": metres in one of its horizontal units}
#        raster.py --ecw <job json> <out>: ECW images (England's EA vertical aerial photography, SRC35)
#        warped to the job's box like tools/cog_raster.py: job {"merc", "width", "height",
#        "files": [paths, newest first], "bands": [1-based]}; needs a GDAL with the ECW driver
# params: merc [w,s,e,n], wkt (the points' coordinate system, null for Web Mercator; heights are in
#   its vertical unit, else its horizontal one), width, height, ground [classes], noise [classes], remap [[from, to]], above (m), low_min (m), mid [lo, hi] (m),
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
#   veg     share of the returns above `above` classified as vegetation (`vegetation` [classes]): the
#           survey's own vegetation mask (canopy.toml [classes]); NaN when no return is classified so
#   prof0.. returns between successive `profile` edges (metres over the ground): a barrier's vertical
#           profile (a solid plinth under sparse railing bars, a wall's top, a fence's boards)
# beside out (its name without .part, extension .json): what the cloud says about itself, for the
#   ledger (defs/raster.toml): acquisition dates from GPS time (SRC3), the vegetation-classified share
#   (SRC10), the share of cells with non-ground returns and whether that makes a full cloud (SRC11),
#   whether the ground was estimated because the cloud has no ground class (VEG112)
# --points: every return kept (x, y local to the box's south-west corner in metres, height over the
#   ground in cm, class, return number) with a cell index for window queries (SRC16)
import sys, json, os, shutil, zipfile, tomllib, datetime
import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
with open(os.path.join(ROOT, "defs", "raster.toml"), "rb") as _f:
    D = tomllib.load(_f)


def proj_grids(d):
    """PROJ looks for grid files in `d` too (a transformation without its grid is metres off)"""
    if d:
        import pyproj
        pyproj.datadir.append_data_dir(d)


def box_mode(a):
    from pyproj import CRS, Transformer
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


# exit status: no decoder for the format here (the source has nothing for the place, not a failure)
NO_DECODER = 3


def ecw_mode(job, out):
    import rasterio
    from rasterio.enums import Resampling
    from rasterio.transform import from_bounds
    from rasterio.vrt import WarpedVRT
    if not _has_driver("ECW"):
        print("this GDAL has no ECW driver: install a GDAL build with the ECW SDK to read EA aerial photography", file=sys.stderr)
        sys.exit(NO_DECODER)
    w, s, e, n = job["merc"]
    W, H = job["width"], job["height"]
    tr = from_bounds(w, s, e, n, W, H)
    acc = np.full((len(job["bands"]), H, W), np.nan, np.float32)
    for f in job["files"]:
        with rasterio.open(f) as src, WarpedVRT(src, crs="EPSG:3857", transform=tr, width=W, height=H, resampling=Resampling.bilinear, nodata=np.nan, dtype="float32") as v:
            a = v.read(job["bands"])
        fill = np.isnan(acc) & np.isfinite(a)
        acc[fill] = a[fill]
        if not np.isnan(acc).any():
            break
    acc.astype("<f4").tofile(out)


def _has_driver(name):
    import rasterio
    with rasterio.Env() as env:
        return name in env.drivers()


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
    """the point records of one list line, in parts, each with whether its GPS time is adjusted standard time"""
    import laspy
    parts = f.split("\t")
    if parts[0] == "copc":
        x0, y0, x1, y1 = map(float, parts[2].split())
        with laspy.CopcReader.open(parts[1]) as r:
            std = bool(r.header.global_encoding.gps_time_type)
            yield r.query(bounds=laspy.copc.Bounds(mins=np.array([x0, y0]), maxs=np.array([x1, y1]))), std
    elif parts[0] == "las":
        x0, y0, x1, y1 = map(float, parts[3].split())
        for src in las_sources(parts[1], parts[2]):
            with src, laspy.open(src) as r:
                h = r.header
                if h.maxs[0] < x0 or h.mins[0] > x1 or h.maxs[1] < y0 or h.mins[1] > y1:
                    continue
                std = bool(h.global_encoding.gps_time_type)
                for c in r.chunk_iterator(CHUNK):
                    cx, cy = np.asarray(c.x), np.asarray(c.y)
                    k = (cx >= x0) & (cx <= x1) & (cy >= y0) & (cy <= y1)
                    if k.any():
                        yield c[k], std
    else:
        las = laspy.read(f)
        yield las, bool(las.header.global_encoding.gps_time_type)


def gps_dates(times):
    """the 1st and 99th percentile acquisition dates of adjusted standard GPS times (ISO dates)"""
    d = D["date"]
    if times.size == 0:
        return None
    epoch = datetime.datetime.fromisoformat(d["gps_epoch"])
    out = []
    for q in d["percentiles"]:
        s = float(np.percentile(times, q)) + d["adjusted_offset_s"] - d["leap_s"]
        out.append((epoch + datetime.timedelta(seconds=s)).date().isoformat())
    return out


def estimated_ground(x, y, z, w, s, e, n, W, H):
    """VEG112: the lowest return of each block of cells, as the ground of a cloud with no ground class"""
    b = D["ground_fallback"]["block_cells"]
    bw, bh = -(-W // b), -(-H // b)
    col = np.clip(((x - w) / (e - w) * W).astype(np.int64) // b, 0, bw - 1)
    row = np.clip(((n - y) / (n - s) * H).astype(np.int64) // b, 0, bh - 1)
    lo = np.full(bw * bh, np.inf)
    np.minimum.at(lo, row * bw + col, z)
    lo = lo.reshape(bh, bw)
    return np.isfinite(lo), lo


def rasterize(paths, out, p, points_out):
    from scipy import ndimage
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

    xs, ys, zs, cl, rn, nr, gt = [], [], [], [], [], [], []
    for f in paths:
        for las, std in records(f):
            x, y = np.asarray(las.x), np.asarray(las.y)
            if to_merc is not None:
                x, y = to_merc.transform(x, y)
            k = (x >= w) & (x < e) & (y >= s) & (y < n)
            names = set(las.point_format.dimension_names)
            # SRC9: points the provider flags withheld (LAS 1.4 R15 classification flag) are not data
            if "withheld" in names:
                k &= ~np.asarray(las.withheld, dtype=bool)
            if not k.any():
                continue
            xs.append(x[k]); ys.append(y[k]); zs.append(np.asarray(las.z)[k] * zscale)
            cl.append(np.asarray(las.classification)[k]); rn.append(np.asarray(las.return_number)[k]); nr.append(np.asarray(las.number_of_returns)[k])
            if std and "gps_time" in names:
                gt.append(np.asarray(las.gps_time)[k])
    if not xs:
        sys.exit("no points in the box")
    x = np.concatenate(xs); y = np.concatenate(ys); z = np.concatenate(zs)
    c = np.concatenate(cl); r = np.concatenate(rn); m = np.concatenate(nr)
    # SRC9: a provider's own or synthetic classes read as the standard ones its manifest names
    # (`remap` [[from, to], ...]); then noise classes are dropped
    for a, b in p.get("remap") or []:
        c = np.where(c == a, b, c).astype(c.dtype)
    keep = ~np.isin(c, noise)
    x, y, z, c, r, m = x[keep], y[keep], z[keep], c[keep], r[keep], m[keep]
    col = np.clip(((x - w) / (e - w) * W).astype(np.int64), 0, W - 1)
    row = np.clip(((n - y) / (n - s) * H).astype(np.int64), 0, H - 1)
    idx = row * W + col
    N = W * H

    g = np.isin(c, ground)
    estimated = not g.any()
    if estimated:
        # VEG112: no ground class: the ground is each block's lowest return, marked estimated
        seen, lo = estimated_ground(x, y, z, w, s, e, n, W, H)
        _, (iy, ix) = ndimage.distance_transform_edt(~seen, return_indices=True)
        b = D["ground_fallback"]["block_cells"]
        dtm = np.kron(lo[iy, ix], np.ones((b, b)))[:H, :W]
        g = np.zeros_like(g)
    else:
        gs = np.bincount(idx[g], weights=z[g], minlength=N)
        gc = np.bincount(idx[g], minlength=N)
        dtm = np.full(N, np.nan)
        dtm[gc > 0] = gs[gc > 0] / gc[gc > 0]
        dtm = dtm.reshape(H, W)
        hole = np.isnan(dtm)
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
        with np.errstate(invalid="ignore", divide="ignore"):
            veg_share = np.where(cnt > 0, np.bincount(idx[ag & veg], minlength=N) / cnt, 0.0)
    else:
        mid_veg = np.full(N, np.nan)
        veg_share = np.full(N, np.nan)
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

    named = {"dtm": dtm.reshape(-1), "dsm": dsm.reshape(-1), "height": height.reshape(-1), "multi": multi, "first": first, "count": cnt, "density": dens, "low": low, "mid": mid, "ground": gnd, "mid_veg": mid_veg, "veg": veg_share}
    named.update({"prof%d" % i: b for i, b in enumerate(prof)})
    # the bands the manifest names, in its order
    np.concatenate([named[b].astype(np.float32) for b in p["bands"]]).tofile(out)

    # what the cloud says about itself (defs/raster.toml)
    cd = D["cloud"]
    cell_m = (e - w) / W
    ratio = max(1, int(round(cd["check_cell_m"] / cell_m)))
    cw, ch = -(-W // ratio), -(-H // ratio)
    coarse = (row // ratio) * cw + (col // ratio)
    nong = np.bincount(coarse[~np.isin(c, ground)], minlength=cw * ch) > 0
    share = float(nong.mean())
    above_g = hz > above
    vc = np.isin(c, np.array(cd["vegetation_classes"], dtype=c.dtype))
    meta = {"points": int(len(x)), "dates": gps_dates(np.concatenate(gt)) if gt else None,
            "vegetation_classified_share": float((vc & above_g).sum() / max(1, above_g.sum())),
            "nonground_cell_share": share, "full_cloud": share >= cd["full_cloud_share"], "ground_estimated": estimated}
    base = out[:-len(".part")] if out.endswith(".part") else out
    with open(base + ".json", "w") as fh:
        json.dump(meta, fh)

    if points_out:
        pd = D["points"]
        lx, ly = x - w, y - s
        cell = (np.floor(ly / pd["cell_m"]).astype(np.int32) * int(np.ceil((e - w) / pd["cell_m"])) + np.floor(lx / pd["cell_m"]).astype(np.int32))
        order = np.argsort(cell, kind="stable")
        np.savez_compressed(points_out, x=lx[order].astype(np.float32), y=ly[order].astype(np.float32), h_cm=np.round(hz[order] / pd["height_unit_m"]).astype(np.int32),
                            cls=c[order].astype(np.uint8), ret=r[order].astype(np.uint8), cell=cell[order], cell_m=pd["cell_m"])
    print(len(x))


if __name__ == "__main__":
    if sys.argv[1] == "--box":
        box_mode(json.loads(sys.argv[2]))
    elif sys.argv[1] == "--ecw":
        ecw_mode(json.load(open(sys.argv[2])), sys.argv[3])
    else:
        pts = sys.argv[sys.argv.index("--points") + 1] if "--points" in sys.argv else None
        rasterize([l.strip() for l in open(sys.argv[1]) if l.strip()], sys.argv[2], json.loads(sys.argv[3]), pts)
