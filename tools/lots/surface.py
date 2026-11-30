import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
import harness
from common import DATA, KY, areas

PX = {2: 0, 7: 0, 5: 1, 6: 1, 3: 2, 4: 2, 8: 1}


def run(a, tag):
    d = DATA / "scores" / tag
    d.mkdir(parents=True, exist_ok=True)
    out = d / f"{a.id}.bin"
    if not out.exists():
        if a.photo == "property":
            n = int(a.size / 0.25)
            ph = np.load(a.place / "in_photo.npy", mmap_mode="r")
            h, sx, sy = a.size / 2, 111_320.0 / KY, 111_132.0 / KY
            M = np.float32([[sx * 1.25, 0, (h - h * sx) / 0.2], [0, sy * 1.25, (h - h * sy) / 0.2]])
            img = np.dstack([cv2.warpAffine(np.ascontiguousarray(ph[..., b]), M, (n, n), flags=cv2.INTER_LINEAR | cv2.WARP_INVERSE_MAP) for b in range(4)])
        else:
            img = np.ascontiguousarray(np.moveaxis(np.load(a.dir / "x.npy", mmap_mode="r")[:4], 0, 2))
        img.tofile(d / "photo.tmp")
        np.array(np.load(a.dir / "x.npy", mmap_mode="r")[4]).tofile(d / "height.tmp")
        harness.run("classes", a, out, d / "photo.tmp", d / "height.tmp")
        (d / "photo.tmp").unlink()
    return np.fromfile(out, np.uint8).reshape(a.px, a.px)


if __name__ == "__main__":
    for a in areas(sys.argv[2]):
        if not (a.dir / "g.npz").exists() or not (a.dir / "y.npz").exists() or a.id == "lexington_us":
            continue
        px = run(a, sys.argv[1])
        lut = np.full(256, 254, np.uint8)
        for k, v in PX.items():
            lut[k] = v
        pr = lut[px]
        g = np.load(a.dir / "g.npz")
        t = g["t"]
        ct = np.full(t.shape, 255, np.uint8)
        ct[(t > 0) & ((t & ~np.uint16(31)) == 0)] = 0
        for i in (5, 6):
            ct[t == 1 << i] = i - 4
        k = (ct != 255) & (px != 255) & (px != 1)
        lot = np.load(a.dir / "y.npz")["lot"] > 0
        for name, m in (("all", k), ("yards", k & lot), ("yards, open sky", k & lot & ~g["high"])):
            if m.sum() > 5000:
                said = m & (pr != 254)
                iou = [((pr == i) & (ct == i) & m).sum() / max(1, (((pr == i) | (ct == i)) & m).sum()) for i in range(3)]
                print(f"{sys.argv[1]:14s} {a.id:16s} {name:16s} right {(pr[m] == ct[m]).mean():.3f} where said {(pr[said] == ct[said]).mean():.3f} said {said.sum() / m.sum():.2f} IoU paved {iou[0]:.2f} green {iou[1]:.2f} water {iou[2]:.2f}")
