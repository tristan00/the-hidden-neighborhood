import concurrent.futures
import json
import math
import os
from pathlib import Path

import numpy as np

from ml_common import get_json

EXP_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data") / "expanded"
CLIMATE_CACHE = EXP_DIR / "climate_power_cache.json"
ECOLOGY_CACHE = EXP_DIR / "ecology_gbif_cache.json"

MONTHS = ("JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC")
CLIMATE_FEATS = [
    "clim_mean_temp", "clim_min_temp", "clim_max_temp",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
]

ARECACEAE_FAMILY = 7681

WILDLIFE_KEYS = [
    (5218786, "raccoon"),
    (5219243, "red_fox"),
    (2439261, "brown_rat"),
    (5218887, "stone_marten"),
    (2439923, "virginia_opossum"),
    (5219681, "grey_squirrel"),
    (5219380, "striped_skunk"),
    (5219616, "european_hedgehog"),
    (2433875, "eurasian_badger"),
    (2440254, "brushtail_possum"),
    (2440062, "common_ringtail_possum"),
]

GENERA_KEYS = [
    (3189834, "acer", False),
    (2875008, "betula", False),
    (3152811, "platanus", False),
    (2877951, "quercus", False),
    (3040183, "populus", False),
    (3039576, "salix", False),
    (2684241, "pinus", True),
    (7606064, "picea", True),
    (2684876, "abies", True),
    (3020559, "prunus", False),
    (3152041, "tilia", False),
    (3172323, "fraxinus", False),
    (2984510, "ulmus", False),
    (3189801, "aesculus", False),
    (10225588, "cupressus", True),
    (3152823, "liquidambar", False),
    (2888195, "magnolia", False),
    (2952066, "robinia", False),
    (2874875, "fagus", False),
    (2684168, "thuja", True),
    (2683908, "sequoia", True),
    (2875770, "carpinus", False),
    (3012146, "sorbus", False),
    (2959442, "gleditsia", False),
    (3013395, "crataegus", False),
    (3001068, "malus", False),
    (2986532, "pyrus", False),
    (2875967, "corylus", False),
    (2687884, "ginkgo", False),
    (2984479, "celtis", False),
    (2876099, "alnus", False),
    (3054350, "juglans", False),
    (3190652, "ailanthus", False),
    (2984588, "ficus", True),
    (7493935, "eucalyptus", True),
    (3082226, "cornus", False),
    (2955919, "cercis", False),
    (2984531, "zelkova", False),
    (3172244, "olea", True),
    (2970763, "prosopis", False),
    (2964820, "parkinsonia", False),
    (2732076, "phoenix", True),
    (2686156, "larix", False),
    (2684902, "taxus", True),
    (10792217, "ilex", True),
]


def _r1(v):
    return round(float(v) * 10.0) / 10.0


def _grid_key(lat, lon):
    la = round(float(lat) * 2.0) / 2.0
    lo = round(float(lon) * 2.0) / 2.0
    return f"{la:.2f},{lo:.2f}"


def parse_power_param(param):
    def val(series, key):
        v = (param.get(series) or {}).get(key)
        if v is None:
            return None
        try:
            f = float(v)
        except (TypeError, ValueError):
            return None
        return f if (math.isfinite(f) and f > -900.0) else None

    mean_t = val("T2M", "ANN")
    precip_day = val("PRECTOTCORR", "ANN")
    if mean_t is None or precip_day is None:
        return None
    precip_yr = max(0.0, precip_day * 365.25)
    hum = val("RH2M", "ANN")
    hum = 55.0 if hum is None else max(0.0, min(100.0, hum))
    mins = [v for m in MONTHS if (v := val("T2M_MIN", m)) is not None]
    maxs = [v for m in MONTHS if (v := val("T2M_MAX", m)) is not None]
    min_t = min(mins) if mins else mean_t - 10.0
    max_t = max(maxs) if maxs else mean_t + 10.0
    frost = sum(1 for t in mins if t < 0.0)
    arid = precip_yr < 15.0 * max(10.0, mean_t + 10.0)
    return {
        "mean_temp_c": _r1(mean_t),
        "min_temp_c": _r1(min_t),
        "max_temp_c": _r1(max_t),
        "precip_mm_yr": round(precip_yr),
        "humidity_pct": _r1(hum),
        "frost_months": int(frost),
        "arid": bool(arid),
    }


