"""Gather every run's metrics into tables for the report: per run, per region, and how the metrics relate.

python tools/lots/results.py            prints Markdown tables
python tools/lots/results.py --stats    dataset figures (lots and area per region and split)
"""

import argparse
import json
import sys
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, RES, SIZE, areas  # noqa: E402

COLS = ["lot_score", "pq", "sq", "rq", "bf1_1m", "bf1_2m", "shared_f1_1m", "lot_iou", "boundary_iou", "miou", "recall_75", "area_err", "merged", "split"]
SHORT = {"lot_score": "score", "shared_f1_1m": "shared F1 1m", "bf1_1m": "BF1 1m", "bf1_2m": "BF1 2m", "lot_iou": "lot IoU",
         "boundary_iou": "line IoU", "recall_75": "found @0.75", "area_err": "area err"}


def runs(prefix=None):
    out = {}
    for p in sorted((DATA / "runs").glob("*/metrics.json")):
        if prefix and not p.parent.name.startswith(prefix):
            continue
        out[p.parent.name] = json.load(open(p))
    return out


def table(rs, cols=COLS, by_region=False):
    head = ["run", "train s"] + [SHORT.get(c, c) for c in cols]
    L = ["| " + " | ".join(head) + " |", "|" + "---|" * len(head)]
    for name, r in rs.items():
        if by_region:
            for aid, s in r["areas"].items():
                L.append(f"| {name} / {aid} | {r['train_s']} | " + " | ".join(f"{s[c]:.2f}" for c in cols) + " |")
        else:
            m = r["mean"]
            L.append(f"| {name} | {r['train_s']} | " + " | ".join(f"{m[c]:.2f}" for c in cols) + " |")
    return "\n".join(L)


def correlations(rs, cols=COLS):
    rows = [[s[c] for c in cols] for r in rs.values() for s in r["areas"].values()]
    if len(rows) < 3:
        return ""
    M = np.corrcoef(np.array(rows).T)
    L = ["| | " + " | ".join(SHORT.get(c, c) for c in cols) + " |", "|" + "---|" * (len(cols) + 1)]
    for i, c in enumerate(cols):
        L.append(f"| {SHORT.get(c, c)} | " + " | ".join(f"{M[i, j]:+.2f}" for j in range(len(cols))) + " |")
    return f"{len(rows)} run-areas.\n\n" + "\n".join(L)


def stats():
    L = ["| region | split | areas | km² | 128 m tiles | lots | median lot m² |", "|---|---|---|---|---|---|---|"]
    for reg in ("nl", "fr", "us", "au"):
        for split in ("train", "val", "test"):
            ars = areas(split, reg)
            n, sizes = 0, []
            for a in ars:
                lot = np.load(a.dir / "labels.npz")["lot"]
                c = np.bincount(lot.ravel())[1:]
                c = c[c > 0]
                n += len(c)
                sizes.append(c * RES * RES)
            km2 = len(ars) * (SIZE / 1000) ** 2
            L.append(f"| {reg} | {split} | {len(ars)} | {km2:.0f} | {int(km2 / 0.128 ** 2)} | {n} | {np.median(np.concatenate(sizes)):.0f} |")
    return "\n".join(L)


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--stats", action="store_true")
    ap.add_argument("--prefix")
    ap.add_argument("--regions", action="store_true")
    a = ap.parse_args()
    if a.stats:
        print(stats())
    else:
        rs = runs(a.prefix)
        print(table(rs, by_region=a.regions))
        print()
        print(correlations(rs))
