"""Full-density lidar point clouds per place, in local metres, with height above ground.

The 0.5-1 m surface models in inputs.py keep one height per cell, which misses thin things (board fences, railings,
carport posts) and blurs roof planes. The raw clouds have 4-25 points per m2 and every return.

  needham_us        USGS 3DEP via EPT (all nodes overlapping the place)
  houten_nl         AHN5 subtiles (1 x 1.25 km, GeoTiles mirror of Het Waterschapshuis)
  uster_ch          swissSURFACE3D 2024 (COPC, 1 km tiles, STAC)
  hiltrup_de        NRW 3D-Messdaten (1 km LAZ tiles)
  tournefeuille_fr  IGN LiDAR HD (COPC, 1 km tiles, block IQ)

Stored in places/<id>/ as memory-mappable arrays sorted by 10 m cell (row-major from the south-west, 200 x 200):
  cloud_xy.npy  float32 (N, 2) local metres, with the nDSM's alignment shift applied (onto the footprints)
  cloud_h.npy   int16 height above the place's DTM in cm
  cloud_c.npy   uint8 ASPRS class as delivered (AHN puts vegetation in 1, unclassified)
  cloud_r.npy   uint8 return number | number of returns << 4
  cloud_off.npy int64 (40001,) start of each cell
Ground points (class 2) are thinned to one in four: the DTM already holds the ground.

python tools/property/clouds.py [--place ID]
"""

import argparse
import io
import os
import json
import re
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import requests

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, RES, SIZE, places  # noqa: E402

CELL = 10.0
NC = int(SIZE / CELL)
UA = {"User-Agent": "urban-life-property/0.1 (research prototype)"}
LAZ = DATA / "cache" / "laz"


def _download(url, path):
    if path.exists() and path.stat().st_size > 0:
        return path
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(f".{os.getpid()}.part")  # one per process: two runs may fetch the same tile
    for i in range(4):
        try:
            with requests.get(url, headers=UA, stream=True, timeout=(20, 600)) as r:
                r.raise_for_status()
                with open(tmp, "wb") as f:
                    for b in r.iter_content(1 << 22):
                        f.write(b)
            tmp.replace(path)
            return path
        except Exception as e:  # noqa: BLE001
            print("   retry", url, e, flush=True)
    raise RuntimeError(f"download failed: {url}")


def _bbox_in(p, epsg, pad=30):
    from pyproj import Transformer

    t = Transformer.from_crs(4326, epsg, always_xy=True)
    s, w, n, e = p.bbox(-pad, -pad, SIZE + pad, SIZE + pad)
    xs, ys = t.transform([w, e, w, e], [s, s, n, n])
    return min(xs), min(ys), max(xs), max(ys)


