"""Lot-line barrier classifier: fence or wall, hedge, or nothing, per 4 m lot-line segment.

Features: fences.cloud_feats (point cloud on and beside the line, photo vegetation and brightness step, the old nDSM
rule). Labels come from the sources only (OSM barriers, Swiss AV walls, BGT fences and walls): a segment a source
line runs along is a positive of that kind. No source maps every barrier, so the other segments are unlabelled, not
negatives: the classifier learns "looks like a mapped barrier" (positive vs unlabelled), and the threshold where its
calls stop being right comes from one spot-check sheet across score bands (review sheet, numbered crops).

python tools/property/edges.py features     places/<id>/edge_feats.pkl
python tools/property/edges.py train        runs/edges_v1/model.pkl; recall of source barriers per place, held out
python tools/property/edges.py sheet        review/edges.jpg (+ .json): 30 unlabelled segments across score bands
"""

import argparse
import json
import pickle
import random
import sys
import time
import warnings
from collections import Counter
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, SIZE, places, split_of  # noqa: E402
from fences import CF, SEG, cloud_feats  # noqa: E402

RUN = DATA / "runs" / "edges_v1"
SRC_OK = ("osm", "av", "bgt", "bdtopo")


def _rasters(p):
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    meta = json.load(open(p.dir / "in_meta.json"))
    r, g, b, nir = (np.asarray(ph[..., i], np.float32) for i in range(4))
    veg = ((nir - r) / (nir + r + 1e-3) > 0.15) if meta["nir"] else ((2 * g - r - b) / (r + g + b + 1e-3) > 0.04)
    gray = ((r + g + b) / 3).astype(np.uint8)
    nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
    return nd, veg, gray


def segments(lots):
    """Unique 4 m segments of the lot boundaries: [(LineString, lot index)]."""
    from shapely.geometry import LineString

    seen, out = set(), []
    for i, g in enumerate(lots):
        g = g if g.geom_type == "Polygon" else max(g.geoms, key=lambda q: q.area)
        ring = np.asarray(g.exterior.coords)
        for a, b in zip(ring[:-1], ring[1:]):
            seg = LineString([a, b])
            if seg.length < 1.0:
                continue
            k = max(1, int(round(seg.length / SEG)))
            for j in range(k):
                part = LineString([seg.interpolate(j / k, normalized=True).coords[0], seg.interpolate((j + 1) / k, normalized=True).coords[0]])
                key = tuple(np.round(sorted([part.coords[0], part.coords[1]]), 1).ravel())
                if key not in seen:
                    seen.add(key)
                    out.append((part, i))
    return out


def features():
    from clouds import Cloud
    from shapely.geometry import box
    from shapely.strtree import STRtree

    for p in places():
        if not (p.dir / "cloud_off.npy").exists():
            print(p.id, "no cloud yet")
            continue
        t0 = time.time()
        tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
        bt = STRtree([g for g, _ in tr["buildings"]])
        lots = [g for g, a in tr["lots"] if not g.is_empty and (a["is_lot"] or len(bt.query(g, predicate="intersects")))]
        lots = [g for g in lots if g.intersects(box(0, 0, SIZE, SIZE)) and g.area < 20000]
        src = [(g, a["type"], a["src"].split(":")[0]) for g, a in tr["yard"] if a["type"] in ("fence", "wall", "hedge") and a["src"].split(":")[0] in SRC_OK]
        st = STRtree([g.buffer(1.0) for g, _, _ in src]) if src else None
        cl = Cloud(p)
        nd, veg, gray = _rasters(p)
        rows = []
        for line, li in segments(lots):
            f = cloud_feats(line, cl, nd, veg, gray)
            if f is None:
                continue
            lab = None
            if st is not None:
                for j in st.query(line):
                    g, ty, s = src[j]
                    if line.intersection(g.buffer(1.0)).length > 0.5 * line.length:
                        lab = ("hedge" if ty == "hedge" else "fence_or_wall", s)
                        break
            c = line.interpolate(0.5, normalized=True)
            rows.append({"line": list(line.coords), "x": c.x, "y": c.y, "f": f, "label": lab})
        pickle.dump(rows, open(p.dir / "edge_feats.pkl", "wb"))
        print(p.id, len(rows), "segments", Counter(r["label"][0] if r["label"] else None for r in rows), f"{time.time() - t0:.0f}s", flush=True)


def _X(rows):
    return np.array([[r["f"][k] for k in CF] for r in rows], np.float32)


