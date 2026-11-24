"""Where do the lot model's sources exist? Measured at population-weighted sample points in the US, Canada,
Australia and Western Europe.

  python tools/lots/coverage.py sample --n 300     points, Overture/OSM building counts, US NAIP and 3DEP checks
  python tools/lots/coverage.py table               shares per source and combination (needs coverage_units.csv)

Points: a town of 15,000+ people (GeoNames cities15000) picked with probability by population, then a random spot
within a radius that grows with the town, kept if a 400 m square there holds at least 15 Overture buildings (so it
is built up). Measured per point: Overture buildings and how many of them come from OSM (OSM completeness); in the
US, the newest NAIP year (Planetary Computer) and whether a 3DEP lidar project covers it (USGS EPT index). Photo,
elevation and parcels elsewhere come from coverage_units.csv: one row per country or state/province with the share
of its people each source covers.
"""

import argparse
import csv
import io
import json
import math
import sys
import threading
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, get  # noqa: E402

OUT = DATA / "coverage"
WEU = ["GB", "IE", "FR", "BE", "NL", "LU", "DE", "AT", "CH", "ES", "PT", "IT", "DK", "SE", "NO", "FI"]
REGIONS = {"us": ["US"], "ca": ["CA"], "au": ["AU"], "weu": WEU}
HALF = 200  # metres


def cities():
    z = zipfile.ZipFile(io.BytesIO(get("https://download.geonames.org/export/dump/cities15000.zip", timeout=120)))
    rows = []
    for line in z.read("cities15000.txt").decode("utf-8").splitlines():
        f = line.split("\t")
        if f[7] == "PPLX":  # a section of a city, whose people the city already counts
            continue
        rows.append(dict(name=f[1], lat=float(f[4]), lon=float(f[5]), cc=f[8], admin1=f[10], pop=int(f[14] or 0)))
    return rows


def bbox(lat, lon, half=HALF):
    dy = half / 111_320
    dx = half / (111_320 * math.cos(math.radians(lat)))
    return lat - dy, lon - dx, lat + dy, lon + dx


_ov = {}
_ov_lock = threading.Lock()


def overture_counts(lat, lon):
    import duckdb

    with _ov_lock:
        if "files" not in _ov:
            rel = json.loads(get("https://stac.overturemaps.org/catalog.json"))["latest"]
            d = duckdb.connect()
            d.sql("INSTALL httpfs; LOAD httpfs; SET s3_region='us-west-2'; SET enable_http_metadata_cache=true;")
            _ov["files"] = d.sql(f"SELECT collection, bbox, assets.aws.alternate.s3.href FROM read_parquet('https://stac.overturemaps.org/{rel}/collections.parquet')").fetchall()
            _ov["db"] = d
            _ov["rel"] = rel
    s, w, n, e = bbox(lat, lon)
    files = [h for c, b, h in _ov["files"] if c == "building" and b["xmin"] <= e and b["xmax"] >= w and b["ymin"] <= n and b["ymax"] >= s]
    if not files:
        return 0, 0
    cur = _ov["db"].cursor()
    tot, osm = cur.execute(
        f"SELECT count(*), count(*) FILTER (WHERE sources[1].dataset = 'OpenStreetMap') FROM read_parquet({files!r}) "
        f"WHERE bbox.xmin < {e} AND bbox.xmax > {w} AND bbox.ymin < {n} AND bbox.ymax > {s}").fetchone()
    return int(tot), int(osm)


def naip_year(lat, lon):
    s, w, n, e = bbox(lat, lon, 50)
    j = json.loads(get("https://planetarycomputer.microsoft.com/api/stac/v1/search",
                       {"collections": "naip", "bbox": f"{w:.6},{s:.6},{e:.6},{n:.6}", "limit": 50}))
    yrs = [int(f["properties"]["datetime"][:4]) for f in j.get("features", [])]
    return max(yrs) if yrs else 0


_lidar = {}
_lidar_lock = threading.Lock()


def lidar_3dep(lat, lon):
    from shapely.geometry import Point, shape
    from shapely.strtree import STRtree

    with _lidar_lock:
        if "tree" not in _lidar:
            g = json.loads(get("https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson", timeout=300))
            polys = [shape(f["geometry"]) for f in g["features"]]
            _lidar["polys"], _lidar["tree"] = polys, STRtree(polys)
    p = Point(lon, lat)
    return int(any(_lidar["polys"][i].contains(p) for i in _lidar["tree"].query(p)))


