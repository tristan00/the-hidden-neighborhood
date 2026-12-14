"""Read facade crops of street photos (EVL-021, EVL-022; called by crates/verify/src/photos/facade.rs).

args: list_json config_json
list_json: [crop_path, ...]. config_json: {"parser": hub id of a facade segmentation model,
"clip": hub id of an image-text model, "classes": {"windows": [class names], "doors": [...],
"balconies": [...]}, "min_blob_px": n, "texts": {group: [label text, ...]}}.
Prints, on the last line, a JSON list with one object per crop: the number of window, door and
balcony blobs of at least min_blob_px pixels (4-connected), the median gap between neighbouring
window centres as a share of the crop's width (null under two windows), and per text group the
zero-shot probabilities of its labels in order. Everything is fetched from the hub (HF_HOME).
"""
import json
import sys

import numpy as np
import torch
from PIL import Image
from scipy import ndimage
from transformers import AutoImageProcessor, AutoModelForSemanticSegmentation, CLIPModel, CLIPProcessor


def main():
    crops = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    sp = AutoImageProcessor.from_pretrained(cfg["parser"])
    sm = AutoModelForSemanticSegmentation.from_pretrained(cfg["parser"]).to(dev).eval()
    names = [sm.config.id2label[i].lower() for i in range(len(sm.config.id2label))]
    ids = {k: [i for i, n in enumerate(names) if n in [c.lower() for c in v]] for k, v in cfg["classes"].items()}
    cm = CLIPModel.from_pretrained(cfg["clip"]).to(dev).eval()
    cp = CLIPProcessor.from_pretrained(cfg["clip"])
    out = []
    for path in crops:
        img = Image.open(path).convert("RGB")
        with torch.no_grad():
            seg = sm(**sp(images=img, return_tensors="pt").to(dev))
        lab = sp.post_process_semantic_segmentation(seg, target_sizes=[(img.height, img.width)])[0].cpu().numpy()
        row = {}
        for k, cls in ids.items():
            blobs, n = ndimage.label(np.isin(lab, cls))
            sizes = ndimage.sum(np.ones_like(blobs), blobs, range(1, n + 1)) if n else []
            keep = [i + 1 for i, s in enumerate(sizes) if s >= cfg["min_blob_px"]]
            row[k] = len(keep)
            if k == "windows":
                xs = sorted(ndimage.center_of_mass(np.ones_like(blobs), blobs, keep)[j][1] / img.width for j in range(len(keep)))
                gaps = np.diff(xs)
                row["window_spacing"] = float(np.median(gaps)) if len(gaps) else None
        for group, texts in cfg["texts"].items():
            inp = cp(text=texts, images=img, return_tensors="pt", padding=True).to(dev)
            with torch.no_grad():
                p = cm(**inp).logits_per_image.softmax(dim=-1)[0].cpu().tolist()
            row[group] = p
        out.append(row)
    print(json.dumps(out))


if __name__ == "__main__":
    main()
