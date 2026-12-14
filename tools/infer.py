"""Run a trained image model over a place: the runner a consumer calls (through a sources/model
manifest or directly). A model setup has not trained, or trained only as a --tiny check or from an
older model file, is a hard error naming the setup command (never a fallback).

usage: python tools/infer.py <model> <dump dir> <out>
  image models (kind seg):
  dump dir: what `mapmaker dump --px <model px>` wrote for the place (its rasters and claims)
  out: uint8 planes of the dump's n x n grid, row 0 north: for a class model the class index, then
       one plane per mark (probability x 255); for a lot partition its three outputs (inside a
       lot, on a boundary, closeness to the centre; probability x 255), which observe_lots
       partitions with the def's values (defs/concepts/lot.toml [model])
  tabular models (kind gbdt): out is JSON lines, one per object the model file's `predict` rules
       select (objects no source gives the label), {"source", "fid", "attr", "value"}; for a
       site model one line {"site": true, "attr", "value"}. The value is the label's class as the
       sources write it (the first raw value of the class) or the number.
Exits 3 where the place's photo is coarser than the model reads (max_input_m): another tier serves.
Prints the planes' names (JSON) on the last line: "class" and the marks, or the three outputs;
then the class names (JSON) for a class model.
"""
import json
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import defs, dump, export, inputs, tiles  # noqa: E402

BYTE = 255
# a partition model's outputs (defs/models/lots.toml outputs = 3), in order
PARTITION_PLANES = ["inside", "boundary", "centre"]
PARTITION = len(PARTITION_PLANES)
# a two-class tree model keeps one score (the second class's log-odds)
BINARY = 2
# exit status: the place is not one this model serves (its photo is coarser than it reads)
NOT_HERE = 3


def tree_value(nodes, x):
    """one tree's value at a feature row (scikit-learn's histogram trees: left when x <= threshold,
    a missing value the side the tree learnt)"""
    n = nodes[0]
    while not n["leaf"]:
        v = x[n["f"]]
        n = nodes[n["l"] if (n["miss_left"] if not np.isfinite(v) else v <= n["t"]) else n["r"]]
    return n["v"]


def predict(tm, x):
    """the trees' prediction for one row: a number, or the class"""
    raw = np.array(tm["baseline"], dtype=np.float64)
    for per in tm["trees"]:
        raw = raw + np.array([tree_value(t, x) for t in per])
    if not tm["classes"]:
        return float(raw[0])
    if len(tm["classes"]) == BINARY:
        return tm["classes"][int(raw[0] > 0)]
    return tm["classes"][int(np.argmax(raw))]


def tabular(name, m, d, out):
    from trainlib import claims as cl
    from trainlib import draw as dr
    from trainlib.features import Ctx, feature
    path = export.require(name)
    if not export.index()[name].get("beats_baseline"):
        # a model no better than its baseline gives nothing: the fill defaults stand in for it
        print(f"{name} does not beat its baseline on its test split", file=sys.stderr)
        sys.exit(NOT_HERE)
    tm = json.load(open(path))
    dp = dump.Dump(d)
    ctx = Ctx(dp, {})
    L = m["label"]
    raw = lambda v: L.get("values", {}).get(v, [v])[0] if isinstance(v, str) else v  # noqa: E731
    lines = []
    if m.get("predict", m["objects"]) == "site":
        # the features of the whole square, as site_rows measures them for training
        from shapely.geometry import box
        sq = box(-dp.half, -dp.half, dp.half, dp.half)
        f = {x["name"]: feature(x, {"attrs": {}, "geom": {"type": "area", "coords": [[list(sq.exterior.coords)]]}}, sq, ctx, {}) for x in m["feature"]}
        x = np.array([np.nan if f[k] is None else f[k] for k in tm["features"]])
        lines.append({"site": True, "attr": L.get("attr", m["name"]), "value": raw(predict(tm, x))})
    else:
        for c, _ in cl.select(m["predict"], dp.claims):
            shp = dr.shape(c["geom"])
            if shp is None or shp.is_empty:
                continue
            cache = {}
            f = {x["name"]: feature(x, c, shp, ctx, cache) for x in m["feature"]}
            x = np.array([np.nan if f[k] is None else f[k] for k in tm["features"]])
            lines.append({"source": c["source"], "fid": c["fid"], "attr": L["attr"], "value": raw(predict(tm, x))})
    with open(out, "w") as fh:
        for r in lines:
            fh.write(json.dumps(r) + "\n")
    print(json.dumps([L.get("attr", m["name"])]))


def main():
    name, d, out = sys.argv[1], sys.argv[2], sys.argv[3]
    m = defs.model(name)
    if m["kind"] == "gbdt":
        tabular(name, m, d, out)
        return
    path = export.require(name)
    sess = export.onnx_session(path)
    meta = sess.get_modelmeta().custom_metadata_map
    dp = dump.Dump(d)
    if abs(dp.px - m["px"]) > np.finfo(np.float32).eps:
        raise SystemExit(f"{name} reads a {m['px']} m grid; the dump is {dp.px} m")
    from trainlib.samples import sharp_enough
    ok, why = sharp_enough(m, dp)
    if not ok:
        # the tier gate (yard.toml max_input_m): not this model's place; the build takes the next
        print(why, file=sys.stderr)
        sys.exit(NOT_HERE)
    x, _ = inputs.build(dp, m["input"])
    from trainlib.seg import activate
    fn = export.onnx_fn(sess, post=lambda o: activate(o, m))
    prob = tiles.run(fn, x.astype(np.float32), defs.setup()["train"]["window"], defs.setup()["train"]["window"] // 4, int(meta["multiple"]))
    if m["task"] == "partition":
        np.stack([np.round(p * BYTE).astype(np.uint8) for p in prob[:PARTITION]]).tofile(out)
        print(json.dumps(PARTITION_PLANES))
        return
    k = len(m["class"])
    planes = [prob[:k].argmax(0).astype(np.uint8)] + [np.round(p * BYTE).astype(np.uint8) for p in prob[k:]]
    np.stack(planes).tofile(out)
    print(json.dumps(["class"] + [mk["name"] for mk in m.get("mark", [])]))
    print(json.dumps([c["name"] for c in m["class"]]))


if __name__ == "__main__":
    main()
