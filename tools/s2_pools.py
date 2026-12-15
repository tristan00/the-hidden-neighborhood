"""Pools in the Sentinel-2 summer water index (LOT110; run by crates/sources_raster/src/model.rs).

args: in_path out_path w h pixel_m model_json merc_json
The input's pixels are not read: only its grid (w x h over the Web Mercator bounds merc_json =
[minx, miny, maxx, maxy]). model_json: {"stac": search URL, "collection", "green", "nir" (asset
keys), "years": [...], "summer_north": [months], "summer_south": [months], "max_cloud": %,
"background_px": side of the median window (pixels of 10 m), "delta": the water index over its
surroundings a pool cell needs, "max_scenes": per year, "workers": requests at once}.
Per year, the median McFeeters water index (green - nir) / (green + nir) of that year's summer
scenes under max_cloud (summer months by the hemisphere of the bounds' centre); a cell is a pool in
a year where it exceeds the median of the window around it by delta. Written: one byte a pixel of
the input's grid, 0 none, else 1 + the index in years of the first year of the run of pool years
that reaches the last year read (a pool still there, since that year).
"""
import json
import math
import os
import sys
from concurrent.futures import ThreadPoolExecutor

import numpy as np
import rasterio
import requests
from rasterio.warp import Resampling, reproject
from scipy import ndimage

MERC = "EPSG:3857"
# a COG is read by ranges: no directory listing beside it; Element 84 Sentinel-2 COGs are public on S3
os.environ.setdefault("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
os.environ.setdefault("AWS_NO_SIGN_REQUEST", "YES")


def lat_of(y):
    return math.degrees(2 * math.atan(math.exp(y / 6378137.0)) - math.pi / 2)


def lon_of(x):
    return math.degrees(x / 6378137.0)


def main():
    out_path, w, h = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
    cfg, merc = json.loads(sys.argv[6]), json.loads(sys.argv[7])
    bbox = [lon_of(merc[0]), lat_of(merc[1]), lon_of(merc[2]), lat_of(merc[3])]
    months = cfg["summer_north"] if bbox[1] + bbox[3] > 0 else cfg["summer_south"]
    # the 10 m working grid over the bounds
    cell = cfg["cell_m"]
    nx, ny = max(1, int((merc[2] - merc[0]) / cell)), max(1, int((merc[3] - merc[1]) / cell))
    grid = rasterio.transform.from_bounds(*merc, nx, ny)
    # every year's summer searches, then every scene's two bands, read side by side (cfg "workers"
    # requests at once); the scenes are stacked in search order, so the result is the one a read in
    # turn gives
    searches = []
    for year in cfg["years"]:
        for m in months:
            y = year if not (m < months[0]) else year + 1
            last = [31, 29 if y % 4 == 0 else 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][m - 1]
            searches.append((year, {"collections": [cfg["collection"]], "bbox": bbox, "datetime": f"{y}-{m:02d}-01T00:00:00Z/{y}-{m:02d}-{last}T23:59:59Z",
                                    "query": {"eo:cloud_cover": {"lt": cfg["max_cloud"]}}, "limit": cfg["max_scenes"]}))

    def search(body):
        return requests.post(cfg["stac"], json=body, timeout=cfg["timeout_s"]).json().get("features", [])

    def band(href):
        dst = np.full((ny, nx), np.nan, dtype=np.float32)
        with rasterio.open(href) as src:
            reproject(rasterio.band(src, 1), dst, dst_transform=grid, dst_crs=MERC, resampling=Resampling.bilinear, src_nodata=0, dst_nodata=np.nan)
        return dst

    with ThreadPoolExecutor(cfg["workers"]) as ex:
        found = list(ex.map(search, [b for _, b in searches]))
        scenes = [(year, f) for (year, _), fs in zip(searches, found) for f in fs]
        read = list(ex.map(band, [f["assets"][k]["href"] for _, f in scenes for k in (cfg["green"], cfg["nir"])]))
    by_year = {}
    for i, (year, _) in enumerate(scenes):
        g, n = read[2 * i], read[2 * i + 1]
        with np.errstate(invalid="ignore", divide="ignore"):
            by_year.setdefault(year, []).append((g - n) / (g + n))
    pool_years = []
    for year in cfg["years"]:
        stack = by_year.get(year, [])
        if not stack:
            pool_years.append(None)
            continue
        med = np.nanmedian(np.stack(stack), axis=0)
        bg = ndimage.median_filter(np.nan_to_num(med, nan=-1.0), size=cfg["background_px"])
        pool_years.append((med - bg) >= cfg["delta"])
    out = np.zeros((ny, nx), dtype=np.uint8)
    run_start = np.full((ny, nx), -1)
    for i, p in enumerate(pool_years):
        if p is None:
            continue
        run_start = np.where(p, np.where(run_start < 0, i, run_start), -1)
    read = [i for i, p in enumerate(pool_years) if p is not None]
    if read:
        out = np.where(run_start >= 0, run_start + 1, 0).astype(np.uint8)
    # onto the input's grid, nearest
    full = np.zeros((h, w), dtype=np.uint8)
    reproject(out, full, src_transform=grid, src_crs=MERC, dst_transform=rasterio.transform.from_bounds(*merc, w, h), dst_crs=MERC, resampling=Resampling.nearest)
    full.tofile(out_path)


if __name__ == "__main__":
    main()
