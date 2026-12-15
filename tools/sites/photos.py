import os, json, time, hashlib, tomllib

from .common import ROOT, D, check_time, cpath, http_get
from .geo import square_bounds
from .draw import draw_result

def service():
    P = D["photos"]
    svc = json.load(open(os.path.join(ROOT, P["service"]), encoding="utf-8"))
    with open(os.path.join(ROOT, P["photo_defs"]), "rb") as f:
        pano_min_fov = tomllib.load(f)["pano_min_fov"]
    return svc, pano_min_fov

_LAST = [0.0]

def query(svc, lat, lon, half):
    s, w, n, e = square_bounds(lat, lon, half)
    first = svc["search"].format(w=f"{w:.6f}", s=f"{s:.6f}", e=f"{e:.6f}", n=f"{n:.6f}", limit=svc["limit"])
    key = hashlib.sha1(first.encode()).hexdigest()[:24]
    return first, cpath("photos", svc["id"], key[:2], key + ".json")

def listing(svc, first, p):
    if os.path.exists(p):
        return json.load(open(p))
    pics, url, pages = [], first, 0
    while url is not None and pages < svc["max_pages"]:
        check_time()
        wait = D["http"]["pause_s"] - (time.time() - _LAST[0])
        if wait > 0:
            time.sleep(wait)
        js = json.loads(http_get(url, "photos_" + svc["id"]))
        _LAST[0] = time.time()
        pages += 1
        feats = js.get("features", [])
        for f in feats:
            pr = f.get("properties", {})
            fov = (pr.get("pers:interior_orientation") or {}).get("field_of_view")
            pics.append([pr.get("view:azimuth"), fov, f.get("collection")])
        url = next((l["href"] for l in js.get("links", []) if l.get("rel") == "next"), None) if feats else None
    res = {"query": first, "fetched": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "pages": pages,
           "complete": url is None, "pictures": pics}
    json.dump(res, open(p + ".tmp", "w"))
    os.replace(p + ".tmp", p)
    return res

def counts(lst, bin_deg, pano_min_fov):
    pics = lst["pictures"]
    heads = {int((az % 360) // bin_deg) for az, fov, c in pics if az is not None}
    panos = sum(1 for az, fov, c in pics if fov is not None and fov >= pano_min_fov)
    return {"photos": len(pics), "headings": len(heads), "panoramas": panos, "complete": lst["complete"]}

def step_photos(args):
    state = draw_result()
    half = D["run"]["square_m"] / 2
    svc, pano_min_fov = service()
    limit = getattr(args, "sites", None)
    out, new = {}, 0
    try:
        for s in state["sites"]:
            first, lp = query(svc, s["lat"], s["lon"], half)
            cached = os.path.exists(lp)
            if not cached and limit is not None and new >= limit:
                continue
            key = f"{s['lat']:.6f},{s['lon']:.6f}"
            out[key] = {"service": svc["id"], **counts(listing(svc, first, lp), D["photos"]["heading_bin_deg"], pano_min_fov)}
            if not cached:
                new += 1
                print(f"  photos {key}: {out[key]['photos']} photos, {out[key]['headings']} headings, "
                      f"{out[key]['panoramas']} panoramas", flush=True)
    finally:
        p = cpath("photos.json")
        json.dump(out, open(p + ".tmp", "w"))
        os.replace(p + ".tmp", p)
        print(f"photos: {len(out)} of {len(state['sites'])} sites counted ({svc['id']}), {new} fetched in this run")
