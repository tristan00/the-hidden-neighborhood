"""Homes dataset: what real sources say about homes, lots and streets, place by place.

    python tools/dataset/homes_dataset.py run PLACES.csv [--out DIR] [--workers 6] [--half 200]
    python tools/dataset/homes_dataset.py tables [--out DIR]
    python tools/dataset/homes_dataset.py report [--out DIR]

Per place, every adapter that covers it (sources.py) runs at once, each with its own time budget. A slow or failing
source is recorded as such and the place is written anyway, in one file, as soon as it is done. Climate and census
are adapters like any other, so there is no second pass. Nothing is generated or guessed. Every value keeps its
source, and when sources disagree all their values are kept.

Stop a run with Ctrl-C, or by creating the file STOP in the output folder. Places already written are kept, and a
rerun skips them.
"""

import argparse
import csv
import json
import os
import sys
import threading
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from shapely.geometry import Point
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).resolve().parent))
import net  # noqa: E402
import sources  # noqa: E402
from sources import Place  # noqa: E402

DEFAULT_OUT = Path(os.environ.get("LOCALAPPDATA", Path.home())) / "urban_life" / "dataset"

# Which source wins a harmonised field when several give it (all values are kept in `by_source`).
PRECEDENCE = {
    "kind": ["ch_gwr", "nl_bag", "fr_bdnb", "fr_bdtopo", "osm", "us_nsi", "us_fema", "overture"],
    "storeys": ["fr_bdnb", "fr_bdtopo", "osm", "overture", "us_nsi"],
    "storeys_register": ["ch_gwr", "nl_3dbag"],
    "year_built": ["nl_bag", "ch_gwr", "fr_bdnb", "us_parcels", "osm", "overture"],
    "roof_shape": ["osm", "overture", "nl_3dbag"],
    "roof_material": ["osm", "fr_bdnb", "overture"],
    "wall_material": ["osm", "fr_bdnb", "overture"],
    "structure": ["us_nsi"],
    "foundation": ["us_nsi"],
    "height_m": ["nl_3dbag", "us_fema", "fr_bdtopo", "osm", "overture"],
    "dwellings": ["ch_gwr", "nl_bag", "fr_bdnb", "fr_bdtopo", "us_parcels", "us_nsi"],
    "living_area_m2": ["us_parcels"],
    "lot_m2": ["us_parcels"],
    "block_median_year": ["us_nsi"],
    "party_wall_m2": ["nl_3dbag"],
    "roof_colour": ["osm"],
    "wall_colour": ["osm"],
    "style": ["us_parcels"],
    "use": ["us_parcels"],
}
FIELDS = list(PRECEDENCE)
HOME_KINDS = {"house", "house_detached", "house_semi", "house_terrace", "two_family", "small_multi", "apartments", "residential", "manufactured"}
SPECIFIC_HOUSE = {"house_detached", "house_semi", "house_terrace"}
# Footprints are taken from these sources, in this order; later ones only add buildings the earlier ones lack.
FOOTPRINT_ORDER = ["nl_bag", "fr_bdtopo", "osm", "us_fema", "overture"]


# ------------------------------------------------------------------------------------------------ one place


def collect(place: Place):
    """Run every adapter that covers the place, all at once. Returns ({name: Result}, {name: status}).

    Each adapter runs on a daemon thread. One that overruns its budget is recorded as such and abandoned: nothing
    waits for it (a DuckDB or socket read cannot be interrupted, so it finishes or dies with the process)."""
    results, status = {}, {}
    todo = list(sources.applicable(place))
    t0 = time.time()
    box = {}

    def run(name, fn, deadline):
        try:
            box[name] = ("ok", fn(place, deadline), round(time.time() - t0, 1))
        except Exception as e:  # a source failing must never stop the place
            box[name] = ("err", f"{type(e).__name__}: {str(e)[:200]}", round(time.time() - t0, 1))

    threads = []
    for name, fn, budget in todo:
        th = threading.Thread(target=run, args=(name, fn, t0 + budget), daemon=True, name=f"{place.id}:{name}")
        th.start()
        threads.append((name, th, budget))
    for name, th, budget in threads:
        th.join(timeout=max(0.0, t0 + budget - time.time()))
        got = box.get(name)
        if got is None:
            status[name] = {"ok": False, "error": f"no answer within {budget} s", "s": round(time.time() - t0, 1)}
        elif got[0] == "err":
            status[name] = {"ok": False, "error": got[1], "s": got[2]}
        else:
            r = got[1]
            results[name] = r
            n = len(r.buildings) + len(r.lots) + len(r.lines) + len(r.features)
            status[name] = {"ok": True, "items": n, "place_fields": len(r.place), "s": got[2], **({"notes": r.notes} if r.notes else {})}
    return results, status


