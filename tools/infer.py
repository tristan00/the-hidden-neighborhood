"""Run a trained image model over a place: the runner a consumer calls (through a sources/model
manifest or directly). A model setup has not trained, or trained only as a --tiny check or from an
older model file, is a hard error naming the setup command (D3: never a fallback).

usage: python tools/infer.py <model> <dump dir> <out>
  dump dir: what `mapmaker dump --px <model px>` wrote for the place (its rasters and claims)
  out: uint8, the dump's n x n grid, row 0 north: per pixel the class index, then one byte per
       mark (probability x 255); for a lot partition the lot id as uint32
Prints the class names (JSON) on the last line.
"""
import json
import os
import sys

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import defs, dump, export, inputs, tiles  # noqa: E402

BYTE = 255


def main():
    name, d, out = sys.argv[1], sys.argv[2], sys.argv[3]
    m = defs.model(name)
    path = export.require(name)
    sess = export.onnx_session(path)
    meta = sess.get_modelmeta().custom_metadata_map
    dp = dump.Dump(d)
    if abs(dp.px - m["px"]) > np.finfo(np.float32).eps:
        raise SystemExit(f"{name} reads a {m['px']} m grid; the dump is {dp.px} m")
    x, _ = inputs.build(dp, m["input"])
    from trainlib.seg import activate, watershed
    fn = export.onnx_fn(sess, post=lambda o: activate(o, m))
    prob = tiles.run(fn, x.astype(np.float32), defs.setup()["train"]["window"], defs.setup()["train"]["window"] // 4, int(meta["multiple"]))
    if m["task"] == "partition":
        watershed(prob, m["post"]).astype("<u4").tofile(out)
        print(json.dumps(["lot"]))
        return
    k = len(m["class"])
    planes = [prob[:k].argmax(0).astype(np.uint8)] + [np.round(p * BYTE).astype(np.uint8) for p in prob[k:]]
    np.stack(planes).tofile(out)
    print(json.dumps([c["name"] for c in m["class"]] + [mk["name"] for mk in m.get("mark", [])]))


if __name__ == "__main__":
    main()
