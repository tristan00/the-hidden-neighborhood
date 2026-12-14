# Reproducible sampler of the 1,000 development sites.
# Settings: defs/sites.toml. Output: defs/site_list.toml, verify/sites_rejections.md. Caches: out/cache/sites/.
#
# usage: python tools/sample_sites.py <step> [--budget-s S]
#   fetch    download the bulk sources (GHSL 1 km grids, Natural Earth, Koppen); resumable
#   grid     per country: the candidate 1 km cells with their GHSL values, unit and derived variables
#   quotas   print the unit x type quota table (largest-remainder / controlled rounding)
#   draw     draw the sites cell by cell; square checks from WorldCover and OSM (Overpass), all answers cached
#   traits   per chosen site: relief (Terrarium), distance to coast (Natural Earth), Koppen class
#   write    write defs/site_list.toml and verify/sites_rejections.md, print the summary and check it
#   all      every step in order, as far as the time budget allows
# Each step stops cleanly when the time budget runs out (exit code 3) and resumes from its caches on the next run.
# The draw is deterministic: the same defs and the same cached answers give the same list.

import sys, os, json, time, math, hashlib, zipfile, io, tomllib, argparse, re, copy
import numpy as np

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFS = os.path.join(ROOT, "defs", "sites.toml")
INCOMPLETE = 3


class OutOfTime(Exception):
    pass


class FetchError(Exception):
    pass


def load_defs():
    with open(DEFS, "rb") as f:
        return tomllib.load(f)


D = load_defs()
CACHE = os.path.join(ROOT, D["run"]["cache_dir"])
T0 = time.time()
BUDGET = float(D["run"]["budget_s"])


def check_time():
    if time.time() - T0 > BUDGET:
        raise OutOfTime()


def cpath(*parts):
    p = os.path.join(CACHE, *parts)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    return p


# ------------------------------------------------------------------------------------------------
# HTTP
# ------------------------------------------------------------------------------------------------
import requests

SESSION = requests.Session()
SESSION.headers["User-Agent"] = D["http"]["user_agent"]
TIMEOUT = (D["http"]["connect_s"], D["http"]["read_s"])
LEDGER = cpath("downloads.json")


import threading
LEDGER_LOCK = threading.Lock()


def ledger_add(kind, url, nbytes):
    with LEDGER_LOCK:
        _ledger_add(kind, url, nbytes)


def _ledger_add(kind, url, nbytes):
    led = json.load(open(LEDGER)) if os.path.exists(LEDGER) else {}
    e = led.setdefault(kind, {"requests": 0, "bytes": 0})
    e["requests"] += 1
    e["bytes"] += int(nbytes)
    tmp = LEDGER + ".tmp"
    json.dump(led, open(tmp, "w"), indent=1)
    os.replace(tmp, LEDGER)


def http_get(url, kind, params=None):
    """GET with retries; returns bytes. Any final failure raises FetchError."""
    last = None
    for a in range(D["http"]["attempts"]):
        try:
            r = SESSION.get(url, params=params, timeout=TIMEOUT)
            if r.status_code == 200:
                ledger_add(kind, url, len(r.content))
                return r.content
            last = f"HTTP {r.status_code}: {r.text[:200]!r}"
            if r.status_code == 404:
                break
        except requests.RequestException as e:
            last = repr(e)
        time.sleep(D["http"]["retry_wait_s"])
    raise FetchError(f"{url}: {last}")


def download(url, dest, kind):
    """Resumable streamed download of one file to dest. Raises OutOfTime when the budget ends mid-file."""
    if os.path.exists(dest):
        return
    h = SESSION.head(url, timeout=TIMEOUT, allow_redirects=True)
    if h.status_code != 200:
        raise FetchError(f"{url}: HEAD HTTP {h.status_code}")
    total = int(h.headers.get("Content-Length", "0"))
    if total > D["http"]["max_bulk_bytes"]:
        raise FetchError(f"{url}: {total} bytes is over the bulk download limit {D['http']['max_bulk_bytes']}")
    part = dest + ".part"
    have = os.path.getsize(part) if os.path.exists(part) else 0
    while have < total or total == 0:
        check_time()
        hdr = {"Range": f"bytes={have}-{min(total, have + D['http']['chunk_bytes'] * 16) - 1}"} if total else {}
        r = SESSION.get(url, headers=hdr, timeout=TIMEOUT, stream=True)
        if r.status_code not in (200, 206):
            raise FetchError(f"{url}: HTTP {r.status_code}")
        if r.status_code == 200 and have:
            raise FetchError(f"{url}: server ignored the Range request")
        got = 0
        with open(part, "ab") as f:
            for chunk in r.iter_content(D["http"]["chunk_bytes"]):
                f.write(chunk)
                got += len(chunk)
                if time.time() - T0 > BUDGET:
                    break
        ledger_add(kind, url, got)
        have = os.path.getsize(part)
        if total == 0:
            break
        if time.time() - T0 > BUDGET and have < total:
            raise OutOfTime()
    if total and have != total:
        raise FetchError(f"{url}: got {have} of {total} bytes")
    os.replace(part, dest)


def bulk_sources():
    s = D["sources"]
    out = []
    for k in ("smod", "pop", "built_2020", "built_1975", "built_1980", "built_nres_2020", "volume_2020", "volume_nres_2020"):
        out.append(("ghsl_" + k, s["ghsl"][k]))
    for k in ("admin0", "admin1", "coastline"):
        out.append(("ne_" + k, s["natural_earth"][k]))
    out.append(("koppen", s["koppen"]["url"]))
    return out


def bulk_path(name):
    url = dict(bulk_sources())[name]
    return cpath("bulk", name, os.path.basename(url))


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



# ------------------------------------------------------------------------------------------------
# Geometry helpers
# ------------------------------------------------------------------------------------------------
with open(os.path.join(ROOT, "defs", "geodesy.toml"), "rb") as _f:
    GEO = tomllib.load(_f)


def m_per_deg(lat):
    """WGS84 metres per degree of latitude and of longitude (series of defs/geodesy.toml)."""
    p = np.radians(lat)
    a, b = GEO["lat"], GEO["lon"]
    mlat = a[0] + a[1] * np.cos(2 * p) + a[2] * np.cos(4 * p)
    mlon = b[0] * np.cos(p) + b[1] * np.cos(3 * p) + b[2] * np.cos(5 * p)
    return mlat, mlon


def square_bounds(lat, lon, half):
    """(s, w, n, e) of the square of half-side `half` metres centred on lat, lon."""
    mlat, mlon = m_per_deg(lat)
    return lat - half / mlat, lon - half / mlon, lat + half / mlat, lon + half / mlon


def offset(lat, lon, dx, dy):
    mlat, mlon = m_per_deg(lat)
    return lat + dy / mlat, lon + dx / mlon


def read_shapes(zpath):
    import shapefile
    from shapely.geometry import shape
    with zipfile.ZipFile(zpath) as zf:
        base = [n for n in zf.namelist() if n.endswith(".shp")][0][:-4]
        r = shapefile.Reader(shp=io.BytesIO(zf.read(base + ".shp")), dbf=io.BytesIO(zf.read(base + ".dbf")),
                             shx=io.BytesIO(zf.read(base + ".shx")), encoding="utf-8")
        names = [f[0] for f in r.fields[1:]]
        out = []
        for sr in r.iterShapeRecords():
            rec = dict(zip(names, sr.record))
            g = sr.shape.__geo_interface__
            out.append((rec, shape(g) if g.get("coordinates") else None))
    return out