def _fetch_point_power(lat, lon, tries=3):
    url = (
        "https://power.larc.nasa.gov/api/temporal/climatology/point"
        f"?parameters=T2M,T2M_MIN,T2M_MAX,PRECTOTCORR,RH2M&community=RE&longitude={lon:.4f}&latitude={lat:.4f}&format=JSON"
    )
    j = get_json(url, tries=tries, timeout=30)
    if j is None:
        return None
    return parse_power_param((j.get("properties") or {}).get("parameter") or {})


def _fetch_regional_box(la0, la1, lo0, lo1):
    params = ("T2M", "T2M_MIN", "T2M_MAX", "PRECTOTCORR", "RH2M")
    merged = {}
    for p in params:
        url = (
            "https://power.larc.nasa.gov/api/temporal/climatology/regional"
            f"?parameters={p}&community=RE&latitude-min={la0}&latitude-max={la1}"
            f"&longitude-min={lo0}&longitude-max={lo1}&format=JSON"
        )
        j = get_json(url, tries=3, timeout=45, delay=0.6)
        if j is None:
            return {}
        for feat in j.get("features") or []:
            coords = (feat.get("geometry") or {}).get("coordinates") or []
            if len(coords) < 2:
                continue
            k = _grid_key(coords[1], coords[0])
            merged.setdefault(k, {})[p] = ((feat.get("properties") or {}).get("parameter") or {}).get(p) or {}
    out = {}
    for k, param in merged.items():
        rec = parse_power_param(param)
        if rec is not None:
            out[k] = rec
    return out


