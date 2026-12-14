"""Square checks from ESA WorldCover: share of water, built-up and no-data pixels, read block by block from the
Cloud-Optimised GeoTIFFs; every block and every answer cached."""
import os, json, math, hashlib
import numpy as np

from .common import D, FetchError, check_time, cpath, ledger_add
from .geo import square_bounds


_WC = {}


def wc_tile_name(lat, lon):
    s = D["sources"]["worldcover"]["tile_deg"]
    la = int(math.floor(lat / s) * s)
    lo = int(math.floor(lon / s) * s)
    return f"{'N' if la >= 0 else 'S'}{abs(la):02d}{'E' if lo >= 0 else 'W'}{abs(lo):03d}", la, lo


def wc_dataset(tile):
    import rasterio
    if tile not in _WC:
        url = D["sources"]["worldcover"]["url"].format(tile=tile)
        env = rasterio.Env(GDAL_DISABLE_READDIR_ON_OPEN="EMPTY_DIR", CPL_VSIL_CURL_ALLOWED_EXTENSIONS=".tif",
                           GDAL_HTTP_USERAGENT=D["http"]["user_agent"], GDAL_HTTP_MAX_RETRY=str(D["http"]["attempts"]),
                           GDAL_HTTP_RETRY_DELAY=str(D["http"]["retry_wait_s"]))
        env.__enter__()
        try:
            ds = rasterio.open("/vsicurl/" + url, overview_level=D["sources"]["worldcover"]["overview_level"])
        except Exception as e:
            raise FetchError(f"{url}: {e}")
        _WC[tile] = ds
    return _WC[tile]


def wc_block(tile, bx, by):
    p = cpath("worldcover", f"{tile}_{D['sources']['worldcover']['overview_level']}_{bx}_{by}.npz")
    if os.path.exists(p):
        return np.load(p)["a"]
    from rasterio.windows import Window
    check_time()
    ds = wc_dataset(tile)
    bh, bw = ds.block_shapes[0]
    win = Window(bx * bw, by * bh, min(bw, ds.width - bx * bw), min(bh, ds.height - by * bh))
    try:
        a = ds.read(1, window=win)
        size = ds.get_tag_item(f"BLOCK_SIZE_{bx}_{by}", "TIFF", bidx=1)
    except Exception as e:
        raise FetchError(f"WorldCover {tile} block {bx},{by}: {e}")
    ledger_add("worldcover", tile, int(size or 0))
    np.savez_compressed(p + ".tmp.npz", a=a)
    os.replace(p + ".tmp.npz", p)
    return a


def wc_window(s, w, n, e):
    """Class array (row 0 north) covering the lat/lon box, with its pixel-centre latitudes and longitudes."""
    tile, la, lo = wc_tile_name((s + n) / 2, (w + e) / 2)
    st = D["sources"]["worldcover"]["tile_deg"]
    # pixel size from the tile's own grid: open (cached) the dataset only if a block is missing
    meta_p = cpath("worldcover", f"{tile}_{D['sources']['worldcover']['overview_level']}_meta.json")
    if os.path.exists(meta_p):
        meta = json.load(open(meta_p))
    else:
        ds = wc_dataset(tile)
        meta = {"width": ds.width, "height": ds.height, "bw": ds.block_shapes[0][1], "bh": ds.block_shapes[0][0],
                "west": ds.transform.c, "north": ds.transform.f, "px": ds.transform.a, "py": -ds.transform.e}
        json.dump(meta, open(meta_p, "w"))
    if s < la or n > la + st or w < lo or e > lo + st:
        # the box crosses a tile edge: split it (rare; at most four tiles)
        raise CrossTile()
    c0 = int(math.floor((w - meta["west"]) / meta["px"])); c1 = int(math.ceil((e - meta["west"]) / meta["px"]))
    r0 = int(math.floor((meta["north"] - n) / meta["py"])); r1 = int(math.ceil((meta["north"] - s) / meta["py"]))
    c0, r0 = max(c0, 0), max(r0, 0)
    c1, r1 = min(c1, meta["width"]), min(r1, meta["height"])
    out = np.zeros((r1 - r0, c1 - c0), np.uint8)
    for by in range(r0 // meta["bh"], (r1 - 1) // meta["bh"] + 1):
        for bx in range(c0 // meta["bw"], (c1 - 1) // meta["bw"] + 1):
            a = wc_block(tile, bx, by)
            br0, bc0 = by * meta["bh"], bx * meta["bw"]
            ys0, ys1 = max(r0, br0), min(r1, br0 + a.shape[0])
            xs0, xs1 = max(c0, bc0), min(c1, bc0 + a.shape[1])
            out[ys0 - r0:ys1 - r0, xs0 - c0:xs1 - c0] = a[ys0 - br0:ys1 - br0, xs0 - bc0:xs1 - bc0]
    lats = meta["north"] - (np.arange(r0, r1) + 0.5) * meta["py"]
    lons = meta["west"] + (np.arange(c0, c1) + 0.5) * meta["px"]
    return out, lats, lons


class CrossTile(Exception):
    pass


def wc_shares(lat, lon, positions, half):
    """Per position (lat, lon): share of water, of built-up and of no-data pixels in the square."""
    key = hashlib.sha1(json.dumps([round(lat, 6), round(lon, 6), positions, half,
                                   D["sources"]["worldcover"]]).encode()).hexdigest()[:20]
    p = cpath("wc_shares", key[:2], key + ".json")
    if os.path.exists(p):
        return json.load(open(p))
    S = D["sources"]["worldcover"]
    pts = []
    for plat, plon in positions:
        s, w, n, e = square_bounds(plat, plon, half)
        pts.append((s, w, n, e))
    s = min(b[0] for b in pts); w = min(b[1] for b in pts); n = max(b[2] for b in pts); e = max(b[3] for b in pts)
    pieces = []
    try:
        pieces.append(wc_window(s, w, n, e))
    except CrossTile:
        st = S["tile_deg"]
        lat_cuts = sorted({s, n} | {k * st for k in range(int(math.floor(s / st)) + 1, int(math.floor(n / st)) + 1)})
        lon_cuts = sorted({w, e} | {k * st for k in range(int(math.floor(w / st)) + 1, int(math.floor(e / st)) + 1)})
        for a0, a1 in zip(lat_cuts[:-1], lat_cuts[1:]):
            for o0, o1 in zip(lon_cuts[:-1], lon_cuts[1:]):
                pieces.append(wc_window(a0, o0, a1, o1))
    out = []
    for (bs, bw, bn, be) in pts:
        tot = wat = blt = nod = 0
        for arr, lats, lons in pieces:
            mr = (lats >= bs) & (lats <= bn)
            mc = (lons >= bw) & (lons <= be)
            sub = arr[np.ix_(mr, mc)]
            tot += sub.size
            wat += np.isin(sub, S["water_classes"]).sum()
            blt += np.isin(sub, S["built_classes"]).sum()
            nod += np.isin(sub, S["nodata_classes"]).sum()
        out.append({"water": float(wat / tot) if tot else 1.0, "built": float(blt / tot) if tot else 0.0,
                    "nodata": float(nod / tot) if tot else 1.0})
    json.dump(out, open(p + ".tmp", "w"))
    os.replace(p + ".tmp", p)
    return out