def moll_transformer(crs, inverse=False):
    from pyproj import Transformer
    if inverse:
        return Transformer.from_crs(crs, "EPSG:4326", always_xy=True)
    return Transformer.from_crs("EPSG:4326", crs, always_xy=True)


def project(geom, tr):
    import shapely
    def f(xy):
        x, y = tr.transform(xy[:, 0], xy[:, 1])
        return np.column_stack([x, y])
    return shapely.transform(geom, f)


# ------------------------------------------------------------------------------------------------
# Units and quotas
# ------------------------------------------------------------------------------------------------
TYPES = list(D["types"].keys())
MACROS = list(D["macro"].keys())
UNITS = D["unit"]
UNIT_IDS = [u["id"] for u in UNITS]
COUNTRIES = D["country"]


def check_defs():
    tot = sum(u["count"] for u in UNITS)
    if tot != D["run"]["total_sites"]:
        raise SystemExit(f"unit counts sum to {tot}, not {D['run']['total_sites']}")
    for m in MACROS:
        mu = [u for u in UNITS if u["macro"] == m]
        ms = sum(u["count"] for u in mu)
        ts = sum(D["macro"][m]["types"][t] for t in TYPES)
        if ms != ts:
            raise SystemExit(f"macro {m}: units sum to {ms}, types to {ts}")
        if set(D["macro"][m]["types"]) != set(TYPES):
            raise SystemExit(f"macro {m}: type list differs from [types]")


def min_cost_flow(n, edges, s, t, need):
    """Successive shortest paths (Bellman-Ford); edges: list of [u, v, cap, cost]. Deterministic."""
    g = [[] for _ in range(n)]
    E = []
    for u, v, cap, cost in edges:
        g[u].append(len(E)); E.append([u, v, cap, cost])
        g[v].append(len(E)); E.append([v, u, 0, -cost])
    flow = 0
    while flow < need:
        dist = [math.inf] * n
        prev = [-1] * n
        dist[s] = 0
        for _ in range(n):
            changed = False
            for i, (u, v, cap, cost) in enumerate(E):
                if cap > 0 and dist[u] + cost < dist[v] - 1e-12:
                    dist[v] = dist[u] + cost
                    prev[v] = i
                    changed = True
            if not changed:
                break
        if dist[t] == math.inf:
            raise SystemExit("quota rounding: no feasible assignment")
        v = t
        while v != s:
            i = prev[v]
            E[i][2] -= 1
            E[i ^ 1][2] += 1
            v = E[i][0]
        flow += 1
    return E


def quotas():
    """Each macro region's type counts spread over its units in proportion to unit counts. The floors are kept;
    the leftover units of each row and column go to the cells with the largest fractional remainders, chosen
    jointly (a min-cost flow) so both every unit's total and every type's total are met exactly."""
    q = {}
    for m in MACROS:
        mu = [u for u in UNITS if u["macro"] == m]
        M = sum(u["count"] for u in mu)
        T = D["macro"][m]["types"]
        exact = {(u["id"], t): u["count"] * T[t] / M for u in mu for t in TYPES}
        base = {k: math.floor(v + 1e-9) for k, v in exact.items()}
        frac = {k: exact[k] - base[k] for k in exact}
        rdef = {u["id"]: u["count"] - sum(base[(u["id"], t)] for t in TYPES) for u in mu}
        cdef = {t: T[t] - sum(base[(u["id"], t)] for u in mu) for t in TYPES}
        need = sum(rdef.values())
        nu, nt = len(mu), len(TYPES)
        S, K = 0, 1 + nu + nt
        edges = []
        for i, u in enumerate(mu):
            if rdef[u["id"]]:
                edges.append([S, 1 + i, rdef[u["id"]], 0.0])
        cell_edge = {}
        for i, u in enumerate(mu):
            for j, t in enumerate(TYPES):
                if frac[(u["id"], t)] > 1e-9:
                    cell_edge[(u["id"], t)] = len(edges)
                    edges.append([1 + i, 1 + nu + j, 1, -frac[(u["id"], t)]])
        for j, t in enumerate(TYPES):
            if cdef[t]:
                edges.append([1 + nu + j, K, cdef[t], 0.0])
        E = min_cost_flow(K + 1, edges, S, K, need) if need else []
        for k in base:
            add = 0
            if k in cell_edge:
                add = 1 - E[2 * cell_edge[k]][2]
            q[k] = base[k] + add
        for u in mu:
            assert sum(q[(u["id"], t)] for t in TYPES) == u["count"]
        for t in TYPES:
            assert sum(q[(u["id"], t)] for u in mu) == T[t]
    return q


def print_table(counts, title, ref=None):
    short = [D["types"][t]["short"] for t in TYPES]
    print(f"\n{title}")
    hdr = f"{'unit':<8}" + "".join(f"{s:>7}" for s in short) + f"{'total':>7}"
    print(hdr)
    for m in MACROS:
        tot_t = {t: 0 for t in TYPES}
        for u in [u for u in UNITS if u["macro"] == m]:
            row = [counts.get((u["id"], t), 0) for t in TYPES]
            for t, c in zip(TYPES, row):
                tot_t[t] += c
            mark = ""
            if ref is not None:
                bad = [t for t in TYPES if counts.get((u["id"], t), 0) != ref.get((u["id"], t), 0)]
                mark = "  <- differs: " + ",".join(D["types"][t]["short"] for t in bad) if bad else ""
            print(f"{u['id']:<8}" + "".join(f"{c:>7}" for c in row) + f"{sum(row):>7}{mark}")
        print(f"{'=' + m[:7]:<8}" + "".join(f"{tot_t[t]:>7}" for t in TYPES) + f"{sum(tot_t.values()):>7}")


def step_quotas(args):
    check_defs()
    q = quotas()
    print_table(q, "quotas (unit x type)")


# ------------------------------------------------------------------------------------------------
# Grid: candidate 1 km cells per country
# ------------------------------------------------------------------------------------------------
LAYERS = ["smod", "pop", "built_2020", "built_1975", "built_1980", "built_nres_2020", "volume_2020", "volume_nres_2020"]


def grid_path(cc):
    return cpath("grid", f"{cc}.npz")


def load_admin():
    a0 = read_shapes(bulk_path("ne_admin0"))
    a1 = read_shapes(bulk_path("ne_admin1"))
    return a0, a1


def country_geom(a0, cc):
    from shapely.geometry import box
    from shapely.ops import unary_union
    f0 = D["natural_earth_fields"]["admin0_code"]
    gs = [g for r, g in a0 if r[f0] == cc and g is not None]
    if not gs:
        raise SystemExit(f"country {cc} not found in Natural Earth admin-0 ({f0})")
    g = unary_union(gs)
    c = COUNTRIES[cc]
    if "lonlat_box" in c:
        g = g.intersection(box(*c["lonlat_box"]))
    return g


