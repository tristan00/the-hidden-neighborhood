import json
import math
import re
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

UA = {"User-Agent": "hidden-neighborhood-mapgen/0.1"}
OUT = Path(__file__).resolve().parents[1] / "crates/area_describer/models/assets.json"

SEARCHES = [
    ("hydrant", "esriGeometryPoint", r"hydrant", r"outage|test|flush|flow|insp|main|valve|zone|buffer|dist|hydrant.?test", ['title:"Fire Hydrants"', 'title:"Hydrants"'], 120),
    ("light", "esriGeometryPoint", r"(street.?light|luminaire|lamp)", r"banner|outage|repair|request|311|work|decor|holiday|signal|audit", ['title:"Street Lights"', 'title:"Streetlights"'], 120),
    ("drain", "esriGeometryPoint", r"(catch.?basin|storm.?inlet|inlet|storm.?drain)", r"clean|adopt|outfall|pipe|line|basin.?poly|insp|work|request|311", ['title:"Catch Basins"', 'title:"Storm Inlets"', 'title:"Storm Drains"'], 120),
    ("manhole", "esriGeometryPoint", r"manhole", r"insp|work|rehab|repair|clean|test|depth|project", ['title:"Sewer Manholes"', 'title:"Storm Manholes"', 'title:"Manholes"'], 120),
    ("tree", "esriGeometryPoint", r"tree", r"stump|remov|trim|prune|plant.?site|vacant|request|311|canopy|heritage|memorial|risk|damage|work|insp|ash|borer|oak|wilt", ['title:"Street Trees"', 'title:"Tree Inventory"', 'title:"Public Trees"'], 120),
    ("sign", "esriGeometryPoint", r"\bsign(s)?\b", r"signal|design|trail|brush|clearance|work|request|311|insp|permit|historic|wayfind|park|bike|adopt|parking.?zone", ['title:"Traffic Signs"', 'title:"Street Signs"', 'title:"Sign Inventory"'], 120),
    ("pole", "esriGeometryPoint", r"(utility.?pole|light.?pole|\bpoles\b)", r"flag|outage|insp|work|request|attach|permit|cell|5g|small.?cell", ['title:"Utility Poles"', 'title:"Light Poles"'], 80),
    ("curb", "esriGeometryPolyline", r"(curb|kerb)", r"ramp|cut|paint|zone|park|color|restriction|no.?park|loading|request|work|proj|design", ['title:"Curbs"', 'title:"Curb Lines"', 'title:"Planimetric Curb"'], 80),
    ("wall", "esriGeometryPolyline", r"(retaining.?wall|stone.?wall)", r"insp|work|request|proj|design|seawall", ['title:"Retaining Walls"', 'title:"Retaining Wall"'], 80),
    ("sidewalk", "esriGeometryPolygon", r"(sidewalk|walkway)", r"gap|need|plan|proj|repair|damage|closure|request|311|priority|snow|clear|buffer|caf", ['title:"Sidewalks"', 'title:"Planimetric Sidewalk"'], 80),
    ("bench", "esriGeometryPoint", r"bench", r"mark|survey|geodet|monument|control|elev|ngvd|navd|request|memorial", ['title:"Benches"'], 60),
]

SPECIES_RE = re.compile(r"(botan|latin|species|sci_name|genus|common_name|tree_type)", re.I)
DBH_RE = re.compile(r"^(dbh|tree_dbh|diam|diameter|mapdbh|trunk_diam)", re.I)
SIGN_RE = re.compile(r"(mutcd|sign_type|signtype|sign_code|signcode|legend|sign_text|desc|category)", re.I)
BAD_TITLE = re.compile(r"(test|demo|sample|draft|copy|internal|private|survey123|template|edit|inspection|workorder|damage|proposed|deleted|historic|example|cemetery|do.?not.?use|backup|deprecated|archive|corridor.?analysis|outside.?the.?beltway|o_m_|199\d|200\d|201[0-5])", re.I)


def get_json(url, timeout=12):
    req = urllib.request.Request(url, headers=UA)
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read().decode("utf-8", errors="replace"))


def merc_to_ll(x, y):
    lon = x / 20037508.34 * 180.0
    lat = math.degrees(2.0 * math.atan(math.exp(y / 20037508.34 * math.pi)) - math.pi / 2.0)
    return lat, lon


def extent_bbox(ext):
    if not isinstance(ext, dict):
        return None
    try:
        x0, y0, x1, y1 = float(ext["xmin"]), float(ext["ymin"]), float(ext["xmax"]), float(ext["ymax"])
    except (KeyError, TypeError, ValueError):
        return None
    if not all(math.isfinite(v) for v in (x0, y0, x1, y1)) or x1 <= x0 or y1 <= y0:
        return None
    sr = ext.get("spatialReference") or {}
    wkid = sr.get("latestWkid") or sr.get("wkid")
    if wkid in (4326, 4269) or (-180 <= x0 < x1 <= 180 and -90 <= y0 < y1 <= 90):
        s, w, n, e = y0, x0, y1, x1
    elif wkid in (3857, 102100, 102113):
        s, w = merc_to_ll(x0, y0)
        n, e = merc_to_ll(x1, y1)
    else:
        return None
    if not (18.0 <= s < n <= 72.0 and -170.0 <= w < e <= -65.0):
        return None
    area = (n - s) * (e - w)
    if area < 2e-4 or area > 25.0:
        return None
    return [round(s, 4), round(w, 4), round(n, 4), round(e, 4)]


