"""The write step: defs/site_list.toml and verify/sites_rejections.md from the draw and the traits, then the
summary and its check against the quotas."""
import os, sys, json, math

from .common import ROOT, D, TYPES, MACROS, UNITS, UNIT_IDS, COUNTRIES, cpath
from .quotas import print_table
from .draw import REASONS, draw_result


def tq(s):
    return '"' + str(s).replace("\\", "\\\\").replace('"', '\\"') + '"'


def step_write(args):
    state = draw_result()
    partial = state.get("partial", False)
    traits = json.load(open(cpath("traits.json"))) if os.path.exists(cpath("traits.json")) else {}
    photos = json.load(open(cpath("photos.json"))) if os.path.exists(cpath("photos.json")) else {}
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
             "# seed_draw = index of the draw (0-based, rejected draws counted) in its unit x type cell.",
             f"# photos / photo_headings / photo_panoramas = street photos over the square in {D['photos']['service']} (plain",
             f"# counts; headings in {D['photos']['heading_bin_deg']} degree bins); present once the photos step has counted the site;",
             "# photos_capped = the square holds more photos than the service's page limit (photos is then a lower bound).", ""]
    if partial:
        lines[1:1] = [f"# PARTIAL LIST: the draw has not finished; {len(sites)} of {D['run']['total_sites']} sites so far (ids may change when it does)."]
    hilly = coastal = with_traits = with_photos = 0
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
        ph = photos.get(f"{s['lat']:.6f},{s['lon']:.6f}")
        if ph is not None:
            with_photos += 1
            lines += [f"photos = {ph['photos']}", f"photo_headings = {ph['headings']}", f"photo_panoramas = {ph['panoramas']}"]
            if not ph["complete"]:
                lines.append("photos_capped = true")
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
    print(f"photo counts for {with_photos} of {len(sites)} sites ({D['photos']['service']})")
    ledger = cpath("downloads.json")
    led = json.load(open(ledger)) if os.path.exists(ledger) else {}
    print("downloaded: " + ", ".join(f"{k} {e['bytes'] / 1e6:.1f} MB in {e['requests']} requests" for k, e in led.items())
          + f"; total {sum(e['bytes'] for e in led.values()) / 1e9:.2f} GB")
    if partial:
        print("PARTIAL list written (draw not finished)")
    elif not (ok_final and ok_macro and sum(counts.values()) == D["run"]["total_sites"]):
        sys.exit(1)
