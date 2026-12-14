"""Run a published semantic-segmentation model from the Hugging Face hub over a raster: a SegFormer
(transformers), or a segmentation_models_pytorch U-Net whose weights file is on the hub ("arch":
"smp_unet", "encoder", "weights", "logits"; the IGNF FLAIR models, VEG85).

args: in_path out_path width height pixel_m model_json
in_path: width*height pixels, bands interleaved, u8. out_path: width*height u8 class ids.
model_json: {"hub_id", "arch" (default segformer), "native_m" (ground size of a pixel the model was trained on), "tile",
"overlap", "mean", "std", "batch", "off" (class ids never predicted: logits the model leaves
untrained)}. Everything the model needs is fetched from the hub (cached
under HF_HOME). Prints nothing on success; raises on any failure.
"""
import json
import sys

import numpy as np
import torch
import torch.nn.functional as F


def load(cfg, dev):
    """the model, as a function from a normalised batch to logits, and its class count"""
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
    # the published file may wrap the U-Net (a training module's prefix): keep from its own parts on
    sd = {k[min(k.find(p) for p in parts if p in k):]: v for k, v in sd.items() if any(p in k for p in parts)}
    m.load_state_dict(sd)
    m = m.to(dev).eval()
    return m, cfg["logits"], m


def main():
    inp, out, w, h, pixel_m, cfg = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), float(sys.argv[5]), json.loads(sys.argv[6])
    raw = np.fromfile(inp, dtype=np.uint8)
    nb = raw.size // (w * h)
    if nb * w * h != raw.size:
        raise SystemExit(f"input has {raw.size} bytes, not a multiple of {w}x{h}")
    img = raw.reshape(h, w, nb)[:, :, :3]
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    run, ncls, model = load(cfg, dev)
    if dev == "cuda":
        model.half()
    scale = pixel_m / cfg["native_m"]
    tile, ov = cfg["tile"], cfg["overlap"]
    # input-resolution window that becomes one model tile
    win = max(8, int(round(tile / scale)))
    keep = max(1, int(round((tile - 2 * ov) / scale)))
    mean = torch.tensor(cfg["mean"], device=dev).view(1, 3, 1, 1)
    std = torch.tensor(cfg["std"], device=dev).view(1, 3, 1, 1)
    pad = (win - keep) // 2
    padded = np.pad(img, ((pad, win), (pad, win), (0, 0)), mode="reflect")
    t = torch.from_numpy(padded).to(dev).permute(2, 0, 1).float() / 255.0
    off = torch.tensor(cfg.get("off", []), dtype=torch.long, device=dev)
    res = np.zeros((h, w), dtype=np.uint8)
    jobs = [(y, x) for y in range(0, h, keep) for x in range(0, w, keep)]
    bs = cfg["batch"]
    with torch.no_grad():
        for k in range(0, len(jobs), bs):
            chunk = jobs[k:k + bs]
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
    if res.max() >= ncls:
        raise SystemExit("class id out of range")
    res.tofile(out)


if __name__ == "__main__":
    main()
