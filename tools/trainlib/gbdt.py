"""Tabular models: gradient-boosted trees (scikit-learn HistGradientBoosting: CPU seconds, D3) on the
rows tools/labels.py harvested, with missing-input augmentation (SRC169: copies of the training rows
with a feature group blanked, weighted down, so a model tolerates a site without lidar or imagery),
scored on the test split against the trivial baseline (the majority class, or the median) and, where
the model file names one, the rule it would replace (EVL-102: a model ships only if it beats both).
Export: the trees as JSON (every node: feature, threshold, which side a missing value takes, the
children or the leaf value), small enough for a Rust consumer to evaluate without Python."""
import json
import sys
import os

import numpy as np

from . import defs, export, metrics


def load(name, split, tiny):
    d = defs.data_dir(name)
    idx_p = os.path.join(d, "index.json")
    idx = json.load(open(idx_p)) if os.path.exists(idx_p) else {}
    rows = []
    for site, v in sorted(idx.items()):
        f = os.path.join(d, site + ".jsonl")
        if v.get("ok") and os.path.exists(f) and (tiny or v["split"] == split):
            rows += [dict(json.loads(l), site=site) for l in open(f)]
    if tiny and not rows:
        for f in sorted(os.listdir(defs.data_dir("check", name))):
            if f.endswith(".jsonl"):
                rows += [dict(json.loads(l), site=f[:-6]) for l in open(os.path.join(defs.data_dir("check", name), f))]
    return rows


def matrix(rows, names):
    return np.array([[np.nan if r["features"].get(n) is None else r["features"][n] for n in names] for r in rows], np.float64)


def augment(X, y, w, m):
    """copies of the rows with each missing-input group blanked, at that group's weight"""
    names = [f["name"] for f in m["feature"]]
    Xs, ys, ws = [X], [y], [w]
    for g in m.get("missing", []):
        cols = [names.index(c) for c in g["features"]]
        Xg = X.copy()
        Xg[:, cols] = np.nan
        Xs.append(Xg)
        ys.append(y)
        ws.append(w * g["weight"])
    return np.vstack(Xs), np.concatenate(ys), np.concatenate(ws)


# relative agreement of a regression's JSON trees with scikit-learn's own prediction: thresholds are
# float64 in both, so only summation order differs (1e-9 relative, float64 rounding over 200 trees)
PARITY_TOL = 1e-9


def tree_json(model, classes, cols=None):
    """the trees as JSON; cols maps the fitted columns back to the feature list (None: the same)"""
    col = (lambda f: int(cols[f])) if cols is not None else int  # noqa: E731
    out = {"baseline": np.asarray(model._baseline_prediction).ravel().tolist(), "classes": classes, "trees": []}
    for it in model._predictors:
        per = []
        for p in it:
            nodes = p.nodes
            per.append([{"f": col(n["feature_idx"]) if not n["is_leaf"] else 0, "t": float(n["num_threshold"]), "miss_left": bool(n["missing_go_to_left"]),
                         "l": int(n["left"]), "r": int(n["right"]), "leaf": bool(n["is_leaf"]), "v": float(n["value"])} for n in nodes])
        out["trees"].append(per)
    return out


def scores(y, p, kind, classes):
    if kind == "number":
        return {"mae": float(np.mean(np.abs(y - p))), "rows": int(len(y))}
    c = metrics.Counts()
    for k in classes:
        c.add(k, tp=((y == k) & (p == k)).sum(), fp=((y != k) & (p == k)).sum(), fn=((y == k) & (p != k)).sum())
    per = {}
    for k in classes:
        d = c.c[k]
        per[k] = {"precision": d["tp"] / (d["tp"] + d["fp"]) if d["tp"] + d["fp"] else None,
                  "recall": d["tp"] / (d["tp"] + d["fn"]) if d["tp"] + d["fn"] else None, "rows": int(d["tp"] + d["fn"])}
    return {"accuracy": float(np.mean(y == p)), "rows": int(len(y)), "per_class": per}


def train(m, o, log):
    from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

    names = [f["name"] for f in m["feature"]]
    kind = m["label"]["type"]
    tr, va, te = (load(m["name"], s, o.tiny) for s in ("train", "val", "test"))
    if not tr:
        raise SystemExit(f"{m['name']}: no harvested rows: run `python tools/labels.py {m['name']}` (or tools/setup.py)")
    log(f"{m['name']}: {len(tr)} train, {len(va)} val, {len(te)} test rows")
    X, y = matrix(tr, names), np.array([r["label"] for r in tr], dtype=object if kind != "number" else np.float64)
    G = m["gbdt"]
    if kind == "number":
        est = HistGradientBoostingRegressor(max_iter=G["iterations"], learning_rate=G["learning_rate"], max_leaf_nodes=G["leaves"], random_state=0)
    else:
        y = y.astype(str)
        est = HistGradientBoostingClassifier(max_iter=G["iterations"], learning_rate=G["learning_rate"], max_leaf_nodes=G["leaves"], random_state=0, class_weight=G.get("class_weight"))
    if kind != "number" and len(set(y.tolist())) < 2:
        raise SystemExit(f"{m['name']}: the harvested rows hold one class only ({y[0]}): harvest more sites")
    Xa, ya, wa = augment(X, y, np.ones(len(y)), m)
    # a feature no harvested row has (an input none of the sites gives) is left out of the fit
    cols = np.flatnonzero(np.isfinite(Xa).any(0))
    from threadpoolctl import threadpool_limits
    with threadpool_limits(defs.setup()["train"]["gbdt_threads"]):
        est.fit(Xa[:, cols], ya, sample_weight=wa)
    classes = [str(c) for c in getattr(est, "classes_", [])]
    test = te or (va if not o.tiny else tr)
    Xt = matrix(test, names)
    yt = np.array([r["label"] for r in test], dtype=np.float64 if kind == "number" else object)
    if kind != "number":
        yt = yt.astype(str)
    pt = est.predict(Xt[:, cols])
    base = np.full(len(yt), np.median(y) if kind == "number" else max(set(y.tolist()), key=y.tolist().count))
    sc = {"model": scores(yt, pt, kind, classes), "baseline": scores(yt, base, kind, classes)}
    better = sc["model"]["mae"] < sc["baseline"]["mae"] if kind == "number" else sc["model"]["accuracy"] > sc["baseline"]["accuracy"]
    tj = {"model": m["name"], "features": names, "label": m["label"], **tree_json(est, classes, cols)}
    # the build's runner (tools/infer.py predict) must give what scikit-learn gives on every test row
    # (SRC130): a raw score within float32 rounding of the trees' thresholds, the same class
    sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
    from infer import predict
    ours = [predict(tj, row) for row in Xt]
    same = [abs(a - b) <= PARITY_TOL * max(1.0, abs(b)) if kind == "number" else str(a) == str(b) for a, b in zip(ours, pt)]
    if not all(same):
        raise SystemExit(f"{m['name']}: the JSON trees disagree with scikit-learn on {same.count(False)} of {len(same)} test rows")
    path = export.model_path(m["name"], "json")
    with open(path + ".part", "w") as f:
        json.dump(tj, f)
    os.replace(path + ".part", path)
    entry = {"file": os.path.basename(path), "kind": "gbdt", "tiny": bool(o.tiny), "test_scores": sc, "beats_baseline": bool(better),
             "rows": {"train": len(tr), "val": len(va), "test": len(te)}}
    export.record(m["name"], entry)
    return entry
