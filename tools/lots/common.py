"""Shared setup for the lot-segmentation experiment: the areas, their local grids, the data folder, a byte cache."""

import hashlib
import math
import os
import threading
import time
from dataclasses import dataclass
from pathlib import Path

import requests

DATA = Path(os.environ.get("LOCALAPPDATA", ".")) / "urban_life" / "lots"
RES = 0.5  # metres per pixel, every raster
SIZE = 3000  # area side, metres
CHUNK = 1000  # request side, metres
PX = int(SIZE / RES)  # area side, pixels
CPX = int(CHUNK / RES)  # chunk side, pixels

UA = {"User-Agent": "urban-life-lots-experiment/0.1 (research prototype)"}

# (region, name, lat, lon, split). Suburban centres with parcel, photo (and, in NL and FR, elevation) coverage.
AREAS = [
    ("nl", "amersfoort", 52.1700, 5.4100, "train"),
    ("nl", "almere_buiten", 52.3900, 5.2650, "train"),
    ("nl", "eindhoven_woensel", 51.4700, 5.4700, "train"),
    ("nl", "zwolle_stadshagen", 52.5300, 6.0600, "train"),
    ("nl", "apeldoorn", 52.1950, 6.0000, "val"),
    ("nl", "breda", 51.6100, 4.7600, "test"),
    ("fr", "colomiers", 43.6100, 1.3300, "train"),
    ("fr", "reze", 47.1850, -1.5500, "train"),
    ("fr", "merignac", 44.8350, -0.6600, "train"),
    ("fr", "villeneuve_dascq", 50.6300, 3.1600, "train"),
    ("fr", "olivet", 47.8650, 1.9000, "val"),
    ("fr", "cesson_sevigne", 48.1200, -1.6000, "test"),
    ("us", "framingham", 42.3000, -71.4400, "train"),
    ("us", "brockton", 42.0800, -71.0300, "train"),
    ("us", "quincy", 42.2600, -71.0100, "train"),
    ("us", "chicopee", 42.1600, -72.5900, "train"),
    ("us", "chelmsford", 42.6000, -71.3500, "val"),
    ("us", "shrewsbury", 42.2900, -71.7100, "test"),
    ("au", "blacktown", -33.7700, 150.9100, "train"),
    ("au", "penrith", -33.7600, 150.6900, "train"),
    ("au", "hornsby", -33.7050, 151.0950, "train"),
    ("au", "miranda", -34.0350, 151.1000, "train"),
    ("au", "lambton", -32.9150, 151.7050, "val"),
    ("au", "figtree", -34.4350, 150.8600, "test"),
]


@dataclass
class Area:
    region: str
    name: str
    lat: float
    lon: float
    split: str

    @property
    def id(self):
        return f"{self.region}_{self.name}"

    @property
    def dir(self) -> Path:
        d = DATA / "areas" / self.id
        d.mkdir(parents=True, exist_ok=True)
        return d

    # Local equirectangular metres, origin at the area's south-west corner, x east, y north.
    @property
    def ky(self):
        return 111_132.0

    @property
    def kx(self):
        return 111_320.0 * math.cos(math.radians(self.lat))

    def ll(self, x, y):
        return self.lat + (y - SIZE / 2) / self.ky, self.lon + (x - SIZE / 2) / self.kx

    def to_local(self, lon, lat):
        return (lon - self.lon) * self.kx + SIZE / 2, (lat - self.lat) * self.ky + SIZE / 2

    def bbox(self, x0=0, y0=0, x1=SIZE, y1=SIZE):
        """(south, west, north, east) of a local box."""
        s, w = self.ll(x0, y0)
        n, e = self.ll(x1, y1)
        return s, w, n, e

    def chunks(self):
        """(col, row, bbox) of the 1 km request chunks; row 0 is the north edge."""
        k = SIZE // CHUNK
        for r in range(k):
            for c in range(k):
                y1 = SIZE - r * CHUNK
                yield c, r, self.bbox(c * CHUNK, y1 - CHUNK, (c + 1) * CHUNK, y1)


def areas(split=None, region=None):
    out = [Area(*a) for a in AREAS]
    return [a for a in out if (split is None or a.split == split) and (region is None or a.region == region)]


def to_px(x, y):
    """Local metres to raster (col, row) floats."""
    return x / RES, (SIZE - y) / RES


_tls = threading.local()


def _ok(check, b):
    if check is None:
        return True
    try:
        check(b)
        return True
    except Exception:  # noqa: BLE001 - any parse failure means a bad answer
        return False


def get(url, params=None, timeout=120, tries=3, check=None):
    """GET bytes, cached on disk by URL and parameters. `check(bytes)` must not raise, or the answer is neither cached
    nor returned (servers sometimes answer 200 with an error page)."""
    key = hashlib.sha1((url + "|" + repr(sorted((params or {}).items()))).encode()).hexdigest()
    path = DATA / "cache" / key[:2] / key
    if path.exists():
        b = path.read_bytes()
        if _ok(check, b):
            return b
        path.unlink()
    s = getattr(_tls, "s", None)
    if s is None:
        s = _tls.s = requests.Session()
        s.headers.update(UA)
    last = None
    for i in range(tries):
        try:
            r = s.get(url, params=params, timeout=(15, timeout))
            if r.status_code in (400, 429, 500, 502, 503, 504) and i < tries - 1:  # geopf answers a passing 400 now and then
                last = f"HTTP {r.status_code}"
                time.sleep(2 + 3 * i)
                continue
            if r.status_code >= 400:
                raise RuntimeError(f"HTTP {r.status_code}: {r.text[:200]}")
            if not _ok(check, r.content):
                last = f"bad answer: {r.content[:80]!r}"
                time.sleep(2 + 3 * i)
                continue
            path.parent.mkdir(parents=True, exist_ok=True)
            tmp = path.with_suffix(f".{os.getpid()}.{threading.get_ident()}.tmp")
            tmp.write_bytes(r.content)
            os.replace(tmp, path)
            return r.content
        except requests.RequestException as e:
            last = type(e).__name__
            time.sleep(2 + 3 * i)
    raise RuntimeError(f"{url[:80]}: {last}")
