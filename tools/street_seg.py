import json
import sys

import numpy as np
import torch
from PIL import Image
from transformers import AutoImageProcessor, AutoModelForUniversalSegmentation

from model_runner import autocast_ctx, pick_device, run_oom_safe, unload_cuda


def main():
    items = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = pick_device()
    dtype = torch.float16 if dev == "cuda" else torch.float32
    proc = AutoImageProcessor.from_pretrained(cfg["hub_id"])
    model = AutoModelForUniversalSegmentation.from_pretrained(cfg["hub_id"], torch_dtype=dtype).to(dev).eval()
    names = [model.config.id2label[i] for i in range(len(model.config.id2label))]
    if len(names) > 255:
        raise SystemExit("more than 255 classes")

    def run_chunk(chunk):
        imgs = [Image.open(i).convert("RGB") for i, _ in chunk]
        inputs = proc(images=imgs, return_tensors="pt").to(dev)
        with autocast_ctx(dev):
            out = model(**inputs)
        maps = proc.post_process_semantic_segmentation(out, target_sizes=[(im.height, im.width) for im in imgs])
        for (_, o), m in zip(chunk, maps):
            m.to("cpu").numpy().astype(np.uint8).tofile(o)

    with torch.inference_mode():
        run_oom_safe(items, cfg["batch"] if dev == "cuda" else 1, run_chunk, dev)
    unload_cuda(model, proc)
    print(json.dumps(names))


if __name__ == "__main__":
    main()