def conflate(place: Place, results: dict):
    """Join every source's buildings into homes. Footprints come from the first source that has the building
    (FOOTPRINT_ORDER); other sources' buildings attach to the footprint they overlap or stand in."""
    homes = []  # {geom, ids:{src:id}, vals:{field:{src:value}}}

    def attach(h, b):
        h["ids"].setdefault(b["src"], b["id"])
        for k, v in b["harm"].items():
            h["vals"].setdefault(k, {}).setdefault(b["src"], v)

    # Footprints.
    for src in FOOTPRINT_ORDER:
        r = results.get(src)
        if not r:
            continue
        polys = [b for b in r.buildings if b["geom"].geom_type == "Polygon" and b["geom"].area >= 4]
        tree = STRtree([h["geom"] for h in homes]) if homes else None
        for b in polys:
            g = b["geom"]
            best, best_ov = None, 0.0
            if tree is not None:
                for i in tree.query(g):
                    hg = homes[i]["geom"]
                    if hg.geom_type != "Polygon":
                        continue
                    ov = g.intersection(hg).area / max(1e-6, min(g.area, hg.area))
                    if ov > best_ov:
                        best, best_ov = homes[i], ov
            if best is not None and best_ov >= 0.3:
                attach(best, b)
            else:
                h = {"geom": g, "footprint_src": src, "ids": {}, "vals": {}}
                attach(h, b)
                homes.append(h)

    # 3D BAG joins BAG by id.
    bag_ids = {h["ids"].get("nl_bag"): h for h in homes if "nl_bag" in h["ids"]}
    if "nl_3dbag" in results:
        for b in results["nl_3dbag"].buildings:
            h = bag_ids.get(b["id"])
            if h:
                attach(h, b)
            else:  # falls through to the point join below
                results.setdefault("_unmatched", sources.Result()).buildings.append(b)

    # Point sources (and polygon sources that were not footprint sources).
    poly_homes = [h for h in homes if h["geom"].geom_type == "Polygon"]
    tree = STRtree([h["geom"] for h in poly_homes]) if poly_homes else None
    point_srcs = [s for s in results if s not in FOOTPRINT_ORDER and s != "nl_3dbag"]
    for src in point_srcs:
        for b in results[src].buildings:
            pt = b["geom"] if b["geom"].geom_type == "Point" else b["geom"].representative_point()
            target = None
            if tree is not None:
                inside = [poly_homes[i] for i in tree.query(pt, predicate="within")]
                if inside:
                    target = min(inside, key=lambda h: h["geom"].area)
                else:
                    near = tree.query_nearest(pt, max_distance=4.0)
                    if len(near):
                        target = poly_homes[near[0]]
            if target is None:
                target = {"geom": pt, "footprint_src": None, "ids": {}, "vals": {}}
                homes.append(target)
            attach(target, b)

    # Lots: a building takes the lot its centre stands in.
    lots = [l for r in results.values() for l in r.lots]
    lot_tree = STRtree([l["geom"] for l in lots]) if lots else None
    lot_of = {}
    if lot_tree is not None:
        for i, h in enumerate(homes):
            pt = h["geom"].representative_point()
            hit = [j for j in lot_tree.query(pt, predicate="within")]
            if hit:
                j = min(hit, key=lambda j: lots[j]["geom"].area)
                lot_of[i] = j
                for k, v in lots[j]["harm"].items():
                    h["vals"].setdefault(k, {}).setdefault("us_parcels", v)
                h["ids"]["lot"] = j

    # Final values, derived measurements, and whether it is a home.
    out = []
    footprint_tree = STRtree([h["geom"] for h in homes]) if homes else None
    pools = [f["geom"] for r in results.values() for f in r.features if f["kind"] == "pool"]
    for i, h in enumerate(homes):
        row = {"footprint_src": h["footprint_src"], "sources": sorted(s for s in h["ids"] if s != "lot")}
        for fld in FIELDS:
            vals = h["vals"].get(fld)
            if not vals:
                continue
            src = next((s for s in PRECEDENCE[fld] if s in vals), next(iter(vals)))
            row[fld] = vals[src]
            row[fld + "_src"] = src
        kinds = h["vals"].get("kind", {})
        if row.get("kind") in ("house", "residential", None):
            spec = [v for v in kinds.values() if v in SPECIFIC_HOUSE]
            if spec:
                row["kind_detail"] = spec[0]
        g = h["geom"]
        row["has_footprint"] = g.geom_type == "Polygon"
        if row["has_footprint"]:
            row["footprint_m2"] = round(g.area, 1)
            # Buildings sharing a wall: other footprints within 0.5 m that are not outbuildings.
            near = [j for j in footprint_tree.query(g.buffer(0.5)) if j != i and homes[j]["geom"].geom_type == "Polygon"]
            row["attached_to"] = sum(1 for j in near if "outbuilding" not in homes[j]["vals"].get("kind", {}).values() and homes[j]["geom"].area >= 25 and g.buffer(0.5).intersection(homes[j]["geom"]).area > 0.5)
        rs = row.get("roof_shape")
        if rs:
            row["roof_pitched"] = rs != "flat"
        if i in lot_of:
            lot = lots[lot_of[i]]
            built = sum(homes[j]["geom"].area for j in footprint_tree.query(lot["geom"]) if homes[j]["geom"].geom_type == "Polygon" and lot["geom"].contains(homes[j]["geom"].representative_point()))
            if row.get("lot_m2"):
                row["yard_m2"] = round(max(0.0, lot["geom"].area - built))
            row["lot_pool_mapped"] = any(lot["geom"].contains(p) for p in pools) or None
        kind = row.get("kind")
        if kind in HOME_KINDS:
            row["home"] = "yes"
        elif kind is None and row.get("footprint_m2") and 35 <= row["footprint_m2"] <= 400:
            row["home"] = "probable"
        else:
            row["home"] = "no"
        c = g.representative_point()
        lon, lat = c.x / place.kx + place.lon, c.y / place.ky + place.lat
        row["lat"], row["lon"] = round(lat, 6), round(lon, 6)
        row["by_source"] = {k: v for k, v in h["vals"].items() if len(v) > 1}
        out.append(row)
    return out


