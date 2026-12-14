"""Read builder street photos (SRC106; called by crates/sources/src/street_photos.rs).

args: todo_json config_json
todo_json: [[image_path, out_json_path], ...]. config_json: {"seg": hub id of a street segmentation
model, "clip": hub id of an image-text model, "classes": {"wall": [class names], "fence": [...],
"hedge": [...]}, "band": [top, bottom] rows of the band read as shares of the image height (the
horizon of a level camera is the middle row), "min_col": share of a column's band pixels a class
needs to hold the column, "vegetation": {class: text}, "min_vegetation": share of the band's pixels
that must be vegetation for the vegetation class to be read}.
Writes, per photo, {"wall": share of columns, "fence": ..., "hedge": ..., "open": ...,
"wall_colour": [r, g, b] median of the wall pixels (absent when none), "fence_colour": ...,
"vegetation_share": share of band pixels, "vegetation": {class: probability} (absent when too
little vegetation)}. Prints "ok" when done. Models come from the hub (HF_HOME).
"""
import json
import sys

import numpy as np
import torch
from PIL import Image
from transformers import AutoImageProcessor, AutoModelForUniversalSegmentation, CLIPModel, CLIPProcessor


def main():
    todo = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    sp = AutoImageProcessor.from_pretrained(cfg["seg"])
    sm = AutoModelForUniversalSegmentation.from_pretrained(cfg["seg"]).to(dev).eval()
    names = [sm.config.id2label[i] for i in range(len(sm.config.id2label))]
    ids = {k: [i for i, n in enumerate(names) if n in v] for k, v in cfg["classes"].items()}
    cm = CLIPModel.from_pretrained(cfg["clip"]).to(dev).eval()
    cp = CLIPProcessor.from_pretrained(cfg["clip"])
    vclasses = list(cfg["vegetation"].keys())
    vtexts = [cfg["vegetation"][k] for k in vclasses]
    for img_path, out_path in todo:
        img = Image.open(img_path).convert("RGB")
        with torch.no_grad():
            out = sm(**sp(images=img, return_tensors="pt").to(dev))
        lab = sp.post_process_semantic_segmentation(out, target_sizes=[(img.height, img.width)])[0].cpu().numpy()
        rgb = np.asarray(img)
        top, bottom = int(cfg["band"][0] * img.height), int(cfg["band"][1] * img.height)
        band, band_rgb = lab[top:bottom], rgb[top:bottom]
        row = {}
        held = np.zeros(img.width, dtype=bool)
        for k, cls in ids.items():
            m = np.isin(band, cls)
            cols = m.mean(axis=0) >= cfg["min_col"]
            cols &= ~held
            held |= cols
            row[k] = float(cols.mean())
            if k != "hedge" and m.any():
                row[k + "_colour"] = [int(x) for x in np.median(band_rgb[m], axis=0)]
        row["open"] = float(1 - held.mean())
        veg = np.isin(band, ids["hedge"]).mean()
        row["vegetation_share"] = float(veg)
        if veg >= cfg["min_vegetation"]:
            inp = cp(text=vtexts, images=img, return_tensors="pt", padding=True).to(dev)
            with torch.no_grad():
                p = cm(**inp).logits_per_image.softmax(dim=-1)[0].cpu().tolist()
            row["vegetation"] = dict(zip(vclasses, p))
        json.dump(row, open(out_path, "w"))
    print("ok")


if __name__ == "__main__":
    main()
