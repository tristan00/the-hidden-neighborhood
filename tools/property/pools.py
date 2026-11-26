"""Second check on detector pools: is the box really water at ground level?

OWLv2's pool boxes are right 85 % of the time in Tournefeuille (a summer photo full of pools) but in Uster's winter
photo only 29 % of its confident boxes are AV pools, and in Houten and Hiltrup (few pools) most are ponds, blue
tarps, trampolines and cars. Water has a signature that does not depend on the region:
  - lidar: water returns few points (laser light is absorbed or reflected away), so the box is a hole in the cloud,
    or delivered as class 9;
  - height: a pool's surface sits at ground level (an above-ground pool about 1 m up), never 2-4 m like a roof;
  - photo: blue or cyan, dark in near-infrared.
A classifier on those features plus the detector scores, trained on the places whose sources map every pool (Swiss
AV, Tournefeuille's OSM pools), scored on the other place (never seen), decides which boxes become pools in fuse.py.

python tools/property/pools.py features   places/<id>/pool_feats.pkl
python tools/property/pools.py train      runs/pools_v1/model.pkl
"""

import argparse
import json
import pickle
import sys
import warnings
from collections import Counter
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, EVAL, PX, RES, SIZE, places  # noqa: E402

RUN = DATA / "runs" / "pools_v1"
COMPLETE = {"uster_ch", "tournefeuille_fr"}  # sources that map (nearly) every pool
PF = ["owl", "rclip", "area", "aspect", "blue", "sat", "bright", "nir", "ndvi", "nd50", "nd90", "ring_nd50", "dens_ratio",
      "water_cls", "low_share", "in_building"]


def _px(x0, y0, x1, y1):
    return slice(max(0, int((SIZE - y1) / RES)), min(PX, int((SIZE - y0) / RES) + 1)), slice(max(0, int(x0 / RES)), min(PX, int(x1 / RES) + 1))


def box_feats(d, ph, nd, tb, cl, nir_ok):
    x0, y0, x1, y1 = d["box"]
    w, h = x1 - x0, y1 - y0
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    ix0, iy0, ix1, iy1 = cx - 0.3 * w, cy - 0.3 * h, cx + 0.3 * w, cy + 0.3 * h  # inner 60 %
    rs, cs = _px(ix0, iy0, ix1, iy1)
    P = np.asarray(ph[rs, cs], np.float32).reshape(-1, 4)
    if len(P) == 0:
        return None
    r, g, b, n = P.T
    mx, mn = P[:, :3].max(1), P[:, :3].min(1)
    f = {"owl": d["owl"], "rclip": d.get("rclip") if d.get("rclip") is not None else -1.0, "area": w * h, "aspect": max(w, h) / max(0.1, min(w, h)),
         "blue": float(np.mean((b - (r + g) / 2) / 255)), "sat": float(np.mean((mx - mn) / (mx + 1))), "bright": float(np.mean(mx) / 255),
         "nir": float(np.mean(n) / 255) if nir_ok else np.nan, "ndvi": float(np.mean((n - r) / (n + r + 1))) if nir_ok else np.nan}
    v = np.asarray(nd[rs, cs], np.float32).ravel()
    f["nd50"], f["nd90"] = float(np.median(v)), float(np.percentile(v, 90))
    ors, ocs = _px(x0 - 2, y0 - 2, x1 + 2, y1 + 2)
    ring = np.asarray(nd[ors, ocs], np.float32)
    f["ring_nd50"] = float(np.median(ring))
    f["in_building"] = float(np.asarray(tb[_px(x0, y0, x1, y1)]).mean() > 0) if tb is not None else 0.0
    xy, hh, c, _, _ = cl.window(x0 - 3, y0 - 3, x1 + 3, y1 + 3)
    ins = (xy[:, 0] >= ix0) & (xy[:, 0] < ix1) & (xy[:, 1] >= iy0) & (xy[:, 1] < iy1)
    outr = ~((xy[:, 0] >= x0) & (xy[:, 0] < x1) & (xy[:, 1] >= y0) & (xy[:, 1] < y1))
    a_in = max(0.25, (ix1 - ix0) * (iy1 - iy0))
    a_out = max(1.0, (w + 6) * (h + 6) - w * h)
    f["dens_ratio"] = float((ins.sum() / a_in) / max(0.1, outr.sum() / a_out))
    f["water_cls"] = float(np.mean(c[ins] == 9)) if ins.any() else 0.0
    f["low_share"] = float(np.mean(hh[ins] < 0.4)) if ins.any() else 0.0
    return f


