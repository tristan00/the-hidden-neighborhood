import json
import sys

import numpy as np
import torch
from PIL import Image
from scipy import ndimage
from transformers import AutoImageProcessor, AutoModelForSemanticSegmentation, CLIPModel, CLIPProcessor

from model_runner import autocast_ctx, pick_device, unload_cuda, white_balance_neutral


def _tensor(out):
    return out.pooler_output if hasattr(out, "pooler_output") else out


def _wb_crop(rgb):
    out = white_balance_neutral(rgb)
    return rgb if out is None else out


def main():
    crops = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = pick_device()
    dtype = torch.float16 if dev == "cuda" else torch.float32
    sp = AutoImageProcessor.from_pretrained(cfg["parser"])
    sm = AutoModelForSemanticSegmentation.from_pretrained(cfg["parser"], torch_dtype=dtype).to(dev).eval()
    names = [sm.config.id2label[i].lower() for i in range(len(sm.config.id2label))]
    ids = {k: [i for i, n in enumerate(names) if n in [c.lower() for c in v]] for k, v in cfg["classes"].items()}
    facade_ids = [i for i, n in enumerate(names) if n == "facade"]
    out = []
    seg_bs = 16 if dev == "cuda" else 4
    with torch.inference_mode():
        for start in range(0, len(crops), seg_bs):
            chunk = crops[start:start + seg_bs]
            imgs = [Image.open(path).convert("RGB") for path in chunk]
            sizes = [(img.height, img.width) for img in imgs]
            with autocast_ctx(dev):
                seg = sm(**sp(images=imgs, return_tensors="pt").to(dev))
            labs = sp.post_process_semantic_segmentation(seg, target_sizes=sizes)
            for img, lab_t in zip(imgs, labs):
                lab = lab_t.cpu().numpy()
                rgb = np.asarray(img)
                row = {}
                for k, cls in ids.items():
                    blobs, n = ndimage.label(np.isin(lab, cls))
                    sizes_b = ndimage.sum(np.ones_like(blobs), blobs, range(1, n + 1)) if n else []
                    keep = [i + 1 for i, s in enumerate(sizes_b) if s >= cfg["min_blob_px"]]
                    row[k] = len(keep)
                    if k == "windows":
                        xs = sorted(ndimage.center_of_mass(np.ones_like(blobs), blobs, keep)[j][1] / img.width for j in range(len(keep)))
                        gaps = np.diff(xs)
                        row["window_spacing"] = float(np.median(gaps)) if len(gaps) else None
                    elif k == "doors" and keep:
                        coms = ndimage.center_of_mass(np.ones_like(blobs), blobs, keep)
                        row["door_cxs"] = [round(float(c[1] / max(1, img.width)), 4) for c in coms]
                if facade_ids:
                    fm = np.isin(lab, facade_ids)
                    if int(fm.sum()) >= 16:
                        wb = _wb_crop(rgb)
                        wb_f = wb.astype(np.float32)
                        luma = 0.299 * wb_f[:, :, 0] + 0.587 * wb_f[:, :, 1] + 0.114 * wb_f[:, :, 2]
                        sel = fm & (luma >= 28.0) & (luma <= 245.0)
                        if int(sel.sum()) < 16:
                            sel = fm
                        med = [int(max(0, min(255, round(float(v))))) for v in np.median(wb[sel], axis=0)]
                        row["wall_colour"] = f"#{med[0]:02x}{med[1]:02x}{med[2]:02x}"
                out.append(row)
    unload_cuda(sm, sp)

    cm = CLIPModel.from_pretrained(cfg["clip"], torch_dtype=dtype).to(dev).eval()
    cp = CLIPProcessor.from_pretrained(cfg["clip"])
    with torch.inference_mode():
        logit_scale = cm.logit_scale.exp().float()
        group_feats = {}
        for group, texts in cfg["texts"].items():
            inp = cp(text=texts, return_tensors="pt", padding=True).to(dev)
            with autocast_ctx(dev):
                feat = _tensor(cm.get_text_features(**inp)).float()
            group_feats[group] = feat / feat.norm(dim=-1, keepdim=True)
        bs = 16 if dev == "cuda" else 1
        for i in range(0, len(crops), bs):
            chunk_paths = crops[i:i + bs]
            imgs = [Image.open(p).convert("RGB") for p in chunk_paths]
            inp = cp(images=imgs, return_tensors="pt").to(dev)
            with autocast_ctx(dev):
                emb = _tensor(cm.get_image_features(**inp)).float()
            emb = emb / emb.norm(dim=-1, keepdim=True)
            for group, t_feat in group_feats.items():
                probs = (logit_scale * (emb @ t_feat.T)).softmax(dim=-1).cpu().tolist()
                for j, p in enumerate(probs):
                    out[i + j][group] = p
    unload_cuda(cm, cp)
    print(json.dumps(out))


if __name__ == "__main__":
    main()
