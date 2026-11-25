"""Shared setup for the property predictor: the five development places, their local grid, the data folder, a byte
cache (the lots experiment's `get`, pointed at this tool's own folder).

Every raster of a place is SIZE x SIZE metres at RES metres per pixel, row 0 at the north edge. Vectors are in local
metres: origin at the place's south-west corner, x east, y north.
"""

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
_lots.DATA = DATA  # the HTTP cache goes under this tool's folder
get = _lots.get

RES = 0.2  # metres per pixel
SIZE = 2000  # place side, metres
CHUNK = 400  # request side, metres
PX = int(SIZE / RES)
CPX = int(CHUNK / RES)

# Chosen for their sources, not for earlier map work: each has a photo of 15 cm or finer (France: 20 cm), lidar or a
# surface model, register footprints, OSM holding 90-98 % of the buildings, open parcels, and a register of storeys
# and/or roof shapes to score against.
PLACES = {
    "needham_us": (42.2830, -71.2400),  # MassGIS 15 cm leaf-off + CIR, 3DEP, MassGIS structures, MA parcels + assessor storeys
    "houten_nl": (52.0300, 5.1650),  # PDOK 8 cm + CIR, AHN, BAG, BRK, 3D BAG roofs, BGT fences/hedges/paving
    "uster_ch": (47.3480, 8.7130),  # SWISSIMAGE 10 cm, swissSURFACE3D, swissBUILDINGS3D 3.0, AV parcels + land cover, GWR
    "hiltrup_de": (51.9020, 7.6400),  # NRW DOP 10 cm + CIR, DOM1/DGM1 + lidar, LoD2 roof types, ALKIS parcels + buildings
    "tournefeuille_fr": (43.5800, 1.3350),  # BD ORTHO 20 cm + IRC, LiDAR HD MNS/MNT, BD TOPO storeys, Parcellaire Express
}


# Novel places, never trained on: the comparison with mapgen (compare.py). Each takes its data paths from the training
# place of the same country (`kind`): the same photo, elevation, parcel and register services. places() leaves them
# out; name them to use them.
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
        """(south, west, north, east) of a local box."""
        s, w = self.ll(x0, y0)
        n, e = self.ll(x1, y1)
        return s, w, n, e

    def chunks(self, size=CHUNK):
        """(col, row, (x0, y0, x1, y1)) of square request chunks; row 0 is the north edge."""
        k = SIZE // size
        for r in range(k):
            for c in range(k):
                y1 = SIZE - r * size
                yield c, r, (c * size, y1 - size, (c + 1) * size, y1)


def places(only=None):
    """The training places, or the named ones (training or novel, comma-separated)."""
    if only is None:
        return [Place(k, *v) for k, v in PLACES.items()]
    names = only.split(",")
    return [Place(k, *v) for k, v in PLACES.items() if k in names] + [Place(k, *v) for k, v in EVAL.items() if k in names]


def to_px(x, y):
    """Local metres to raster (col, row) floats."""
    return x / RES, (SIZE - y) / RES


def split_of(x, y):
    """Quadrant split of a place: north half train, south-west val, south-east test."""
    if y >= SIZE / 2:
        return "train"
    return "val" if x < SIZE / 2 else "test"
