"""Scores of a place's exported JSON (and the scene model's yard maps) against the truth, on the test quadrant (south-
east) or the val quadrant (south-west). Never trained on.

  lots       PQ, BF1 1 m, shared-line F1 1 m, merged / split shares (the lots experiment's metrics, at 0.4 m)
  buildings  footprints found (register footprint matched at IoU > 0.5) and precision; roof type accuracy (CH, DE: 8
             kinds; NL: flat vs sloped); floors MAE and share exact (rounded to the half storey); height MAE
  yard       per class trained here: pixel IoU and F1 at P > 0.5; pools as objects (found / precision)

python tools/property/score.py --scene scene_v1 [--split test]       writes DATA/out/scores_<split>.json
"""

import argparse
import importlib.util
import json
import pickle
import sys
import warnings
from collections import Counter
from pathlib import Path

import cv2
import numpy as np
from shapely.geometry import Polygon, box, shape
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, RES, SIZE, places  # noqa: E402
from targets import LOT_PX, LOT_RES, ROOFS, VALID, YARD  # noqa: E402

_spec = importlib.util.spec_from_file_location("lots_metrics", Path(__file__).parent.parent / "lots" / "metrics.py")
M = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(M)
M.RES = LOT_RES
M.BORDER = int(10 / LOT_RES)

QUAD = {"test": box(SIZE / 2, 0, SIZE, SIZE / 2), "val": box(0, 0, SIZE / 2, SIZE / 2)}


def quad_mask(split, n):
    m = np.zeros((n, n), bool)
    h = n // 2
    if split == "test":
        m[h:, h:] = True
    else:
        m[h:, :h] = True
    return m


def poly(rings):
    return Polygon(rings[0], rings[1:]).buffer(0)


def score_lots(p, doc, split):
    z = np.load(p.dir / "tg_lot.npz")
    cls, ids = z["cls"].copy(), z["ids"]
    cls[~quad_mask(split, LOT_PX)] = 255
    pred = np.zeros((LOT_PX, LOT_PX), np.int32)
    for i, pr in enumerate(sorted(doc["properties"], key=lambda q: -q["lot"]["area_m2"]), start=1):
        g = poly(pr["lot"]["polygon"])
        xy = np.asarray(g.exterior.coords)
        pts = np.round(np.stack([xy[:, 0] / LOT_RES, (SIZE - xy[:, 1]) / LOT_RES], 1) * 8).astype(np.int32)
        cv2.fillPoly(pred, [pts], i, shift=3)
    # metrics.score wants class probabilities; give it the predicted instances through a fake 3-channel map whose
    # instance step reproduces them exactly (each lot a core, no boundary).
    prob = np.zeros((3, LOT_PX, LOT_PX), np.float32)
    prob[0] = (pred == 0).astype(np.float32)
    prob[1] = 1 - prob[0]
    orig = M.instances
    M.instances = lambda prob_, t=0.5, min_px=0: pred
    try:
        s, _ = M.score(prob, cls, ids, 0.5)
    finally:
        M.instances = orig
    return {k: round(float(s[k]), 3) for k in ("lot_score", "pq", "bf1_1m", "shared_f1_1m", "merged", "split", "lot_iou")} | {"true_lots": s["true_lots"]}


