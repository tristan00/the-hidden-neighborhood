# Read cloud-optimised GeoTIFFs (COG) over a Web Mercator box: only the tiles the box needs, by HTTP
# range (GDAL's /vsicurl/), reprojected to the box's grid.
# usage: cog_raster.py <job json path> <out path>
# job: {"merc": [w, s, e, n] (EPSG:3857 m), "width": W, "height": H,
#       "layers": [{"urls": [...], "bands": [source band numbers, 1-based], "resampling": "bilinear"|"nearest"|...,
#                   "nodata": extra no-data value or null}]}
#   A layer's urls are in order of preference (newest survey first): a pixel takes the first file that
#   has data there; later files fill only what earlier ones left empty.
# out: float32, every layer's bands in order, each W*H, row 0 north; NaN where no file has data.
# stdout: {"used": [[url index of each layer's files that gave pixels]]}
import sys, json
import numpy as np
import rasterio
from rasterio.enums import Resampling
from rasterio.transform import from_bounds
from rasterio.vrt import WarpedVRT

job = json.load(open(sys.argv[1]))
w, s, e, n = job["merc"]
W, H = job["width"], job["height"]
transform = from_bounds(w, s, e, n, W, H)
out = []
used = []
# GDAL HTTP behaviour: no directory listing for sibling files (one request per COG instead of a
# listing), retries on transient errors
env = rasterio.Env(GDAL_DISABLE_READDIR_ON_OPEN="EMPTY_DIR", CPL_VSIL_CURL_ALLOWED_EXTENSIONS=".tif,.tiff,.TIF", GDAL_HTTP_MAX_RETRY="3", GDAL_HTTP_RETRY_DELAY="1", VSI_CACHE="TRUE")
with env:
    for layer in job["layers"]:
        bands = layer["bands"]
        acc = np.full((len(bands), H, W), np.nan, dtype=np.float32)
        took = []
        for k, url in enumerate(layer["urls"]):
            with rasterio.open(url) as src:
                for b in bands:
                    if b > src.count:
                        sys.exit(f"{url} has {src.count} bands, band {b} asked")
                nodata = src.nodata
                with WarpedVRT(src, crs="EPSG:3857", transform=transform, width=W, height=H,
                               resampling=Resampling[layer["resampling"]], src_nodata=nodata,
                               nodata=np.nan, dtype="float32") as vrt:
                    v = vrt.read(bands).astype(np.float32)
            if layer.get("nodata") is not None:
                v[v == np.float32(layer["nodata"])] = np.nan
            empty = np.isnan(acc)
            fill = empty & np.isfinite(v)
            if fill.any():
                took.append(k)
            acc[fill] = v[fill]
            if not np.isnan(acc).any():
                break
        out.append(acc)
        used.append(took)
np.concatenate(out).astype("<f4").tofile(sys.argv[2])
print(json.dumps({"used": used}))
