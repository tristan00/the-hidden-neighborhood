"""Train the area describer's per-building models (crates/area_describer/src/models.rs) on its own features.

The describer's features are dumped (AREA_DESCRIBER_DUMP, models off) from five 800 m squares in each training place
(common.PLACES: the centre and four squares 500 m off it on the diagonals), matched to the registers there
(truth.pkl: best overlap of half the smaller footprint, each register building once) and fitted with scikit-learn's
HistGradientBoosting. The trees are written as JSON into crates/area_describer/models/, which the crate compiles in.
The novel places (common.EVAL) are never used; they are scored by compare.py.

  roof     classes flat, gable, hip, shed, complex (half-hip and pyramid count as hip, mansard as complex); labels from
           NRW LoD2 (hiltrup_de) and swissBUILDINGS3D (uster_ch). Validation: train on one place, score the other.
  storeys  regression on register storeys: GWR (uster_ch), MA assessor (needham_us), BD TOPO (tournefeuille_fr).
           Validation: each place left out in turn (its own country's flag then never seen), and a quadrant split
           (north half train, south half test) inside each place.

python tools/property/describer_models.py dump      runs target/release/area_describer.exe over the squares
python tools/property/describer_models.py train     validation scores, then models/roof.json, models/storeys.json
"""

import argparse
import json
import math
import os
import pickle
import subprocess
import sys
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from shapely.geometry import Polygon
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, SIZE, places  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
EXE = Path(os.environ.get("AREA_DESCRIBER_EXE", ROOT / "target" / "release" / "area_describer.exe"))
MODELS = ROOT / "crates" / "area_describer" / "models"
WORK = DATA.parent / "areas" / "train"
R_EARTH = 6371008.8
SQ = 800.0
OFFSETS = [(0, 0), (-500, -500), (500, -500), (-500, 500), (500, 500)]
ROOF_CLASSES = ["flat", "gable", "hip", "shed", "complex"]
ROOF_MAP = {"flat": "flat", "gable": "gable", "hip": "hip", "half_hip": "hip", "pyramid": "hip", "shed": "shed", "complex": "complex", "mansard": "complex"}
ROOF_TRUTH = {"hiltrup_de", "uster_ch"}
FLOOR_SRC = {"gwr", "ma_assessor", "bdtopo"}
NOT_ROOF = {"is_us", "is_ch", "is_fr", "is_de", "is_nl", "eave", "storey_cut", "storeys_rule"}


def squares():
    out = []
    for p in places():
        for dx, dy in OFFSETS:
            lat, lon = p.ll(SIZE / 2 + dx, SIZE / 2 + dy)
            out.append((p, f"{p.id}_{dx:+d}_{dy:+d}", lat, lon))
    return out


def dump(workers=4):
    def run(job):
        p, name, lat, lon = job
        d = WORK / "dump" / name
        if (d / "buildings.jsonl").exists():
            return name, "have"
        d.mkdir(parents=True, exist_ok=True)
        env = dict(os.environ, AREA_DESCRIBER_DUMP=str(d), AREA_DESCRIBER_NO_MODELS="1")
        t = time.time()
        r = subprocess.run([str(EXE), f"{lat:.6f}", f"{lon:.6f}", str(int(SQ)), str(d / "area.json")], env=env, capture_output=True, text=True)
        return name, r.returncode, f"{time.time() - t:.0f}s", r.stderr.strip().splitlines()[-1:] if r.stderr else ""

    with ThreadPoolExecutor(workers) as ex:
        for res in ex.map(run, squares()):
            print(*res, flush=True)


def to_place(p, lat0, lon0):
    """Square metres (SW corner origin, equirectangular about lat0, lon0) -> the place's local metres."""
    def f(xy):
        a = np.asarray(xy, float).reshape(-1, 2)
        lon = lon0 + np.degrees((a[:, 0] - SQ / 2) / (R_EARTH * math.cos(math.radians(lat0))))
        lat = lat0 + np.degrees((a[:, 1] - SQ / 2) / R_EARTH)
        x, y = p.to_local(lon, lat)
        return np.stack([x, y], 1)
    return f


