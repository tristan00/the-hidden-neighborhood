import json
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
from shapely import STRtree
from shapely.geometry import Point, Polygon
from sklearn.ensemble import HistGradientBoostingClassifier

sys.path.insert(0, str(Path(__file__).parent))
import harness
from common import DATA, areas

TRUTH = {"house": "home", "detached": "home", "semidetached_house": "home", "terrace": "home", "bungalow": "home", "residential": "home", "apartments": "home", "static_caravan": "home",
         "dwelling_house": "home", "garage": "garage", "garages": "garage", "shed": "shed", "hut": "shed", "greenhouse": "shed", "outbuilding": "shed", "carport": "carport",
         "roof": "carport", "retail": "other", "commercial": "other", "industrial": "other", "office": "other", "church": "other", "school": "other", "warehouse": "other",
         "supermarket": "other", "hospital": "other", "university": "other", "hotel": "other", "service": "other", "public": "other", "civic": "other", "kindergarten": "other",
         "farm_auxiliary": "other", "barn": "other", "sports_hall": "other", "parking": "other"}
RULE = {"House": "home", "Terrace": "home", "Apartments": "home", "Garage": "garage", "Shed": "shed"}
NAMES = [l.strip().strip('",') for l in (harness.ROOT / "crates" / "area_describer" / "src" / "roles.rs").read_text().split("FEATURES: &[&str] = &[")[1].split("];")[0].replace('"', "").split(",") if l.strip()]
NAMES = [n.strip() for n in NAMES]


def rows(a):
    f = DATA / "scores" / "roles" / f"{a.id}.json"
    if not f.exists():
        f.parent.mkdir(parents=True, exist_ok=True)
        harness.run("roles", a, f)
    ov = json.load(open(a.dir / "overture.json"))
    g = [Polygon([a.to_local(q[1], q[0]) for q in o["ring"]]).buffer(0) for o in ov]
    tree = STRtree(g)
    out = []
    for x, y, kind, _, feats in json.load(open(f)):
        hit = [j for j in tree.query(Point(x, y)) if g[j].contains(Point(x, y))]
        t = TRUTH.get(ov[hit[0]]["class"]) if len(hit) == 1 else None
        if t:
            out.append((t, RULE.get(kind, "other"), feats))
    return out


def describer_models():
    src = (harness.ROOT / "tools" / "property" / "describer_models.py").read_text(encoding="utf-8")
    ns = {"np": np, "json": json}
    exec(src[src.index("def export("):src.index("def eval_doc(")], ns)
    return ns


def coarse(v):
    return np.array(["home" if c == "home" else "other" if c == "other" else "out" for c in v])


if __name__ == "__main__":
    todo = [a for a in areas() if (a.dir / "osm.json").exists() and (a.dir / "overture.json").exists()]
    with ThreadPoolExecutor(8) as ex:
        data = dict(zip([a.id for a in todo], ex.map(rows, todo)))
    use = {a.id: a for a in todo if len(data[a.id]) >= 300}
    print({k: dict(Counter(r[0] for r in data[k])) for k in use})
    rng = np.random.default_rng(0)
    X, y, w = [], [], []
    for k, a in use.items():
        if a.split == "train":
            idx = rng.permutation(len(data[k]))[:3000]
            X += [data[k][i][2] for i in idx]
            y += [data[k][i][0] for i in idx]
            w += [1.0] * len(idx)
    cnt = Counter(y)
    w = np.array([(len(y) / cnt[c]) ** 0.4 for c in y])
    m = HistGradientBoostingClassifier(max_iter=160, learning_rate=0.08, max_leaf_nodes=24, l2_regularization=1.0, random_state=0).fit(np.array(X, np.float32), y, sample_weight=w)
    for k, a in use.items():
        if a.split == "train":
            continue
        t = np.array([r[0] for r in data[k]])
        rule = np.array([r[1] for r in data[k]])
        P = m.predict_proba(np.array([r[2] for r in data[k]], np.float32))
        p = m.classes_[P.argmax(1)]
        kind = np.where(p == "carport", "garage", p)
        tk = np.where(t == "carport", "garage", t)
        print(f"{a.split:5s} {k:20s} n {len(t):5d} exact model {np.mean(kind == tk):.3f} rule {np.mean(rule == tk):.3f} | home/out/other model {np.mean(coarse(kind) == coarse(tk)):.3f} rule {np.mean(coarse(rule) == coarse(tk)):.3f} "
              f"| per class " + " ".join(f"{c} {np.mean(kind[tk == c] == c):.2f}/{np.mean(rule[tk == c] == c):.2f}" for c in ("home", "garage", "shed", "other") if (tk == c).sum() >= 10))
    doc = describer_models()["export"](m, NAMES, harness.ROOT / "target" / "roles.json", m.classes_)
    print("trees", len(doc["trees"]), "bytes", (harness.ROOT / "target" / "roles.json").stat().st_size)
