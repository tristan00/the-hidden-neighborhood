"""Training targets of a place on its 0.2 m grid, from truth.pkl (registers, parcels):

  tg_build.npy  uint8 (PX, PX)  0 ground, 1 building (register footprints), 255 unknown
  tg_roof.npy   uint8 (PX, PX)  index into ROOFS inside footprints with a known roof; 254 "sloped, kind unknown" (3D BAG);
                                255 unknown
  tg_yard.npy   uint8 (Y, PX, PX)  per yard class 0/1, only meaningful where VALID[place] lists the class
  tg_lot.npz    lots at LOT_RES for the lot model: cls (0 not lot, 1 lot, 2 line, 255 ignore), lot ids

A class is "valid" in a place when its register maps it completely there, so a 0 means absent; elsewhere the loss
ignores it.

python tools/property/targets.py [--place ID]
"""

import argparse
import pickle
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import PX, RES, SIZE, places  # noqa: E402
from inputs import fill, lines  # noqa: E402

ROOFS = ["flat", "shed", "gable", "hip", "half_hip", "mansard", "pyramid", "complex"]
YARD = ["pool", "shed", "carport", "wall", "fence", "hedge", "paved", "planted"]
VALID = {
    "needham_us": [],
    "houten_nl": ["shed", "carport"],
    "uster_ch": ["pool", "shed", "wall", "paved", "planted"],
    "hiltrup_de": ["shed"],
    "tournefeuille_fr": ["pool", "shed"],
}
SHED_MAX = 40.0  # m2: a register building this small, not the lot's main building, is a shed or garage
LOT_RES = 0.4
LOT_PX = int(SIZE / LOT_RES)


def _lot_targets(lots):
    """Lot classes and ids at LOT_RES (row 0 north), lines 2 px wide on either side."""
    from common import to_px

    ids = np.zeros((LOT_PX, LOT_PX), np.int32)
    k = RES / LOT_RES
    for g, a in sorted(lots, key=lambda t: -t[0].area):
        if not a["is_lot"]:
            continue
        for poly in getattr(g, "geoms", [g]):
            if poly.geom_type != "Polygon":
                continue
            xy = np.asarray(poly.exterior.coords)
            c, r = to_px(xy[:, 0], xy[:, 1])
            pts = np.round(np.stack([c * k, r * k], 1) * 8).astype(np.int32)
            cv2.fillPoly(ids, [pts], int(a["id"]) + 1, shift=3)
    cls = (ids > 0).astype(np.uint8)
    e = np.zeros_like(cls, bool)
    e[:-1] |= ids[:-1] != ids[1:]
    e[1:] |= ids[:-1] != ids[1:]
    e[:, :-1] |= ids[:, :-1] != ids[:, 1:]
    e[:, 1:] |= ids[:, :-1] != ids[:, 1:]
    e = cv2.dilate(e.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0
    cls[e & (cv2.dilate((ids > 0).astype(np.uint8), np.ones((3, 3), np.uint8)) > 0)] = 2
    return cls, ids


def build(p):
    t = pickle.load(open(p.dir / "truth.pkl", "rb"))
    B = t["buildings"]
    bld = np.zeros((PX, PX), np.uint8)
    fill(bld, [g for g, _ in B])
    roof = np.full((PX, PX), 255, np.uint8)
    for g, a in sorted(B, key=lambda t: -t[0].area):
        r = a.get("roof")
        if r in ROOFS:
            fill(roof, [g], ROOFS.index(r))
        elif r == "sloped":
            fill(roof, [g], 254)
    roof[bld == 0] = 255
    if p.kind == "needham_us":
        # MassGIS structures miss some new and small buildings: unknown where the photo's place has a footprint
        # from Overture but the register has none.
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        extra = np.zeros((PX, PX), np.uint8)
        fill(extra, [g for g, _ in ov])
        bld[(extra > 0) & (bld == 0)] = 255

    Y = np.zeros((len(YARD), PX, PX), np.uint8)
    # Sheds: small register buildings that are not the biggest on their lot.
    from shapely.strtree import STRtree

    lots = [g for g, a in t["lots"] if a["is_lot"]]
    lt = STRtree(lots) if lots else None
    big = {}
    for i, (g, a) in enumerate(B):
        if lt is None:
            break
        for j in lt.query(g.representative_point()):
            if lots[j].contains(g.representative_point()):
                big[j] = max(big.get(j, 0), g.area)
    for g, a in B:
        if g.area > SHED_MAX or g.area < 2:
            continue
        own = [j for j in (lt.query(g.representative_point()) if lt is not None else []) if lots[j].contains(g.representative_point())]
        if not own or big.get(own[0], 0) > g.area:
            fill(Y[1], [g])
    for g, a in t["yard"]:
        if a["src"] == "osm" and p.kind != "tournefeuille_fr":
            continue
        k = {"pool": 0, "shed": 1, "garage": 1, "carport_or_canopy": 2, "wall": 3, "fence": 4, "hedge": 5, "paved": 6,
             "garden": 7, "planted": 7}.get(a["type"])
        if k is None:
            continue
        if g.geom_type in ("LineString", "MultiLineString"):
            lines(Y[k], [g], 1, 0.4 if k in (3, 4) else 1.0)
        elif g.geom_type in ("Polygon", "MultiPolygon"):
            fill(Y[k], [g])
    np.save(p.dir / "tg_build.npy", bld)
    np.save(p.dir / "tg_roof.npy", roof)
    np.save(p.dir / "tg_yard.npy", Y)
    cls, ids = _lot_targets(t["lots"])
    np.savez_compressed(p.dir / "tg_lot.npz", cls=cls, ids=ids)
    known = roof[(roof < 254)]
    return (f"buildings {np.mean(bld == 1):.1%}, roofs known {np.bincount(known, minlength=len(ROOFS)).tolist()}, "
            f"yard {dict((YARD[i], f'{Y[i].mean():.2%}') for i in range(len(YARD)) if YARD[i] in VALID[p.kind])}, "
            f"lots {np.mean(cls == 1):.0%} line {np.mean(cls == 2):.0%}")


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        if (p.dir / "in_vec.npy").exists():
            print(p.id, build(p), flush=True)
