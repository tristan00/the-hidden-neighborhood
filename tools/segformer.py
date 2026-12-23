import json
import sys
import time

import numpy as np
import torch
import torch.nn.functional as F

from model_runner import emit_ml_stats, peak_vram_mb, pick_device, reset_peak_vram, run_oom_safe, unload_cuda


def load(cfg, dev):
    if cfg.get("arch", "segformer") == "segformer":
        from transformers import SegformerForSemanticSegmentation
        m = SegformerForSemanticSegmentation.from_pretrained(cfg["hub_id"]).to(dev).eval()
        return (lambda b: m(pixel_values=b).logits), m.config.num_labels, m
    import segmentation_models_pytorch as smp
    from huggingface_hub import hf_hub_download
    m = smp.Unet(encoder_name=cfg["encoder"], encoder_weights=None, in_channels=len(cfg["mean"]), classes=cfg["logits"])
    sd = torch.load(hf_hub_download(cfg["hub_id"], cfg["weights"]), map_location="cpu", weights_only=False)
    sd = sd.get("state_dict", sd)
    parts = ("encoder.", "decoder.", "segmentation_head.")
    sd = {k[min(k.find(p) for p in parts if p in k):]: v for k, v in sd.items() if any(p in k for p in parts)}
    m.load_state_dict(sd)
    m = m.to(dev).eval()
    return m, cfg["logits"], m


def main():
    t_wall0 = time.perf_counter()
    inp, out, w, h, pixel_m, cfg = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), float(sys.argv[5]), json.loads(sys.argv[6])
    raw = np.fromfile(inp, dtype=np.uint8)
    nb = raw.size // (w * h)
    if nb * w * h != raw.size:
        raise SystemExit(f"input has {raw.size} bytes, not a multiple of {w}x{h}")
    img = raw.reshape(h, w, nb)[:, :, :3]
    dev = pick_device()
    reset_peak_vram(dev)
    run, ncls, model = load(cfg, dev)
    if dev == "cuda":
        model.half()
    scale = pixel_m / cfg["native_m"]
    tile, ov = cfg["tile"], cfg["overlap"]
    win = max(8, int(round(tile / scale)))
    keep = max(1, int(round((tile - 2 * ov) / scale)))
    mean = torch.tensor(cfg["mean"], device=dev).view(1, 3, 1, 1)
    std = torch.tensor(cfg["std"], device=dev).view(1, 3, 1, 1)
    pad = (win - keep) // 2
    pad_mode = "reflect" if h > 1 and w > 1 else "edge"
    padded = np.pad(img, ((pad, win), (pad, win), (0, 0)), mode=pad_mode)
    t = torch.from_numpy(padded).to(dev).permute(2, 0, 1).float() / 255.0
    off = torch.tensor(cfg.get("off", []), dtype=torch.long, device=dev)
    res = np.zeros((h, w), dtype=np.uint8)
    jobs = [(y, x) for y in range(0, h, keep) for x in range(0, w, keep)]
    t_inf0 = time.perf_counter()

    def run_chunk(chunk):
        batch = torch.stack([t[:, y:y + win, x:x + win] for y, x in chunk])
        batch = F.interpolate(batch, size=(tile, tile), mode="bilinear", align_corners=False)
        batch = (batch - mean) / std
        if dev == "cuda":
            batch = batch.half()
        logits = run(batch).float()
        if len(off):
            logits[:, off] = -torch.inf
        logits = F.interpolate(logits, size=(win, win), mode="bilinear", align_corners=False)
        cls = logits.argmax(1).to(torch.uint8).cpu().numpy()
        for (y, x), c in zip(chunk, cls):
            hh, ww = min(keep, h - y), min(keep, w - x)
            res[y:y + hh, x:x + ww] = c[pad:pad + hh, pad:pad + ww]

    with torch.inference_mode():
        used_bs = run_oom_safe(jobs, cfg["batch"], run_chunk, dev)

    infer_s = time.perf_counter() - t_inf0
    if res.max() >= ncls:
        raise SystemExit("class id out of range")
    res.tofile(out)
    vram = peak_vram_mb(dev)
    unload_cuda(model, run, t, off)
    emit_ml_stats({
        "wall_s": round(time.perf_counter() - t_wall0, 3),
        "infer_s": round(infer_s, 3),
        "peak_vram_mb": vram,
        "tiles_or_photos": len(jobs),
        "batch_size": used_bs,
        "cache_hit": False,
    })


if __name__ == "__main__":
    main()
