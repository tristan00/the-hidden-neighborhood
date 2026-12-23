import json
import sys
import time

import numpy as np
import torch
from transformers import Owlv2ForObjectDetection, Owlv2Processor
from transformers.models.owlv2.modeling_owlv2 import Owlv2ObjectDetectionOutput

from model_runner import autocast_ctx, emit_ml_stats, peak_vram_mb, pick_device, reset_peak_vram, run_oom_safe, unload_cuda


def _tensor(out):
    return out.pooler_output if hasattr(out, "pooler_output") else out


def _starts(limit, win, step):
    if limit <= win:
        return [0]
    vals = list(range(0, limit - win + 1, step))
    last = limit - win
    if vals[-1] < last:
        vals.append(last)
    return vals


def _nms(boxes, iou_thr=0.4):
    if not boxes:
        return []
    boxes = sorted(boxes, key=lambda b: -b[4])
    keep = []
    for b in boxes:
        x0, y0, x1, y1, _ = b
        a1 = (x1 - x0) * (y1 - y0)
        ok = True
        for kb in keep:
            ix0 = max(x0, kb[0])
            iy0 = max(y0, kb[1])
            ix1 = min(x1, kb[2])
            iy1 = min(y1, kb[3])
            inter = max(0, ix1 - ix0) * max(0, iy1 - iy0)
            a2 = (kb[2] - kb[0]) * (kb[3] - kb[1])
            if inter / max(a1 + a2 - inter, 1e-6) > iou_thr:
                ok = False
                break
        if ok:
            keep.append(b)
    return keep