def summarise(place: Place, results: dict, homes: list) -> dict:
    """Place-level figures: each source's own figures, plus what the homes and lines add up to."""
    s = {}
    for name, r in results.items():
        for k, v in r.place.items():
            if k == "census_raw":
                continue
            s[k if name in ("climate",) or k.startswith(("census", "share_", "owner", "density", "median")) else f"{name}.{k}"] = v
    area = (2 * place.half) ** 2
    built = sum(h.get("footprint_m2", 0) for h in homes)
    hs = [h for h in homes if h["home"] == "yes"]
    s["buildings"] = len(homes)
    s["homes"] = len(hs)
    s["probable_homes"] = sum(1 for h in homes if h["home"] == "probable")
    s["built_share"] = round(built / area, 3)
    lines = [l for r in results.values() for l in r.lines]
    for l in lines:
        k = f"{l['src']}.{l['kind']}_m"
        s[k] = round(s.get(k, 0) + l["length_m"], 1)
    feats = [f for r in results.values() for f in r.features]
    s["osm.pools"] = sum(1 for f in feats if f["kind"] == "pool")
    s["osm.trees"] = sum(1 for f in feats if f["kind"] == "tree")
    return s


def survey_place(place: Place, out: Path) -> dict:
    t0 = time.time()
    results, status = collect(place)
    homes = conflate(place, results)
    summary = summarise(place, results, homes)
    rec = {
        "id": place.id, "country": place.country, "region": place.region, "lat": place.lat, "lon": place.lon, "half_m": place.half,
        "collected": time.strftime("%Y-%m-%dT%H:%M:%S"), "seconds": round(time.time() - t0, 1),
        "sources": status, "summary": summary,
        "lines": [l for r in results.values() for l in r.lines],
        "homes": homes,
    }
    path = out / "places" / f"{place.id}.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(rec, ensure_ascii=False, default=str), encoding="utf-8")
    os.replace(tmp, path)
    return rec


# ------------------------------------------------------------------------------------------------ runs and tables


def read_places(path: Path, half: float):
    out = []
    with open(path, encoding="utf-8") as f:
        for row in csv.DictReader(f):
            if not row.get("id") or row["id"].startswith("#"):
                continue
            out.append(Place(row["id"].strip(), float(row["lat"]), float(row["lon"]), row["country"].strip().upper(), (row.get("region") or "").strip(), half))
    return out


