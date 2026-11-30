import io
import json
import math
import pickle
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

import cv2
import numpy as np
from PIL import Image
from shapely.geometry import Polygon, shape
from shapely.ops import transform

sys.path.insert(0, str(Path(__file__).parents[1] / "lots"))
import fetch as lots_fetch
import guard
from common import DATA, KY, get

ROOT = DATA.parent / "yard"
RES, SIZE = 0.2, 1000
N = int(SIZE / RES)
Z = 19
CAPE = "https://gis-services.capecodcommission.org/arcgis/rest/services/Planimetrics/Planimetrics2025/MapServer/"
FX = "https://services1.arcgis.com/ioennV6PpG5Xodq0/arcgis/rest/services/"
CT = "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Impervious_Surface_Land_Connecticut_2023/FeatureServer/1"
MASS_LOTS = "https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0"
CT_LOTS = "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0"
VA_LOTS = "https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VA_Base_Layers/VA_Parcels/FeatureServer/0"
LAYERS = {
    "cape": {"line": (CAPE + "8", "AMENTYPE"), "poly": (CAPE + "9", "AMENTYPE"), "land": (CAPE + "2", "SURFTYPE"), "veg": (CAPE + "20", "VegetationType"), "bld": (CAPE + "15", "OBJECTID"),
             "street": (CAPE + "11", "SURFUSE,SURFTYPE", "SURFUSE<>'Street'"), "road": (CAPE + "11", "SURFUSE", "SURFUSE='Street'"), "walk": (CAPE + "7", "SURFTYPE"), "water": (CAPE + "21", "WTRTYPE"), "tree": (CAPE + "13", "OBJECTID"), "pole": (CAPE + "5", "POLEUSE"),
             "space": (CAPE + "3", "OBJECTID"), "paint": (CAPE + "4", "MARKTYPE"), "item": (CAPE + "10", "FURNTYPE"), "edge": (CAPE + "12", "SURFUSE"), "site": (CAPE + "16", "FCODE"), "box": (CAPE + "17", "FEATURECODE"),
             "inlet": (CAPE + "24", "OBJECTID"), "manhole": (CAPE + "25", "OBJECTID"), "culvert": (CAPE + "23", "OBJECTID"), "drain": (CAPE + "26", "OBJECTID"), "hydrant": (CAPE + "27", "OBJECTID"),
             "stream": (CAPE + "22", "WTRTYPE"), "trail": (CAPE + "14", "SURFTYPE"), "coast": (CAPE + "1", "CoastalStructureType"), "record": (MASS_LOTS, "STYLE,STORIES,YEAR_BUILT,USE_CODE")},
    "fairfax": {"imp": (FX + "2023_Countywide_Impervious/FeatureServer/0", "IMPERVIOUS_TYPE,IMPERVIOUS_SUBTYPE"), "bld": (FX + "Buildings/FeatureServer/0", "TYPE,TOP_ELEV,GROUND_ELEV"),
                "record": ((VA_LOTS, "PTM_ID"), (FX + "Tax_Administration_Real_Estate_Dwelling_Data/FeatureServer/0/query", "PARID", "EXTWALL_DESC,USER13_DESC,USER7_DESC,STYLE_DESC,YRBLT"))},
    "ct": {"cover": (CT, "CateTitle"), "record": ((CT_LOTS, "CAMA_Link"), ("https://data.ct.gov/resource/ibe8-9i3q.json", "link", "roof_structure_description,roof_cover_description,ext_wall1_description,style_desc,stories,ayb"))},
    "easton": {"record": (MASS_LOTS, "STYLE,STORIES,YEAR_BUILT,USE_CODE"), "line": ("https://services2.arcgis.com/G6TP4SnXQoFs2r0T/arcgis/rest/services/Planimetry_2017/FeatureServer/6", "Type")},
    "osm": {},
    "king": {"cover": ("https://services.arcgis.com/Ej0PsM5Aw677QF1W/arcgis/rest/services/2023_Land_Cover_Feature_Service/FeatureServer/0", "Category")},
}
for _layers in LAYERS.values():
    _layers["osm"] = ("osm", "building")