def main():
    t_wall0 = time.perf_counter()
    inp, out, w, h, pixel_m, cfg = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4]), float(sys.argv[5]), json.loads(sys.argv[6])
    raw = np.fromfile(inp, dtype=np.uint8)
    nb = raw.size // (w * h)
    if nb * w * h != raw.size:
        raise SystemExit(f"input has {raw.size} bytes, not a multiple of {w}x{h}")
    arr = raw.reshape(h, w, nb)
    img = arr[:, :, :3]
    has_bld_plane = nb >= 5
    flair_cls = arr[:, :, 3] if has_bld_plane else None
    flair_has = arr[:, :, 4] if has_bld_plane else None

    dev = pick_device()
    reset_peak_vram(dev)
    proc = Owlv2Processor.from_pretrained(cfg["hub_id"])
    dtype = torch.float16 if dev == "cuda" else torch.float32
    model = Owlv2ForObjectDetection.from_pretrained(cfg["hub_id"], dtype=dtype).to(dev).eval()
    groups = cfg.get("groups") or [{"band": "class", "queries": cfg["queries"]}]
    flat = []
    for gi, g in enumerate(groups):
        for q in g["queries"]:
            cls_id, prompt = int(q[0]), q[1]
            thr = float(q[2]) if len(q) >= 3 else float(cfg["threshold"])
            min_m = float(q[3]) if len(q) >= 4 else 0.0
            max_m = float(q[4]) if len(q) >= 5 else 1e9
            flat.append((gi, cls_id, prompt, thr, min_m, max_m))
    texts = [[t for _, _, t, _, _, _ in flat]]
    min_thr = min(x[3] for x in flat)
    solar_ids = {int(c) for c in cfg.get("building_only_classes", [5])}

    scale = pixel_m / cfg["native_m"]
    win = max(8, int(round(cfg["tile"] / scale)))
    step = max(1, win - int(round(cfg["overlap"] / scale)))
    ng = len(groups)
    res = np.zeros((ng, h, w), dtype=np.uint8)
    best = np.zeros((ng, h, w), dtype=np.float32)

    jobs = []
    for y in _starts(h, win, step):
        for x in _starts(w, win, step):
            tile = img[y:y + win, x:x + win]
            th, tw = tile.shape[:2]
            if th < 8 or tw < 8:
                continue
            jobs.append((x, y, th, tw, tile))

    t_inf0 = time.perf_counter()
    init_bs = cfg.get("batch", 8 if dev == "cuda" else 1)
    used_bs = init_bs
    dets = {(gi, cls_id): [] for gi, cls_id, _, _, _, _ in flat}

    with torch.inference_mode():
        t_enc = proc(text=texts, return_tensors="pt").to(dev)
        with autocast_ctx(dev):
            t_out = model.owlv2.get_text_features(input_ids=t_enc["input_ids"], attention_mask=t_enc["attention_mask"])
        t_emb = _tensor(t_out).float()
        t_emb = t_emb / torch.linalg.norm(t_emb, ord=2, dim=-1, keepdim=True)
        q_mask_full = (t_enc["input_ids"][..., 0] > 0).unsqueeze(0)
        q_emb_full = t_emb.unsqueeze(0)

        def run_chunk(chunk):
            tiles = [c[4] for c in chunk]
            pix = proc(images=tiles, return_tensors="pt")["pixel_values"].to(dev)
            bs = pix.shape[0]
            with autocast_ctx(dev):
                v_out = model.owlv2.vision_model(pixel_values=pix)
                img_emb = model.owlv2.vision_model.post_layernorm(v_out[0])
                cls_tok = torch.broadcast_to(img_emb[:, :1, :], img_emb[:, :-1].shape)
                img_emb = model.layer_norm(img_emb[:, 1:, :] * cls_tok)
                fmap = img_emb.reshape(bs, model.num_patches_height, model.num_patches_width, -1)
                ifeats = fmap.reshape(bs, model.num_patches_height * model.num_patches_width, -1)
                logits, _ = model.class_predictor(ifeats, q_emb_full.to(ifeats.dtype).expand(bs, -1, -1), q_mask_full.expand(bs, -1))
                boxes = model.box_predictor(ifeats, fmap, False)
            det = Owlv2ObjectDetectionOutput(logits=logits.float(), pred_boxes=boxes.float())
            target_sizes = torch.tensor([[max(c[2], c[3]), max(c[2], c[3])] for c in chunk], device=dev)
            outs = proc.post_process_grounded_object_detection(det, threshold=min_thr, target_sizes=target_sizes)
            for (x, y, th, tw, _), r in zip(chunk, outs):
                for s, lab, b in zip(r["scores"].tolist(), r["labels"].tolist(), r["boxes"].tolist()):
                    gi, cls_id, _, thr, min_m, max_m = flat[lab]
                    if s < thr:
                        continue
                    x0, y0, x1, y1 = [int(round(v)) for v in b]
                    x0, y0, x1, y1 = max(0, x0), max(0, y0), min(tw, x1), min(th, y1)
                    if x1 <= x0 or y1 <= y0:
                        continue
                    dm = max((x1 - x0) * pixel_m, (y1 - y0) * pixel_m)
                    sm = min((x1 - x0) * pixel_m, (y1 - y0) * pixel_m)
                    if sm < min_m or dm > max_m:
                        continue
                    dets[(gi, cls_id)].append((x + x0, y + y0, x + x1, y + y1, float(s)))

        used_bs = min(used_bs, run_oom_safe(jobs, init_bs, run_chunk, dev))

    for (gi, cls_id), boxes in dets.items():
        for x0, y0, x1, y1, s in _nms(boxes, float(cfg.get("nms_iou", 0.4))):
            sl = (gi, slice(y0, y1), slice(x0, x1))
            sure = best[sl] < s
            if has_bld_plane and cls_id in solar_ids:
                f_has = flair_has[y0:y1, x0:x1] > 0
                f_bld = flair_cls[y0:y1, x0:x1] == 0
                allowed = (~f_has) | f_bld
                sure = sure & allowed
            res[sl][sure] = cls_id
            best[sl][sure] = s

    infer_s = time.perf_counter() - t_inf0
    res.tofile(out)
    vram = peak_vram_mb(dev)
    unload_cuda(model, proc, t_emb, q_emb_full)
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
