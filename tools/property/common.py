
import math
import os
import sys
from dataclasses import dataclass
from pathlib import Path

import importlib.util as _ilu

_spec = _ilu.spec_from_file_location("lots_common", Path(__file__).parent.parent / "lots" / "common.py")
_lots = _ilu.module_from_spec(_spec)
_spec.loader.exec_module(_lots)

DATA = Path(os.environ.get("LOCALAPPDATA", ".")) / "urban_life" / "property"
_lots.DATA = DATA
get = _lots.get

RES = 0.2
SIZE = 2000
CHUNK = 400
PX = int(SIZE / RES)
CPX = int(CHUNK / RES)

PLACES = {
    "needham_us": (42.2830, -71.2400),
    "houten_nl": (52.0300, 5.1650),
    "uster_ch": (47.3480, 8.7130),
    "hiltrup_de": (51.9020, 7.6400),
    "tournefeuille_fr": (43.5800, 1.3350),
}


EVAL = {
    "lexington_us": (42.4440, -71.2280, "needham_us"),
    "zeist_nl": (52.0870, 5.2400, "houten_nl"),
    "winterthur_ch": (47.4950, 8.7470, "uster_ch"),
    "paderborn_de": (51.7020, 8.7550, "hiltrup_de"),
    "balma_fr": (43.6100, 1.4950, "tournefeuille_fr"),
}


@dataclass
class Place:
    id: str
    lat: float
    lon: float
    kind: str = ""

    def __post_init__(self):
        self.kind = self.kind or self.id

    @property
    def dir(self) -> Path:
        d = DATA / "places" / self.id
        d.mkdir(parents=True, exist_ok=True)
        return d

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
        s, w = self.ll(x0, y0)
        n, e = self.ll(x1, y1)
        return s, w, n, e

    def chunks(self, size=CHUNK):
        k = SIZE // size
        for r in range(k):
            for c in range(k):
                y1 = SIZE - r * size
                yield c, r, (c * size, y1 - size, (c + 1) * size, y1)


def places(only=None):
    if only is None:
        return [Place(k, *v) for k, v in PLACES.items()]
    names = only.split(",")
    return [Place(k, *v) for k, v in PLACES.items() if k in names] + [Place(k, *v) for k, v in EVAL.items() if k in names]


def to_px(x, y):
    return x / RES, (SIZE - y) / RES


def split_of(x, y):
    if y >= SIZE / 2:
        return "train"
    return "val" if x < SIZE / 2 else "test"
