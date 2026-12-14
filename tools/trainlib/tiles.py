"""Tiled inference for every image model (SRC129): overlapping windows spread evenly over the
raster, blended with sine weights (a window's centre counts most), and averaged with the model run
on the mirrored input. `run` takes any callable from a float batch (1 x C x h x w) to outputs, so the
same code runs a torch model and an ONNX model (ours or an old reference)."""
import math

import numpy as np


def starts(size, win, overlap):
    if size <= win:
        return [0]
    k = math.ceil((size - overlap) / (win - overlap))
    return sorted({round(i * (size - win) / (k - 1)) for i in range(k)}) if k > 1 else [0]


def weights(win):
    t = (np.arange(win) + 0.5) / win * math.pi
    w = np.sin(t)
    return np.outer(w, w).astype(np.float32)


def run(fn, x, win, overlap, multiple, flip=True):
    """x: C x H x W float32 (what fn's model reads); returns outputs x H x W (fn's activations)"""
    c, h, w = x.shape
    win = min(win, max(h, w))
    win = max(multiple, (win // multiple) * multiple)
    ph, pw = max(0, win - h), max(0, win - w)
    xp = np.pad(x, ((0, 0), (0, ph), (0, pw))) if ph or pw else x
    H, W = xp.shape[1:]
    acc, wsum = None, np.zeros((H, W), np.float32)
    wt = weights(win)
    for r in starts(H, win, overlap):
        for q in starts(W, win, overlap):
            tile = xp[None, :, r:r + win, q:q + win]
            o = fn(tile)
            if flip:
                o = 0.5 * (o + fn(tile[..., ::-1].copy())[..., ::-1])
            if acc is None:
                acc = np.zeros((o.shape[1], H, W), np.float32)
            acc[:, r:r + win, q:q + win] += o[0] * wt
            wsum[r:r + win, q:q + win] += wt
    return (acc / np.maximum(wsum, np.finfo(np.float32).tiny))[:, :h, :w]