def windows_for(geom_m, transform, shape, gap_m, pad):
    """Grid windows (row0, row1, col0, col1) around the parts of a projected (multi)polygon, nearby parts merged."""
    parts = list(geom_m.geoms) if hasattr(geom_m, "geoms") else [geom_m]
    boxes = [list(p.bounds) for p in parts]
    merged = True
    while merged:
        merged = False
        out = []
        for b in boxes:
            for o in out:
                if b[0] <= o[2] + gap_m and o[0] <= b[2] + gap_m and b[1] <= o[3] + gap_m and o[1] <= b[3] + gap_m:
                    o[0], o[1], o[2], o[3] = min(o[0], b[0]), min(o[1], b[1]), max(o[2], b[2]), max(o[3], b[3])
                    merged = True
                    break
            else:
                out.append(list(b))
        boxes = out
    inv = ~transform
    wins = []
    for b in sorted(boxes):
        c0, r0 = inv * (b[0], b[3])
        c1, r1 = inv * (b[2], b[1])
        r0 = max(0, int(math.floor(r0)) - pad); c0 = max(0, int(math.floor(c0)) - pad)
        r1 = min(shape[0], int(math.ceil(r1)) + pad); c1 = min(shape[1], int(math.ceil(c1)) + pad)
        wins.append((r0, r1, c0, c1))
    return wins


