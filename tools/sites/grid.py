"""Candidate 1 km cells per country (the grid step), their derived variables, the type filters and the
candidate pools (the pools step)."""
import os, math, time
import numpy as np

from .common import D, TYPES, UNITS, UNIT_IDS, COUNTRIES, check_time, cpath, bulk_path
from .fetch import ghsl_tif
from .geo import read_shapes, moll_transformer, project
from .quotas import check_defs, quotas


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
