"""Fill rates measured from OpenStreetMap over the development sites (defs/fill/rates.toml
[[measure]]): playground items per playground area, waste containers along the back walls of shops,
reeds along water, decks around public pools. Writes each row's rate under [rate.<row>] of the same
file, which fill/place reads as the row's last cited default.

usage: python -I tools/osm_corpus.py [--sites N] [--rows a,b] [--dry]
  --dry  measure and print, write nothing

One Overpass query per site and measure, cached by the site sampler's cache (tools/sites/osm.py).
"""
import argparse
import json
import os
import sys
import time
import tomllib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from sites.geo import m_per_deg, square_bounds  # noqa: E402
from sites.osm import osm_polygons, overpass  # noqa: E402
from trainlib.guard import held_out  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORPUS = os.path.join(ROOT, "defs", "fill", "rates.toml")
SITES = os.path.join(ROOT, "defs", "site_list.toml")


def body(sel, bb):
    """an Overpass body returning every selector in the box with geometry"""
    parts = "".join(s.strip() + bb + ";" for s in sel.split(";") if s.strip())
    return "(" + parts + ");out geom qt;"


def lines(elems, lat0, lon0):
    """the open ways as shapely lines, local metres"""
    from shapely.geometry import LineString
    mlat, mlon = m_per_deg(lat0)
    out = []
    for el in elems:
        g = el.get("geometry")
        if el["type"] == "way" and g and len(g) >= 2:
            out.append(LineString([((p["lon"] - lon0) * mlon, (p["lat"] - lat0) * mlat) for p in g]))
    return out


def anything(elems, lat0, lon0):
    """every element as a geometry (points, lines, areas), local metres"""
    from shapely.geometry import Point
    import shapely
    mlat, mlon = m_per_deg(lat0)
    out = [Point((el["lon"] - lon0) * mlon, (el["lat"] - lat0) * mlat) for el in elems if el["type"] == "node" and "lat" in el]
    out += lines(elems, lat0, lon0)
    poly = osm_polygons(elems, lat0, lon0)
    if poly is not None:
        out.append(poly)
    return shapely.union_all(out) if out else None


def probes(edges, step):
    """sites every `step` m along the edges"""
    from shapely.geometry import Point
    pts = []
    for e in edges:
        n = max(int(e.length // step), 1)
        pts += [e.interpolate((i + 0.5) * e.length / n) for i in range(n)]
    return [Point(p.x, p.y) for p in pts]


def edges_of(poly, which, streets, front_m):
    """a polygon's outline edges; `back`: those whose midpoint lies farther than front_m from every street"""
    from shapely.geometry import LineString
    out = []
    for part in getattr(poly, "geoms", [poly]):
        c = list(part.exterior.coords)
        for a, b in zip(c, c[1:]):
            e = LineString([a, b])
            if which == "back" and streets is not None and e.interpolate(0.5, normalized=True).distance(streets) <= front_m:
                continue
            out.append(e)
    return out


def measure_site(m, run, lat, lon):
    """(quantity, objects) at one site, or None where the site does not count (only_with)"""
    import shapely
    s, w, n, e = square_bounds(lat, lon, run["half_m"])
    bb = f"({s:.6f},{w:.6f},{n:.6f},{e:.6f})"
    objs = anything(overpass(body(m["objects"], bb)), lat, lon)
    if m["only_with"] == "site" and objs is None:
        return None
    areas = osm_polygons(overpass(body(m["anchor"], bb)), lat, lon)
    if areas is None:
        return None
    if "anchor_holds" in m:
        held = anything(overpass(body(m["anchor_holds"], bb)), lat, lon)
        if held is None:
            return None
        areas = shapely.union_all([p for p in getattr(areas, "geoms", [areas]) if p.intersects(held)] or [shapely.Polygon()])
        if areas.is_empty:
            return None
    if m["kind"] == "area_per":
        parts = [p for p in getattr(areas, "geoms", [areas]) if objs is not None and p.intersects(objs)] if m["only_with"] == "anchor" else list(getattr(areas, "geoms", [areas]))
        if not parts:
            return None
        count = sum(len(getattr(objs.intersection(p), "geoms", [objs.intersection(p)])) for p in parts)
        return sum(p.area for p in parts), count
    streets = None
    if "streets" in m:
        ls = lines(overpass(body(m["streets"], bb)), lat, lon)
        streets = shapely.union_all(ls) if ls else None
    sites = probes(edges_of(areas, m["edges"], streets, m.get("front_m", 0.0)), run["probe_m"])
    if not sites:
        return None
    hit = sum(1 for p in sites if objs is not None and p.distance(objs) <= run["reach_m"])
    return len(sites) * run["probe_m"], hit


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--sites", type=int)
    a.add_argument("--rows")
    a.add_argument("--dry", action="store_true")
    o = a.parse_args()
    cfg = tomllib.load(open(CORPUS, "rb"))
    run = cfg["run"]
    # no site near a test place (the training guard, tools/trainlib/guard.py): the rates fill those
    # places, and a rate measured on them would be scored against itself
    sites = [st for st in tomllib.load(open(SITES, "rb"))["site"] if held_out(st["lat"], st["lon"]) is None][: o.sites or run["max_sites"]]
    want = set(o.rows.split(",")) if o.rows else None
    rates = {}
    for m in cfg["measure"]:
        if want and m["row"] not in want:
            continue
        total, count, used = 0.0, 0, 0
        for st in sites:
            try:
                r = measure_site(m, run, st["lat"], st["lon"])
            except Exception as e:  # noqa: BLE001 - a site that fails is reported and skipped, never guessed
                print(f"{m['row']} {st['id']}: {e}", file=sys.stderr)
                continue
            if r is None:
                continue
            total, count, used = total + r[0], count + r[1], used + 1
        if used < run["min_sites"] or count == 0:
            print(f"{m['row']}: {used} sites, {count} objects: too few for a rate", file=sys.stderr)
            continue
        unit = "m2" if m["kind"] == "area_per" else "m"
        rates[m["row"]] = {"value": round(total / count, 2), "sites": used, "objects": count, "measured": time.strftime("%Y-%m-%d"),
                           "source": f"OpenStreetMap over {used} development sites (tools/osm_corpus.py, defs/fill/rates.toml): {total:.0f} {unit} per {count} objects"}
        print(m["row"], rates[m["row"]])
    if not o.dry and rates:
        write_rates(rates)


def write_rates(rates):
    """replace the [rate.<row>] tables of the corpus file with these, keeping every other line"""
    text = open(CORPUS, encoding="utf-8").read()
    head, _, tail = text.partition("\n[rate]\n")
    kept = {}
    cur = None
    for line in tail.splitlines():
        if line.startswith("[rate."):
            cur = line[len("[rate."):-1]
            kept[cur] = [line]
        elif cur:
            kept[cur].append(line)
    for row, r in rates.items():
        # a JSON string or number is a TOML one
        kept[row] = [f"[rate.{row}]"] + [f"{k} = {json.dumps(v)}" for k, v in r.items()]
    out = head + "\n[rate]\n" + "".join("\n".join(v).rstrip() + "\n\n" for _, v in sorted(kept.items()))
    open(CORPUS, "w", encoding="utf-8", newline="\n").write(out.rstrip() + "\n")


if __name__ == "__main__":
    main()