class ClimateStore:
    def __init__(self, path=CLIMATE_CACHE):
        self.path = Path(path)
        self.data = json.loads(self.path.read_text(encoding="utf-8")) if self.path.exists() else {}
        self._coords = None
        self._keys = None

    def save(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text(json.dumps(self.data, separators=(",", ":")), encoding="utf-8")
        self._coords = None
        self._keys = None

    def _build_index(self):
        if self._coords is not None:
            return
        keys = list(self.data.keys())
        if not keys:
            self._keys = []
            self._coords = np.zeros((0, 2), float)
            return
        pts = []
        for k in keys:
            a, b = k.split(",")
            pts.append((float(a), float(b)))
        self._keys = keys
        self._coords = np.array(pts, float)

    def ensure_boxes(self, boxes, workers=4):
        todo = []
        for la0, la1, lo0, lo1 in boxes:
            la_m, lo_m = 0.5 * (la0 + la1), 0.5 * (lo0 + lo1)
            if _grid_key(la_m, lo_m) not in self.data:
                todo.append((la0, la1, lo0, lo1))
        if not todo:
            return 0
        added = 0
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as ex:
            futs = [ex.submit(_fetch_regional_box, *b) for b in todo]
            for f in concurrent.futures.as_completed(futs):
                res = f.result()
                self.data.update(res)
                added += len(res)
        self.save()
        return added

    def ensure_points(self, coords, workers=6, max_deg_dist=0.55):
        self._build_index()
        missing = {}
        for lat, lon in coords:
            if lat is None or lon is None or not (math.isfinite(lat) and math.isfinite(lon)):
                continue
            k = _grid_key(lat, lon)
            if k in self.data:
                continue
            if len(self._coords) > 0:
                d2 = (self._coords[:, 0] - lat) ** 2 + (self._coords[:, 1] - lon) ** 2
                if float(d2.min()) <= max_deg_dist ** 2:
                    continue
            missing[k] = (round(float(lat) * 2.0) / 2.0, round(float(lon) * 2.0) / 2.0)
        if not missing:
            return 0
        added = 0
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as ex:
            futs = {ex.submit(_fetch_point_power, la, lo): k for k, (la, lo) in missing.items()}
            for f in concurrent.futures.as_completed(futs):
                k = futs[f]
                rec = f.result()
                if rec is not None:
                    self.data[k] = rec
                    added += 1
        if added:
            self.save()
        return added

    def get(self, lat, lon):
        if lat is None or lon is None or not (math.isfinite(lat) and math.isfinite(lon)):
            return None
        k = _grid_key(lat, lon)
        rec = self.data.get(k)
        if rec is not None:
            return rec
        self._build_index()
        if len(self._coords) == 0:
            return None
        d2 = (self._coords[:, 0] - lat) ** 2 + (self._coords[:, 1] - lon) ** 2
        idx = int(np.argmin(d2))
        if float(d2[idx]) <= 1.25 ** 2:
            return self.data[self._keys[idx]]
        return None

    def vec(self, lat, lon):
        rec = self.get(lat, lon)
        if rec is None:
            return [math.nan] * len(CLIMATE_FEATS)
        return [
            float(rec["mean_temp_c"]),
            float(rec["min_temp_c"]),
            float(rec["max_temp_c"]),
            float(rec["precip_mm_yr"]),
            float(rec["humidity_pct"]),
            float(rec["frost_months"]),
            1.0 if rec["arid"] else 0.0,
        ]


def fetch_gbif_ecology(lat, lon, tries=3):
    dlat_w = 0.25
    dlon_w = min(1.0, 0.25 / max(0.25, abs(math.cos(math.radians(lat)))))
    w_url = (
        "https://api.gbif.org/v1/occurrence/search"
        f"?decimalLatitude={max(-85.0, lat - dlat_w):.4f},{min(85.0, lat + dlat_w):.4f}"
        f"&decimalLongitude={max(-180.0, lon - dlon_w):.4f},{min(180.0, lon + dlon_w):.4f}"
        "&classKey=359&limit=0&facet=speciesKey&facetLimit=150"
    )
    dlat_p = 0.15
    dlon_p = min(0.6, 0.15 / max(0.25, abs(math.cos(math.radians(lat)))))
    p_url = (
        "https://api.gbif.org/v1/occurrence/search"
        f"?decimalLatitude={max(-85.0, lat - dlat_p):.4f},{min(85.0, lat + dlat_p):.4f}"
        f"&decimalLongitude={max(-180.0, lon - dlon_p):.4f},{min(180.0, lon + dlon_p):.4f}"
        "&kingdomKey=6&limit=0&facet=familyKey&facet=genusKey&facetLimit=150"
    )

    wv = get_json(w_url, tries=tries, timeout=25)
    pv = get_json(p_url, tries=tries, timeout=25)
    if wv is None or pv is None:
        return None

    def facets(v, field):
        out = {}
        for f in v.get("facets") or []:
            if f.get("field") == field:
                for c in f.get("counts") or []:
                    try:
                        out[int(c["name"])] = int(c["count"])
                    except Exception:
                        pass
        return out

    sp = facets(wv, "SPECIES_KEY")
    fam = facets(pv, "FAMILY_KEY")
    gen = facets(pv, "GENUS_KEY")
    mammals_total = int(wv.get("count") or 0)
    plants_total = int(pv.get("count") or 0)
    wildlife = {name: int(sp.get(k, 0)) for k, name in WILDLIFE_KEYS if sp.get(k, 0) > 0}
    palm_obs = int(fam.get(ARECACEAE_FAMILY, 0))
    total_trees = 0
    evergreen_obs = 0
    genera = {}
    for gk, gname, is_eg in GENERA_KEYS:
        cnt = int(gen.get(gk, 0))
        if cnt > 0:
            total_trees += cnt
            if is_eg:
                evergreen_obs += cnt
            genera[gname] = cnt
    evergreen_share = round(max(0.0, min(1.0, evergreen_obs / total_trees)), 3) if total_trees >= 10 else None
    palm_share = round(max(0.0, min(0.65, (palm_obs / (total_trees + palm_obs)) * 1.8)), 3) if (palm_obs >= 5 and total_trees + palm_obs > 0) else 0.0
    return {
        "lat": round(float(lat), 4),
        "lon": round(float(lon), 4),
        "mammals_total": mammals_total,
        "plants_total": plants_total,
        "total_trees": total_trees,
        "palm_obs": palm_obs,
        "palm_share": palm_share,
        "evergreen_share": evergreen_share,
        "wildlife": wildlife,
        "genera": genera,
    }


def populate_base_climate():
    store = ClimateStore()
    us_boxes = [
        (la, min(la + 8, 50), lo, min(lo + 10, -66))
        for la in range(24, 50, 8)
        for lo in range(-125, -66, 10)
    ]
    eu_boxes = [
        (la, min(la + 8, 62), lo, min(lo + 10, 26))
        for la in range(36, 62, 8)
        for lo in range(-10, 26, 10)
    ]
    n_box = store.ensure_boxes(us_boxes + eu_boxes, workers=6)
    print(f"climate boxes fetched +{n_box} cells, total={len(store.data)}", flush=True)
    return store


if __name__ == "__main__":
    populate_base_climate()
