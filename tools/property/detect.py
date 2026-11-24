"""Yard object detections over a whole place from local open-weight vision models, for the fusion rules (fuse.py):

  OWLv2-large (google/owlv2-large-patch14-ensemble), open-vocabulary boxes for every class in gold.CLASSES, on 64 m
  tiles of the 0.1 m photo (lined up with the footprints), merged across tiles per class (NMS);
  RemoteCLIP ViT-L/14, a second score for each box: how much more its crop (at least 12 m) looks like "a backyard
  with a <class>" than "a backyard".

The two models were the best of six on the gold chips (bench.py). Output DATA/places/<id>/detections.pkl:
[{"cls", "box": (x0, y0, x1, y1) local metres, "owl": score, "rclip": score}].

python tools/property/detect.py [--place ID] [--min 0.08]
"""

import argparse
import json
import pickle
import sys
import threading
import time
import warnings
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np
import torch
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from bench import NAMES  # noqa: E402
from common import SIZE, places  # noqa: E402
from gold import CLASSES  # noqa: E402
from label import photo_crop  # noqa: E402

DEV = "cuda"
TILE, STEP, CRES = 64.0, 56.0, 0.1
RCLIP_CLASSES = {"pool"}


def nms(dets, iou=0.4):
    """Per-class non-maximum suppression (torchvision), across the overlapping tiles."""
    from torchvision.ops import batched_nms

    if not dets:
        return []
    bx = torch.tensor([d["box"] for d in dets], dtype=torch.float32)
    sc = torch.tensor([d["owl"] for d in dets], dtype=torch.float32)
    cl = torch.tensor([CLASSES.index(d["cls"]) for d in dets])
    keep = batched_nms(bx, sc, cl, iou)
    return [dets[i] for i in keep.tolist()]


def run(p, min_score):
    from transformers import Owlv2ForObjectDetection, Owlv2Processor
    import open_clip
    from huggingface_hub import hf_hub_download

    name = "google/owlv2-large-patch14-ensemble"
    proc = Owlv2Processor.from_pretrained(name)
    owl = Owlv2ForObjectDetection.from_pretrained(name, torch_dtype=torch.float16).to(DEV).eval()
    texts = [[f"a {NAMES[c]}" for c in CLASSES]]
    sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
    starts = list(np.arange(0, SIZE - TILE, STEP)) + [SIZE - TILE]
    jobs = [(x, y) for y in starts for x in starts]

    def fetch(xy):
        x, y = xy
        return xy, photo_crop(p, x - sdx, y - sdy, x + TILE - sdx, y + TILE - sdy, CRES)

    dets = []
    t0 = time.time()
    with ThreadPoolExecutor(6) as ex:
        for i, ((x, y), img) in enumerate(ex.map(fetch, jobs)):
            im = Image.fromarray(img)
            inp = proc(text=texts, images=im, return_tensors="pt").to(DEV)
            inp["pixel_values"] = inp["pixel_values"].half()
            with torch.no_grad():
                o = owl(**inp)
            logits = o.logits[0].float().sigmoid().cpu().numpy()  # (boxes, classes)
            boxes = o.pred_boxes[0].float().cpu().numpy()  # cx, cy, w, h in the padded square, 0-1
            best = logits.max(1)
            # OWLv2 pads to a square at the bottom/right; tiles are square, so box units are tile units.
            for j in np.nonzero(best >= min_score)[0]:
                for k in np.nonzero(logits[j] >= min_score)[0]:
                    cx, cy, w, h = boxes[j]
                    x0, x1 = x + (cx - w / 2) * TILE, x + (cx + w / 2) * TILE
                    y1, y0 = y + TILE - (cy - h / 2) * TILE, y + TILE - (cy + h / 2) * TILE
                    if w * TILE > 30 or h * TILE > 30:  # a "pool" the size of the tile is the tile
                        continue
                    dets.append({"cls": CLASSES[k], "box": (float(x0), float(y0), float(x1), float(y1)), "owl": float(logits[j, k])})
            if i % 200 == 0:
                print(f"  {p.id} tile {i}/{len(jobs)} {time.time() - t0:.0f}s, {len(dets)} raw boxes", flush=True)
    dets = nms(dets)
    del owl
    torch.cuda.empty_cache()

    # RemoteCLIP second opinion on each box's surroundings.
    ckpt = hf_hub_download("chendelong/RemoteCLIP", "RemoteCLIP-ViT-L-14.pt")
    rc, _, pre = open_clip.create_model_and_transforms("ViT-L-14")
    rc.load_state_dict(torch.load(ckpt, map_location="cpu"))
    rc = rc.to(DEV).eval()
    tok = open_clip.get_tokenizer("ViT-L-14")
    with torch.no_grad():
        tf = rc.encode_text(tok([f"an aerial photo of a backyard with a {NAMES[c]}" for c in CLASSES] + ["an aerial photo of a backyard"]).to(DEV))
        tf = tf / tf.norm(dim=-1, keepdim=True)

    def crop(d):
        x0, y0, x1, y1 = d["box"]
        cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
        half = max(6.0, 0.75 * max(x1 - x0, y1 - y0))
        return photo_crop(p, cx - half - sdx, cy - half - sdy, cx + half - sdx, cy + half - sdy, CRES)

    # Only the classes whose fusion rule uses this vote (pools); every other box keeps rclip = None.
    cand = [d for d in dets if d["cls"] in RCLIP_CLASSES]
    for d in dets:
        d["rclip"] = None
    with ThreadPoolExecutor(6) as ex:
        for d, img in zip(cand, ex.map(crop, cand)):
            with torch.no_grad():
                f = rc.encode_image(pre(Image.fromarray(img))[None].to(DEV))
                f = f / f.norm(dim=-1, keepdim=True)
            sim = (f @ tf.T)[0].float().cpu().numpy()
            d["rclip"] = float(sim[CLASSES.index(d["cls"])] - sim[-1])
    pickle.dump(dets, open(p.dir / "detections.pkl", "wb"))
    from collections import Counter

    return f"{len(dets)} boxes in {time.time() - t0:.0f}s: " + str(dict(Counter(d["cls"] for d in dets if d["owl"] >= 0.2)))


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--place")
    ap.add_argument("--min", type=float, default=0.08)
    a = ap.parse_args()
    for p in places(a.place):
        if (p.dir / "detections.pkl").exists():
            print(p.id, "cached")
            continue
        print(p.id, run(p, a.min), flush=True)