def features(only=None):
    from clouds import Cloud
    from shapely.geometry import box
    from shapely.strtree import STRtree

    for p in places(only):
        if not (p.dir / "cloud_off.npy").exists():
            print(p.id, "no cloud yet")
            continue
        dets = [d for d in pickle.load(open(p.dir / "detections.pkl", "rb")) if d["cls"] == "pool" and d["owl"] >= 0.08]
        tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
        pools = [g for g, a in tr["yard"] if a["type"] == "pool" and g.geom_type.endswith("Polygon")]
        t = STRtree(pools) if pools else None
        ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
        nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
        tb = np.load(p.dir / "tg_build.npy", mmap_mode="r")
        nir_ok = json.load(open(p.dir / "in_meta.json"))["nir"]
        cl = Cloud(p)
        rows = []
        for d in dets:
            f = box_feats(d, ph, nd, tb, cl, nir_ok)
            if f is None:
                continue
            g = box(*d["box"])
            f["match"] = bool(t is not None and any(pools[j].intersects(g) for j in t.query(g)))
            f["box"] = d["box"]
            rows.append(f)
        if p.id in EVAL and rows and (RUN / "model.pkl").exists():  # a novel place: score with the trained verifier
            m = pickle.load(open(RUN / "model.pkl", "rb"))
            X = np.nan_to_num(np.array([[r[k] for k in m["feats"]] for r in rows], np.float32), nan=-1.0)
            for r, q in zip(rows, m["model"].predict_proba(X)[:, 1]):
                r["p"] = float(q)
        pickle.dump(rows, open(p.dir / "pool_feats.pkl", "wb"))
        print(p.id, len(rows), "boxes", sum(r["match"] for r in rows), "on source pools", flush=True)


def train():
    from sklearn.ensemble import HistGradientBoostingClassifier

    data = {p.id: pickle.load(open(p.dir / "pool_feats.pkl", "rb")) for p in places() if (p.dir / "pool_feats.pkl").exists()}
    RUN.mkdir(parents=True, exist_ok=True)
    X_ = lambda rows: np.nan_to_num(np.array([[r[k] for k in PF] for r in rows], np.float32), nan=-1.0)  # noqa: E731  (no NIR in Uster)

    def fit(ids):
        rows = [r for pid in ids for r in data[pid]]
        return HistGradientBoostingClassifier(max_iter=200, learning_rate=0.05, max_leaf_nodes=15, random_state=0).fit(
            X_(rows), np.array([r["match"] for r in rows]))

    have = [q for q in COMPLETE if q in data]
    for test in have:
        m = fit([q for q in have if q != test])
        rows = data[test]
        pr = m.predict_proba(X_(rows))[:, 1]
        y = np.array([r["match"] for r in rows])
        owl = np.array([r["owl"] for r in rows])
        print(f"{test} held out ({y.sum()} of {len(y)} boxes on source pools):")
        for t in (0.3, 0.5, 0.7):
            k = pr >= t
            print(f"   p>={t}: kept {k.sum():4d}, precision {y[k].mean() if k.any() else 0:.0%}, recall {y[k].sum() / max(1, y.sum()):.0%}")
        k = owl >= 0.4
        print(f"   old rule owl>=0.4: kept {k.sum():4d}, precision {y[k].mean():.0%}, recall {y[k].sum() / max(1, y.sum()):.0%}")
    m = fit(have)
    pickle.dump({"model": m, "feats": PF}, open(RUN / "model.pkl", "wb"))
    for pid, rows in data.items():
        pr = m.predict_proba(X_(rows))[:, 1]
        print(f"{pid:18s} boxes {len(rows):4d}  kept at p>=0.5: {int((pr >= 0.5).sum())} (on source pools {sum(r['match'] for r, q in zip(rows, pr) if q >= 0.5)})")
        for r, q in zip(rows, pr):
            r["p"] = float(q)
        pickle.dump(rows, open(places(pid)[0].dir / "pool_feats.pkl", "wb"))


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["features", "train"])
    ap.add_argument("--place")
    a = ap.parse_args()
    features(a.place) if a.step == "features" else train()