def pick_fields(kind, fields):
    names = [f["name"] for f in fields if isinstance(f, dict) and f.get("name")]
    out = {}
    if kind == "tree":
        for n in names:
            if SPECIES_RE.search(n) and "species" not in out:
                out["species"] = n
            if DBH_RE.search(n) and "dbh" not in out:
                out["dbh"] = n
    elif kind == "sign":
        for n in names:
            if SIGN_RE.search(n) and "text" not in out:
                out["text"] = n
    return out


def slug(s):
    return re.sub(r"[^a-z0-9]+", "_", s.lower()).strip("_")[:48]


def verify_service(args):
    kind, geom, pos_re, neg_re, title, base_url, item_extent = args
    if BAD_TITLE.search(title) or re.search(neg_re, title, re.I) or not base_url or not base_url.startswith("https://"):
        return None
    url = base_url.rstrip("/")
    try:
        if re.search(r"/\d+$", url):
            layer_urls = [url]
        else:
            svc = get_json(f"{url}?f=json", timeout=8)
            layers = svc.get("layers") or []
            if not layers or len(layers) > 30:
                return None
            matched = [l for l in layers if re.search(pos_re, l.get("name") or "", re.I) and not re.search(neg_re, l.get("name") or "", re.I)]
            layer_urls = [f"{url}/{l['id']}" for l in matched[:2]]
        for lurl in layer_urls:
            meta = get_json(f"{lurl}?f=json", timeout=8)
            lname = meta.get("name") or ""
            if not re.search(pos_re, lname, re.I) or re.search(neg_re, lname, re.I):
                continue
            if meta.get("geometryType") != geom:
                continue
            if "Query" not in (meta.get("capabilities") or ""):
                continue
            if "geoJSON" not in (meta.get("supportedQueryFormats") or "geoJSON"):
                continue
            bbox = extent_bbox(meta.get("extent"))
            if bbox is None and isinstance(item_extent, list) and len(item_extent) == 2:
                try:
                    w, s = float(item_extent[0][0]), float(item_extent[0][1])
                    e, n = float(item_extent[1][0]), float(item_extent[1][1])
                    if 18.0 <= s < n <= 72.0 and -170.0 <= w < e <= -65.0 and 2e-4 <= (n - s) * (e - w) <= 25.0:
                        bbox = [round(s, 4), round(w, 4), round(n, 4), round(e, 4)]
                except (TypeError, ValueError, IndexError):
                    pass
            if bbox is None:
                continue
            cnt = get_json(f"{lurl}/query?where=1%3D1&returnCountOnly=true&f=json", timeout=10).get("count") or 0
            if cnt < 50:
                continue
            extra = pick_fields(kind, meta.get("fields") or [])
            ask = ",".join(["OBJECTID"] + list(extra.values()))
            gj = get_json(f"{lurl}/query?where=1%3D1&outSR=4326&outFields={urllib.parse.quote(ask)}&resultRecordCount=3&f=geojson", timeout=10)
            feats = gj.get("features") or []
            if not feats or not (feats[0].get("geometry") or {}).get("coordinates"):
                continue
            row = {"id": f"{kind}_{slug(title)}", "kind": kind, "title": title[:80], "url": lurl, "bbox": bbox, "count": cnt}
            row.update(extra)
            return row
    except Exception:
        return None
    return None


def search_arcgis(query, limit):
    out = []
    start = 1
    while len(out) < limit and start > 0:
        q = f'type:"Feature Service" access:public ({query})'
        params = urllib.parse.urlencode({"q": q, "num": min(100, limit - len(out)), "start": start, "sortField": "numViews", "sortOrder": "desc", "f": "json"})
        try:
            j = get_json(f"https://www.arcgis.com/sharing/rest/search?{params}", timeout=15)
        except Exception:
            break
        res = j.get("results") or []
        if not res:
            break
        out.extend(res)
        start = j.get("nextStart", -1)
    return out


def main():
    candidates = []
    seen_urls = set()
    for kind, geom, pos_re, neg_re, queries, lim in SEARCHES:
        for q in queries:
            for item in search_arcgis(q, lim):
                u = (item.get("url") or "").rstrip("/")
                if not u or u in seen_urls:
                    continue
                seen_urls.add(u)
                candidates.append((kind, geom, pos_re, neg_re, item.get("title") or kind, u, item.get("extent")))
    print(f"Found {len(candidates)} candidate services; verifying...", flush=True)
    verified = []
    with ThreadPoolExecutor(24) as ex:
        for row in ex.map(verify_service, candidates):
            if row is not None:
                verified.append(row)
    verified.sort(key=lambda r: (r["kind"], -r["count"], r["url"]))
    kept = []
    seen_urls = set()
    used_ids = set()
    for r in verified:
        if r["url"] in seen_urls:
            continue
        b = r["bbox"]
        dup_box = any(
            o["kind"] == r["kind"]
            and max(abs(o["bbox"][i] - b[i]) for i in range(4)) < 0.02
            and urllib.parse.urlsplit(o["url"]).netloc == urllib.parse.urlsplit(r["url"]).netloc
            for o in kept
        )
        if dup_box:
            continue
        seen_urls.add(r["url"])
        r.pop("count", None)
        base_id = r["id"]
        n = 1
        while r["id"] in used_ids:
            n += 1
            r["id"] = f"{base_id}_{n}"
        used_ids.add(r["id"])
        kept.append(r)
    kept.sort(key=lambda r: (r["kind"], r["id"]))
    by_kind = {}
    for r in kept:
        by_kind[r["kind"]] = by_kind.get(r["kind"], 0) + 1
    print("Clean verified:", len(kept), by_kind, flush=True)
    OUT.write_text(json.dumps(kept, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