ARC = {"fairfax": "https://www.fairfaxcounty.gov/gisimagery/rest/services/AerialPhotography/2024AerialPhotography3inch/ImageServer",
       "ct": "https://cteco.uconn.edu/ctraster/rest/services/images/Ortho_2023/ImageServer",
       "virginia": "https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VBMP_Imagery/MostRecentImagery_WGS/MapServer"}
MASS = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025"
TILES = {"mass": (MASS + "/MapServer", MASS + "_CIR/MapServer"),
         "king": ("https://gismaps.kingcounty.gov/arcgis/rest/services/BaseMaps/KingCo_Aerial_2023/MapServer", None)}


@dataclass
class Site:
    id: str
    lat: float
    lon: float
    split: str
    labels: str
    photo: str
    size: int = SIZE
    parcels: str = "-"
    elev: str = "hag"
    old: bool = False

    @property
    def px(self):
        return N

    @property
    def dir(self):
        d = ROOT / self.id
        d.mkdir(parents=True, exist_ok=True)
        return d

    @property
    def kx(self):
        return KY * math.cos(math.radians(self.lat))

    def ll(self, x, y):
        return self.lat + (y - SIZE / 2) / KY, self.lon + (x - SIZE / 2) / self.kx

    def to_local(self, lon, lat, z=None):
        return (lon - self.lon) * self.kx + SIZE / 2, (lat - self.lat) * KY + SIZE / 2

    def bbox(self, x0=0, y0=0, x1=SIZE, y1=SIZE):
        s, w = self.ll(x0, y0)
        n, e = self.ll(x1, y1)
        return s, w, n, e

    def chunks(self, k=250):
        for r in range(SIZE // k):
            for c in range(SIZE // k):
                y1 = SIZE - r * k
                yield c, r, self.bbox(c * k, y1 - k, (c + 1) * k, y1)


def sites(split=None, only=None):
    rows = [l.split() for l in (Path(__file__).parent / "sites.txt").read_text().split("\n") if l.strip()]
    out = [Site(r[0], float(r[1]), float(r[2]), *r[3:]) for r in rows]
    return [s for s in out if (split is None or s.split in split.split(",")) and (only is None or s.id in only.split(","))]


def is_image(b):
    Image.open(io.BytesIO(b)).verify()


def arc_photo(s):
    url, k = ARC[s.photo], N // 4
    out = np.zeros((N, N, 4), np.uint8)
    for c, r, (so, w, no, e) in s.chunks():
        q = {"bbox": f"{w:.8f},{so:.8f},{e:.8f},{no:.8f}", "bboxSR": 4326, "imageSR": 4326, "size": f"{k},{k}", "format": "jpgpng", "f": "image", "adjustAspectRatio": "false"}
        sets = [("0,1,2", (0, 1, 2))] + ([("3,0,1", (3,))] if s.photo == "ct" else [])
        for bands, to in sets:
            b = get(url + ("/export" if url.endswith("MapServer") else "/exportImage"), {**q, "format": "png24" if url.endswith("MapServer") else q["format"], "bandIds": bands}, check=is_image)
            im = np.asarray(Image.open(io.BytesIO(b)).convert("RGB").resize((k, k)))
            for i, t in enumerate(to):
                out[r * k:(r + 1) * k, c * k:(c + 1) * k, t] = im[..., i]
    return out


def merc(lat, lon):
    n = 256 * 2 ** Z
    return (lon + 180) / 360 * n, (1 - math.asinh(math.tan(math.radians(lat))) / math.pi) / 2 * n


def tiles(url, s):
    so, w, no, e = s.bbox()
    (x0, y0), (x1, y1) = merc(no, w), merc(so, e)
    tx, ty = range(int(x0 // 256), int(x1 // 256) + 1), range(int(y0 // 256), int(y1 // 256) + 1)
    m = np.zeros((len(ty) * 256, len(tx) * 256, 3), np.uint8)
    for j, y in enumerate(ty):
        for i, x in enumerate(tx):
            try:
                m[j * 256:(j + 1) * 256, i * 256:(i + 1) * 256] = np.asarray(Image.open(io.BytesIO(get(f"{url}/tile/{Z}/{y}/{x}", check=is_image))).convert("RGB"))
            except RuntimeError:
                pass
    sx, sy = (x1 - x0) / N, (y1 - y0) / N
    M = np.float32([[sx, 0, x0 - tx[0] * 256 + sx / 2 - 0.5], [0, sy, y0 - ty[0] * 256 + sy / 2 - 0.5]])
    return cv2.warpAffine(m, M, (N, N), flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP)


def photo(s):
    f = s.dir / "photo.npy"
    if f.exists():
        return "have"
    if s.photo in ARC:
        x = arc_photo(s)
    else:
        rgb, cir = TILES[s.photo]
        x = np.dstack([tiles(rgb, s), tiles(cir, s)[..., 0] if cir else np.zeros((N, N), np.uint8)])
    np.save(f, x)
    return f"mean {x[..., :3].mean():.0f} nir {x[..., 3].mean():.0f} black {(x[..., :3].sum(2) == 0).mean():.1%}"


def edges(g):
    g = cv2.GaussianBlur(g.astype(np.float32), (0, 0), 1.5)
    return cv2.magnitude(cv2.Sobel(g, cv2.CV_32F, 1, 0), cv2.Sobel(g, cv2.CV_32F, 0, 1))


def naip(s):
    f = s.dir / "naip.npy"
    if f.exists() or not (s.dir / "photo.npy").exists():
        return "have"
    x = lots_fetch._naip(s.bbox(), SIZE * 2)
    sharp = cv2.resize(np.load(s.dir / "photo.npy")[..., :3].mean(2).astype(np.float32), (SIZE * 2, SIZE * 2), interpolation=cv2.INTER_AREA)
    (dx, dy), sure = cv2.phaseCorrelate(edges(sharp), edges(x[..., :3].mean(2)), cv2.createHanningWindow((SIZE * 2, SIZE * 2), cv2.CV_32F))
    if max(abs(dx), abs(dy)) > 10:
        dx = dy = 0.0
    x = cv2.warpAffine(x, np.float32([[1, 0, -dx], [0, 1, -dy]]), (SIZE * 2, SIZE * 2), flags=cv2.INTER_LINEAR)
    np.save(f, x)
    return f"mean {x[..., :3].mean():.0f} nir {x[..., 3].mean():.0f} moved {dx / 2:.1f},{dy / 2:.1f} m, strength {sure:.2f}"


def lidar(s):
    f = s.dir / "hag.npy"
    if f.exists():
        return "have"
    out = s.dir / "height.bin"
    done = subprocess.run([str(Path(__file__).resolve().parents[2] / "target/release/area_describer.exe"), "heights", str(s.lat), str(s.lon), str(SIZE), str(out)], capture_output=True, text=True)
    if not out.exists():
        return f"none {done.stderr[-80:]}"
    h = np.fromfile(out, np.float32).reshape(SIZE * 2, SIZE * 2)
    out.unlink()
    np.save(f, np.nan_to_num(h).reshape(SIZE // 2, 4, SIZE // 2, 4).max((1, 3)).astype(np.float16))
    return f"{(h > 2).mean():.0%} above 2 m"


def features(url, fields, s, where="1=1"):
    out, off = [], 0
    so, w, no, e = s.bbox()
    while True:
        q = {"where": where, **({"maxAllowableOffset": "0.000002"} if where.endswith("='Street'") else {}), "geometry": f"{w:.6f},{so:.6f},{e:.6f},{no:.6f}", "geometryType": "esriGeometryEnvelope", "inSR": 4326, "outSR": 4326, "spatialRel": "esriSpatialRelIntersects",
             "outFields": fields, "geometryPrecision": 7, "f": "geojson", **({} if where.endswith("='Street'") else {"resultOffset": off, "resultRecordCount": 1000})}
        j = json.loads(get(url + "/query", q, check=lambda b: json.loads(b)["features"]))
        for f in j["features"]:
            if f.get("geometry"):
                out.append((transform(s.to_local, shape(f["geometry"])), f["properties"] or {}))
        if len(j["features"]) < 1000 and not (j.get("properties") or {}).get("exceededTransferLimit") and not j.get("exceededTransferLimit"):
            return out
        off += len(j["features"])


def joined(parcels, table, s):
    (url, key), (rows_url, column, cols) = parcels, table
    lots = features(url, key, s)
    ids, rows = sorted({p[key] for _, p in lots if p.get(key)}), {}
    for i in range(0, len(ids), 60):
        test = f"{column} in ({','.join(chr(39) + k.replace(chr(39), '') + chr(39) for k in ids[i:i + 60])})"
        if rows_url.endswith("/query"):
            j = json.loads(get(rows_url, {"where": test, "outFields": f"{column},{cols}", "returnGeometry": "false", "f": "json"}, check=lambda b: json.loads(b)["features"]))
            got = [f["attributes"] for f in j["features"]]
        else:
            got = json.loads(get(rows_url, {"$select": f"{column},{cols}", "$where": test, "$limit": 5000}, check=lambda b: json.loads(b)[:0]))
        rows |= {r[column]: r for r in got}
    return [(g, rows[p[key]]) for g, p in lots if p.get(key) in rows]


def osm(tag, s):
    so, w, no, e = s.bbox()
    q = f'[out:json][timeout:120];way["{tag}"]({so:.6f},{w:.6f},{no:.6f},{e:.6f});out tags geom;'
    j = json.loads(get("https://overpass-api.de/api/interpreter", data={"data": q}, headers={"User-Agent": "map-research/1.0", "Accept": "application/json"}, check=lambda b: json.loads(b)["elements"]))
    return [(Polygon([s.to_local(p["lon"], p["lat"]) for p in v["geometry"]]), v["tags"]) for v in j["elements"] if len(v["geometry"]) > 3]


def labels(s):
    f = s.dir / "labels.pkl"
    z = pickle.load(open(f, "rb")) if f.exists() else {}
    todo = [k for k in LAYERS[s.labels] if k not in z]
    if not todo:
        return "have"
    failed = []
    for k in todo:
        u, v, *more = LAYERS[s.labels][k]
        try:
            z[k] = joined(u, v, s) if isinstance(u, tuple) else osm(v, s) if u == "osm" else features(u, v, s, *more)
        except (RuntimeError, SystemExit) as e:
            failed.append(f"{k}: {str(e)[-60:]}")
    pickle.dump(z, open(f, "wb"))
    return {k: len(z[k]) for k in todo if k in z} | ({"FAILED": failed} if failed else {})


STEPS = {"labels": labels, "photo": photo, "naip": naip, "lidar": lidar, "elev": lots_fetch.fetch_elev, "buildings": lots_fetch.fetch_buildings, "vectors": lots_fetch.fetch_vectors}


def main():
    steps = sys.argv[1].split(",") if len(sys.argv) > 1 else list(STEPS)
    for s in sites(None, sys.argv[2] if len(sys.argv) > 2 else None):
        if not guard.clear(s.lat, s.lon, SIZE / 2):
            print("skipped, near a held-out square:", s.id, flush=True)
            continue
        for k in steps:
            t = time.time()
            try:
                msg = STEPS[k](s)
            except (Exception, SystemExit) as e:
                msg = f"FAILED {type(e).__name__}: {str(e)[:150]}"
            if msg != "have":
                print(f"{s.id:16s} {k:9s} {time.time() - t:5.0f}s {msg}", flush=True)


if __name__ == "__main__":
    main()
