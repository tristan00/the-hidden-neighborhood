import json
import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import score
from common import DATA, RES, areas


def view(a, tag, x, y, out, scale=2, sq=400):
    n = int(sq / RES)
    c0, r0 = int(x / RES), int((a.size - y - sq) / RES)
    img = np.load(a.dir / "x.npy", mmap_mode="r")[:3, r0:r0 + n, c0:c0 + n]
    img = np.moveaxis(np.array(img), 0, 2)
    if img.max() == 0:
        b = np.load(a.dir / "x.npy", mmap_mode="r")[8:9, r0:r0 + n, c0:c0 + n]
        img = np.repeat(np.moveaxis(np.array(b), 0, 2) // 3 + 40, 3, 2)
    img = cv2.resize(img, (n * scale, n * scale), interpolation=cv2.INTER_LINEAR)
    lot = np.load(a.dir / "y.npz")["lot"][r0:r0 + n, c0:c0 + n]
    e = score.edges(cv2.resize(lot.astype(np.float32), (n * scale, n * scale), interpolation=cv2.INTER_NEAREST).astype(np.int32))
    img = img.copy()
    img[e] = (60, 255, 60)
    rows = [r for r in json.load(open(DATA / "scores" / tag / f"{a.id}.json")) if round(r["x"]) == x and round(r["y"]) == y]
    for p in rows[0]["lots"]:
        q = np.asarray(p)
        px = np.round(np.stack([(q[:, 0] - x) / RES * scale, (sq - (q[:, 1] - y)) / RES * scale], 1) * 8).astype(np.int32)
        cv2.polylines(img, [px], True, (255, 40, 40), 1, cv2.LINE_AA, 3)
    cv2.imwrite(out, cv2.cvtColor(img, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 88])


if __name__ == "__main__":
    view(areas(None, sys.argv[1])[0], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), sys.argv[5])