def score_buildings(p, doc, split):
    t = pickle.load(open(p.dir / "truth.pkl", "rb"))
    Q = QUAD[split]
    truth = [(g, a) for g, a in t["buildings"] if g.area >= 15 and Q.contains(g.representative_point())]
    pred = []
    for pr in doc["properties"]:
        pred += pr["buildings"]
    pred += doc["unassigned"]["buildings"]
    pred = [(poly(b["footprint"]), b) for b in pred if b["area_m2"] >= 15]
    pred = [(g, b) for g, b in pred if Q.contains(g.representative_point())]
    tree = STRtree([g for g, _ in pred]) if pred else None
    matched, used = [], set()
    for g, a in truth:
        best, bi = 0.0, None
        for j in (tree.query(g) if tree is not None else []):
            if j in used:
                continue
            q = pred[j][0]
            iou = g.intersection(q).area / max(1e-6, g.union(q).area)
            if iou > best:
                best, bi = iou, j
        if bi is not None and best > 0.5:
            used.add(bi)
            matched.append((a, pred[bi][1]))
    s = {"truth": len(truth), "pred": len(pred), "found": round(len(matched) / max(1, len(truth)), 3),
         "precision": round(len(matched) / max(1, len(pred)), 3)}
    rt = [(a["roof"], b["roof"]["type"]) for a, b in matched if a.get("roof")]
    if rt:
        if any(r == "sloped" for r, _ in rt):
            ok = [(r == "flat") == (q == "flat") for r, q in rt]
            s["roof_flat_vs_sloped_acc"] = round(float(np.mean(ok)), 3)
            s["roof_n"] = len(rt)
        else:
            s["roof_acc"] = round(float(np.mean([r == q for r, q in rt])), 3)
            s["roof_flat_vs_sloped_acc"] = round(float(np.mean([(r == "flat") == (q == "flat") for r, q in rt])), 3)
            s["roof_n"] = len(rt)
            conf = Counter(rt)
            s["roof_per_type"] = {r: f"{sum(n for (a, b), n in conf.items() if a == r and b == r)}/{sum(n for (a, b), n in conf.items() if a == r)}"
                                  for r in ROOFS if any(a == r for a, _ in rt)}
    fl = [(float(a["floors"]), b["floors"]["value"], b["floors"]["raw"]) for a, b in matched if a.get("floors") and a.get("floors_src") != "3dbag_estimate"]
    if fl:
        f = np.array(fl)
        s["floors_n"] = len(fl)
        s["floors_mae"] = round(float(np.abs(f[:, 2] - f[:, 0]).mean()), 2)
        s["floors_exact"] = round(float(np.mean(f[:, 1] == f[:, 0])), 3)
        s["floors_within_half"] = round(float(np.mean(np.abs(f[:, 1] - f[:, 0]) <= 0.5)), 3)
    hs = [(a["height"], b["height_m"]["ridge"], b["height_m"]["eave"]) for a, b in matched if a.get("height")]
    if hs:
        h = np.array(hs, float)
        col = 2 if p.id == "tournefeuille_fr" else 1  # BD TOPO's height is to the gutter
        s["height_n"] = len(hs)
        s["height_mae_m"] = round(float(np.abs(h[:, col] - h[:, 0]).mean()), 2)
    return s


def score_yard(p, scene, split):
    yp = np.load(DATA / "runs" / scene / f"{p.id}_yard.npy", mmap_mode="r")
    ty = np.load(p.dir / "tg_yard.npy", mmap_mode="r")
    q = quad_mask(split, PX)
    out = {}
    for i, name in enumerate(YARD):
        if name not in VALID[p.id]:
            continue
        pr = np.asarray(yp[i])[q] > 127
        gt = np.asarray(ty[i])[q] > 0
        tp, fp, fn = (pr & gt).sum(), (pr & ~gt).sum(), (~pr & gt).sum()
        out[name] = {"iou": round(tp / max(1, tp + fp + fn), 3), "f1": round(2 * tp / max(1, 2 * tp + fp + fn), 3), "truth_share": round(float(gt.mean()), 4)}
        if name == "pool":
            from scipy import ndimage as ndi

            gl, ng = ndi.label(gt)
            pl, npd = ndi.label(pr & (cv2.morphologyEx(pr.astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8)) > 0))
            hit_g = len(set(np.unique(gl[pr & gt])) - {0})
            hit_p = len(set(np.unique(pl[pr & gt])) - {0})
            out[name].update(objects_true=int(ng), found=round(hit_g / max(1, ng), 3), objects_pred=int(npd), precision=round(hit_p / max(1, npd), 3))
    return out


def main():
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--scene", required=True)
    ap.add_argument("--split", default="test")
    a = ap.parse_args()
    res = {}
    for p in places():
        doc = json.load(open(DATA / "out" / f"{p.id}.json"))
        res[p.id] = {"lots": score_lots(p, doc, a.split), "buildings": score_buildings(p, doc, a.split), "yard": score_yard(p, a.scene, a.split)}
        print(p.id, json.dumps(res[p.id]), flush=True)
    json.dump(res, open(DATA / "out" / f"scores_{a.split}.json", "w"), indent=1)


if __name__ == "__main__":
    main()
