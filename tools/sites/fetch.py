"""The fetch step: download the bulk sources (GHSL 1 km grids, Natural Earth, Koppen) and unpack the GHSL
GeoTIFFs; resumable."""
import os, zipfile

from .common import D, FetchError, OutOfTime, check_time, download, bulk_sources, bulk_path


def step_fetch(args):
    from concurrent.futures import ThreadPoolExecutor
    todo = [(n, u) for n, u in bulk_sources() if not os.path.exists(bulk_path(n))]
    for n, u in todo:
        print(f"fetch {n}: {u}", flush=True)
    # the JRC server serves each connection at a few hundred kB/s: a few files at once, one connection each
    with ThreadPoolExecutor(D["http"]["parallel_files"]) as ex:
        futs = [ex.submit(download, u, bulk_path(n), "bulk") for n, u in todo]
        errs = []
        for f in futs:
            try:
                f.result()
            except (OutOfTime, FetchError) as e:
                errs.append(e)
    for e in errs:
        if isinstance(e, FetchError):
            raise e
    if errs:
        raise OutOfTime()
    # unpack the GeoTIFFs (GDAL reads them much faster outside the zip)
    for name, url in bulk_sources():
        if not name.startswith("ghsl_"):
            continue
        z = bulk_path(name)
        with zipfile.ZipFile(z) as zf:
            tifs = [n for n in zf.namelist() if n.lower().endswith(".tif")]
            if len(tifs) != 1:
                raise FetchError(f"{z}: expected one GeoTIFF, found {tifs}")
            dest = os.path.join(os.path.dirname(z), os.path.basename(tifs[0]))
            if not os.path.exists(dest):
                check_time()
                with zf.open(tifs[0]) as src, open(dest + ".part", "wb") as f:
                    while True:
                        b = src.read(1 << 24)
                        if not b:
                            break
                        f.write(b)
                os.replace(dest + ".part", dest)
    print("fetch: all bulk sources present")


def ghsl_tif(name):
    d = os.path.dirname(bulk_path("ghsl_" + name))
    t = [f for f in os.listdir(d) if f.lower().endswith(".tif")]
    if len(t) != 1:
        raise FetchError(f"{d}: run the fetch step first")
    return os.path.join(d, t[0])