def _tiles(p):
    """(url, local file, epsg, clip box in the tile CRS or None)."""
    d = LAZ / p.id
    if p.kind == "uster_ch":
        w, s, e, n = _bbox_in(p, 4326)
        j = requests.get("https://data.geo.admin.ch/api/stac/v0.9/collections/ch.swisstopo.swisssurface3d/items",
                         params={"bbox": f"{w},{s},{e},{n}", "limit": 100}, headers=UA, timeout=60).json()
        best = {}
        for f in j["features"]:
            yr, tile = re.match(r"swisssurface3d_(\d{4})_(\S+)", f["id"]).groups()
            if tile not in best or yr > best[tile][0]:
                best[tile] = (yr, next(a["href"] for a in f["assets"].values()))
        return [(u, d / u.rsplit("/", 1)[1], 2056, None) for _, u in best.values()]
    if p.kind == "hiltrup_de":
        x0, y0, x1, y1 = _bbox_in(p, 25832)
        html = requests.get("https://www.opengeodata.nrw.de/produkte/geobasis/hm/3dm_l_las/3dm_l_las/", headers=UA, timeout=120).text
        out = []
        for name in sorted(set(re.findall(r'name="(3dm_32_(\d+)_(\d+)_1_nw[^"]*\.laz)"', html))):
            fn, kx, ky = name[0], int(name[1]), int(name[2])
            if kx * 1000 < x1 and (kx + 1) * 1000 > x0 and ky * 1000 < y1 and (ky + 1) * 1000 > y0:
                out.append((f"https://www.opengeodata.nrw.de/produkte/geobasis/hm/3dm_l_las/3dm_l_las/{fn}", d / fn, 25832, None))
        return out
    if p.kind == "tournefeuille_fr":
        x0, y0, x1, y1 = _bbox_in(p, 2154)
        base = "https://data.geopf.fr/telechargement/download/LiDARHD-NUALID/" + _ign_block(p, x0, y1)
        out = []
        for kx in range(int(x0 // 1000), int(x1 // 1000) + 1):
            for ky in range(int(y0 // 1000) + 1, int(y1 // 1000) + 2):  # names give the north-west corner
                fn = f"LHD_FXX_{kx:04d}_{ky:04d}_PTS_LAMB93_IGN69.copc.laz"
                out.append((f"{base}/{fn}", d / fn, 2154, None))
        return out
    if p.kind == "houten_nl":
        # AHN sheets are 5 x 6.25 km, cut into 5 x 5 subtiles of 1 x 1.25 km numbered row by row from the north-west;
        # a sheet's first subtile's header gives its corner (with a 20 m buffer).
        x0, y0, x1, y1 = _bbox_in(p, 28992)
        cands = [f"{s}{l}{h}{k}" for s in (31, 32, 38, 39) for l in "ABCDEFGH" for h in "NZ" for k in "12"]

        def corner(n):
            t = requests.get(f"https://geotiles.citg.tudelft.nl/AHN5_T/{n}_01.txt", headers=UA, timeout=60).text
            m = re.search(r"min x y z:\s+([\d.]+)\s+([\d.]+)", t)
            return n, (float(m[1]) + 20, float(m[2]) + 20 + 1250) if m else None

        out = []
        with ThreadPoolExecutor(16) as ex:
            for n, c in ex.map(corner, cands):
                if c is None or c[0] > x1 or c[0] + 5000 < x0 or c[1] < y0 or c[1] - 6250 > y1:
                    continue
                for k in range(25):
                    r, q = divmod(k, 5)
                    core = (c[0] + q * 1000, c[1] - (r + 1) * 1250, c[0] + (q + 1) * 1000, c[1] - r * 1250)
                    if core[0] < x1 and core[2] > x0 and core[1] < y1 and core[3] > y0:
                        t = f"{n}_{k + 1:02d}"
                        out.append((f"https://geotiles.citg.tudelft.nl/AHN5_T/{t}.LAZ", d / f"{t}.LAZ", 28992, core))
        return out
    raise ValueError(p.id)


def _ign_block(p, x0, y1):
    """The LiDAR HD delivery block that holds the place's north-west tile: blocks whose outline contains the place,
    newest first, checked by asking for that tile (blocks overlap; a tile is in one of them)."""
    from shapely.geometry import Point, Polygon

    pt, found = Point(p.lon, p.lat), []
    for page in range(1, 40):
        x = requests.get("https://data.geopf.fr/telechargement/resource/LiDARHD-NUALID", params={"page": page}, headers=UA, timeout=60).text
        entries = re.findall(r"<entry>(.*?)</entry>", x, re.S)
        if not entries:
            break
        for e in entries:
            t = re.search(r"<title>(.*?)</title>", e).group(1)
            m = re.search(r"<georss:polygon>(.*?)</georss:polygon>", e)
            if m:
                v = list(map(float, m.group(1).split()))
                if Polygon([(v[i], v[i + 1]) for i in range(0, len(v), 2)]).buffer(0).contains(pt):
                    found.append(t)
    fn = f"LHD_FXX_{int(x0 // 1000):04d}_{int(y1 // 1000) + 1:04d}_PTS_LAMB93_IGN69.copc.laz"
    for t in sorted(found, key=lambda t: t[-10:], reverse=True):
        r = requests.head(f"https://data.geopf.fr/telechargement/download/LiDARHD-NUALID/{t}/{fn}", headers=UA, timeout=60)
        if r.status_code == 200:
            return t
    raise RuntimeError(f"no LiDAR HD block holds {fn}: {found}")


def _ept_nodes(p):
    """3DEP EPT node files overlapping the place (as fetch._ept), downloaded to the cache."""
    from shapely.geometry import Point, shape

    from common import get

    idx = json.loads(get("https://raw.githubusercontent.com/hobu/usgs-lidar/master/boundaries/resources.geojson", timeout=300))
    pt = Point(p.lon, p.lat)
    res = sorted([f["properties"] for f in idx["features"] if shape(f["geometry"]).contains(pt)], key=lambda r: r["name"][-4:])[-1]
    base = res["url"].rsplit("/", 1)[0]
    ept = json.loads(get(res["url"]))
    B = _bbox_in(p, 3857)
    root = ept["bounds"]

    def hits(key):
        dd, x, y, _ = map(int, key.split("-"))
        k = 2 ** dd
        sx, sy = (root[3] - root[0]) / k, (root[4] - root[1]) / k
        a = (root[0] + x * sx, root[1] + y * sy, root[0] + (x + 1) * sx, root[1] + (y + 1) * sy)
        return a[0] < B[2] and a[2] > B[0] and a[1] < B[3] and a[3] > B[1]

    hier = {}

    def load_h(key):
        for k2, v in json.loads(get(f"{base}/ept-hierarchy/{key}.json")).items():
            if hits(k2):
                if v == -1:
                    load_h(k2)
                else:
                    hier[k2] = v

    load_h("0-0-0-0")
    d = LAZ / p.id
    return [(f"{base}/ept-data/{k}.laz", d / f"{k}.laz", 3857, None) for k, v in hier.items() if v > 0]


def build(p):
    import laspy
    from pyproj import Transformer

    tiles = _ept_nodes(p) if p.kind == "needham_us" else _tiles(p)
    print(p.id, len(tiles), "tiles", flush=True)
    with ThreadPoolExecutor(4) as ex:
        list(ex.map(lambda t: _download(t[0], t[1]), tiles))
    meta = json.load(open(p.dir / "in_meta.json"))
    sdx, sdy = meta.get("shift_ndsm_m", [0, 0])
    dtm = np.load(p.dir / "dtm.npy", mmap_mode="r")
    rng = np.random.default_rng(0)
    parts = []
    tr = {}
    for url, f, epsg, core in tiles:
        if epsg not in tr:
            tr[epsg] = Transformer.from_crs(epsg, 4326, always_xy=True)
        with laspy.open(f) as fh:
            for ch in fh.chunk_iterator(5_000_000):
                x, y, z = np.asarray(ch.x), np.asarray(ch.y), np.asarray(ch.z)
                cls = np.asarray(ch.classification, np.uint8)
                keep = (cls != 7) & (cls != 18)  # noise
                if core is not None:
                    keep &= (x >= core[0]) & (x < core[2]) & (y >= core[1]) & (y < core[3])
                g = cls == 2
                keep &= ~g | (rng.random(len(cls)) < 0.25)
                if not keep.any():
                    continue
                x, y, z, cls = x[keep], y[keep], z[keep], cls[keep]
                rn = np.asarray(ch.return_number, np.uint8)[keep]
                nr = np.asarray(ch.number_of_returns, np.uint8)[keep]
                lon, lat = tr[epsg].transform(x, y)
                lx, ly = p.to_local(np.asarray(lon), np.asarray(lat))
                inside = (lx >= 0) & (lx < SIZE) & (ly >= 0) & (ly < SIZE)
                if not inside.any():
                    continue
                lx, ly, z, cls, rn, nr = lx[inside], ly[inside], z[inside], cls[inside], rn[inside], nr[inside]
                c = np.clip((lx / RES).astype(int), 0, PX - 1)
                r = np.clip(((SIZE - ly) / RES).astype(int), 0, PX - 1)
                h = z - dtm[r, c]
                parts.append((np.stack([lx + sdx, ly + sdy], 1).astype(np.float32),
                              np.clip(np.round(h * 100), -32000, 32000).astype(np.int16), cls,
                              (np.minimum(rn, 15) | (np.minimum(nr, 15) << 4)).astype(np.uint8)))
        print("  ", f.name, sum(len(q[1]) for q in parts), flush=True)
    xy = np.concatenate([q[0] for q in parts])
    h = np.concatenate([q[1] for q in parts])
    c = np.concatenate([q[2] for q in parts])
    rr = np.concatenate([q[3] for q in parts])
    del parts
    cell = np.clip((xy[:, 1] // CELL).astype(np.int32), 0, NC - 1) * NC + np.clip((xy[:, 0] // CELL).astype(np.int32), 0, NC - 1)
    o = np.argsort(cell, kind="stable")
    off = np.searchsorted(cell[o], np.arange(NC * NC + 1)).astype(np.int64)
    for name, a in (("xy", xy), ("h", h), ("c", c), ("r", rr)):
        np.save(p.dir / f"cloud_{name}.npy", a[o])
    np.save(p.dir / "cloud_off.npy", off)
    print(p.id, len(o), "points", f"{len(o) / SIZE ** 2:.1f}/m2", dict(zip(*np.unique(c, return_counts=True))), flush=True)


class Cloud:
    """Windowed access to a place's stored cloud."""

    def __init__(self, p):
        self.xy = np.load(p.dir / "cloud_xy.npy", mmap_mode="r")
        self.h = np.load(p.dir / "cloud_h.npy", mmap_mode="r")
        self.c = np.load(p.dir / "cloud_c.npy", mmap_mode="r")
        self.r = np.load(p.dir / "cloud_r.npy", mmap_mode="r")
        self.off = np.load(p.dir / "cloud_off.npy")

    def window(self, x0, y0, x1, y1):
        """(xy, h metres, class, return number, number of returns) of points in a box."""
        c0, c1 = max(0, int(x0 // CELL)), min(NC - 1, int(x1 // CELL))
        r0, r1 = max(0, int(y0 // CELL)), min(NC - 1, int(y1 // CELL))
        idx = [np.arange(self.off[r * NC + c0], self.off[r * NC + c1 + 1]) for r in range(r0, r1 + 1)]
        i = np.concatenate(idx) if idx else np.zeros(0, int)
        xy = np.asarray(self.xy[i])
        k = (xy[:, 0] >= x0) & (xy[:, 0] < x1) & (xy[:, 1] >= y0) & (xy[:, 1] < y1)
        i = i[k]
        r = np.asarray(self.r[i])
        return xy[k], np.asarray(self.h[i], np.float32) / 100, np.asarray(self.c[i]), r & 15, r >> 4


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        if (p.dir / "cloud_off.npy").exists():
            print(p.id, "done")
            continue
        build(p)
