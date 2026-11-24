"""The dataset report: which sources answered, what is known for how many homes where, and how far sources agree
where they overlap. Written to OUT/report.md from the place files."""

import statistics
from collections import Counter, defaultdict
from pathlib import Path

COARSE = {
    "house": "house", "house_detached": "house", "house_semi": "house", "house_terrace": "house", "manufactured": "house",
    "two_family": "multi", "small_multi": "multi", "apartments": "multi",
    "residential": None, "outbuilding": "outbuilding", "non_residential": "non_residential",
}
KNOW = [
    ("kind", "kind (house / flats / ...)"),
    ("kind_detail", "detached / semi / terrace (tagged)"),
    ("attached_to", "shares a wall (from footprints)"),
    ("storeys", "storeys (OSM convention, no attic)"),
    ("storeys_register", "storeys incl. attic (registers)"),
    ("year_built", "year built (the building's own)"),
    ("block_median_year", "year built (census block median)"),
    ("roof_shape", "roof shape"),
    ("roof_material", "roof material"),
    ("wall_material", "wall / facade material"),
    ("structure", "structural frame"),
    ("foundation", "foundation"),
    ("height_m", "height"),
    ("dwellings", "dwellings in the building"),
    ("lot_m2", "lot size (and yard)"),
    ("living_area_m2", "living area"),
    ("roof_colour", "roof colour"),
]


def pct(a, b):
    return f"{100 * a / b:.0f}%" if b else "–"


def med(xs):
    xs = [x for x in xs if x is not None]
    return statistics.median(xs) if xs else None


