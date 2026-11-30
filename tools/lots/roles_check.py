import json
import pickle
import sys
from pathlib import Path

import numpy as np
from scipy.spatial import cKDTree

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, KY, areas
from roles import RULE


def scores(doc, X):
    out = np.tile(np.array(doc["baseline"]), (len(X), 1))
    for it in doc["trees"]:
        for k, t in enumerate(it):
            f, thr, lft, rgt, val, mis = (np.array(t[q]) for q in ("f", "t", "l", "r", "v", "m"))
            n = np.zeros(len(X), int)
            while True:
                live = f[n] >= 0
                if not live.any():
                    break
                v = X[np.arange(len(X)), np.maximum(f[n], 0)]
                go = np.where(np.isnan(v), mis[n] > 0, v <= thr[n])
                n = np.where(live, np.where(go, lft[n], rgt[n]), n)
            out[:, k] += val[n]
    return out


if __name__ == "__main__":
    doc = json.load(open(sys.argv[1]))
    for a in areas("test"):
        f = a.place / "struct_feats.pkl"
        if a.photo != "property" or not f.exists():
            continue
        h = a.size / 2
        reg = [r for r in pickle.load(open(f, "rb")) if r["role"]]
        xy = np.array([[(r["x"] - h) * KY / 111_320.0 + h, (r["y"] - h) * KY / 111_132.0 + h] for r in reg])
        rows = json.load(open(DATA / "scores" / "roles" / f"{a.id}.json"))
        tree = cKDTree(xy)
        d, j = tree.query([[r[0], r[1]] for r in rows])
        keep = [(r, reg[q]["role"]) for r, q, dd in zip(rows, j, d) if dd < 1.0 and abs(reg[q]["area"] - r[4][0]) < 0.3 * reg[q]["area"]]
        X = np.array([r[4] for r, _ in keep], np.float32)
        p = np.array(doc["classes"])[scores(doc, X).argmax(1)]
        fold = {"main": "home", "carport": "garage"}
        t = np.array([fold.get(c, c) for _, c in keep])
        p = np.where(p == "carport", "garage", p)
        rule = np.array([RULE.get(r[2], "other") for r, _ in keep])
        print(f"{a.id:16s} register roles n {len(t):5d} exact model {np.mean(p == t):.3f} rule {np.mean(rule == t):.3f} | home-or-not model {np.mean((p == 'home') == (t == 'home')):.3f} rule {np.mean((rule == 'home') == (t == 'home')):.3f}")
