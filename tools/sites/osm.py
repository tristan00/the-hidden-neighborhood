"""OSM through Overpass: batched, cached queries, and the per-square OSM metrics and score of a site type's rule."""
import os, json, time, hashlib
import numpy as np
import requests

from .common import D, SESSION, FetchError, OutOfTime, cpath, ledger_add, out_of_time
from .geo import m_per_deg, square_bounds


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
            if out_of_time(reserve):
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