def train():
    from sklearn.ensemble import HistGradientBoostingClassifier

    data = {p.id: pickle.load(open(p.dir / "edge_feats.pkl", "rb")) for p in places() if (p.dir / "edge_feats.pkl").exists()}
    RUN.mkdir(parents=True, exist_ok=True)

    def fit(ids):
        rows = [r for pid in ids for r in data[pid]]
        X = _X(rows)
        y = np.array([0 if not r["label"] else (1 if r["label"][0] == "fence_or_wall" else 2) for r in rows])
        return HistGradientBoostingClassifier(max_iter=300, learning_rate=0.05, max_leaf_nodes=31, class_weight="balanced", random_state=0).fit(X, y)

    # Held out by place: train on the others; rank this place's segments and compare with the old nDSM rule at the
    # same share of segments flagged (sources are incomplete, so recall of source-mapped barriers is the measure).
    from sklearn.metrics import roc_auc_score

    print("held-out place: recall of its source-mapped barriers when flagging as many segments as the old nDSM rule")
    for pid in data:
        rows = data[pid]
        lab = np.array([bool(r["label"]) for r in rows])
        if lab.sum() < 30:
            continue
        m = fit([q for q in data if q != pid])
        P = m.predict_proba(_X(rows))
        bar = P[:, 1:].sum(1)
        old = np.array([max(r["f"]["fs_dsm"], r["f"]["hs_dsm"]) >= 0.45 for r in rows])
        thr = np.quantile(bar, 1 - old.mean())
        new = bar >= thr
        kind_ok = np.mean([(P[i, 1] >= P[i, 2]) == (r["label"][0] == "fence_or_wall") for i, r in enumerate(rows) if r["label"]])
        print(f"  {pid:18s} n={len(rows):6d} source={lab.sum():5d} flagged {old.mean():.0%}: recall new {new[lab].mean():.0%} vs old {old[lab].mean():.0%} | "
              f"AUC new {roc_auc_score(lab, bar):.2f} vs old-share {roc_auc_score(lab, [max(r['f']['fs_dsm'], r['f']['hs_dsm']) for r in rows]):.2f} | fence-vs-hedge right {kind_ok:.0%}")
    m = fit(list(data))
    pickle.dump({"model": m, "feats": CF}, open(RUN / "model.pkl", "wb"))
    for pid, rows in data.items():
        P = m.predict_proba(_X(rows))
        for r, q in zip(rows, P):
            r["p"] = q.tolist()
        pickle.dump(rows, open(places(pid)[0].dir / "edge_feats.pkl", "wb"))


def sheet(seed=0):
    """Spot check of the lidar lot-edge calls in the fused JSON: 12 fence_or_wall, 6 hedge and 6 none, spread over the
    places, each an 8 m crop of the photo with the segment drawn (magenta) and its call."""
    from label import photo_crop

    rng = random.Random(seed)
    pool = {"fence_or_wall": [], "hedge": [], "none": []}
    allp = {p.id: p for p in places()}
    for pid in allp:
        f = DATA / "out" / f"{pid}.json"
        if not f.exists():
            continue
        doc = json.load(open(f))
        for pr in doc["properties"]:
            for e in pr["lot"]["edges"]:
                if e["src"] == "lidar+photo" and e["kind"] in pool:
                    pool[e["kind"]].append((pid, e))
    pick = []
    for k, n in (("fence_or_wall", 12), ("hedge", 6), ("none", 6)):
        by = defaultdict_list(pool[k])
        for pid in sorted(by):
            pick += [(k, x) for x in rng.sample(by[pid], min(len(by[pid]), max(1, n // len(by))))]
    tile, cols = 220, 6
    rows_n = (len(pick) + cols - 1) // cols
    img = np.full((rows_n * (tile + 4), cols * (tile + 4), 3), 255, np.uint8)
    meta = {}
    for i, (k, (pid, e)) in enumerate(pick):
        p = allp[pid]
        sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
        (xa, ya), (xb, yb) = e["line"][0], e["line"][-1]
        cx, cy, h = (xa + xb) / 2, (ya + yb) / 2, 4.0
        crop = np.array(photo_crop(p, cx - h - sdx, cy - h - sdy, cx + h - sdx, cy + h - sdy, 0.05))
        crop = cv2.resize(crop, (tile, tile), interpolation=cv2.INTER_AREA)
        q = tile / (2 * h)
        pts = np.array([[(x - (cx - h)) * q, ((cy + h) - y) * q] for x, y in e["line"]], np.int32)
        cv2.polylines(crop, [pts], False, (255, 0, 255), 1, cv2.LINE_AA)
        rr, cc = divmod(i, cols)
        img[rr * (tile + 4):rr * (tile + 4) + tile, cc * (tile + 4):cc * (tile + 4) + tile] = crop
        lbl = f"{i} {pid[:2]} {k[:5]} {e['height_m'] or ''}"
        for col, th in (((0, 0, 0), 3), ((255, 255, 0), 1)):
            cv2.putText(img, lbl, (cc * (tile + 4) + 3, rr * (tile + 4) + 16), cv2.FONT_HERSHEY_SIMPLEX, 0.45, col, th, cv2.LINE_AA)
        meta[i] = {"place": pid, "kind": k, "line": e["line"]}
    out = DATA / "review"
    out.mkdir(parents=True, exist_ok=True)
    cv2.imwrite(str(out / "edges.jpg"), cv2.cvtColor(img, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])
    json.dump(meta, open(out / "edges.json", "w"), indent=1)
    print(out / "edges.jpg", len(pick))


def defaultdict_list(items):
    out = {}
    for pid, e in items:
        out.setdefault(pid, []).append((pid, e))
    return out


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["features", "train", "sheet"])
    a = ap.parse_args()
    {"features": features, "train": train, "sheet": sheet}[a.step]()
