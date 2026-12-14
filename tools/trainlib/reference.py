"""The old models (dens yard.onnx, lots.onnx), only to compare a retrain against on the same held-out
tiles: they read the same channels (the model files' inputs are their layouts) normalised outside
the network, and their outputs are mapped onto the model file's classes. Never shipped (D3)."""
import os

import numpy as np

from . import export, tiles

# the old networks downsample five times (ResNet34 encoder): inputs a multiple of 32
OLD_MULTIPLE = 32


def available(m):
    r = m.get("reference")
    return bool(r) and os.path.exists(r["onnx"])


def prob_fn(m, win):
    r = m["reference"]
    sess = export.onnx_session(r["onnx"])
    mean = np.array([i["mean"] for i in m["input"]], np.float32)[None, :, None, None]
    std = np.array([i["std"] for i in m["input"]], np.float32)[None, :, None, None]
    raw = export.onnx_fn(sess)

    def sig(v):
        return 1 / (1 + np.exp(-v))

    if m["task"] == "partition":
        def fn(t):
            return sig(raw((t / 255.0 - mean) / std))
    else:
        names = [c["name"] for c in m["class"]]
        k_old = len(r["areas"])
        to = np.zeros((len(names), k_old), np.float32)
        for j, a in enumerate(r["areas"]):
            to[names.index(r["map"].get(a, "other")), j] = 1
        mark_idx = [r["marks"].index(mk["name"]) for mk in m.get("mark", [])]

        def fn(t):
            o = raw((t / 255.0 - mean) / std)
            a = o[:, :k_old] - o[:, :k_old].max(1, keepdims=True)
            e = np.exp(a)
            p = e / e.sum(1, keepdims=True)
            ours = np.einsum("ck,nkhw->nchw", to, p)
            mk = sig(o[:, k_old:][:, mark_idx])
            return np.concatenate([ours, mk], 1)

    return lambda s: tiles.run(fn, s["x"].astype(np.float32), win, win // 4, OLD_MULTIPLE)
