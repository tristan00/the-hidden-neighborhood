import hashlib
import math
import os
import time
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import urlsplit

import requests

ROOT = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or Path(os.environ.get("LOCALAPPDATA", ".")) / "hidden_neighborhood")
DATA = ROOT / "lots"
PROPERTY = ROOT / "property"
RES = 0.5
GAP_S = 1.05
KY = 6371008.8 * math.pi / 180


@dataclass
class Area:
    id: str
    lat: float
    lon: float
    size: int
    split: str
    parcels: str
    photo: str
    elev: str

    @property
    def px(self):
        return int(self.size / RES)

    @property
    def dir(self) -> Path:
        d = DATA / "areas" / self.id
        d.mkdir(parents=True, exist_ok=True)
        return d

    @property
    def place(self) -> Path:
        return PROPERTY / "places" / self.id

    @property
    def kx(self):
        return KY * math.cos(math.radians(self.lat))

    @property
    def old(self):
        return self.size == 3000 or self.photo == "property"

    def ll(self, x, y):
        return self.lat + (y - self.size / 2) / KY, self.lon + (x - self.size / 2) / self.kx

    def to_local(self, lon, lat):
        return (lon - self.lon) * self.kx + self.size / 2, (lat - self.lat) * KY + self.size / 2

    def bbox(self, x0=0, y0=0, x1=None, y1=None):
        s, w = self.ll(x0, y0)
        n, e = self.ll(self.size if x1 is None else x1, self.size if y1 is None else y1)
        return s, w, n, e

    def chunks(self, size=1000):
        k = self.size // size
        for r in range(k):
            for c in range(k):
                y1 = self.size - r * size
                yield c, r, self.bbox(c * size, y1 - size, (c + 1) * size, y1)


def areas(split=None, only=None):
    out = []
    for line in (Path(__file__).parent / "areas.txt").read_text().split("\n"):
        f = line.split()
        if f:
            out.append(Area(f[0], float(f[1]), float(f[2]), int(f[3]), *f[4:]))
    return [a for a in out if (split is None or a.split in split.split(",")) and (only is None or a.id in only.split(","))]


_last = [0.0]
_refused = set()
_session = requests.Session()
_session.headers.update({"User-Agent": "Mozilla/5.0"})


def get(url, params=None, timeout=180, tries=3, check=None, data=None, headers=None):
    tag = url + "|" + repr(sorted((params or {}).items())) + (repr(data) + repr(headers) if data or headers else "")
    key = hashlib.sha1(tag.encode()).hexdigest()
    path = DATA / "cache" / key[:2] / key
    if path.exists():
        return path.read_bytes()
    if urlsplit(url).netloc in _refused:
        raise SystemExit(f"{url[:80]} refused earlier in this run")
    last = None
    for i in range(tries):
        wait = _last[0] + GAP_S * (1 + 6 * i) - time.time()
        if wait > 0:
            time.sleep(wait)
        try:
            r = _session.request("POST" if data else "GET", url, params=params, data=data, headers=headers, timeout=(15, timeout))
            _last[0] = time.time()
            if r.status_code in (403, 406, 429):
                _refused.add(urlsplit(url).netloc)
                raise SystemExit(f"{url[:80]} answered {r.status_code}")
            if r.status_code >= 400:
                last = f"HTTP {r.status_code}: {r.text[:120]}"
                continue
            if check is not None:
                try:
                    check(r.content)
                except Exception as e:
                    last = f"bad answer ({type(e).__name__}): {r.content[:100]!r}"
                    continue
            path.parent.mkdir(parents=True, exist_ok=True)
            tmp = path.with_suffix(f".{os.getpid()}.tmp")
            tmp.write_bytes(r.content)
            os.replace(tmp, path)
            return r.content
        except requests.RequestException as e:
            _last[0] = time.time()
            last = type(e).__name__
    raise RuntimeError(f"{url[:80]}: {last}")