def sample(n, seed=0):
    OUT.mkdir(parents=True, exist_ok=True)
    rng = np.random.default_rng(seed)
    allc = cities()
    jobs = []
    for reg, ccs in REGIONS.items():
        cs = [c for c in allc if c["cc"] in ccs and c["pop"] > 0]
        p = np.array([c["pop"] for c in cs], float)
        for k, i in enumerate(rng.choice(len(cs), n, p=p / p.sum())):
            jobs.append((reg, k, cs[i], int(rng.integers(1 << 30))))

    def one(job):
        reg, k, c, sd = job
        r = np.random.default_rng(sd)
        R = min(12.0, max(1.0, math.sqrt(c["pop"]) / 150)) * 1000
        for _ in range(8):
            a, d = r.uniform(0, 2 * math.pi), R * math.sqrt(r.uniform())
            lat = c["lat"] + d * math.sin(a) / 111_320
            lon = c["lon"] + d * math.cos(a) / (111_320 * math.cos(math.radians(c["lat"])))
            tot, osm = overture_counts(lat, lon)
            if tot >= 15:
                break
        row = dict(region=reg, k=k, city=c["name"], cc=c["cc"], admin1=c["admin1"], city_pop=c["pop"],
                   lat=round(lat, 5), lon=round(lon, 5), buildings=tot, osm=osm, naip=-1, lidar3dep=-1)
        if reg == "us":
            row["naip"] = naip_year(lat, lon)
            row["lidar3dep"] = lidar_3dep(lat, lon)
        return row

    overture_counts(0, 0)
    if any(j[0] == "us" for j in jobs):
        lidar_3dep(40, -100)
    rows = []
    with ThreadPoolExecutor(12) as ex:
        for i, row in enumerate(ex.map(one, jobs)):
            rows.append(row)
            if i % 100 == 0:
                print(i, row, flush=True)
    with open(OUT / "points.csv", "w", newline="", encoding="utf-8") as f:
        w = csv.DictWriter(f, rows[0].keys())
        w.writeheader()
        w.writerows(rows)
    print("wrote", OUT / "points.csv", len(rows))


SOURCES = ["photo", "footprints", "osm", "elevation"]


def table(osm_min=0.8):
    """Share of sampled people (points) each source and each combination of sources covers, per region. Unit rows in
    coverage_units.csv give the share of a unit's people covered (0-1); `admin1` "*" covers the whole country. In the
    US, photo and elevation are the point's own NAIP and 3DEP checks."""
    pts = list(csv.DictReader(open(OUT / "points.csv", encoding="utf-8")))
    units = {}
    for u in csv.DictReader(open(Path(__file__).parent / "coverage_units.csv", encoding="utf-8")):
        units[(u["cc"], u["admin1"])] = {k: float(u[k]) for k in ("photo", "elevation", "parcels")}
    missing = set()
    out = {}
    for reg in REGIONS:
        P = []
        for p in pts:
            if p["region"] != reg:
                continue
            u = units.get((p["cc"], p["admin1"])) or units.get((p["cc"], "*"))
            if u is None:
                missing.add((p["cc"], p["admin1"]))
                u = {"photo": 0.0, "elevation": 0.0, "parcels": 0.0}
            b, o = int(p["buildings"]), int(p["osm"])
            q = {"footprints": 1.0 if b >= 15 else 0.0, "osm": 1.0 if b >= 15 and o >= osm_min * b else 0.0, **u}
            if reg == "us":
                q["photo"] = 1.0 if int(p["naip"]) >= 2020 else 0.0
                q["elevation"] = float(p["lidar3dep"])
            P.append(q)
        n = len(P)
        r = {"points": n}
        for k in SOURCES + ["parcels"]:
            r[k] = sum(q[k] for q in P) / n
        # Every combination of the four sources (independent within a unit, so partial shares multiply).
        combos = {}
        for mask in range(16):
            have = [SOURCES[i] for i in range(4) if mask >> i & 1]
            pr = sum(math.prod(q[k] if k in have else 1 - q[k] for k in SOURCES) for q in P) / n
            combos[" + ".join(have) or "none"] = pr
        r["exact"] = combos
        r["at_least"] = {k: sum(v for c, v in combos.items() if all(x in c.split(" + ") for x in k.split(" + "))) for k in
                         ["photo + footprints", "photo + elevation", "photo + footprints + elevation", "photo + footprints + osm",
                          "photo + footprints + osm + elevation", "footprints + osm"]}
        r["no_parcels"] = {k: sum(q[k] * (1 - q["parcels"]) for q in P) / n for k in SOURCES}
        r["no_parcels"]["people"] = sum(1 - q["parcels"] for q in P) / n
        out[reg] = r
    if missing:
        print("no unit row for:", sorted(missing))
    return out


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["sample", "table"])
    ap.add_argument("--n", type=int, default=300)
    a = ap.parse_args()
    if a.step == "sample":
        sample(a.n)
    else:
        print(json.dumps(table(), indent=1))
