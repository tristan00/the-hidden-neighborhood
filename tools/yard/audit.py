import argparse
import sys
from pathlib import Path

import cv2
import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
import yardnet as net
from targets import A, AREAS

THINGS = {"house": 45, "outbuilding": 4, "driveway": 8, "parking": 30, "walk": 4, "patio": 4, "deck": 4, "pool": 5}


def pieces(mask, least):
    n, lab, st, _ = cv2.connectedComponentsWithStats(mask.astype(np.uint8), connectivity=4)
    return lab, st, [i for i in range(1, n) if st[i, 4] * 0.04 >= least]


def matched(pred, true, least):
    lp, sp, ip = pieces(pred, least)
    lt, st, it = pieces(true, least)
    hit = 0
    for i in it:
        x, y, w, h, a = st[i]
        box = (slice(y, y + h), slice(x, x + w))
        mine = lt[box] == i
        under = np.bincount(lp[box][mine], minlength=1)
        under[0] = 0
        if len(under) > 1 and under.max():
            j = under.argmax()
            hit += under[j] / (a + sp[j, 4] - under[j]) >= 0.5
    return hit, len(it), len(ip)


@torch.no_grad()
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", required=True)
    ap.add_argument("--split", default="test")
    ap.add_argument("--naip", action="store_true")
    a = ap.parse_args()
    model = net.UNet().to(net.DEV)
    model.load_state_dict(torch.load(net.RUNS / a.name / "tuned.pt"))
    model.eval()
    rows, loose = {}, {}
    for s in net.ready(a.split):
        g = s.id[:2]
        if a.naip and not (s.dir / "naip.npy").exists():
            continue
        x, y = net.planes(s, a.naip)
        for way in ("all inputs", "no outlines"):
            q = x.copy()
            if way == "no outlines":
                q[7] = 0
            o = net.predict(model, q)
            p, t = o[:net.K].argmax(0).cpu().numpy(), y["t"]
            for c in THINGS:
                if c not in net.SURE.get(g, ()):
                    continue
                bit = A[c]
                true = (t > 0) & ((t & ~bit) == 0)
                mine = np.isin(p, [i for i in range(net.K) if bit >> i & 1])
                judged = (t > 0) & (true | ((t & bit) == 0))
                r = rows.setdefault((c, way, g), np.zeros(3))
                r += matched(mine & judged, true, THINGS[c])
            if way == "all inputs" and g == "os":
                for c in ("shed", "garage"):
                    mine = p == AREAS.index(c)
                    loose[c] = (len(pieces(mine, 4)[2]), len(pieces(mine & (t > 0), 4)[2]))
            del o
    print("one match per object, half overlap (found / right)")
    for c in THINGS:
        for way in ("all inputs", "no outlines"):
            by = {g: r for (k, w, g), r in rows.items() if k == c and w == way}
            if by:
                f = lambda r: f"{r[0] / max(r[1], 1):4.0%}/{r[0] / max(r[2], 1):4.0%}"
                print(f"{c:12s} {way:12s} all {f(sum(by.values()))}   " + "  ".join(f"{g} {f(r)} of {int(r[1])}" for g, r in by.items()))
    for c, (made, seen) in loose.items():
        print(f"{c}: {made} made, of which only {seen} stand on labelled ground")


if __name__ == "__main__":
    main()