def rows():
    """(place id, truth index, x, y, kind, feature dict, truth attributes) per matched building, each register
    building once (the first square that holds it)."""
    names = None
    out, seen = [], set()
    truth = {}
    for p, name, lat, lon in squares():
        f = WORK / "dump" / name / "buildings.jsonl"
        if not f.exists():
            print("missing dump", name)
            continue
        if p.id not in truth:
            tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
            reg = [(g.buffer(0), a) for g, a in tr["buildings"]]
            reg = [(g, a) for g, a in reg if not g.is_empty and g.area >= 20]
            truth[p.id] = (reg, STRtree([g for g, _ in reg]))
        reg, tree = truth[p.id]
        T = to_place(p, lat, lon)
        lines = open(f, encoding="utf-8").read().splitlines()
        head = json.loads(lines[0])["features"]
        names = names or head
        assert head == names, "feature lists differ between dumps: re-dump"
        for ln in lines[1:]:
            b = json.loads(ln)
            if len(b["fp"]) < 3:
                continue
            g = Polygon(T(b["fp"])).buffer(0)
            if g.is_empty:
                continue
            best, ba = None, 0.0
            for j in tree.query(g):
                a = reg[j][0].intersection(g).area
                if a > ba:
                    best, ba = j, a
            if best is None or ba < 0.5 * min(g.area, reg[best][0].area) or (p.id, best) in seen:
                continue
            seen.add((p.id, best))
            c = reg[best][0].representative_point()
            out.append((p.id, best, c.x, c.y, b["kind"], dict(zip(names, [np.nan if v is None else v for v in b["f"]])), reg[best][1]))
    return names, out


def export(m, feats, path, classes=None):
    """A fitted HistGradientBoosting model as the JSON models.rs reads."""
    trees = []
    for it in m._predictors:
        per = []
        for pr in it:
            n = pr.nodes
            leaf = n["is_leaf"].astype(bool)
            per.append({"f": np.where(leaf, -1, n["feature_idx"]).astype(int).tolist(), "t": [float(v) for v in n["num_threshold"]],
                        "m": n["missing_go_to_left"].astype(int).tolist(), "l": n["left"].astype(int).tolist(), "r": n["right"].astype(int).tolist(),
                        "v": [float(v) for v in n["value"]]})
            assert not n["is_categorical"].any()
        trees.append(per)
    base = np.asarray(m._baseline_prediction, float).ravel().tolist()
    doc = {"features": feats, "classes": [str(c) for c in classes] if classes is not None else [], "baseline": base, "trees": trees,
           "trained": "tools/property/describer_models.py"}
    path.write_text(json.dumps(doc, separators=(",", ":")))
    return doc


def eval_doc(doc, X):
    """models.rs's evaluation, in Python, to check the export against scikit-learn."""
    out = np.tile(np.array(doc["baseline"]), (len(X), 1))
    for it in doc["trees"]:
        for k, t in enumerate(it):
            for r, x in enumerate(X):
                n = 0
                while t["f"][n] >= 0:
                    v = x[t["f"][n]]
                    left = t["m"][n] if np.isnan(v) else v <= t["t"][n]
                    n = t["l"][n] if left else t["r"][n]
                out[r, k] += t["v"][n]
    return out


def fit_roof(X, y, seed=0):
    from sklearn.ensemble import HistGradientBoostingClassifier

    return HistGradientBoostingClassifier(max_iter=300, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=1.0, class_weight="balanced",
                                          random_state=seed).fit(X, y)


def fit_storeys(X, y, seed=0):
    from sklearn.ensemble import HistGradientBoostingRegressor

    return HistGradientBoostingRegressor(max_iter=300, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=1.0, random_state=seed).fit(X, y)


def rule_roof(f):
    if f["fit_ok"] != 1:
        return None
    for k, c in (("fit_flat", "flat"), ("fit_gable", "gable"), ("fit_hip", "hip"), ("fit_shed", "shed"), ("fit_complex", "complex")):
        if f[k] == 1:
            return c
    return None


