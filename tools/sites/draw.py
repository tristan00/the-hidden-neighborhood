"""The draw step: sites drawn cell by cell from the candidate pools, each checked on its square (WorldCover, OSM)
at every snap position; deterministic for the same defs and cached answers."""
import os, json, math, copy
import numpy as np

from .common import D, TYPES, MACROS, UNITS, UNIT_IDS, COUNTRIES, OutOfTime, cpath
from .fetch import ghsl_tif
from .geo import offset, moll_transformer
from .quotas import check_defs, quotas
from .grid import load_grid, variables, candidates
from .worldcover import wc_shares
from . import osm
from .osm import osm_query, osm_box, ovp_path, osm_metrics, osm_score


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
        osm.overpass_batch(bodies[:S["batch_draws"]])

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


def draw_result():
    """The finished draw, else the partial one (sites drawn so far)."""
    p = cpath("draw_state.json")
    if os.path.exists(p):
        return json.load(open(p))
    return json.load(open(cpath("draw_partial.json")))
