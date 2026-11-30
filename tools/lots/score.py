import json
import sys
from pathlib import Path

import cv2
import numpy as np
from scipy.ndimage import distance_transform_edt

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, RES

TOL = 1.0


def raster(polys, size, dx=0.0, dy=0.0):
    n = int(size / RES)
    lab = np.zeros((n, n), np.int32)
    order = sorted(range(len(polys)), key=lambda i: -cv2.contourArea(np.asarray(polys[i], np.float32)))
    for i in order:
        xy = np.asarray(polys[i], float)
        px = np.round(np.stack([(xy[:, 0] - dx) / RES - 0.5, (size - (xy[:, 1] - dy)) / RES - 0.5], 1) * 16).astype(np.int32)
        cv2.fillPoly(lab, [px], i + 1, lineType=cv2.LINE_8, shift=4)
    return lab


def edges(lab):
    e = np.zeros(lab.shape, bool)
    d = lab[:-1] != lab[1:]
    e[:-1] |= d
    d = lab[:, :-1] != lab[:, 1:]
    e[:, :-1] |= d
    return e


class Tally:
    def __init__(self):
        self.tp = self.fp = self.fn = self.iou = 0.0
        self.pe = self.pok = self.ge = self.gok = 0.0
        self.homes = self.right = self.any = 0

    def add(self, pred, truth, void, homes):
        n = truth.shape[0]
        truth = np.where(void, 0, truth)
        np_, ng = pred.max() + 1, truth.max() + 1
        pa, ga = np.bincount(pred.ravel(), minlength=np_), np.bincount(truth.ravel(), minlength=ng)
        key = truth.ravel().astype(np.int64) * np_ + pred.ravel()
        uk, cnt = np.unique(key, return_counts=True)
        gi, pi = uk // np_, uk % np_
        on_void = np.bincount(pred[void], minlength=np_)
        k = (gi > 0) & (pi > 0)
        iou = np.zeros(len(uk))
        iou[k] = cnt[k] / (ga[gi[k]] + pa[pi[k]] - on_void[pi[k]] - cnt[k])
        hit = k & (iou > 0.5)
        counted = np.ones(np_, bool)
        counted[0] = False
        counted &= (pa > 0) & (on_void < 0.5 * np.maximum(pa, 1))
        self.tp += hit.sum()
        self.iou += iou[hit].sum()
        self.fn += (ga[1:] > 0).sum() - hit.sum()
        fpm = counted.copy()
        fpm[pi[hit]] = False
        self.fp += fpm.sum()
        pe, ge = edges(pred), edges(truth)
        near_void = cv2.dilate(void.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0
        ok = ~near_void
        ok[:4] = ok[-4:] = False
        ok[:, :4] = ok[:, -4:] = False
        pe, ge = pe & ok, ge & ok
        tol = TOL / RES
        if ge.any():
            dg = distance_transform_edt(~ge)
            self.pok += (dg[pe] <= tol).sum()
        if pe.any():
            dp = distance_transform_edt(~pe)
            self.gok += (dp[ge] <= tol).sum()
        self.pe += pe.sum()
        self.ge += ge.sum()
        best = {}
        for g, i in zip(gi[k], iou[k]):
            best[g] = max(best.get(g, 0.0), i)
        for x, y in homes:
            c, r = int(x / RES), int(n - y / RES)
            if not (0 <= c < n and 0 <= r < n):
                continue
            g = truth[r, c]
            if g == 0 or void[r, c]:
                continue
            self.homes += 1
            self.right += best.get(g, 0.0) >= 0.75
            self.any += best.get(g, 0.0) >= 0.5

    def merge(self, o):
        for k in vars(self):
            setattr(self, k, getattr(self, k) + getattr(o, k))

    def out(self):
        sq = self.iou / max(1, self.tp)
        rq = self.tp / max(1e-9, self.tp + 0.5 * self.fp + 0.5 * self.fn)
        p, r = self.pok / max(1, self.pe), self.gok / max(1, self.ge)
        return {"pq": sq * rq, "bf1": 2 * p * r / max(1e-9, p + r), "right": self.right / max(1, self.homes), "half": self.any / max(1, self.homes),
                "bp": p, "br": r, "lots": int(self.tp + self.fn), "pred": int(self.tp + self.fp)}


def area_squares(a, y, sq):
    k = int(a.size / sq)
    n = int(sq / RES)
    for r in range(k):
        for c in range(k):
            s = (slice(r * n, (r + 1) * n), slice(c * n, (c + 1) * n))
            yield c * sq, a.size - (r + 1) * sq, y["lot"][s], y["void"][s]


def relabel(lab):
    u, inv = np.unique(lab, return_inverse=True)
    inv = inv.reshape(lab.shape).astype(np.int32)
    return inv if u[0] == 0 else inv + 1


def score(a, rows, sq=400.0):
    y = np.load(a.dir / "y.npz")
    t = Tally()
    by = {(round(r["x"]), round(r["y"])): r for r in rows}
    base = DATA / "scores" / "rule" / f"{a.id}.json"
    for r in json.load(open(base)) if base.exists() else []:
        by[(round(r["x"]), round(r["y"]))]["homes"] = r["homes"]
    for dx, dy, lot, void in area_squares(a, y, sq):
        r = by.get((round(dx), round(dy)))
        if r is None or (lot > 0).mean() < 0.1:
            continue
        homes = [(np.mean([p[0] for p in h]) - dx, np.mean([p[1] for p in h]) - dy) for h in r["homes"]]
        t.add(raster(r["lots"], sq, dx, dy), relabel(lot), void > 0, homes)
    return t


def table(results):
    print(f"{'area':24s} " + " ".join(f"{k:>6s}" for k in ("pq", "bf1", "right", "half", "bp", "br", "lots", "pred")))
    tot = []
    for name, t in results.items():
        o = t.out()
        tot.append(o)
        print(f"{name:24s} " + " ".join(f"{v:6.3f}" if isinstance(v, float) else f"{v:6d}" for v in o.values()))
    print(f"{'mean':24s} " + " ".join(f"{np.mean([o[k] for o in tot]):6.3f}" for k in ("pq", "bf1", "right", "half", "bp", "br")))


if __name__ == "__main__":
    from common import areas
    import harness

    name = sys.argv[1]
    out = DATA / "scores" / name
    out.mkdir(parents=True, exist_ok=True)
    res = {}
    for a in areas(sys.argv[2] if len(sys.argv) > 2 else "test"):
        if not (a.dir / "y.npz").exists():
            continue
        f = out / f"{a.id}.json"
        if not f.exists():
            harness.run(name, a, 400, f)
        res[a.id] = score(a, json.load(open(f)))
    table(res)
