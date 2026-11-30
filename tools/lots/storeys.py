import json
import pickle
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from shapely import STRtree
from shapely.affinity import affine_transform
from shapely.geometry import Polygon
from sklearn.ensemble import HistGradientBoostingRegressor

sys.path.insert(0, str(Path(__file__).parent))
import harness
from common import DATA, KY, Area, areas
from roles import describer_models

TRAIN = ("uster_ch", "tournefeuille_fr", "hiltrup_de")
TEST = ("winterthur_ch", "balma_fr", "paderborn_de")
DROP = {"is_us", "is_nl", "storeys_rule"}


def points(a: Area, out):
    h, sx, sy = a.size / 2, KY / 111_320.0, KY / 111_132.0
    xy = np.load(a.place / "cloud_xy.npy", mmap_mode="r")
    dtm = np.load(a.place / "dtm.npy", mmap_mode="r")
    rows = []
    for i in range(0, len(xy), 8_000_000):
        s = slice(i, i + 8_000_000)
        p = np.asarray(xy[s])
        r = np.clip(((a.size - p[:, 1]) * dtm.shape[0] / a.size).astype(int), 0, dtm.shape[0] - 1)
        c = np.clip((p[:, 0] * dtm.shape[1] / a.size).astype(int), 0, dtm.shape[1] - 1)
        z = np.asarray(dtm[r, c]) + np.load(a.place / "cloud_h.npy", mmap_mode="r")[s].astype(np.float32) / 100
        rec = np.zeros(len(p), np.dtype([("x", "<f4"), ("y", "<f4"), ("z", "<f4"), ("c", "u1"), ("r", "u1"), ("n", "u1"), ("_", "u1")]))
        ret = np.load(a.place / "cloud_r.npy", mmap_mode="r")[s]
        rec["x"], rec["y"], rec["z"] = (p[:, 0] - h) * sx + h, (p[:, 1] - h) * sy + h, z
        rec["c"], rec["r"], rec["n"] = np.load(a.place / "cloud_c.npy", mmap_mode="r")[s], ret & 15, ret >> 4
        rows.append(rec[np.isfinite(rec["z"])])
    np.concatenate(rows).tofile(out)


def features(a):
    d = DATA / "scores" / "storeys" / a.id
    if not d.exists():
        d.mkdir(parents=True)
        with tempfile.TemporaryDirectory(dir=d) as t:
            points(a, Path(t) / "points.bin")
            harness.run("storeys", a, Path(t) / "points.bin", d)
    out = []
    for f in sorted(d.glob("*/buildings.jsonl")):
        dx, dy = map(float, f.parent.name.split("_"))
        lines = f.read_text().splitlines()
        names = json.loads(lines[0])["features"]
        for b in map(json.loads, lines[1:]):
            xy = np.array(b["fp"])
            if len(xy) > 2 and b["kind"] not in ("Shed", "Garage") and (xy.min() > 1 and xy.max() < 399):
                out.append((Polygon(xy + [dx, dy]).buffer(0), dict(zip(names, [np.nan if v is None else v for v in b["f"]]))))
    return names, out


def truth(a):
    h, sx, sy = a.size / 2, KY / 111_320.0, KY / 111_132.0
    if a.id.endswith("_de"):
        out = []
        for w in json.load(open(a.place / "osm.json", encoding="utf-8"))["elements"]:
            v = w.get("tags", {}).get("building:levels", "")
            if v.isdigit() and 0 < int(v) < 40 and len(w.get("geometry", [])) > 3:
                out.append((Polygon([a.to_local(q["lon"], q["lat"]) for q in w["geometry"]]).buffer(0), float(v)))
        return out
    rows = pickle.load(open(a.place / "truth.pkl", "rb"))["buildings"]
    return [(affine_transform(g, [sx, 0, 0, sy, h - h * sx, h - h * sy]).buffer(0), float(t["floors"])) for g, t in rows if t.get("floors") and t["floors_src"] in ("gwr", "bdtopo")]


def rows(a):
    names, feats = features(a)
    reg = truth(a)
    tree = STRtree([g for g, _ in reg])
    use = [n for n in names if n not in DROP]
    X, y, rule, full = [], [], [], []
    for g, f in feats:
        best = max(((reg[j][0].intersection(g).area, j) for j in tree.query(g)), default=(0, 0))
        if best[0] > 0.5 * max(g.area, reg[best[1]][0].area) and np.isfinite(f["h50"]) and np.isfinite(f["storeys_rule"]):
            f["is_" + a.id[-2:]] = 1.0
            X.append([f[n] for n in use])
            full.append(f)
            y.append(reg[best[1]][1])
            rule.append(f["storeys_rule"])
    return use, np.array(X, float), np.array(y), np.array(rule), full


def fit(X, y):
    return HistGradientBoostingRegressor(max_iter=300, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=1.0, random_state=0).fit(X, y)


def report(name, p, y, rule):
    r = np.round(p).clip(1, 60)
    print(f"{name:34s} n {len(y):5d} exact {np.mean(r == y):.3f} rule {np.mean(rule == y):.3f} | within 1 {np.mean(np.abs(r - y) <= 1):.3f} / {np.mean(np.abs(rule - y) <= 1):.3f} | MAE {np.mean(np.abs(r - y)):.3f} / {np.mean(np.abs(rule - y)):.3f}")


if __name__ == "__main__":
    todo = {a.id: a for a in areas() if a.id in TRAIN + TEST}
    with ThreadPoolExecutor(3) as ex:
        data = dict(zip(todo, ex.map(rows, todo.values())))
    print({k: (len(v[2]), Counter(v[2].astype(int)).most_common(5)) for k, v in data.items()})
    stack = lambda ids, i: np.concatenate([data[k][i] for k in ids])
    for k in TEST:
        rest = [q for q in TRAIN if q[-2:] != k[-2:]]
        report(f"{k}, country not in training", fit(stack(rest, 1), stack(rest, 2)).predict(data[k][1]), data[k][2], data[k][3])
    m = fit(stack(TRAIN, 1), stack(TRAIN, 2))
    for k in TEST:
        report(k, m.predict(data[k][1]), data[k][2], data[k][3])
    if len(sys.argv) > 1:
        old = json.load(open(sys.argv[1]))
        from roles_check import scores

        for k in TEST:
            X = np.array([[f[n] for n in old["features"]] for f in data[k][4]], float)
            report(k + " (old storeys.json)", scores(old, X)[:, 0], data[k][2], data[k][3])
    doc = describer_models()["export"](m, data[TRAIN[0]][0], harness.ROOT / "target" / "storeys.json")
    print("trees", len(doc["trees"]))
