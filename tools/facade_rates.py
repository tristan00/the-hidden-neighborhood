"""Fill rates of things on walls and street fixtures before them measured from street photos over the development sites
(defs/fill/rates.toml [photos]): ivy and climbers, wall vents, benches, bins, post boxes, hydrants,
bicycle racks, CCTV (STR206). For each photo the facade it faces is
the first OSM building edge its central ray meets; an open-vocabulary detector (OWLv2) counts the
things the measure names on it; the rate is metres of facade seen per thing found. Writes
[rate.<row>] of defs/fill/rates.toml (fill/place reads it as the row's last cited default).

usage: python -I tools/facade_rates.py [--sites N] [--rows a,b] [--dry]

Photos come from the keyless Panoramax catalogue (verify/panoramax.json); panoramas are skipped
(their facade is not the frame's centre). Every listing and image is cached under the site
sampler's cache.
"""
import argparse
import hashlib
import json
import math
import os
import sys
import time
import tomllib

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from osm_corpus import CORPUS, SITES, body, write_rates  # noqa: E402
from sites.common import cpath, http_get  # noqa: E402
from sites.geo import m_per_deg, square_bounds  # noqa: E402
from sites.osm import osm_polygons, overpass  # noqa: E402
from trainlib.guard import held_out  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PHOTOS = os.path.join(ROOT, "verify", "panoramax.json")
PANO_DEFS = os.path.join(ROOT, "defs", "photos.toml")


def photos(svc, lat, lon, half):
    """the square's photo features (STAC), cached"""
    s, w, n, e = square_bounds(lat, lon, half)
    url = svc["search"].format(w=f"{w:.6f}", s=f"{s:.6f}", e=f"{e:.6f}", n=f"{n:.6f}", limit=svc["limit"])
    p = cpath("facade_photos", hashlib.sha1(url.encode()).hexdigest()[:24] + ".json")
    if not os.path.exists(p):
        js = json.loads(http_get(url, "photos_" + svc["id"]))
        json.dump(js.get("features", []), open(p, "w"))
    return json.load(open(p))


def facade(feat, buildings, lat0, lon0, max_range):
    """(metres of facade seen, image url) for a photo facing a building edge within range, else None"""
    from shapely.geometry import LineString, Point
    pr = feat.get("properties", {})
    az = pr.get("view:azimuth")
    fov = (pr.get("pers:interior_orientation") or {}).get("field_of_view")
    lon, lat = feat["geometry"]["coordinates"][:2]
    if az is None or fov is None:
        return None
    mlat, mlon = m_per_deg(lat0)
    o = Point((lon - lon0) * mlon, (lat - lat0) * mlat)
    a = math.radians(az)
    ray = LineString([o, (o.x + max_range * math.sin(a), o.y + max_range * math.cos(a))])
    hit = ray.intersection(buildings.boundary)
    if hit.is_empty:
        return None
    d = min(o.distance(g) for g in getattr(hit, "geoms", [hit]))
    seen = 2 * d * math.tan(math.radians(fov) / 2)
    href = next((v["href"] for k, v in feat.get("assets", {}).items() if k == "sd"), None)
    return (seen, href) if href else None


def detector(name):
    from transformers import Owlv2ForObjectDetection, Owlv2Processor
    return Owlv2Processor.from_pretrained(name), Owlv2ForObjectDetection.from_pretrained(name).eval()


def count(det, image_path, queries, min_score):
    """things found in the photo for any of the queries"""
    import torch
    from PIL import Image
    proc, model = det
    im = Image.open(image_path).convert("RGB")
    inputs = proc(text=[queries], images=im, return_tensors="pt")
    with torch.no_grad():
        out = model(**inputs)
    res = proc.post_process_grounded_object_detection(out, threshold=min_score, target_sizes=torch.tensor([[im.height, im.width]]))[0]
    return len(res["scores"])


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--sites", type=int)
    a.add_argument("--rows")
    a.add_argument("--dry", action="store_true")
    o = a.parse_args()
    cfg = tomllib.load(open(CORPUS, "rb"))
    run, ph = cfg["run"], cfg["photos"]
    pano_min_fov = tomllib.load(open(PANO_DEFS, "rb"))["pano_min_fov"]
    svc = json.load(open(PHOTOS, encoding="utf-8"))
    # no site near a test place (the training guard, tools/trainlib/guard.py): the rates fill those
    # places, and a rate measured on them would be scored against itself
    sites = [st for st in tomllib.load(open(SITES, "rb"))["site"] if held_out(st["lat"], st["lon"]) is None][: o.sites or run["max_sites"]]
    ms = [m for m in ph["measure"] if not o.rows or m["row"] in o.rows.split(",")]
    det = detector(ph["detector"])
    seen = {m["row"]: [0.0, 0, set()] for m in ms}
    for st in sites:
        try:
            feats = photos(svc, st["lat"], st["lon"], run["half_m"])
            s, w, n, e = square_bounds(st["lat"], st["lon"], run["half_m"])
            bld = osm_polygons(overpass(body('way["building"]', f"({s:.6f},{w:.6f},{n:.6f},{e:.6f})")), st["lat"], st["lon"])
        except Exception as err:  # noqa: BLE001 - a site that fails is reported and skipped
            print(f"{st['id']}: {err}", file=sys.stderr)
            continue
        if bld is None:
            continue
        bins = {}
        for f in feats:
            fov = (f.get("properties", {}).get("pers:interior_orientation") or {}).get("field_of_view")
            az = f.get("properties", {}).get("view:azimuth")
            if fov is None or fov >= pano_min_fov or az is None:
                continue
            bins.setdefault(int((az % 360) // ph["heading_bin_deg"]), f)
        for f in list(bins.values())[: ph["per_site"]]:
            fc = facade(f, bld, st["lat"], st["lon"], ph["max_range_m"])
            if fc is None:
                continue
            path = cpath("facade_images", hashlib.sha1(fc[1].encode()).hexdigest()[:24] + ".jpg")
            if not os.path.exists(path):
                open(path, "wb").write(http_get(fc[1], "photos_" + svc["id"]))
            for m in ms:
                k = count(det, path, m["queries"], ph["min_score"])
                seen[m["row"]][0] += fc[0]
                seen[m["row"]][1] += k
                seen[m["row"]][2].add(st["id"])
    rates = {}
    for row, (metres, k, used) in seen.items():
        if len(used) < run["min_sites"] or k == 0:
            print(f"{row}: {len(used)} sites, {k} found: too few for a rate", file=sys.stderr)
            continue
        rates[row] = {"value": round(metres / k, 2), "sites": len(used), "objects": k, "measured": time.strftime("%Y-%m-%d"),
                      "source": f"Panoramax street photos over {len(used)} development sites, {ph['detector']} (tools/facade_rates.py): {metres:.0f} m of facade per {k} found"}
        print(row, rates[row])
    if not o.dry and rates:
        write_rates(rates)


if __name__ == "__main__":
    main()
