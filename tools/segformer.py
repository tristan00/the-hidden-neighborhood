"""Run a SegFormer semantic-segmentation model from the Hugging Face hub over a raster.

args: in_path out_path width height pixel_m model_json
in_path: width*height pixels, bands interleaved, u8. out_path: width*height u8 class ids.
model_json: {"hub_id", "native_m" (ground size of a pixel the model was trained on), "tile",
"overlap", "mean", "std", "batch"}. Everything the model needs is fetched from the hub (cached
under HF_HOME). Prints nothing on success; raises on any failure.
"""
import json
import sys

import numpy as np
import torch
import torch.nn.functional as F
from transformers import SegformerForSemanticSegmentation


def main():
    inp, out, w, h, pixel_m, cfg = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), float(sys.argv[5]), json.loads(sys.argv[6])
    raw = np.fromfile(inp, dtype=np.uint8)
    nb = raw.size // (w * h)
    if nb * w * h != raw.size:
        raise SystemExit(f"input has {raw.size} bytes, not a multiple of {w}x{h}")
    img = raw.reshape(h, w, nb)[:, :, :3]
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    model = SegformerForSemanticSegmentation.from_pretrained(cfg["hub_id"]).to(dev).eval()
    if dev == "cuda":
        model = model.half()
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
    ncls = model.config.num_labels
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
            logits = model(pixel_values=batch).logits.float()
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
