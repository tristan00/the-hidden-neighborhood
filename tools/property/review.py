"""Spot checks of detector output, one class per image: 24 detections across score bands (4 per band, highest band
first), each a 16 m crop of the 0.1 m photo with its box, numbered, with the score. A reviewer says which are right;
the score where they turn wrong sets the class's threshold in fuse.RULES. Writes DATA/review/<cls>.jpg and
<cls>.json (number -> place, box, score).

python tools/property/review.py --cls trampoline
"""

import argparse
import json
import pickle
import random
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, places  # noqa: E402
from label import photo_crop  # noqa: E402

BANDS = [(0.5, 1.01), (0.4, 0.5), (0.3, 0.4), (0.25, 0.3), (0.2, 0.25), (0.15, 0.2)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cls", required=True)
    ap.add_argument("--seed", type=int, default=0)
    a = ap.parse_args()
    rng = random.Random(a.seed)
    allp = {p.id: p for p in places()}
    dets = []
    for p in allp.values():
        f = p.dir / "detections.pkl"
        if f.exists():
            dets += [(p.id, d) for d in pickle.load(open(f, "rb")) if d["cls"] == a.cls]
    pick = []
    for lo, hi in BANDS:
        band = [x for x in dets if lo <= x[1]["owl"] < hi]
        pick += rng.sample(band, min(4, len(band)))
    tile, cols = 240, 6
    rows = (len(pick) + cols - 1) // cols
    sheet = np.full((rows * (tile + 4), cols * (tile + 4), 3), 255, np.uint8)
    meta = {}
    font = cv2.FONT_HERSHEY_SIMPLEX
    for i, (pid, d) in enumerate(pick):
        p = allp[pid]
        sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
        x0, y0, x1, y1 = d["box"]
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        h = max(8.0, 0.8 * max(x1 - x0, y1 - y0))
        img = np.array(photo_crop(p, cx - h - sdx, cy - h - sdy, cx + h - sdx, cy + h - sdy, 0.1))
        k = tile / img.shape[1]
        img = cv2.resize(img, (tile, tile), interpolation=cv2.INTER_AREA)
        X0, X1 = int((x0 - (cx - h)) / 0.1 * k), int((x1 - (cx - h)) / 0.1 * k)
        Y0, Y1 = int(((cy + h) - y1) / 0.1 * k), int(((cy + h) - y0) / 0.1 * k)
        cv2.rectangle(img, (X0, Y0), (X1, Y1), (255, 0, 0), 2)
        r, c = divmod(i, cols)
        sheet[r * (tile + 4):r * (tile + 4) + tile, c * (tile + 4):c * (tile + 4) + tile] = img
        label = f"{i} {d['owl']:.2f}"
        cv2.putText(sheet, label, (c * (tile + 4) + 4, r * (tile + 4) + 20), font, 0.6, (0, 0, 0), 3, cv2.LINE_AA)
        cv2.putText(sheet, label, (c * (tile + 4) + 4, r * (tile + 4) + 20), font, 0.6, (255, 255, 0), 1, cv2.LINE_AA)
        meta[i] = {"place": pid, "box": d["box"], "owl": d["owl"]}
    out = DATA / "review"
    out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(out / f"{a.cls}.jpg"), cv2.cvtColor(sheet, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])
    json.dump(meta, open(out / f"{a.cls}.json", "w"), indent=1)
    print(out / f"{a.cls}.jpg", len(pick), "of", len(dets))


if __name__ == "__main__":
    main()