def train():
    names, R = rows()
    print(f"{len(R)} matched register buildings:", dict(Counter(r[0] for r in R)))
    MODELS.mkdir(parents=True, exist_ok=True)

    # ---------------------------------------------------------------- roof
    rf = [n for n in names if n not in NOT_ROOF]
    ro = [r for r in R if r[0] in ROOF_TRUTH and ROOF_MAP.get(r[6].get("roof"))]
    Xr = np.array([[r[5][k] for k in rf] for r in ro], float)
    yr = np.array([ROOF_MAP[r[6]["roof"]] for r in ro])
    pr = np.array([r[0] for r in ro])
    rule = np.array([rule_roof(r[5]) or "none" for r in ro])
    print("\nroof: labels", dict(Counter(zip(pr, yr)).most_common()))
    for test in sorted(ROOF_TRUTH):
        tr, te = pr != test, pr == test
        m = fit_roof(Xr[tr], yr[tr])
        p = m.predict(Xr[te])
        print(f"  train {sorted(set(pr[tr]))} -> {test} (never seen): model exact {np.mean(p == yr[te]):.1%}, plane-fit rule {np.mean(rule[te] == yr[te]):.1%} "
              f"(unknown {np.mean(rule[te] == 'none'):.0%}); flat vs sloped {np.mean((p == 'flat') == (yr[te] == 'flat')):.1%} vs {np.mean((rule[te] == 'flat') == (yr[te] == 'flat')):.1%}")
        conf = Counter(zip(yr[te], p))
        for c in ROOF_CLASSES:
            row = {k[1]: v for k, v in conf.items() if k[0] == c}
            tot = sum(row.values())
            if tot:
                print(f"    {c:8s} n={tot:5d} -> " + ", ".join(f"{k} {v / tot:.0%}" for k, v in sorted(row.items(), key=lambda kv: -kv[1])[:4]))
    m = fit_roof(Xr, yr)
    doc = export(m, rf, MODELS / "roof.json", m.classes_)
    chk = np.abs(eval_doc(doc, Xr[:200]) - m._raw_predict(Xr[:200])).max()
    print(f"  roof.json: {len(doc['trees'])} iterations x {len(doc['classes'])} classes, export check max |diff| {chk:.2e}")

    # ---------------------------------------------------------------- storeys
    so = [r for r in R if r[6].get("floors_src") in FLOOR_SRC and r[6].get("floors") and r[4] not in ("Shed", "Garage")]
    Xs = np.array([[r[5][k] for k in names] for r in so], float)
    ys = np.array([float(r[6]["floors"]) for r in so])
    ps = np.array([r[0] for r in so])
    north = np.array([r[3] >= SIZE / 2 for r in so])
    rule = np.array([r[5]["storeys_rule"] for r in so])
    print("\nstoreys:", dict(Counter(ps)))

    def rep(name, p, y, rl):
        ok = ~np.isnan(rl)
        print(f"  {name}: n={len(y)} model exact {np.mean(np.round(p) == y):.1%} within 1 {np.mean(np.abs(np.round(p) - y) <= 1):.1%} MAE {np.mean(np.abs(np.round(p) - y)):.2f}; "
              f"rule exact {np.mean(rl[ok] == y[ok]):.1%} (n={ok.sum()})")

    for test in sorted(set(ps)):
        tr, te = ps != test, ps == test
        rep(f"leave out {test}", fit_storeys(Xs[tr], ys[tr]).predict(Xs[te]), ys[te], rule[te])
    m = fit_storeys(Xs[north], ys[north])
    for pid in sorted(set(ps)):
        te = (~north) & (ps == pid)
        rep(f"north half -> south half, {pid}", m.predict(Xs[te]), ys[te], rule[te])
    m = fit_storeys(Xs, ys)
    doc = export(m, names, MODELS / "storeys.json")
    chk = np.abs(eval_doc(doc, Xs[:200])[:, 0] - m.predict(Xs[:200])).max()
    print(f"  storeys.json: {len(doc['trees'])} iterations, export check max |diff| {chk:.2e}")


if __name__ == "__main__":
    import warnings

    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["dump", "train"])
    ap.add_argument("--workers", type=int, default=4)
    a = ap.parse_args()
    dump(a.workers) if a.step == "dump" else train()