def step_grid(args):
    import rasterio
    from rasterio.windows import Window
    from rasterio import features
    from scipy import ndimage
    from shapely.geometry import box
    check_defs()
    todo = [cc for cc in COUNTRIES if not os.path.exists(grid_path(cc))]
    if not todo:
        print("grid: all countries done")
        return
    G = D["grid"]
    srcs = {k: rasterio.open(ghsl_tif(k)) for k in LAYERS}
    ref = srcs["smod"]
    for k, s in srcs.items():
        if s.transform != ref.transform or s.shape != ref.shape:
            raise SystemExit(f"GHSL layer {k} is not on the SMOD grid")
    tr = moll_transformer(ref.crs)
    a0, a1 = load_admin()
    f0, f1c = D["natural_earth_fields"]["admin0_code"], D["natural_earth_fields"]["admin1_country"]
    # every admin-0 polygon, projected once: cells whose centre lies in another country are never ours
    all0 = [(r[f0], project(g, tr)) for r, g in a0 if g is not None]
    cell = D["sources"]["ghsl"]["cell_m"]
    for cc in todo:
        check_time()
        t0 = time.time()
        c = COUNTRIES[cc]
        cg = country_geom(a0, cc)
        cgm = project(cg, tr)
        units = [u for u in UNITS if u["country"] == cc]
        f1 = [(r, g) for r, g in a1 if r[f1c] == cc and g is not None]
        if "lonlat_box" in c:
            bx = box(*c["lonlat_box"])
            f1 = [(r, g) for r, g in f1 if g.intersects(bx)]
        rfield = c.get("region_field", D["natural_earth_fields"]["admin1_name"])
        rnames = sorted({str(r[rfield]) for r, g in f1})
        # admin-1 feature -> unit index
        def unit_of(rec):
            for i, u in enumerate(units):
                if "admin1_field" not in u:
                    return i
                if str(rec[u["admin1_field"]]) in u["admin1_values"]:
                    return i
            rest = [i for i, u in enumerate(units) if u.get("admin1_rest")]
            if rest:
                return rest[0]
            raise SystemExit(f"{cc}: admin-1 feature {rec[rfield]!r} matches no unit")
        f1m = [(unit_of(r), rnames.index(str(r[rfield])), project(g, tr)) for r, g in f1]
        cols = {k: [] for k in ["row", "col", "unit", "region", "smod", "pop", "pop_nbhd", "b20", "b75", "b80", "bn",
                                "v20", "vn", "inner", "peak"]}
        for (r0, r1, c0, c1) in windows_for(cgm, ref.transform, ref.shape, G["window_gap_m"], G["window_pad_cells"]):
            win = Window(c0, r0, c1 - c0, r1 - r0)
            wt = ref.window_transform(win)
            L = {k: srcs[k].read(1, window=win).astype(np.float64) for k in LAYERS}
            H, W = r1 - r0, c1 - c0
            wbox = box(*rasterio.windows.bounds(win, ref.transform))
            near = [(g, i + 1) for i, (code, g) in enumerate(all0) if g.intersects(wbox)]
            owner = features.rasterize(near, out_shape=(H, W), transform=wt, fill=0, dtype="int32") if near else np.zeros((H, W), "int32")
            ours = {i for i, (code, g) in enumerate(all0, 1) if code == cc}
            inside = np.isin(owner, list(ours)) if ours else np.zeros((H, W), bool)
            if "lonlat_box" in c:
                inside &= features.rasterize([(cgm, 1)], out_shape=(H, W), transform=wt, fill=0, dtype="uint8") > 0
            # coastal cells whose centre falls just off the generalised coastline: touched by us, owned by nobody
            touched = features.rasterize([(cgm, 1)], out_shape=(H, W), transform=wt, fill=0, all_touched=True, dtype="uint8") > 0
            mine = inside | (touched & (owner == 0))
            # unit and region per cell: the admin-1 polygon under the centre, else the nearest one
            ureg = features.rasterize([(g, 1 + ui * 10000 + ri) for ui, ri, g in f1m], out_shape=(H, W), transform=wt,
                                      fill=0, dtype="int32") if f1m else np.zeros((H, W), "int32")
            if (ureg == 0).any() and (ureg > 0).any():
                idx = ndimage.distance_transform_edt(ureg == 0, return_distances=False, return_indices=True)
                ureg = ureg[idx[0], idx[1]]
            smod = L["smod"]
            pop = np.maximum(L["pop"], 0)
            nb = G["nbhd_cells"]
            pop_nbhd = ndimage.uniform_filter(pop, size=nb, mode="constant") * nb * nb
            peak = (pop > 0) & (pop >= ndimage.maximum_filter(pop, size=G["peak_cells"], mode="constant"))
            # urban centres (SMOD 30, 4-connected as in the GHSL definition): distance to the centre's cell of largest
            # built volume, over the radius of a disc of the centre's area
            uc = smod == G["smod_urban_centre"]
            lab, n = ndimage.label(uc)
            inner = np.full((H, W), np.nan)
            if n:
                idx = np.arange(1, n + 1)
                pk = np.array(ndimage.maximum_position(L["volume_2020"], lab, idx))
                area = ndimage.sum(np.ones_like(smod), lab, idx)
                rad = np.maximum(np.sqrt(area / math.pi), 1.0)
                rr, cc_ = np.nonzero(uc)
                li = lab[rr, cc_] - 1
                inner[rr, cc_] = np.hypot(rr - pk[li, 0], cc_ - pk[li, 1]) / rad[li]
            keep = mine & (smod != D["sources"]["ghsl"]["smod_water"]) & (smod != D["sources"]["ghsl"]["smod_nodata"]) \
                & ((pop > 0) | (L["built_2020"] > 0)) & (ureg > 0)
            rr, cc_ = np.nonzero(keep)
            cols["row"].append(rr + r0); cols["col"].append(cc_ + c0)
            cols["unit"].append(ureg[rr, cc_] // 10000 - 0); cols["region"].append(ureg[rr, cc_] % 10000 - 1)
            cols["smod"].append(smod[rr, cc_]); cols["pop"].append(pop[rr, cc_]); cols["pop_nbhd"].append(pop_nbhd[rr, cc_])
            for k, l in (("b20", "built_2020"), ("b75", "built_1975"), ("b80", "built_1980"), ("bn", "built_nres_2020"),
                         ("v20", "volume_2020"), ("vn", "volume_nres_2020")):
                cols[k].append(L[l][rr, cc_])
            cols["inner"].append(inner[rr, cc_]); cols["peak"].append(peak[rr, cc_])
        out = {k: np.concatenate(v) for k, v in cols.items()}
        out["unit"] = (out["unit"]).astype(np.int16)  # index into this country's units
        out["region"] = out["region"].astype(np.int32)
        for k in ("row", "col"):
            out[k] = out[k].astype(np.int32)
        out["smod"] = out["smod"].astype(np.int16)
        out["peak"] = out["peak"].astype(bool)
        for k in ("pop", "pop_nbhd", "b20", "b75", "b80", "bn", "v20", "vn", "inner"):
            out[k] = out[k].astype(np.float32)
        out["unit_ids"] = np.array([u["id"] for u in units])
        out["region_names"] = np.array(rnames)
        tmp = grid_path(cc) + ".tmp.npz"
        np.savez_compressed(tmp, **out)
        os.replace(tmp, grid_path(cc))
        print(f"grid {cc}: {len(out['row'])} cells, pop {out['pop'].sum() / 1e6:.1f} M, {time.time() - t0:.0f} s", flush=True)
    print("grid: all countries done")


# ------------------------------------------------------------------------------------------------
# Candidate variables and filters
# ------------------------------------------------------------------------------------------------
def load_grid():
    """All countries' cells in one table; unit indices refer to UNITS."""
    tabs = []
    for cc in COUNTRIES:
        z = np.load(grid_path(cc))
        t = {k: z[k] for k in z.files}
        uid = [UNIT_IDS.index(u) for u in t["unit_ids"]]
        t["unit"] = np.array(uid, np.int16)[t["unit"]]
        t["country"] = np.full(len(t["row"]), list(COUNTRIES).index(cc), np.int16)
        names = list(t["region_names"])
        t["region_name"] = np.array(names, dtype=object)[t["region"]] if len(names) else np.array([], object)
        for k in ("unit_ids", "region_names", "region"):
            del t[k]
        tabs.append(t)
    return {k: np.concatenate([t[k] for t in tabs]) for k in tabs[0]}


def variables(g):
    cell_area = D["sources"]["ghsl"]["cell_m"] ** 2
    with np.errstate(divide="ignore", invalid="ignore"):
        b20 = g["b20"].astype(np.float64)
        v = {
            "smod": g["smod"].astype(np.float64),
            "pop": g["pop"].astype(np.float64),
            "pop_nbhd": g["pop_nbhd"].astype(np.float64),
            "built20": b20 / cell_area,
            "built75": g["b75"] / cell_area,
            "built80": g["b80"] / cell_area,
            "old75": np.where(b20 > 0, np.minimum(g["b75"] / b20, 1.0), np.nan),
            "old80": np.where(b20 > 0, np.minimum(g["b80"] / b20, 1.0), np.nan),
            "nres": np.where(b20 > 0, np.minimum(g["bn"] / b20, 1.0), np.nan),
            "height": np.where(b20 > 0, g["v20"] / b20, np.nan),
            "height_res": np.where(b20 - g["bn"] > 0, (g["v20"] - g["vn"]) / (b20 - g["bn"]), np.nan),
            "inner": g["inner"].astype(np.float64),
            "peak": g["peak"].astype(np.float64),
        }
    v["new80"] = 1.0 - v["old80"]
    def rank_in_unit(x, classes):
        """rank (0..1) of x among the unit's cells of the given SMOD classes (nan elsewhere)"""
        rank = np.full(len(b20), np.nan)
        cls = np.isin(g["smod"], classes) & np.isfinite(x)
        for ui in range(len(UNITS)):
            m = np.nonzero((g["unit"] == ui) & cls)[0]
            if len(m):
                order = np.argsort(x[m], kind="stable")
                r = np.empty(len(m))
                r[order] = (np.arange(len(m)) + 0.5) / len(m)
                rank[m] = r
        return rank
    # mean building height among the unit's urban-centre cells; residential height among its urban cells
    v["height_rank_uc"] = rank_in_unit(v["height"], [D["grid"]["smod_urban_centre"]])
    v["height_res_rank"] = rank_in_unit(v["height_res"], D["grid"]["smod_urban"])
    return v


def apply_filter(v, f):
    if "any" in f:
        m = np.zeros(len(v["pop"]), bool)
        for sub in f["any"]:
            mm = np.ones(len(v["pop"]), bool)
            for s in sub:
                mm &= apply_filter(v, s)
            m |= mm
        return m
    x = v[f["var"]]
    m = np.isfinite(x)
    if "in" in f:
        m &= np.isin(x, f["in"])
    if "min" in f:
        m &= x >= f["min"]
    if "max" in f:
        m &= x <= f["max"]
    if "below" in f:
        m &= x < f["below"]
    if "above" in f:
        m &= x > f["above"]
    return m


_UNIT_IDX = {}


def candidates(v, g, ui, t):
    """Global indices of the unit's cells that pass the type's filters, and their draw weights (> 0)."""
    if ui not in _UNIT_IDX:
        _UNIT_IDX[ui] = np.nonzero(g["unit"] == ui)[0]
    idx = _UNIT_IDX[ui]
    sub = {k: x[idx] for k, x in v.items()}
    m = np.ones(len(idx), bool)
    for f in D["types"][t]["filters"]:
        m &= apply_filter(sub, f)
    w = np.where(m, sub[D["types"][t]["weight"]], 0.0)
    w[~np.isfinite(w)] = 0.0
    keep = w > 0
    return idx[keep], w[keep].astype(np.float64)


def step_pools(args):
    """Diagnostics: candidate pool size and population weight per unit x type (no network)."""
    check_defs()
    g = load_grid()
    v = variables(g)
    q = quotas()
    print(f"{'unit':<8}" + "".join(f"{D['types'][t]['short']:>9}" for t in TYPES))
    for ui, u in enumerate(UNITS):
        row = []
        for t in TYPES:
            ci, w = candidates(v, g, ui, t)
            row.append(f"{len(ci):>6}/{q[(u['id'], t)]:<2}")
        print(f"{u['id']:<8}" + "".join(f"{r:>9}" for r in row))


# ------------------------------------------------------------------------------------------------
# Square checks: WorldCover (water, built-up) and OSM (type rules)
# ------------------------------------------------------------------------------------------------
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


# --- OSM through Overpass -------------------------------------------------------------------------
_OVP_FAIL = {}
_OVP_LAST = [0.0]


def ovp_path(body):
    key = hashlib.sha1(body.encode()).hexdigest()[:24]
    return cpath("overpass", key[:2], key + ".json")


def overpass(body):
    """Cached answer (list of elements) of one Overpass query body."""
    p = ovp_path(body)
    if not os.path.exists(p):
        overpass_batch([body])
    return json.load(open(p))


def overpass_batch(bodies):
    """Fetch several query bodies in ONE request (each after a marker element "sub"), and cache each answer under
    its own body. One request at a time; mirrors tried in defs order; every failure is an error."""
    bodies = [b for b in dict.fromkeys(bodies) if not os.path.exists(ovp_path(b))]
    if not bodies:
        return
    S = D["sources"]["overpass"]
    query = f"[out:json][timeout:{S['timeout_s']}];" + "".join(f'make marker sub="{i}";out;' + b for i, b in enumerate(bodies))
    reserve = S["timeout_s"] + S["connect_s"]
    t_start = time.time()
    errs = []
    for ep in S["endpoints"]:
        if _OVP_FAIL.get(ep, 0) >= S["skip_after_failures"]:
            continue
        for a in range(D["http"]["attempts"]):
            # do not start a request that could outlast the budget
            if time.time() - T0 > BUDGET - reserve:
                raise OutOfTime()
            wait = D["http"]["pause_s"] - (time.time() - _OVP_LAST[0])
            if wait > 0:
                time.sleep(wait)
            try:
                r = SESSION.post(ep, data={"data": query}, timeout=(S["connect_s"], S["timeout_s"]))
                _OVP_LAST[0] = time.time()
            except requests.ConnectionError as e:
                _OVP_LAST[0] = time.time()
                _OVP_FAIL[ep] = _OVP_FAIL.get(ep, 0) + 1
                errs.append(f"{ep}: {e!r}"[:300])
                break
            except requests.RequestException as e:
                _OVP_LAST[0] = time.time()
                errs.append(f"{ep}: {e!r}"[:300])
                continue
            js = None
            if r.status_code == 200 and r.headers.get("Content-Type", "").startswith("application/json"):
                try:
                    js = r.json()
                except ValueError:
                    js = None
            if js is not None and "remark" in js and ("runtime error" in js["remark"] or "timed out" in js["remark"]):
                errs.append(f"{ep}: {js['remark'][:200]}")
                js = None
            if js is not None:
                ledger_add("overpass", ep, len(r.content))
                parts = {}
                cur = None
                for el in js.get("elements", []):
                    if el["type"] == "marker" and "sub" in el.get("tags", {}):
                        cur = int(el["tags"]["sub"])
                        parts[cur] = []
                    elif cur is not None:
                        parts[cur].append(el)
                if sorted(parts) != list(range(len(bodies))):
                    errs.append(f"{ep}: answer incomplete ({len(parts)} of {len(bodies)} parts)")
                    continue
                stamp = {"endpoint": ep, "fetched": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                         "osm_base": js.get("osm3s", {}).get("timestamp_osm_base", "")}
                for i, b in enumerate(bodies):
                    p = ovp_path(b)
                    json.dump({"query": b, **stamp, "elements": parts[i]}, open(p + ".tmp", "w"))
                    os.replace(p + ".tmp", p)
                print(f"  overpass: {len(bodies)} queries, {len(r.content) / 1e3:.0f} kB in {time.time() - t_start:.0f} s", flush=True)
                return
            errs.append(f"{ep}: HTTP {r.status_code} {r.text[:150]!r}")
            if r.status_code in (429, 504):
                time.sleep(D["http"]["retry_wait_s"])
            elif r.status_code != 200:
                break
    raise FetchError("Overpass: every endpoint failed: " + " | ".join(errs[-6:]))


def osm_query(t, s, w, n, e):
    """The query body of one draw: every OSM group the type's rule uses, each after a marker element naming it,
    every selector limited to the box of all snap positions."""
    O = D["osm"]
    groups = []
    for r in D["types"][t]["osm"]["any"]:
        if r["group"] not in groups:
            groups.append(r["group"])
    bb = f"({s:.6f},{w:.6f},{n:.6f},{e:.6f})"
    q = []
    for gname in groups:
        G = O["groups"][gname]
        q.append(f'make marker g="{gname}";out;')
        sel = "".join(x + bb + ";" for x in G["selectors"])
        if G["geom"] == "area":
            q.append("(" + sel + ");out skel geom qt;")
        else:
            # points only: node coordinates, and the centre of ways and relations
            q.append("(" + sel + ")->.g;node.g;out skel qt;(way.g;rel.g;);out ids center qt;")
    return "".join(q), groups


def osm_box(lat0, lon0, offsets, half):
    reach = max(max(abs(dx), abs(dy)) for dx, dy in offsets) + half
    return square_bounds(lat0, lon0, reach)


def polygonal(geom):
    """The polygon parts of a geometry, made valid (OSM rings can self-intersect)."""
    import shapely
    from shapely.geometry import Polygon, MultiPolygon, GeometryCollection
    gm = shapely.make_valid(geom)
    if isinstance(gm, (Polygon, MultiPolygon)):
        return gm
    if isinstance(gm, GeometryCollection):
        parts = [p for p in gm.geoms if isinstance(p, (Polygon, MultiPolygon))]
        return shapely.union_all(parts) if parts else None
    return None


def osm_polygons(elems, lat0, lon0):
    """Shapely geometry (local metres around lat0, lon0) of the closed ways and multipolygon relations."""
    import shapely
    from shapely.geometry import Polygon, LineString
    from shapely.ops import polygonize, linemerge
    mlat, mlon = m_per_deg(lat0)
    def xy(geom):
        return [((p["lon"] - lon0) * mlon, (p["lat"] - lat0) * mlat) for p in geom if p]
    polys = []
    for el in elems:
        if el["type"] == "way" and "geometry" in el:
            c = xy(el["geometry"])
            if len(c) >= 4 and c[0] == c[-1]:
                pg = polygonal(Polygon(c))
                if pg is not None and not pg.is_empty:
                    polys.append(pg)
        elif el["type"] == "relation":
            outer, inner = [], []
            for m in el.get("members", []):
                if m.get("type") == "way" and m.get("geometry"):
                    c = xy(m["geometry"])
                    if len(c) >= 2:
                        (inner if m.get("role") == "inner" else outer).append(LineString(c))
            if outer:
                po = polygonal(shapely.union_all([polygonal(x) for x in polygonize(linemerge(outer)) if polygonal(x) is not None]))
                if po is not None and not po.is_empty and inner:
                    pis = [polygonal(x) for x in polygonize(linemerge(inner))]
                    pis = [x for x in pis if x is not None]
                    if pis:
                        po = polygonal(po.difference(shapely.union_all(pis)))
                if po is not None and not po.is_empty:
                    polys.append(po)
    return polygonal(shapely.union_all(polys)) if polys else None


def osm_points(elems, lat0, lon0):
    mlat, mlon = m_per_deg(lat0)
    pts = []
    for el in elems:
        if el["type"] == "node" and "lat" in el:
            pts.append(((el["lon"] - lon0) * mlon, (el["lat"] - lat0) * mlat))
        elif "center" in el:
            pts.append(((el["center"]["lon"] - lon0) * mlon, (el["center"]["lat"] - lat0) * mlat))
    return np.array(pts).reshape(-1, 2)


def osm_metrics(t, lat0, lon0, offsets, half):
    """Per snap position: {group: metric}, from one cached Overpass answer over the box of every position."""
    from shapely.geometry import box as sbox
    s, w, n, e = osm_box(lat0, lon0, offsets, half)
    query, groups = osm_query(t, s, w, n, e)
    key = hashlib.sha1((query + json.dumps(offsets) + str(half)).encode()).hexdigest()[:24]
    p = cpath("osm_metrics", key[:2], key + ".json")
    if os.path.exists(p):
        return json.load(open(p))
    js = overpass(query)
    by = {g: [] for g in groups}
    cur = None
    for el in js.get("elements", []):
        if el["type"] == "marker":
            cur = el["tags"]["g"]
            continue
        if cur is not None:
            by[cur].append(el)
    res = [dict() for _ in offsets]
    for gname in groups:
        G = D["osm"]["groups"][gname]
        if G["geom"] == "area":
            geom = osm_polygons(by[gname], lat0, lon0)
            for i, (dx, dy) in enumerate(offsets):
                sq = sbox(dx - half, dy - half, dx + half, dy + half)
                res[i][gname] = float(geom.intersection(sq).area / sq.area) if geom is not None else 0.0
        else:
            pts = osm_points(by[gname], lat0, lon0)
            for i, (dx, dy) in enumerate(offsets):
                inside = (np.abs(pts[:, 0] - dx) <= half) & (np.abs(pts[:, 1] - dy) <= half) if len(pts) else np.zeros(0, bool)
                res[i][gname] = int(inside.sum())
    json.dump(res, open(p + ".tmp", "w"))
    os.replace(p + ".tmp", p)
    return res


def osm_score(t, metrics):
    """Best ratio metric / threshold over the type's rules (>= 1 means the rule is met)."""
    best = 0.0
    for r in D["types"][t]["osm"]["any"]:
        best = max(best, metrics[r["group"]] / r["min"])
    return best


# ------------------------------------------------------------------------------------------------
# Draw
# ------------------------------------------------------------------------------------------------
REASONS = ["overlap", "mostly water", "no buildings", "fails type rule"]


def cell_lonlat(rows, cols, ref):
    tr = ref["transform"]
    x = tr[2] + (cols + 0.5) * tr[0]
    y = tr[5] + (rows + 0.5) * tr[4]
    lon, lat = ref["inv"].transform(x, y)
    return np.asarray(lat), np.asarray(lon)


def grid_ref():
    import rasterio
    with rasterio.open(ghsl_tif("smod")) as d:
        tr = d.transform
        crs = d.crs
    return {"transform": [tr.a, tr.b, tr.c, tr.d, tr.e, tr.f], "inv": moll_transformer(crs, inverse=True)}


def snap_offsets():
    st, k = D["draw"]["snap_step_m"], D["draw"]["snap_steps"]
    offs = [(dx * st, dy * st) for dy in range(-k, k + 1) for dx in range(-k, k + 1)]
    # centre first, then by distance (ties in a fixed order)
    return sorted(offs, key=lambda o: (o[0] ** 2 + o[1] ** 2, -o[1], o[0]))


def enrich(chosen, g, v):
    """GHSL traits of each chosen site's 1 km cell, and its country and admin-1 region."""
    for s_ in chosen:
        i = s_["cell"]
        s_["country"] = list(COUNTRIES)[int(g["country"][i])]
        s_["region"] = str(g["region_name"][i])
        s_["smod"] = int(g["smod"][i])
        s_["pop_cell"] = float(g["pop"][i])
        s_["built_1975"] = float(v["built75"][i])
        s_["built_2020"] = float(v["built20"][i])
        s_["built_1980"] = float(v["built80"][i])
        s_["nres_2020"] = float(v["nres"][i]) if np.isfinite(v["nres"][i]) else 0.0
        s_["height_2020"] = float(v["height"][i]) if np.isfinite(v["height"][i]) else 0.0


def run_all(fill, redistribute, quota, done, unfillable):
    """Type by type, macro region by macro region, unit by unit (defs order); unfillable cells hand their remaining
    quota to the other units of the same macro region and type, which are then filled in the same pass."""
    for t in TYPES:
        for m in MACROS:
            pending = True
            while pending:
                pending = False
                for ui, u in enumerate(UNITS):
                    if u["macro"] != m:
                        continue
                    k = (u["id"], t)
                    if k in unfillable or done[k] >= quota[k]:
                        continue
                    if not fill(ui, t):
                        unfillable.add(k)
                        rest = quota[k] - done[k]
                        redistribute(m, t, k, rest)
                        pending = True


def step_draw(args):
    from pyproj import Geod
    check_defs()
    geod = Geod(ellps="WGS84")
    g = load_grid()
    v = variables(g)
    q = quotas()
    ref = grid_ref()
    Dr = D["draw"]
    half = D["run"]["square_m"] / 2
    offs = snap_offsets()
    seed = D["run"]["seed"]
    chosen = []          # site dicts
    rejections = []
    redistrib = []
    unfillable = set()
    quota = dict(q)
    done = {k: 0 for k in quota}
    used = {}            # (unit, type) -> bool mask of cells already drawn
    draws = {}           # (unit, type) -> number of draws so far
    rngs = {}
    weights = {}

    def chosen_xy():
        if not chosen:
            return np.zeros(0), np.zeros(0)
        return np.array([c["lat"] for c in chosen]), np.array([c["lon"] for c in chosen])

    def overlaps(plat, plon):
        la, lo = chosen_xy()
        if not len(la):
            return False
        _, _, dist = geod.inv(np.full(len(la), plon), np.full(len(la), plat), lo, la)
        return bool((dist < Dr["min_spacing_m"]).any())

    def start(ui, t):
        k = (UNITS[ui]["id"], t)
        if k not in weights:
            weights[k] = candidates(v, g, ui, t)
            rngs[k] = np.random.default_rng(np.random.SeedSequence([seed, ui, TYPES.index(t)]))
            draws[k] = 0
        return k

    def upcoming_bodies(ui, t, n):
        """Query bodies of the next n draws of a unit x type, without drawing (copies of its RNG and weights)."""
        k = start(ui, t)
        cidx, w = weights[k]
        r2, w2, out = copy.deepcopy(rngs[k]), w.copy(), []
        while len(out) < n and w2.sum() > 0:
            j2 = int(r2.choice(len(w2), p=w2 / w2.sum()))
            w2[j2] = 0.0
            la2, lo2 = cell_lonlat(np.array([g["row"][cidx[j2]]]), np.array([g["col"][cidx[j2]]]), ref)
            out.append(osm_query(t, *osm_box(float(la2[0]), float(lo2[0]), offs, half))[0])
        return out

    def prefetch(ui, t, body, streak):
        """The cells every unit x type will draw next do not depend on outcomes: fetch, in one request, the next
        draws of this cell (enough for its remaining quota) and of the cells that come after it in run order."""
        S = D["sources"]["overpass"]
        per = S["lookahead_per_site"]
        order = [(uj, tt) for tt in TYPES if "osm" in D["types"][tt] for m in MACROS
                 for uj, uu in enumerate(UNITS) if uu["macro"] == m]
        pos0 = order.index((ui, t))
        bodies = [body]
        for uj, tt in order[pos0:]:
            kk = (UNITS[uj]["id"], tt)
            need = quota[kk] - done[kk]
            if need <= 0 or kk in unfillable:
                continue
            # the current cell: every draw it may still make before it is declared unfillable
            n = need * per if (uj, tt) != (ui, t) else need - 1 + Dr["max_rejections_per_site"] - streak
            bodies += [b for b in upcoming_bodies(uj, tt, n) if not os.path.exists(ovp_path(b))]
            if len(bodies) >= S["batch_draws"]:
                break
        overpass_batch(bodies[:S["batch_draws"]])

    def fill(ui, t):
        u = UNITS[ui]
        k = start(ui, t)
        cidx, w = weights[k]
        streak = 0
        is_osm = "osm" in D["types"][t]
        while done[k] < quota[k]:
            if w.sum() <= 0 or streak >= Dr["max_rejections_per_site"]:
                return False
            j = int(rngs[k].choice(len(w), p=w / w.sum()))
            w[j] = 0.0
            i = int(cidx[j])
            di = draws[k]
            draws[k] += 1
            lat0, lon0 = cell_lonlat(np.array([g["row"][i]]), np.array([g["col"][i]]), ref)
            lat0, lon0 = float(lat0[0]), float(lon0[0])
            pos = [offset(lat0, lon0, dx, dy) for dx, dy in offs]
            stage = [0] * len(pos)   # how far each position got: 0 overlap, 1 water, 2 buildings, 3 rule, 4 ok
            for j, (pl, po) in enumerate(pos):
                if not overlaps(pl, po):
                    stage[j] = 1
            sh = None
            if max(stage) >= 1:
                sh = wc_shares(lat0, lon0, [list(p) for p in pos], half)
                bmin = D["types"][t].get("built_min_square", Dr["built_min_square"])
                for j in range(len(pos)):
                    if stage[j] == 1 and sh[j]["water"] + sh[j]["nodata"] <= Dr["water_max_square"]:
                        stage[j] = 2
                    if stage[j] == 2 and sh[j]["built"] >= bmin:
                        stage[j] = 3
            met = None
            if max(stage) >= 3:
                if is_osm:
                    body = osm_query(t, *osm_box(lat0, lon0, offs, half))[0]
                    if not os.path.exists(ovp_path(body)):
                        prefetch(ui, t, body, streak)
                    met = osm_metrics(t, lat0, lon0, offs, half)
                    for j in range(len(pos)):
                        if stage[j] == 3 and osm_score(t, met[j]) >= 1.0:
                            stage[j] = 4
                else:
                    stage = [4 if s_ == 3 else s_ for s_ in stage]
            ok = [j for j in range(len(pos)) if stage[j] == 4]
            rec = {"unit": u["id"], "type": t, "draw": di, "cell_lat": round(lat0, 5), "cell_lon": round(lon0, 5)}
            if not ok:
                rec["reason"] = REASONS[max(stage)]
                j0 = 0
                if sh is not None:
                    rec["water"] = round(sh[j0]["water"] + sh[j0]["nodata"], 3)
                    rec["built"] = round(sh[j0]["built"], 3)
                if met is not None:
                    rec["osm_best"] = {kk: (round(max(m[kk] for m in met), 3)) for kk in met[0]}
                rejections.append(rec)
                streak += 1
                continue
            if is_osm:
                best = max(ok, key=lambda j: (osm_score(t, met[j]), -ok.index(j)))
            else:
                best = ok[0]
            pl, po = pos[best]
            site = {"unit": u["id"], "unit_index": ui, "type": t, "lat": pl, "lon": po, "seed_draw": di,
                    "cell": int(i), "snap_m": list(offs[best]), "water": sh[best]["water"] + sh[best]["nodata"],
                    "built": sh[best]["built"]}
            if is_osm:
                site["osm"] = met[best]
            chosen.append(site)
            done[k] += 1
            streak = 0
        return True

    def redistribute(m, t, k_from, n):
        """n remaining sites of (unit k_from, type t) go to the other units of macro m that can still take this
        type, in proportion to their unit counts (largest remainder, ties in defs order)."""
        el = [u for u in UNITS if u["macro"] == m and (u["id"], t) not in unfillable]
        if not el:
            # no unit of the macro region can take them: they stay unfilled, logged (never filled by a weaker rule)
            quota[k_from] -= n
            redistrib.append({"type": t, "from": k_from[0], "to": None, "sites": n})
            print(f"draw: type {t} in {m}: no unit left; {n} site(s) unfilled", flush=True)
            return
        tot = sum(u["count"] for u in el)
        ex = [(u["id"], n * u["count"] / tot) for u in el]
        base = {uid: math.floor(x) for uid, x in ex}
        left = n - sum(base.values())
        for uid, x in sorted(ex, key=lambda p: (-(p[1] - math.floor(p[1])), UNIT_IDS.index(p[0])))[:left]:
            base[uid] += 1
        for uid, add in base.items():
            if add:
                quota[(uid, t)] += add
                quota[k_from] -= add
                redistrib.append({"type": t, "from": k_from[0], "to": uid, "sites": add})

    try:
        run_all(fill, redistribute, quota, done, unfillable)
    except OutOfTime:
        print(f"draw: so far {len(chosen)} sites, {len(rejections)} rejected draws; now at {chosen[-1]['type'] if chosen else '-'}")
        enrich(chosen, g, v)
        json.dump({"sites": chosen, "rejections": rejections, "redistributions": redistrib, "partial": True,
                   "quota_initial": {f"{a}|{b}": c for (a, b), c in q.items()},
                   "quota_final": {f"{a}|{b}": c for (a, b), c in quota.items()}},
                  open(cpath("draw_partial.json"), "w"))
        raise
    state = {"sites": chosen, "rejections": rejections, "redistributions": redistrib, "quota_initial": {f"{a}|{b}": c for (a, b), c in q.items()},
             "quota_final": {f"{a}|{b}": c for (a, b), c in quota.items()},
             "draws": {f"{a}|{b}": c for (a, b), c in draws.items()}}
    enrich(chosen, g, v)
    json.dump(state, open(cpath("draw_state.json") + ".tmp", "w"), indent=0)
    os.replace(cpath("draw_state.json") + ".tmp", cpath("draw_state.json"))
    print(f"draw: {len(chosen)} sites, {len(rejections)} rejected draws, {len(redistrib)} redistributions")


# ------------------------------------------------------------------------------------------------
# Traits
# ------------------------------------------------------------------------------------------------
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


def draw_result():
    """The finished draw, else the partial one (sites drawn so far)."""
    p = cpath("draw_state.json")
    if os.path.exists(p):
        return json.load(open(p))
    return json.load(open(cpath("draw_partial.json")))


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


# ------------------------------------------------------------------------------------------------
# Write
# ------------------------------------------------------------------------------------------------
def tq(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


def step_write(args):
    state = draw_result()
    partial = state.get("partial", False)
    traits = json.load(open(cpath("traits.json"))) if os.path.exists(cpath("traits.json")) else {}
    T = D["traits"]
    sites = state["sites"]
    # ids: per unit, numbered in draw order
    per = {}
    for s in sites:
        per[s["unit"]] = per.get(s["unit"], 0) + 1
        s["id"] = f"{s['unit']}_{per[s['unit']]:0{D['run']['id_digits']}d}"
    lines = ["# Development sites drawn by tools/sample_sites.py from defs/sites.toml. Do not edit by hand: rerun the sampler.",
             f"# seed = {D['run']['seed']}; {len(sites)} sites; square side {D['run']['square_m']} m centred on lat, lon.",
             "# Traits: smod = GHS-SMOD 2020 class of the 1 km cell; pop_cell = GHS-POP 2020 persons in that cell;",
             "# built_1975 / built_1980 / built_2020 = GHS-BUILT-S share of the cell built up at that epoch;",
             "# nres_2020 = non-residential share of the 2020 built-up surface; height_2020 = mean building height (m, volume / surface);",
             "# relief_m = max - min Terrarium elevation in the square; coast_km = distance to the Natural Earth 1:10m ocean coastline;",
             "# koppen = Kottek et al. 2006 class (0.5 degree); hilly / coastal per the thresholds in defs/sites.toml [traits];",
             "# seed_draw = index of the draw (0-based, rejected draws counted) in its unit x type cell.", ""]
    if partial:
        lines[1:1] = [f"# PARTIAL LIST: the draw has not finished; {len(sites)} of {D['run']['total_sites']} sites so far (ids may change when it does)."]
    hilly = coastal = with_traits = 0
    for s in sites:
        tr = traits.get(f"{s['lat']:.6f},{s['lon']:.6f}")
        u = UNITS[UNIT_IDS.index(s["unit"])]
        lines += ["[[site]]",
                  f"id = {tq(s['id'])}",
                  f"country = {tq(COUNTRIES[s['country']]['name'])}",
                  f"unit = {tq(u['name'])}",
                  f"macro = {tq(u['macro'])}",
                  f"region = {tq(s['region'])}",
                  f"type = {tq(s['type'])}",
                  f"lat = {s['lat']:.5f}",
                  f"lon = {s['lon']:.5f}",
                  f"smod = {s['smod']}",
                  f"pop_cell = {round(s['pop_cell'])}",
                  f"built_1975 = {s['built_1975']:.3f}",
                  f"built_1980 = {s['built_1980']:.3f}",
                  f"built_2020 = {s['built_2020']:.3f}",
                  f"nres_2020 = {s['nres_2020']:.3f}",
                  f"height_2020 = {s['height_2020']:.1f}",
                  f"water_share = {s['water']:.3f}",
                  f"builtup_share_square = {s['built']:.3f}"]
        if tr is not None:
            is_h = tr["relief_m"] >= T["hilly_relief_m"]
            is_c = tr["coast_m"] <= T["coastal_km"] * 1000
            hilly += is_h
            coastal += is_c
            with_traits += 1
            lines += [f"coast_km = {tr['coast_m'] / 1000:.2f}" if math.isfinite(tr["coast_m"]) else "coast_km = 9999.0",
                      f"relief_m = {tr['relief_m']:.0f}",
                      f"elevation_m = {tr['elevation_m']:.0f}",
                      f"koppen = {tq(tr['koppen'])}",
                      f"hilly = {'true' if is_h else 'false'}",
                      f"coastal = {'true' if is_c else 'false'}"]
        lines += [f"snap_m = [{s['snap_m'][0]}, {s['snap_m'][1]}]",
                  f"seed_draw = {s['seed_draw']}"]
        if "osm" in s:
            lines.append("osm = { " + ", ".join(f"{k} = {round(x, 3) if isinstance(x, float) else x}" for k, x in s["osm"].items()) + " }")
        lines.append("")
    open(os.path.join(ROOT, D["run"]["output"]), "w", encoding="utf-8", newline="\n").write("\n".join(lines))
    # rejections log
    rej = state["rejections"]
    by_reason = {}
    for r in rej:
        by_reason[r["reason"]] = by_reason.get(r["reason"], 0) + 1
    md = ["# Rejected site draws", "",
          f"Written by tools/sample_sites.py (seed {D['run']['seed']}). Every draw that was not kept, with its reason; the",
          "sampler then drew again in the same unit x type cell. Reasons: overlap = every snap position is within",
          f"{D['draw']['min_spacing_m']} m of a chosen site; mostly water = water (WorldCover) over {D['draw']['water_max_square']:.0%} of every remaining",
          "position; no buildings = built-up (WorldCover) under the type's minimum at every remaining position; fails type rule",
          "= the OSM rule of the type is not met at any remaining position.", "",
          f"Total rejected draws: {len(rej)}", ""]
    for k in REASONS:
        md.append(f"- {k}: {by_reason.get(k, 0)}")
    md += ["", "## Redistributions", ""]
    if state["redistributions"]:
        for r in state["redistributions"]:
            if r["to"] is None:
                md.append(f"- {r['type']}: {r['sites']} site(s) of {r['from']} UNFILLED: no unit of its macro region could take them")
            else:
                md.append(f"- {r['type']}: {r['sites']} site(s) from {r['from']} to {r['to']} (cell could not be filled)")
    else:
        md.append("- none")
    md += ["", "## Draws", "", "| unit | type | draw | cell lat | cell lon | reason | water | built | best OSM metric |",
           "|---|---|---|---|---|---|---|---|---|"]
    for r in rej:
        md.append(f"| {r['unit']} | {r['type']} | {r['draw']} | {r['cell_lat']:.5f} | {r['cell_lon']:.5f} | {r['reason']} | "
                  f"{r.get('water', '')} | {r.get('built', '')} | {json.dumps(r.get('osm_best', '')) if r.get('osm_best') else ''} |")
    open(os.path.join(ROOT, D["run"]["rejections"]), "w", encoding="utf-8", newline="\n").write("\n".join(md) + "\n")
    # summary and check
    counts = {}
    for s in sites:
        counts[(s["unit"], s["type"])] = counts.get((s["unit"], s["type"]), 0) + 1
    qf = {tuple(k.split("|")): c for k, c in state["quota_final"].items()}
    qi = {tuple(k.split("|")): c for k, c in state["quota_initial"].items()}
    print_table(counts, "drawn sites (unit x type)", ref=qi)
    ok_final = all(counts.get(k, 0) == c for k, c in qf.items()) and sum(counts.values()) == sum(qf.values())
    ok_macro = all(sum(counts.get((u["id"], t), 0) for u in UNITS if u["macro"] == m) == D["macro"][m]["types"][t]
                   for m in MACROS for t in TYPES)
    ok_init = all(counts.get(k, 0) == c for k, c in qi.items())
    print(f"\ncheck: total {sum(counts.values())} (want {D['run']['total_sites']}); equals the quotas after redistribution: {ok_final}; "
          f"macro x type totals equal the approved tables: {ok_macro}; equals the initial quotas: {ok_init}")
    print(f"rejected draws: {len(rej)} " + ", ".join(f"{k}: {by_reason.get(k, 0)}" for k in REASONS))
    n_t = max(with_traits, 1)
    print(f"traits for {with_traits} of {len(sites)} sites; hilly (relief >= {T['hilly_relief_m']} m): {hilly} = {hilly / n_t:.1%}; "
          f"coastal (<= {T['coastal_km']} km): {coastal} = {coastal / n_t:.1%}")
    led = json.load(open(LEDGER)) if os.path.exists(LEDGER) else {}
    print("downloaded: " + ", ".join(f"{k} {e['bytes'] / 1e6:.1f} MB in {e['requests']} requests" for k, e in led.items())
          + f"; total {sum(e['bytes'] for e in led.values()) / 1e9:.2f} GB")
    if partial:
        print("PARTIAL list written (draw not finished)")
    elif not (ok_final and ok_macro and sum(counts.values()) == D["run"]["total_sites"]):
        sys.exit(1)


STEPS = {"fetch": step_fetch, "grid": step_grid, "quotas": step_quotas, "pools": step_pools, "draw": step_draw,
         "traits": step_traits, "write": step_write}
ORDER = ["fetch", "grid", "draw", "traits", "write"]


def main():
    global BUDGET
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=list(STEPS) + ["all"])
    ap.add_argument("--budget-s", type=float, default=None)
    a = ap.parse_args()
    if a.budget_s is not None:
        BUDGET = a.budget_s
    steps = ORDER if a.step == "all" else [a.step]
    try:
        for s in steps:
            STEPS[s](a)
    except OutOfTime:
        print(f"[{a.step}] time budget reached after {time.time() - T0:.0f} s; run again to continue", flush=True)
        sys.exit(INCOMPLETE)
    except FetchError as e:
        print(f"FETCH ERROR: {e}", flush=True)
        sys.exit(2)


if __name__ == "__main__":
    main()
