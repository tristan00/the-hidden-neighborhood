"""Semantic segmentation of street-level photos with a Hugging Face hub model (Mask2Former or any
model with a semantic post-processor).

args: list_json model_json
list_json: [[in_image_path, out_path], ...]; each out_path gets width*height u8 class ids at the
photo's own size. model_json: {"hub_id", "batch"}. Prints the model's class names (index order)
as JSON on the last line; raises on any failure.
"""
import json
import sys

import numpy as np
import torch
from PIL import Image
from transformers import AutoImageProcessor, AutoModelForUniversalSegmentation


def main():
    items = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    proc = AutoImageProcessor.from_pretrained(cfg["hub_id"])
    model = AutoModelForUniversalSegmentation.from_pretrained(cfg["hub_id"]).to(dev).eval()
    names = [model.config.id2label[i] for i in range(len(model.config.id2label))]
    if len(names) > 255:
        raise SystemExit("more than 255 classes")
    b = cfg["batch"]
    for k in range(0, len(items), b):
        chunk = items[k : k + b]
        imgs = [Image.open(i).convert("RGB") for i, _ in chunk]
        inputs = proc(images=imgs, return_tensors="pt").to(dev)
        with torch.no_grad(), torch.autocast(device_type=dev, dtype=torch.float16, enabled=dev == "cuda"):
            out = model(**inputs)
        maps = proc.post_process_semantic_segmentation(out, target_sizes=[(im.height, im.width) for im in imgs])
        for (_, o), m in zip(chunk, maps):
            m.to("cpu").numpy().astype(np.uint8).tofile(o)
    print(json.dumps(names))


if __name__ == "__main__":
    main()
