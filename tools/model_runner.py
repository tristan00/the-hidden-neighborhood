import contextlib
import gc
import json
import numpy as np
import torch


def pick_device():
    return "cuda" if torch.cuda.is_available() else "cpu"


def autocast_ctx(dev):
    if dev == "cuda":
        return torch.amp.autocast("cuda", dtype=torch.float16)
    return contextlib.nullcontext()


def reset_peak_vram(dev):
    if dev == "cuda" and torch.cuda.is_available():
        torch.cuda.reset_peak_memory_stats()


def peak_vram_mb(dev):
    if dev == "cuda" and torch.cuda.is_available():
        return round(torch.cuda.max_memory_allocated() / (1024.0 * 1024.0), 1)
    return 0.0


def unload_cuda(*objs):
    for obj in objs:
        del obj
    gc.collect()
    if torch.cuda.is_available():
        torch.cuda.empty_cache()


def is_oom_error(exc):
    if isinstance(exc, torch.OutOfMemoryError):
        return True
    msg = str(exc).lower()
    return "out of memory" in msg or "cuda error: out of memory" in msg


def run_oom_safe(items, batch_size, fn, dev):
    bs = max(1, int(batch_size))
    used_bs = bs
    i = 0
    while i < len(items):
        chunk = items[i:i + bs]
        try:
            fn(chunk)
            i += len(chunk)
        except RuntimeError as exc:
            if not is_oom_error(exc) or bs <= 1:
                raise
            if dev == "cuda" and torch.cuda.is_available():
                torch.cuda.empty_cache()
            gc.collect()
            bs = max(1, bs // 2)
            used_bs = min(used_bs, bs)
    return used_bs


def emit_ml_stats(stats):
    print("ML_STATS:" + json.dumps(stats, separators=(",", ":")))


def white_balance_neutral(rgb, mask=None, min_px=60, diff_max=22.0, luma_min=45.0, luma_max=215.0):
    px = rgb[mask].astype(np.float32) if mask is not None else rgb[::2, ::2].reshape(-1, 3).astype(np.float32)
    diff = px.max(axis=1) - px.min(axis=1)
    luma = 0.299 * px[:, 0] + 0.587 * px[:, 1] + 0.114 * px[:, 2]
    neutral = px[(diff <= diff_max) & (luma >= luma_min) & (luma <= luma_max)]
    if len(neutral) < min_px:
        return None
    med = np.median(neutral, axis=0)
    if float(med.min()) < 20.0:
        return None
    gain = np.clip(float(med.mean()) / np.maximum(med, 1.0), 0.78, 1.28)
    gain = gain / float(gain.mean())
    return np.clip(rgb.astype(np.float32) * gain[None, None, :], 0.0, 255.0).astype(np.uint8)
