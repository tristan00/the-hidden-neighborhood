"""Trained models on disk (models_dir, outside git): ONNX for image models, JSON for tabular ones,
with an index saying what each was trained from and how it scored. `require` is the hard error a
consumer raises when setup has not been run (missing setup fails the build, never a fallback)."""
import hashlib
import json
import os
import sys
import time

import numpy as np

from . import defs

INDEX = "index.json"


def def_hash(name):
    """the model file and the shared feature lists it takes"""
    h = hashlib.sha256()
    p = os.path.join(defs.MODELS, name + ".toml")
    with open(p, "rb") as f:
        h.update(f.read())
    for fs in defs.load(p).get("feature_sets", []):
        with open(os.path.join(defs.MODELS, "features", fs + ".toml"), "rb") as f:
            h.update(f.read())
    return h.hexdigest()[:16]


def model_path(name, ext):
    return os.path.join(defs.models_dir(), f"{name}.{ext}")


def onnx_export(model, m, path):
    import onnx
    import torch

    model = model.cpu().eval()
    c = len(m["input"])
    side = model.multiple * 2
    dummy = torch.zeros(1, c, side, side)
    torch.onnx.export(model, dummy, path + ".part", input_names=["bytes"], output_names=["logits"], opset_version=17, dynamo=False,
                      dynamic_axes={"bytes": {0: "n", 2: "h", 3: "w"}, "logits": {0: "n", 2: "h", 3: "w"}})
    o = onnx.load(path + ".part")
    meta = {"model": m["name"], "def_sha": def_hash(m["name"]), "px": str(m["px"]), "task": m["task"], "inputs": json.dumps([i["name"] for i in m["input"]]),
            "outputs": json.dumps([x["name"] for x in m.get("class", [])] + [x["name"] for x in m.get("mark", [])]), "multiple": str(model.multiple)}
    for k, v in meta.items():
        p = o.metadata_props.add()
        p.key, p.value = k, v
    onnx.save(o, path)
    os.remove(path + ".part")


def record(name, entry, stamp=True):
    """write a model's index entry (atomic); stamp: a newly written model (else scores added to one)"""
    p = os.path.join(defs.models_dir(), INDEX)
    idx = json.load(open(p)) if os.path.exists(p) else {}
    idx[name] = dict(entry, def_sha=def_hash(name), trained=time.strftime("%Y-%m-%dT%H:%M:%S")) if stamp else entry
    with open(p + ".part", "w") as f:
        json.dump(idx, f, indent=1)
    os.replace(p + ".part", p)


def index():
    p = os.path.join(defs.models_dir(), INDEX)
    return json.load(open(p)) if os.path.exists(p) else {}


def require(name):
    """the trained model's file (a model trained on the --tiny subset or from an older
    defs/models/<name>.toml runs, with a note on stderr); without weights there is nothing to run"""
    e = index().get(name)
    path = e and os.path.join(defs.models_dir(), e["file"])
    if not e or not os.path.exists(path):
        raise SystemExit(f"model {name!r} is not trained: run `python tools/setup.py --model {name}`")
    if e.get("tiny"):
        print(f"note: model {name!r} was trained only on the --tiny subset", file=sys.stderr)
    if e["def_sha"] != def_hash(name):
        print(f"note: model {name!r} was trained from an older defs/models/{name}.toml", file=sys.stderr)
    return path


def onnx_session(path):
    import onnxruntime as ort

    # the CPU provider: what every consumer has (no big GPU needed)
    return ort.InferenceSession(path, providers=["CPUExecutionProvider"])


def onnx_fn(sess, post=None):
    """a tiles.run callable from an ONNX session (post: maps raw outputs to probabilities)"""
    name = sess.get_inputs()[0].name

    def fn(t):
        o = sess.run(None, {name: t.astype(np.float32)})[0]
        return post(o) if post else o

    return fn
