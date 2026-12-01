import argparse
import sys
from pathlib import Path

import cv2
import numpy as np
import torch

sys.path.insert(0, str(Path(__file__).parent))
import yardnet as net
from targets import A, LINES


@torch.no_grad()
def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--name", required=True)
    ap.add_argument("--ckpt", default="best.pt")
    ap.add_argument("--split", default="test")
    ap.add_argument("--naip", action="store_true")
    a = ap.parse_args()
    model = net.UNet().to(net.DEV)
    p = next((net.RUNS / a.name / n for n in (a.ckpt, "tuned.pt", "model.pt") if (net.RUNS / a.name / n).exists()), net.RUNS / a.name / a.ckpt)
    state = torch.load(p, map_location=net.DEV, weights_only=True)
    model.load_state_dict({k: v[:net.NOUT] if k.startswith("head.") else v for k, v in state.items()})
    model.eval()
    rows = {}
    marks = {}
    ker = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (11, 11))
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
            pr, t = o[:net.K].argmax(0).cpu().numpy(), y["t"]
            for c in net.OBJECTS:
                if c not in net.SURE.get(g, ()):
                    continue
                bit = A[c]
                true = (t > 0) & ((t & ~bit) == 0)
                mine = np.isin(pr, [i for i in range(net.K) if (bit >> i) & 1])
                judged = (t > 0) & (true | ((t & bit) == 0))
                r = rows.setdefault((c, way, g), np.zeros(3, dtype=np.int64))
                r += net.strict_matched(mine & judged, true, net.OBJECTS[c])
            if way == "all inputs":
                known = set(y["known"].tolist())
                l, pts = np.unpackbits(y["lines"], axis=0)[:len(LINES)], np.unpackbits(y["points"], axis=0)[:8]
                m = np.concatenate([l, pts, y["solar"][None]])
                for i, c in enumerate(net.MARKS):
                    if c not in net.ACTIVE_MARKS or c not in known or m[i].sum() < 50:
                        continue
                    pred_m = (o[net.K + i] > 0.5).cpu().numpy().astype(np.uint8)
                    row = marks.setdefault(c, [0, 0, 0, 0])
                    row[0] += int((m[i] & cv2.dilate(pred_m, ker)).sum())
                    row[1] += int(m[i].sum())
                    row[2] += int((pred_m & cv2.dilate(m[i].astype(np.uint8), ker)).sum())
                    row[3] += int(pred_m.sum())
            del o
    print(f"strict audit ({a.name}/{p.name}, split={a.split}, one match per object, >=50% IoU, found/right):")
    for c in net.OBJECTS:
        for way in ("all inputs", "no outlines"):
            by = {g: r for (k, w, g), r in rows.items() if k == c and w == way}
            if by:
                fmt = lambda r: f"{r[0] / max(r[1], 1):4.0%}/{r[0] / max(r[2], 1):4.0%}"
                print(f"  {c:12s} {way:12s} all {fmt(sum(by.values()))}   " + "  ".join(f"{g} {fmt(r)} of {int(r[1])}" for g, r in sorted(by.items())))
    for c in net.ACTIVE_MARKS:
        if c in marks:
            h, n, g, made = marks[c]
            print(f"  mark {c:10s} found {h / max(n, 1):4.0%}  right {g / max(made, 1):4.0%}")


if __name__ == "__main__":
    main()
