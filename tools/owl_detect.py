"""Run an open-vocabulary object detector from the Hugging Face hub over a raster (SRC135, SRC136):
OWLv2 (transformers Owlv2ForObjectDetection) is asked for each class by its text queries, tile by
tile at the ground size it reads best, and each box it is sure of (score >= threshold) is burnt into
the output as its class (a later, surer box over an earlier one wins).

args: in_path out_path width height pixel_m model_json (the protocol of tools/segformer.py)
in_path: width*height pixels, bands interleaved, u8. out_path: width*height u8 class ids, 0 none.
model_json: {"hub_id", "queries": [[class id, "text"], ...], "threshold", "native_m", "tile",
"overlap"}. Everything is fetched from the hub (cached under HF_HOME). Prints nothing on success.
"""
import json
import sys

import numpy as np
import torch


def main():
    inp, out, w, h, pixel_m, cfg = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), float(sys.argv[5]), json.loads(sys.argv[6])
    from transformers import Owlv2ForObjectDetection, Owlv2Processor
    raw = np.fromfile(inp, dtype=np.uint8)
    nb = raw.size // (w * h)
    if nb * w * h != raw.size:
        raise SystemExit(f"input has {raw.size} bytes, not a multiple of {w}x{h}")
    img = raw.reshape(h, w, nb)[:, :, :3]
    dev = "cuda" if torch.cuda.is_available() else "cpu"
    proc = Owlv2Processor.from_pretrained(cfg["hub_id"])
    model = Owlv2ForObjectDetection.from_pretrained(cfg["hub_id"]).to(dev).eval()
    ids = [q[0] for q in cfg["queries"]]
    texts = [[q[1] for q in cfg["queries"]]]
    # an input window that becomes one model tile at the model's ground size
    scale = pixel_m / cfg["native_m"]
    win = max(8, int(round(cfg["tile"] / scale)))
    step = max(1, win - int(round(cfg["overlap"] / scale)))
    res = np.zeros((h, w), dtype=np.uint8)
    best = np.zeros((h, w), dtype=np.float32)
    with torch.no_grad():
        for y in range(0, h, step):
            for x in range(0, w, step):
                tile = img[y:y + win, x:x + win]
                th, tw = tile.shape[:2]
                if th < 8 or tw < 8:
                    continue
                enc = proc(text=texts, images=tile, return_tensors="pt").to(dev)
                o = model(**enc)
                # boxes in the tile's own pixels (the processor pads to a square of the longer side)
                side = max(th, tw)
                r = proc.post_process_grounded_object_detection(o, threshold=cfg["threshold"], target_sizes=torch.tensor([[side, side]], device=dev))[0]
                for s, lab, b in zip(r["scores"].tolist(), r["labels"].tolist(), r["boxes"].tolist()):
                    x0, y0, x1, y1 = [int(round(v)) for v in b]
                    x0, y0, x1, y1 = max(0, x0), max(0, y0), min(tw, x1), min(th, y1)
                    if x1 <= x0 or y1 <= y0:
                        continue
                    sl = (slice(y + y0, y + y1), slice(x + x0, x + x1))
                    sure = best[sl] < s
                    res[sl][sure] = ids[lab]
                    best[sl][sure] = s
    res.tofile(out)


if __name__ == "__main__":
    main()