def write(out: Path):
    from homes_dataset import load_places

    recs = load_places(out)
    L = []
    w = L.append
    homes_all = [(r, h) for r in recs for h in r["homes"] if h["home"] in ("yes", "probable")]
    w("# Homes dataset report\n")
    w(f"{len(recs)} places, {sum(1 for _, h in homes_all if h['home'] == 'yes')} homes "
      f"(+{sum(1 for _, h in homes_all if h['home'] == 'probable')} probable: no source states a use, footprint 35–400 m²), "
      f"{sum(len(r['homes']) for r in recs)} buildings. Median time per place {med([r['seconds'] for r in recs]) or 0:.0f} s.\n")
    w("Every figure below is what a source states. A missing value means no source gave it, not that the thing is absent.\n")

    # ---------------------------------------------------------------- sources
    w("## Sources\n")
    w("| source | places tried | answered | median s | failures |")
    w("|---|---|---|---|---|")
    by = defaultdict(list)
    for r in recs:
        for name, st in r["sources"].items():
            by[name].append(st)
    for name, sts in sorted(by.items()):
        ok = [s for s in sts if s["ok"]]
        errs = Counter(s.get("error", "")[:70] for s in sts if not s["ok"])
        w(f"| {name} | {len(sts)} | {len(ok)} | {med([s['s'] for s in sts]):.1f} | {'; '.join(f'{e} ({n})' for e, n in errs.most_common(3))} |")
    w("")

    # ---------------------------------------------------------------- knowable
    groups = defaultdict(list)
    for r, h in homes_all:
        groups[r["country"]].append(h)
    cs = sorted(groups, key=lambda c: -len(groups[c]))
    w("## What is known, by country\n")
    w("Share of homes (including probable) with a value, and the source that gives most of them.\n")
    w("| | " + " | ".join(f"{c} ({len(groups[c])})" for c in cs) + " |")
    w("|---|" + "---|" * len(cs))
    for fld, label in KNOW:
        cells = []
        for c in cs:
            hs = groups[c]
            have = [h for h in hs if h.get(fld) is not None]
            if fld == "attached_to":
                have = [h for h in hs if h.get("has_footprint")]
            if not have:
                cells.append("–")
                continue
            srcs = Counter(h.get(fld + "_src") for h in have if h.get(fld + "_src"))
            top = srcs.most_common(1)[0][0] if srcs else ("footprints" if fld == "attached_to" else "")
            cells.append(f"{pct(len(have), len(hs))} {top}")
        w(f"| {label} | " + " | ".join(cells) + " |")
    # Place-level things.
    for label, fn in [
        ("fences/walls/hedges mapped in the square", lambda r: any(k.endswith(("fence_m", "wall_m", "hedge_m")) for k in r["summary"])),
        ("pools mapped in the square", lambda r: r["summary"].get("osm.pools", 0) > 0),
        ("census figures", lambda r: any(k.startswith("census_area") for k in r["summary"])),
        ("climate", lambda r: "koppen" in r["summary"]),
    ]:
        cells = []
        for c in cs:
            rs = [r for r in recs if r["country"] == c]
            cells.append(f"{sum(1 for r in rs if fn(r))}/{len(rs)} places")
        w(f"| {label} | " + " | ".join(cells) + " |")
    w("")

    # ---------------------------------------------------------------- agreement
    w("## Where sources overlap: how often they agree\n")
    w("The same building as given by two sources. This is the first check on each source's accuracy; it does not replace "
      "a check against imagery or LiDAR.\n")
    w("*Mean difference* is the second source minus the first: a steady offset means the two count differently "
      "(for example one includes the attic storey), not that one is wrong.\n")
    w("| field | sources | buildings | agree | rule | mean difference |")
    w("|---|---|---|---|---|---|")
    pairs = defaultdict(lambda: [0, 0])
    diffs = defaultdict(list)
    rules = {
        "storeys": ("same count", lambda a, b: round(float(a)) == round(float(b))),
        "year_built": ("within 2 years", lambda a, b: abs(int(a) - int(b)) <= 2),
        "height_m": ("within 1.5 m", lambda a, b: abs(float(a) - float(b)) <= 1.5),
        "kind": ("house vs flats vs other", lambda a, b: COARSE.get(a) == COARSE.get(b)),
        "roof_shape": ("flat vs pitched", lambda a, b: (a == "flat") == (b == "flat")),
        "dwellings": ("same count", lambda a, b: round(float(a)) == round(float(b))),
        "roof_material": ("same", lambda a, b: a == b),
        "wall_material": ("same", lambda a, b: a == b),
    }
    for r, h in homes_all:
        for fld, vals in (h.get("by_source") or {}).items():
            if fld not in rules:
                continue
            items = sorted(vals.items())
            for i in range(len(items)):
                for j in range(i + 1, len(items)):
                    (sa, va), (sb, vb) = items[i], items[j]
                    if fld == "kind" and (COARSE.get(va) is None or COARSE.get(vb) is None):
                        continue
                    try:
                        ok = rules[fld][1](va, vb)
                    except (TypeError, ValueError):
                        continue
                    k = (fld, f"{sa} / {sb}")
                    pairs[k][0] += 1
                    pairs[k][1] += ok
                    if fld in ("storeys", "year_built", "height_m", "dwellings"):
                        diffs[k].append(float(vb) - float(va))
    for (fld, srcs), (n, ok) in sorted(pairs.items(), key=lambda kv: (kv[0][0], -kv[1][0])):
        if n >= 5:
            d = diffs.get((fld, srcs))
            w(f"| {fld} | {srcs} | {n} | {pct(ok, n)} | {rules[fld][0]} | {f'{statistics.mean(d):+.1f}' if d else ''} |")
    w("")

    # ---------------------------------------------------------------- places
    w("## Places\n")
    w("*Homes* counts buildings a source calls a home, plus (after the +) untyped footprints of 35–400 m². *Houses* and "
      "*detached* include those untyped footprints; *detached* means sharing no wall with another building. Fences and "
      "pools are what is mapped (OSM, BGT), a lower bound; blank where nothing of the kind is mapped in the square.\n")
    w("| place | climate | homes | houses | detached | median year | median storeys | pitched roofs | top roof | top wall | fence+wall m/home | hedge m/home | pools/100 homes | census: houses | census: detached |")
    w("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    for r in sorted(recs, key=lambda r: (r["country"], r["id"])):
        typed = [h for h in r["homes"] if h["home"] == "yes"]
        hs = [h for h in r["homes"] if h["home"] in ("yes", "probable")]
        houses = [h for h in hs if COARSE.get(h.get("kind")) == "house" or h["home"] == "probable"]
        fp = [h for h in houses if h.get("has_footprint")]
        det = pct(sum(1 for h in fp if h.get("attached_to") == 0), len(fp)) if fp else "–"
        yrs = med([h.get("year_built") for h in hs])
        st = med([h.get("storeys") for h in hs])
        rp = [h["roof_pitched"] for h in hs if h.get("roof_pitched") is not None]
        rm = Counter(h["roof_material"] for h in hs if h.get("roof_material")).most_common(1)
        wm = Counter(h["wall_material"] for h in hs if h.get("wall_material")).most_common(1)
        s = r["summary"]
        fence = sum(v for k, v in s.items() if k.endswith(("fence_m", "wall_m")) and isinstance(v, (int, float)))
        hedge = sum(v for k, v in s.items() if k.endswith("hedge_m") and isinstance(v, (int, float)))
        n = len(hs)
        per = lambda x: f"{x / n:.1f}" if n and x else ""
        houses_c = s.get("share_single_family", s.get("share_houses"))
        if houses_c is None and s.get("share_detached") is not None:
            houses_c = round(sum(s.get(k) or 0 for k in ("share_detached", "share_semi", "share_terrace", "share_attached", "share_semi_terrace")), 3)
        cd = s.get("share_detached")
        w(f"| {r['id']} | {s.get('koppen', '')} | {len(typed)} +{len(hs) - len(typed)} | {len(houses)} | {det} | {int(yrs) if yrs else ''} | {st if st is not None else ''} | "
          f"{pct(sum(rp), len(rp)) + f' of {len(rp)}' if rp else ''} | {rm[0][0] + f' ({rm[0][1]})' if rm else ''} | {wm[0][0] + f' ({wm[0][1]})' if wm else ''} | "
          f"{per(fence)} | {per(hedge)} | {per(100 * s.get('osm.pools', 0))} | {houses_c if houses_c is not None else ''} | {cd if cd is not None else ''} |")
    w("")
    thin = [f"{r['id']} ({sum(1 for h in r['homes'] if h['home'] in ('yes', 'probable'))} homes, {len(r['homes'])} buildings)"
            for r in sorted(recs, key=lambda r: r["id"]) if sum(1 for h in r["homes"] if h["home"] in ("yes", "probable")) < 20]
    if thin:
        w("## Spots to move\n")
        w("Fewer than 20 homes in the square: the spot is not in a residential area (or no source maps its buildings). "
          "Their figures above rest on too few homes to use.\n")
        for t in thin:
            w(f"- {t}")
        w("")
    (out / "report.md").write_text("\n".join(L), encoding="utf-8")
