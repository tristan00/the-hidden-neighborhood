"""Draw a place's property JSON over its 0.1 m photo, for spot checks.

  python tools/property/viz.py --place uster_ch --n 6 [--seed 0]    DATA/out/viz/<place>_<k>.jpg, a few properties each

Colours: lot outline white; lot edges red (fence or wall) and green (hedge); buildings cyan with roof type and floors;
yard objects labelled by type: pool blue, carport orange, trampoline magenta, shed yellow, car grey, driveway lilac,
patio white, deck brown; trees as small green circles.
"""

import argparse
import json
import random
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, places  # noqa: E402
from label import photo_crop  # noqa: E402

COL = {"pool": (60, 120, 255), "carport": (255, 150, 0), "trampoline": (255, 0, 255), "shed": (255, 230, 0), "car": (170, 170, 170),
       "wall": (255, 40, 40), "fence": (255, 40, 40), "hedge": (40, 220, 40), "tree": (60, 200, 60),
       "driveway": (140, 140, 255), "patio": (255, 255, 255), "deck": (200, 120, 40), "hot_tub": (0, 220, 255),
       "play_set": (255, 120, 200), "raised_bed": (120, 255, 120), "greenhouse": (220, 255, 220)}


def draw(p, doc, props, res=0.1, pad=6):
    xs = [c[0] for pr in props for c in pr["lot"]["polygon"][0]]
    ys = [c[1] for pr in props for c in pr["lot"]["polygon"][0]]
    x0, y0, x1, y1 = min(xs) - pad, min(ys) - pad, max(xs) + pad, max(ys) + pad
    sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
    img = np.array(photo_crop(p, x0 - sdx, y0 - sdy, x1 - sdx, y1 - sdy, res))
    k = 1.0
    if max(img.shape[:2]) < 900:
        k = 900 / max(img.shape[:2])
        img = cv2.resize(img, None, fx=k, fy=k, interpolation=cv2.INTER_CUBIC)

    def P(pts):
        a = np.asarray(pts, float)
        return np.round(np.stack([(a[:, 0] - x0) / res * k, (y1 - a[:, 1]) / res * k], 1)).astype(np.int32)

    font = cv2.FONT_HERSHEY_SIMPLEX
    for pr in props:
        cv2.polylines(img, [P(pr["lot"]["polygon"][0])], True, (255, 255, 255), 2)
        for e in pr["lot"].get("edges", []):
            c = {"fence": (255, 40, 40), "wall": (255, 40, 40), "fence_or_wall": (255, 40, 40), "hedge": (40, 220, 40)}.get(e["kind"])
            if c:
                cv2.polylines(img, [P(e["line"])], False, c, 4)
        for b in pr["buildings"]:
            cv2.polylines(img, [P(b["footprint"][0])], True, (0, 255, 255), 2)
            c = P(b["footprint"][0]).mean(0).astype(int)
            t = f"{b.get('role', '?')[:4]} {b['roof']['type']} {b['floors']['value']:g}F"
            cv2.putText(img, t, tuple(c - [30, 0]), font, 0.5, (0, 0, 0), 3, cv2.LINE_AA)
            cv2.putText(img, t, tuple(c - [30, 0]), font, 0.5, (0, 255, 255), 1, cv2.LINE_AA)
        for o in pr["yard"]["objects"]:
            c = COL.get(o["type"], (160, 60, 255))
            if "polygon" in o:
                cv2.polylines(img, [P(o["polygon"][0])], True, c, 2)
                q = P(o["polygon"][0]).min(0)
                cv2.putText(img, o["type"], tuple(q + [0, -3]), font, 0.45, c, 1, cv2.LINE_AA)
            elif "line" in o:
                cv2.polylines(img, [P(o["line"])], False, c, 2)
            else:
                q = P([o["point"]])[0]
                cv2.circle(img, tuple(q), 4, c, 2)
    return img


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--place", required=True)
    ap.add_argument("--n", type=int, default=4)
    ap.add_argument("--per", type=int, default=3)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    p = places(a.place)[0]
    doc = json.load(open(DATA / "out" / f"{p.id}.json"))
    props = [q for q in doc["properties"] if q["buildings"] and 150 < q["lot"]["area_m2"] < 2500 and not q["lot"]["clipped"]]
    rng = random.Random(a.seed)
    out = DATA / "out" / "viz"
    out.mkdir(parents=True, exist_ok=True)
    from shapely.geometry import Polygon

    for i in range(a.n):
        seed = rng.choice(props)
        c = Polygon(seed["lot"]["polygon"][0]).centroid
        near = sorted(props, key=lambda q: Polygon(q["lot"]["polygon"][0]).centroid.distance(c))[:a.per]
        img = draw(p, doc, near)
        f = out / f"{p.id}_{i}.jpg"
        cv2.imwrite(str(f), cv2.cvtColor(img, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])
        print(f)


if __name__ == "__main__":
    main()