def cmd_run(args):
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    net.set_cache(out / "cache")
    (out / "run.pid").write_text(str(os.getpid()))
    stop = out / "STOP"
    if stop.exists():
        stop.unlink()
    places = read_places(Path(args.places), args.half)
    todo = [p for p in places if args.redo or not (out / "places" / f"{p.id}.json").exists()]
    print(f"{len(places)} places, {len(places) - len(todo)} already done, {len(todo)} to collect, {args.workers} at a time", flush=True)
    t0 = time.time()
    lock = threading.Lock()
    done = [0]

    def one(p):
        if stop.exists():
            return
        try:
            rec = survey_place(p, out)
        except Exception:
            with lock:
                (out / "errors.log").open("a", encoding="utf-8").write(f"{p.id}\n{traceback.format_exc()}\n")
            print(f"  {p.id}: FAILED (errors.log)", flush=True)
            return
        failed = [k for k, v in rec["sources"].items() if not v["ok"]]
        with lock:
            done[0] += 1
            sm = rec["summary"]
            print(f"  [{done[0]}/{len(todo)}] {p.id:<28} {rec['seconds']:5.1f}s  homes {sm['homes']:>3} (+{sm['probable_homes']} probable)  "
                  f"sources ok {len(rec['sources']) - len(failed)}/{len(rec['sources'])}" + (f"  failed: {', '.join(failed)}" if failed else ""), flush=True)

    ex = ThreadPoolExecutor(max_workers=args.workers)
    futs = [ex.submit(one, p) for p in todo]
    try:
        while not all(f.done() for f in futs):
            time.sleep(0.5)
            if stop.exists():
                print("STOP file found: finishing the places in progress, starting no more", flush=True)
                for f in futs:
                    f.cancel()
                break
    except KeyboardInterrupt:
        print("interrupted: finishing the places in progress, starting no more", flush=True)
        for f in futs:
            f.cancel()
    ex.shutdown(wait=True, cancel_futures=True)
    print(f"collected {done[0]} places in {time.time() - t0:.0f} s", flush=True)
    write_tables(out)
    import report
    report.write(out)
    print(f"tables and report in {out}", flush=True)


def load_places(out: Path):
    recs = []
    for p in sorted((out / "places").glob("*.json")):
        recs.append(json.loads(p.read_text(encoding="utf-8")))
    return recs


def write_tables(out: Path):
    recs = load_places(out)
    # One row per home with its place's figures.
    home_cols = ["place", "country", "region", "lat", "lon", "home", "kind", "kind_src", "kind_detail", "attached_to", "footprint_m2", "footprint_src",
                 "storeys", "storeys_src", "storeys_register", "year_built", "year_built_src", "block_median_year", "roof_shape", "roof_shape_src", "roof_pitched",
                 "roof_material", "roof_material_src", "wall_material", "wall_material_src", "structure", "foundation", "height_m", "height_m_src",
                 "dwellings", "dwellings_src", "living_area_m2", "lot_m2", "yard_m2", "lot_pool_mapped", "party_wall_m2", "roof_colour", "wall_colour",
                 "style", "use", "sources"]
    place_keys = ["koppen", "t_mean_c", "t_coldest_month_c", "t_warmest_month_c", "precip_mm", "frost_days", "density_per_km2", "median_income", "owner_share",
                  "share_detached", "share_semi", "share_terrace", "share_flats", "share_single_family", "census_median_year_built"]
    with open(out / "homes.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(home_cols + ["place." + k for k in place_keys])
        for r in recs:
            for h in r["homes"]:
                row = {**h, "place": r["id"], "country": r["country"], "region": r["region"], "sources": " ".join(h["sources"])}
                w.writerow([row.get(c, "") if row.get(c) is not None else "" for c in home_cols] + [r["summary"].get(k, "") for k in place_keys])
    keys = []
    for r in recs:
        for k in r["summary"]:
            if k not in keys and not isinstance(r["summary"][k], (dict, list)):
                keys.append(k)
    with open(out / "places.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["place", "country", "region", "lat", "lon", "seconds"] + keys)
        for r in recs:
            w.writerow([r["id"], r["country"], r["region"], r["lat"], r["lon"], r["seconds"]] + [r["summary"].get(k, "") for k in keys])
    with open(out / "sources.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["place", "country", "source", "ok", "items", "seconds", "error"])
        for r in recs:
            for name, st in r["sources"].items():
                w.writerow([r["id"], r["country"], name, st["ok"], st.get("items", ""), st["s"], st.get("error", "")])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run")
    r.add_argument("places")
    r.add_argument("--out", default=str(DEFAULT_OUT))
    r.add_argument("--workers", type=int, default=6)
    r.add_argument("--half", type=float, default=200.0, help="half the square's side in metres")
    r.add_argument("--redo", action="store_true")
    t = sub.add_parser("tables")
    t.add_argument("--out", default=str(DEFAULT_OUT))
    rp = sub.add_parser("report")
    rp.add_argument("--out", default=str(DEFAULT_OUT))
    a = ap.parse_args()
    if a.cmd == "run":
        cmd_run(a)
    elif a.cmd == "tables":
        write_tables(Path(a.out))
    else:
        import report
        write_tables(Path(a.out))
        report.write(Path(a.out))


if __name__ == "__main__":
    main()
