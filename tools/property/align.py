"""How far the inputs are offset from each other: the shift (metres) that best lines up the elevation's buildings
(nDSM > 2.5 m) and the photo's edges with the Overture footprints, searched over +-4 m at 0.2 m steps on the middle
of the place. Applied by inputs.py when large (`shift_*` in in_meta.json)."""

import sys
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import PX, RES, places  # noqa: E402

R = int(4 / RES)


def best_shift(a, b):
    """(dy, dx) in pixels moving `a` onto `b` that maximises their correlation (both float, same shape)."""
    a = (a - a.mean()) / (a.std() + 1e-6)
    b = (b - b.mean()) / (b.std() + 1e-6)
    res = cv2.matchTemplate(np.pad(b, R, mode="constant").astype(np.float32), a.astype(np.float32), cv2.TM_CCORR)
    dy, dx = np.unravel_index(res.argmax(), res.shape)
    return dy - R, dx - R, float(res.max() / a.size)


def measure(p):
    c = slice(PX // 2 - 1500, PX // 2 + 1500)
    fp = np.load(p.dir / "in_vec.npy", mmap_mode="r")[0][c, c].astype(np.float32)
    nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")[c, c].astype(np.float32)
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")[c, c, :3].astype(np.float32).mean(2)
    ed_fp = cv2.Laplacian(cv2.GaussianBlur(fp, (0, 0), 1.5), cv2.CV_32F) ** 2
    ed_ph = cv2.Sobel(cv2.GaussianBlur(ph, (0, 0), 1.0), cv2.CV_32F, 1, 0) ** 2 + cv2.Sobel(cv2.GaussianBlur(ph, (0, 0), 1.0), cv2.CV_32F, 0, 1) ** 2
    out = {}
    for name, src, ref in (("ndsm", (nd > 2.5).astype(np.float32), fp), ("photo", np.sqrt(ed_ph), np.sqrt(ed_fp))):
        dy, dx, s = best_shift(src, ref)
        out[name] = (round(dx * RES, 1), round(-dy * RES, 1))  # metres east, north to move the source by
    return out


if __name__ == "__main__":
    for p in places(sys.argv[1] if len(sys.argv) > 1 else None):
        if (p.dir / "in_vec.npy").exists():
            print(p.id, measure(p), flush=True)
