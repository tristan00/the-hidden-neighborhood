"""Hand-made cues for yard objects from the input rasters (photo, NIR, height above ground) at 0.2 m: cheap, no
training, and independent of the learned models, so they can vote with them.

  water    pools: bright cyan/blue pixels, near-infrared absorbed where there is NIR, under 1.5 m high
  ring     trampolines: round objects 2.5-5 m across standing 0.3-1.5 m (Hough circles on the photo, checked on height)
  hut      sheds and garden houses: blobs 1.8-4.5 m high of 3-30 m2 that are not vegetation
  glass    greenhouses: bright, grey, low-saturation blobs 1.8-3.5 m high
  wood     decks: brown-orange, flat, 0.1-1.2 m above ground, not vegetation
  paving   patios: grey, flat, at ground level, next to a building

cue_maps(ph, nd, nir_ok) -> {name: float map 0-1}; chip_scores() gives the gold chips a score per class (bench.py
reads them as model "cues").
"""

import json
import sys
from pathlib import Path

import cv2
import numpy as np
from scipy import ndimage as ndi

sys.path.insert(0, str(Path(__file__).parent))
from common import RES, SIZE, places  # noqa: E402


def _hsv(rgb):
    return cv2.cvtColor(rgb, cv2.COLOR_RGB2HSV_FULL).astype(np.float32)


def veg_index(ph, nir_ok):
    r, g, b, n = (ph[..., i].astype(np.float32) for i in range(4))
    if nir_ok:
        return (n - r) / (n + r + 1e-3)
    return (2 * g - r - b) / (r + g + b + 1e-3) * 2


def cue_maps(ph, nd, nir_ok, fp=None):
    rgb = np.ascontiguousarray(ph[..., :3])
    hsv = _hsv(rgb)
    h, s, v = hsv[..., 0] * 360 / 256, hsv[..., 1] / 255, hsv[..., 2] / 255
    r, g, b, n = (ph[..., i].astype(np.float32) for i in range(4))
    vi = veg_index(ph, nir_ok)
    veg = vi > (0.15 if nir_ok else 0.08)
    out = {}
    # water: cyan-blue hue, saturated enough, bright; NIR far below red/green where available
    water = (h > 170) & (h < 215) & (s > 0.25) & (v > 0.35) & (b > r + 15) & (nd < 1.5)
    if nir_ok:
        water &= n < 0.9 * g
    out["water"] = _clean(water, 4, 200)
    # hut: non-vegetation blobs of shed height and size
    hut = (nd > 1.8) & (nd < 4.5) & ~veg
    out["hut"] = _clean(hut, 3, 30)
    # glass: bright, unsaturated, shed height
    glass = (nd > 1.6) & (nd < 3.8) & (v > 0.6) & (s < 0.18) & ~veg
    out["glass"] = _clean(glass, 4, 60)
    # wood: orange-brown hue, raised a little, flat, not vegetation
    gy, gx = np.gradient(cv2.GaussianBlur(nd, (0, 0), 1.0))
    flat = np.hypot(gx, gy) / RES < 0.25
    wood = (h > 15) & (h < 45) & (s > 0.25) & (v > 0.25) & (v < 0.85) & (nd > 0.1) & (nd < 1.2) & flat & ~veg
    out["wood"] = _clean(wood, 4, 120)
    # paving: grey, flat, ground level, within 6 m of a building
    pav = (s < 0.15) & (v > 0.35) & (nd < 0.3) & flat & ~veg
    if fp is not None:
        near = ndi.distance_transform_edt(fp == 0) * RES < 6
        pav &= near & (fp == 0)
    out["paving"] = _clean(pav, 6, 150)
    out["ring"] = _rings(rgb, nd)
    return out


def _clean(m, min_m2, max_m2):
    m = cv2.morphologyEx(m.astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8))
    lab, k = ndi.label(m)
    if k == 0:
        return np.zeros(m.shape, np.float32)
    area = ndi.sum(m, lab, np.arange(1, k + 1)) * RES * RES
    keep = np.r_[False, (area >= min_m2) & (area <= max_m2)]
    return keep[lab].astype(np.float32)


def _rings(rgb, nd):
    """Trampolines: circles 2.5-5 m across whose middle stands 0.3-1.5 m above the ground."""
    gray = cv2.GaussianBlur(cv2.cvtColor(rgb, cv2.COLOR_RGB2GRAY), (5, 5), 1.2)
    out = np.zeros(gray.shape, np.float32)
    cs = cv2.HoughCircles(gray, cv2.HOUGH_GRADIENT, dp=1.2, minDist=int(3 / RES), param1=80, param2=22,
                          minRadius=int(1.25 / RES), maxRadius=int(2.5 / RES))
    if cs is None:
        return out
    for x, y, rr in cs[0]:
        x, y, rr = int(x), int(y), int(rr)
        m = np.zeros(gray.shape, np.uint8)
        cv2.circle(m, (x, y), max(1, int(rr * 0.6)), 1, -1)
        hh = nd[m > 0]
        if hh.size and 0.3 <= np.median(hh) <= 1.5:
            cv2.circle(out, (x, y), rr, 1.0, -1)
    return out


CUE_FOR = {"pool": "water", "trampoline": "ring", "shed": "hut", "greenhouse": "glass", "deck": "wood", "patio": "paving"}


def chip_scores():
    """Per gold chip and class: the share of the chip's middle 24 m the cue covers (0 if none), as a presence score."""
    from common import DATA
    from gold import CLASSES, GOLD

    index = json.load(open(GOLD / "index.json"))
    out = {}
    for p in places():
        ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
        nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
        fpm = np.load(p.dir / "in_vec.npy", mmap_mode="r")[0]
        nir_ok = json.load(open(p.dir / "in_meta.json"))["nir"]
        for cid, m in index.items():
            if m["place"] != p.id:
                continue
            x0, y0, x1, y1 = m["box"]
            c0, r0 = int(x0 / RES), int((SIZE - y1) / RES)
            n = int((x1 - x0) / RES)
            pad = 20
            sl = (slice(max(0, r0 - pad), r0 + n + pad), slice(max(0, c0 - pad), c0 + n + pad))
            cm = cue_maps(np.asarray(ph[sl]), np.asarray(nd[sl], np.float32), nir_ok, np.asarray(fpm[sl]))
            inner = (slice(pad + n // 8, pad + n - n // 8),) * 2
            out[cid] = {c: (float(cm[CUE_FOR[c]][inner].mean()) if c in CUE_FOR else 0.0) for c in CLASSES}
    return out


if __name__ == "__main__":
    from gold import GOLD

    sc = chip_scores()
    sc["_meta"] = {"s": 0}
    json.dump(sc, open(GOLD / "scores_cues.json", "w"))
    print("wrote scores_cues.json")
