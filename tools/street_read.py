from collections import deque
from concurrent.futures import ThreadPoolExecutor
import json
import math
import sys
import time

import numpy as np
import torch
from PIL import Image
from transformers import AutoImageProcessor, AutoModelForSemanticSegmentation, AutoModelForUniversalSegmentation, CLIPModel, CLIPProcessor

from model_runner import autocast_ctx, emit_ml_stats, peak_vram_mb, pick_device, reset_peak_vram, run_oom_safe, unload_cuda, white_balance_neutral

MAX_IMG_DIM = 1024
MAX_PARSER_DIM = 512


def _tensor(out):
    return out.pooler_output if hasattr(out, "pooler_output") else out


def _hex(rgb):
    r, g, b = [int(max(0, min(255, round(float(v))))) for v in rgb]
    return f"#{r:02x}{g:02x}{b:02x}"


def _bool_lut(cls_ids):
    lut = np.zeros(256, dtype=bool)
    if cls_ids:
        lut[np.asarray(cls_ids, dtype=np.int64)] = True
    return lut


def _azimuth_offset_deg(cx, aspect, is_pano):
    if is_pano:
        off = (cx - 0.5) * 360.0
        while off > 180.0:
            off -= 360.0
        while off < -180.0:
            off += 360.0
        return off
    a = max(0.5, min(2.5, aspect))
    hfov = math.radians(80.0 if a >= 1.5 else 68.0)
    half_t = math.tan(hfov * 0.5)
    return math.degrees(math.atan((cx - 0.5) * 2.0 * half_t))


def _circ_dist(a, b):
    d = abs(a - b) % 1.0
    return min(d, 1.0 - d)


def _box_iou(a, b):
    ix0 = max(a[0], b[0])
    iy0 = max(a[1], b[1])
    ix1 = min(a[2], b[2])
    iy1 = min(a[3], b[3])
    iw = max(0, ix1 - ix0)
    ih = max(0, iy1 - iy0)
    inter = iw * ih
    if inter <= 0:
        return 0.0
    area_a = max(1, (a[2] - a[0]) * (a[3] - a[1]))
    area_b = max(1, (b[2] - b[0]) * (b[3] - b[1]))
    return inter / float(area_a + area_b - inter)


def _horiz_overlap_frac(a, b):
    iw = max(0, min(a[2], b[2]) - max(a[0], b[0]))
    if iw <= 0:
        return 0.0
    min_w = max(1, min(a[2] - a[0], b[2] - b[0]))
    return iw / float(min_w)


def _building_components(mask, is_pano, min_frac=0.015, max_n=4):
    h, w = mask.shape
    if not mask.any():
        return []
    step = max(1, max(h, w) // 160)
    sub = mask[::step, ::step]
    sh, sw = sub.shape
    total_sub = max(1, sh * sw)
    min_sub = max(4, int(math.ceil(min_frac * total_sub)))
    ys_nz, xs_nz = np.nonzero(sub)
    if len(ys_nz) < min_sub:
        return []
    visited = np.zeros_like(sub, dtype=bool)
    cands = []
    for y0, x0 in zip(ys_nz.tolist(), xs_nz.tolist()):
        if visited[y0, x0]:
            continue
        q = deque([(y0, x0)])
        visited[y0, x0] = True
        coords = []
        xmin = xmax = x0
        ymin = ymax = y0
        while q:
            cy, cx = q.popleft()
            coords.append((cy, cx))
            if cx < xmin:
                xmin = cx
            if cx > xmax:
                xmax = cx
            if cy < ymin:
                ymin = cy
            if cy > ymax:
                ymax = cy
            for dy, dx in ((-1, 0), (1, 0), (0, -1), (0, 1)):
                ny = cy + dy
                nx = (cx + dx) % sw if is_pano else cx + dx
                if 0 <= ny < sh and 0 <= nx < sw and sub[ny, nx] and not visited[ny, nx]:
                    visited[ny, nx] = True
                    q.append((ny, nx))
        cnt = len(coords)
        if cnt < min_sub:
            continue
        def _make_cand(pts_coords):
            ys = np.array([p[0] for p in pts_coords], dtype=np.float32)
            xs = np.array([p[1] for p in pts_coords], dtype=np.float32)
            area_frac = len(pts_coords) / float(total_sub)
            my = float(ys.mean()) / max(1, sh)
            if is_pano:
                theta = xs * (2.0 * math.pi / max(1, sw))
                cx_norm = (math.atan2(float(np.sin(theta).mean()), float(np.cos(theta).mean())) / (2.0 * math.pi)) % 1.0
                score = area_frac * (0.7 + 0.3 * my)
            else:
                cx_norm = float(xs.mean()) / max(1, sw)
                score = area_frac * (0.75 + 0.25 * max(0.0, 1.0 - abs(cx_norm - 0.5) * 2.0)) * (0.7 + 0.3 * my)
            px0 = int(int(xs.min()) * step)
            py0 = int(int(ys.min()) * step)
            px1 = min(w, int((int(xs.max()) + 1) * step))
            py1 = min(h, int((int(ys.max()) + 1) * step))
            return (score, area_frac, cx_norm, (px0, py0, px1, py1), pts_coords)

        span_sub_x = xmax - xmin + 1
        n_slices = 3 if span_sub_x >= int(0.72 * sw) else (2 if span_sub_x >= int(0.42 * sw) else 1)
        if n_slices > 1 and (ymax - ymin + 1) >= 4:
            slice_w = span_sub_x / float(n_slices)
            buckets = [[] for _ in range(n_slices)]
            for cy, cx in coords:
                si = min(n_slices - 1, int((cx - xmin) / max(slice_w, 1.0)))
                buckets[si].append((cy, cx))
            valid_slices = [b for b in buckets if len(b) >= min_sub]
            if len(valid_slices) >= 2:
                for b_coords in valid_slices:
                    cands.append(_make_cand(b_coords))
                continue
        cands.append(_make_cand(coords))
    cands.sort(key=lambda item: item[0], reverse=True)
    selected = []
    min_dx = 0.06 if is_pano else 0.10
    for score, area_frac, cx_norm, box, coords in cands:
        dup = False
        for _, _, sel_cx, sel_box, _ in selected:
            if _box_iou(box, sel_box) >= 0.30:
                dup = True
                break
            d_cx = _circ_dist(cx_norm, sel_cx) if is_pano else abs(cx_norm - sel_cx)
            if (is_pano and d_cx < min_dx) or (d_cx < min_dx and _horiz_overlap_frac(box, sel_box) >= 0.50):
                dup = True
                break
        if dup:
            continue
        selected.append((score, area_frac, cx_norm, box, coords))
        if len(selected) >= max_n:
            break
    out = []
    for _, area_frac, cx_norm, box, coords in selected:
        comp_sub = np.zeros_like(sub, dtype=bool)
        ys_i, xs_i = zip(*coords)
        comp_sub[np.array(ys_i), np.array(xs_i)] = True
        full = np.repeat(np.repeat(comp_sub, step, axis=0), step, axis=1)[:h, :w] & mask
        if full.any():
            out.append((full, cx_norm, area_frac, box))
    return out


def _extract_boxes(mask, min_px, max_n, target_dim=1024, min_aspect=0.0):
    h, w = mask.shape
    if not mask.any():
        return []
    step = max(1, max(h, w) // target_dim)
    sub = mask if step == 1 else mask[::step, ::step]
    sh, sw = sub.shape
    min_sub = max(2, int(math.ceil(min_px / (step * step))))
    ys_nz, xs_nz = np.nonzero(sub)
    if len(ys_nz) < min_sub:
        return []
    visited = np.zeros_like(sub, dtype=bool)
    comps = []
    for y0, x0 in zip(ys_nz.tolist(), xs_nz.tolist()):
        if visited[y0, x0]:
            continue
        q = deque([(y0, x0)])
        visited[y0, x0] = True
        xmin = xmax = x0
        ymin = ymax = y0
        cnt = 0
        while q:
            cy, cx = q.popleft()
            cnt += 1
            if cx < xmin:
                xmin = cx
            if cx > xmax:
                xmax = cx
            if cy < ymin:
                ymin = cy
            if cy > ymax:
                ymax = cy
            for dy, dx in ((-1, 0), (1, 0), (0, -1), (0, 1)):
                ny, nx = cy + dy, cx + dx
                if 0 <= ny < sh and 0 <= nx < sw and sub[ny, nx] and not visited[ny, nx]:
                    visited[ny, nx] = True
                    q.append((ny, nx))
        if cnt < min_sub:
            continue
        px0 = int(xmin * step)
        py0 = int(ymin * step)
        px1 = min(w, int((xmax + 1) * step))
        py1 = min(h, int((ymax + 1) * step))
        bw = px1 - px0
        bh = py1 - py0
        if min_aspect > 0.0 and bh < min_aspect * max(1, bw):
            continue
        comps.append((cnt * step * step, px0, py0, px1, py1))
    comps.sort(key=lambda item: item[0], reverse=True)
    return comps[:max_n]


def _detect_sky_wires(rgb, lab_sub, sky_lut, excl_lut):
    if not sky_lut.any():
        return False
    h, w = lab_sub.shape
    h2 = max(20, int(0.55 * h))
    if h2 < 20 or w < 48:
        return False
    sky = sky_lut[lab_sub[:h2]]
    if float(sky.mean()) < 0.06:
        return False
    if excl_lut.any():
        sky &= ~excl_lut[lab_sub[:h2]]
    eroded = sky[6:-6, 6:-6] & sky[:-12, 6:-6] & sky[12:, 6:-6] & sky[6:-6, :-12] & sky[6:-6, 12:]
    if not eroded.any():
        return False
    sub_rgb = rgb[:h2].astype(np.float32)
    gray = 0.299 * sub_rgb[:, :, 0] + 0.587 * sub_rgb[:, :, 1] + 0.114 * sub_rgb[:, :, 2]
    center = gray[6:-6, 6:-6]
    up = np.maximum(gray[3:-9, 6:-6], gray[2:-10, 6:-6])
    dn = np.maximum(gray[9:-3, 6:-6], gray[10:-2, 6:-6])
    dark_ridge = (np.minimum(up, dn) - center >= 28.0) & (np.abs(up - dn) <= 35.0) & (center <= 165.0)
    wire_px = eroded & dark_ridge
    eh, ew = wire_px.shape
    step = max(1, max(eh, ew) // 512)
    sh = (eh // step) * step
    sw = (ew // step) * step
    if sh < step or sw < step:
        return False
    sub = wire_px[:sh, :sw].reshape(sh // step, step, sw // step, step).any(axis=(1, 3))
    nh, nw = sub.shape
    if int(sub.sum()) < max(16, int(0.08 * nw)):
        return False
    min_span_cells = max(16, int(0.16 * nw))
    ys_nz, xs_nz = np.nonzero(sub)
    visited = np.zeros_like(sub, dtype=bool)
    neighbors = [(dy, dx) for dy in (-1, 0, 1) for dx in (-2, -1, 0, 1, 2) if dy != 0 or dx != 0]
    for y0, x0 in zip(ys_nz.tolist(), xs_nz.tolist()):
        if visited[y0, x0]:
            continue
        q = deque([(y0, x0)])
        visited[y0, x0] = True
        xmin = xmax = x0
        ymin = ymax = y0
        by_x = {}
        cnt = 0
        while q:
            cy, cx = q.popleft()
            cnt += 1
            if cx < xmin:
                xmin = cx
            if cx > xmax:
                xmax = cx
            if cy < ymin:
                ymin = cy
            if cy > ymax:
                ymax = cy
            lst = by_x.get(cx)
            if lst is None:
                by_x[cx] = [cy]
            else:
                lst.append(cy)
            for dy, dx in neighbors:
                ny, nx = cy + dy, cx + dx
                if 0 <= ny < nh and 0 <= nx < nw and sub[ny, nx] and not visited[ny, nx]:
                    visited[ny, nx] = True
                    q.append((ny, nx))
        span_x = xmax - xmin + 1
        if span_x < min_span_cells:
            continue
        span_y = ymax - ymin + 1
        if span_y > max(6, int(0.40 * span_x)):
            continue
        cols_hit = len(by_x)
        if cols_hit / float(span_x) < 0.65:
            continue
        if cnt / float(cols_hit) > 3.5:
            continue
        xs_arr = np.array(sorted(by_x.keys()), dtype=np.float32)
        ys_arr = np.array([float(np.median(by_x[int(x)])) for x in xs_arr], dtype=np.float32)
        deg = 2 if len(xs_arr) >= 6 else 1
        coeffs = np.polyfit(xs_arr, ys_arr, deg)
        resid = ys_arr - np.polyval(coeffs, xs_arr)
        if float(np.sqrt(np.mean(resid * resid))) <= 3.0:
            return True
    return False


def _masked_crop(rgb, mask, min_px=16):
    ys, xs = np.where(mask)
    if len(ys) == 0:
        return None
    x0, y0, x1, y1 = int(xs.min()), int(ys.min()), int(xs.max()) + 1, int(ys.max()) + 1
    if x1 - x0 < min_px or y1 - y0 < min_px:
        return None
    crop_rgb = rgb[y0:y1, x0:x1].copy()
    crop_mask = mask[y0:y1, x0:x1]
    crop_rgb[~crop_mask] = 128
    return Image.fromarray(crop_rgb)


def _roof_crop(rgb, box):
    h, w = rgb.shape[:2]
    px0, py0, px1, py1 = box
    bw = max(1, px1 - px0)
    bh = max(1, py1 - py0)
    x0 = max(0, px0 - int(round(0.10 * bw)))
    x1 = min(w, px1 + int(round(0.10 * bw)))
    y0 = max(0, py0 - int(round(0.25 * bh)))
    y1 = min(h, py1)
    if x1 - x0 < 16 or y1 - y0 < 16:
        return None
    return Image.fromarray(rgb[y0:y1, x0:x1])


def _white_balance_rgb(rgb, lab, road_lut, sw_lut):
    rm = road_lut[lab] | sw_lut[lab]
    if int(rm.sum()) >= 120:
        out = white_balance_neutral(rgb, mask=rm, min_px=60, diff_max=28.0, luma_min=35.0, luma_max=225.0)
        if out is not None:
            return out
    out = white_balance_neutral(rgb, min_px=120)
    return rgb if out is None else out


def _box_crop(rgb, px0, py0, px1, py1, pad_frac=0.15):
    h, w = rgb.shape[:2]
    pad_x = max(2, int(round((px1 - px0) * pad_frac)))
    pad_y = max(2, int(round((py1 - py0) * pad_frac)))
    x0, y0 = max(0, px0 - pad_x), max(0, py0 - pad_y)
    x1, y1 = min(w, px1 + pad_x), min(h, py1 + pad_y)
    if x1 - x0 < 10 or y1 - y0 < 10:
        return None
    return Image.fromarray(rgb[y0:y1, x0:x1])


def _load_one_image(item):
    img_path, out_path = item
    with Image.open(img_path) as raw:
        im = raw.convert("RGB")
    orig_w, orig_h = im.size
    if max(orig_w, orig_h) > MAX_IMG_DIM:
        im.thumbnail((MAX_IMG_DIM, MAX_IMG_DIM), Image.Resampling.BILINEAR)
    rgb = np.asarray(im)
    return img_path, out_path, im, rgb, orig_h, orig_w


def _preload_images(todo):
    if len(todo) <= 4:
        return [_load_one_image(it) for it in todo]
    with ThreadPoolExecutor(max_workers=min(8, len(todo))) as ex:
        return list(ex.map(_load_one_image, todo))


def run_mask2former(loaded, cfg, dev):
    sp = AutoImageProcessor.from_pretrained(cfg["seg"])
    dtype = torch.float16 if dev == "cuda" else torch.float32
    sm = AutoModelForUniversalSegmentation.from_pretrained(cfg["seg"], dtype=dtype).to(dev).eval()
    names = [sm.config.id2label[i] for i in range(len(sm.config.id2label))]
    class_luts = {k: _bool_lut([i for i, n in enumerate(names) if n in v]) for k, v in cfg["classes"].items()}
    building_lut = _bool_lut([i for i, n in enumerate(names) if n == "Building"])
    road_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Road", "Service Lane", "Bike Lane")])
    sidewalk_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Sidewalk", "Pedestrian Area")])
    curb_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Curb", "Curb Cut")])
    out_lut = _bool_lut([
        i for i, n in enumerate(names)
        if n in ("Road", "Service Lane", "Bike Lane", "Sidewalk", "Pedestrian Area", "Building", "Wall", "Fence", "Vegetation", "Sky", "Terrain", "Bridge", "Guard Rail", "Barrier", "Curb", "Curb Cut")
    ])
    sign_front_lut = _bool_lut([i for i, n in enumerate(names) if n == "Traffic Sign (Front)"])
    sign_back_lut = _bool_lut([i for i, n in enumerate(names) if n == "Traffic Sign (Back)"])
    barrier_lut = _bool_lut([i for i, n in enumerate(names) if n == "Barrier"])
    utility_pole_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Utility Pole", "Pole", "Traffic Sign Frame")])
    street_light_lut = _bool_lut([i for i, n in enumerate(names) if n == "Street Light"])
    traffic_light_lut = _bool_lut([i for i, n in enumerate(names) if n == "Traffic Light"])
    sky_lut = _bool_lut([i for i, n in enumerate(names) if n == "Sky"])
    wire_excl_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Building", "Vegetation", "Utility Pole", "Pole", "Street Light", "Traffic Light", "Traffic Sign (Front)", "Traffic Sign (Back)", "Traffic Sign Frame")])
    banner_lut = _bool_lut([i for i, n in enumerate(names) if n in ("Banner", "Billboard")])
    inlet_lut = _bool_lut([i for i, n in enumerate(names) if n == "Catch Basin"])
    manhole_lut = _bool_lut([i for i, n in enumerate(names) if n == "Manhole"])
    lane_mark_lut = _bool_lut([i for i, n in enumerate(names) if n == "Lane Marking - General"])
    bench_lut = _bool_lut([i for i, n in enumerate(names) if n == "Bench"])
    trash_lut = _bool_lut([i for i, n in enumerate(names) if n == "Trash Can"])
    mailbox_lut = _bool_lut([i for i, n in enumerate(names) if n == "Mailbox"])
    hydrant_lut = _bool_lut([i for i, n in enumerate(names) if n == "Fire Hydrant"])

    min_bld = min(float(cfg.get("min_building", 0.06)), 0.015)
    max_facades = max(int(cfg.get("max_facades", 4)), 5)
    min_facade_share = min(float(cfg.get("min_facade_share", 0.015)), 0.005)
    min_veg_cfg = min(float(cfg.get("min_vegetation", 0.1)), 0.06)
    min_col_default = float(cfg["min_col"])
    batch_size = 16 if dev == "cuda" else 1
    results = []

    def run_chunk(chunk):
        imgs = [it[2] for it in chunk]
        sizes = [(it[2].height, it[2].width) for it in chunk]
        inputs = sp(images=imgs, return_tensors="pt").to(dev)
        if dev == "cuda":
            inputs["pixel_values"] = inputs["pixel_values"].to(dtype)
        with autocast_ctx(dev):
            out = sm(**inputs)
        labs = sp.post_process_semantic_segmentation(out, target_sizes=sizes)
        for (img_path, out_path, im, rgb, orig_h, orig_w), lab_t in zip(chunk, labs):
            lab = lab_t.to(torch.uint8).cpu().numpy()
            outdoor_share = float(out_lut[lab].mean()) if out_lut.any() else 1.0
            road_px = float(road_lut[lab].mean()) if road_lut.any() else 0.0
            sw_px = float(sidewalk_lut[lab].mean()) if sidewalk_lut.any() else 0.0
            sky_px = float(sky_lut[lab].mean()) if sky_lut.any() else 0.0
            if outdoor_share < 0.08 or (road_px + sw_px < 0.03 and sky_px < 0.04):
                results.append((img_path, out_path, im, {"skip": True}, [], None, [], None, None))
                continue
            wb_rgb = _white_balance_rgb(rgb, lab, road_lut, sidewalk_lut)
            ih, iw = im.height, im.width
            aspect = orig_w / max(1, orig_h)
            is_pano = orig_w >= int(1.95 * orig_h)
            top, bottom = int(0.45 * ih), int(0.85 * ih)
            band, band_rgb = lab[top:bottom], rgb[top:bottom]
            row = {"aspect": round(aspect, 3)}
            if is_pano:
                row["is_pano"] = True
            held = np.zeros(iw, dtype=bool)
            for k, klut in class_luts.items():
                m = klut[band]
                col_th = min(min_col_default, 0.16) if k in ("wall", "fence") else min(min_col_default, 0.20)
                cols = m.mean(axis=0) >= col_th
                cols &= ~held
                held |= cols
                row[k] = float(cols.mean())
                if k != "hedge" and m.any():
                    row[k + "_colour"] = [int(x) for x in np.median(band_rgb[m], axis=0)]
            row["open"] = float(1 - held.mean())
            veg_band = lab[int(0.15 * ih):bottom]
            veg = float(class_luts["hedge"][veg_band].mean())
            row["vegetation_share"] = veg
            veg_crop = None
            if veg >= min_veg_cfg:
                vm = class_luts["hedge"][lab]
                veg_crop = _masked_crop(rgb, vm)

            facade_items = []
            facades = []
            if building_lut.any():
                bm = building_lut[lab]
                if float(bm.mean()) >= min_bld:
                    comps = _building_components(bm, is_pano, min_frac=min_facade_share, max_n=max_facades)
                    for comp, cx_norm, area_frac, box in comps:
                        px0, py0, px1, py1 = box
                        comp_local = comp[py0:py1, px0:px1]
                        crop_wb = wb_rgb[py0:py1, px0:px1]
                        crop_raw = rgb[py0:py1, px0:px1].copy()
                        crop_raw[~comp_local] = 128
                        parser_crop = Image.fromarray(crop_raw) if (px1 - px0) >= 16 and (py1 - py0) >= 16 else None
                        if parser_crop is not None and max(parser_crop.size) > MAX_PARSER_DIM:
                            parser_crop.thumbnail((MAX_PARSER_DIM, MAX_PARSER_DIM), Image.Resampling.BILINEAR)
                        f_entry = {
                            "colour": _hex(np.median(crop_wb[comp_local], axis=0)),
                            "cx": round(float(cx_norm), 4),
                            "az_offset_deg": round(float(_azimuth_offset_deg(cx_norm, aspect, is_pano)), 2),
                            "area": round(float(area_frac), 4),
                        }
                        f_idx = len(facades)
                        facades.append(f_entry)
                        facade_items.append((f_idx, _masked_crop(rgb, comp), _roof_crop(rgb, box), parser_crop, comp_local, crop_wb, box))
            if facades:
                row["facades"] = facades

            s_top, s_bot = int(0.45 * ih), int(0.95 * ih)
            l_x0, l_x1 = (iw // 4, iw // 2) if is_pano else (0, iw // 2)
            r_x0, r_x1 = (iw // 2, (3 * iw) // 4) if is_pano else (iw // 2, iw)
            road_band = float(road_lut[lab[s_top:s_bot]].mean()) if road_lut.any() else 0.0
            is_corridor = road_band >= 0.025
            if is_corridor:
                row["road_share"] = round(road_band, 4)
                if sidewalk_lut.any() and l_x1 > l_x0 and r_x1 > r_x0:
                    sm_band = sidewalk_lut[lab[s_top:s_bot]]
                    row["sidewalk_left"] = round(float((sm_band[:, l_x0:l_x1].mean(axis=0) >= 0.025).mean()), 4)
                    row["sidewalk_right"] = round(float((sm_band[:, r_x0:r_x1].mean(axis=0) >= 0.025).mean()), 4)
                if curb_lut.any() and l_x1 > l_x0 and r_x1 > r_x0:
                    cm_band = curb_lut[lab[s_top:s_bot]]
                    row["curb_left"] = round(float((cm_band[:, l_x0:l_x1].mean(axis=0) >= 0.008).mean()), 4)
                    row["curb_right"] = round(float((cm_band[:, r_x0:r_x1].mean(axis=0) >= 0.008).mean()), 4)
                if lane_mark_lut.any():
                    lm_band = lane_mark_lut[lab[s_top:s_bot]]
                    if int(lm_band.sum()) >= max(36, int(0.0004 * (s_bot - s_top) * iw)):
                        lm_rgb = rgb[s_top:s_bot][lm_band].astype(np.float32)
                        lr, lg, lb = lm_rgb[:, 0], lm_rgb[:, 1], lm_rgb[:, 2]
                        yellow_px = int(((lr >= 135.0) & (lg >= 115.0) & (lb <= 135.0) & ((lr - lb) >= 55.0) & ((lg - lb) >= 35.0)).sum())
                        white_px = int(((lr >= 175.0) & (lg >= 175.0) & (lb >= 175.0) & ((np.maximum(np.maximum(lr, lg), lb) - np.minimum(np.minimum(lr, lg), lb)) <= 28.0)).sum())
                        tot_mw = yellow_px + white_px
                        if tot_mw >= 32:
                            if yellow_px >= 20 and yellow_px >= 0.25 * tot_mw:
                                row["lane_marking_colour"] = "yellow"
                            elif white_px >= 48 and yellow_px < 0.12 * tot_mw:
                                row["lane_marking_colour"] = "white"
                g_top, g_bot = int(0.35 * ih), int(0.92 * ih)
                if barrier_lut.any():
                    bm = barrier_lut[lab[g_top:g_bot]]
                    tot_share = float((bm.mean(axis=0) >= 0.05).mean())
                    if tot_share > 0.02:
                        row["barrier"] = round(tot_share, 4)

            if banner_lut.any() and float(banner_lut[lab].mean()) >= 0.005:
                row["storefront"] = True

            min_sign_px = max(16, int(0.00006 * ih * iw))
            detected_signs = []
            sign_crops = []
            if sign_front_lut.any():
                for _, px0, py0, px1, py1 in _extract_boxes(sign_front_lut[lab], min_sign_px, 10):
                    idx = len(detected_signs)
                    detected_signs.append({
                        "cx": round((px0 + px1) * 0.5 / iw, 4),
                        "cy": round((py0 + py1) * 0.5 / ih, 4),
                        "w": round((px1 - px0) / iw, 4),
                        "h": round((py1 - py0) / ih, 4),
                        "facing": "front",
                        "kind": "sign",
                    })
                    crop = _box_crop(rgb, px0, py0, px1, py1)
                    if crop is not None:
                        sign_crops.append((idx, crop))
            if sign_back_lut.any():
                for _, px0, py0, px1, py1 in _extract_boxes(sign_back_lut[lab], min_sign_px, 6):
                    detected_signs.append({
                        "cx": round((px0 + px1) * 0.5 / iw, 4),
                        "cy": round((py0 + py1) * 0.5 / ih, 4),
                        "w": round((px1 - px0) / iw, 4),
                        "h": round((py1 - py0) / ih, 4),
                        "facing": "back",
                        "kind": "sign",
                    })
            if detected_signs:
                row["detected_signs"] = detected_signs

            min_pole_px = max(20, int(0.00010 * ih * iw))
            detected_poles = []
            for p_kind, p_lut, max_n, min_asp in (
                ("utility_pole", utility_pole_lut, 6, 1.3),
                ("street_lamp", street_light_lut, 6, 1.2),
                ("traffic_signal", traffic_light_lut, 4, 0.7),
            ):
                if not p_lut.any():
                    continue
                for _, px0, py0, px1, py1 in _extract_boxes(p_lut[lab], min_pole_px, max_n, min_aspect=min_asp):
                    detected_poles.append({
                        "cx": round((px0 + px1) * 0.5 / iw, 4),
                        "cy": round((py0 + py1) * 0.5 / ih, 4),
                        "h": round((py1 - py0) / ih, 4),
                        "kind": p_kind,
                    })
            if detected_poles:
                row["detected_poles"] = detected_poles

            sky_crop = None
            if is_corridor and detected_poles and _detect_sky_wires(rgb, lab, sky_lut, wire_excl_lut):
                sky_crop = Image.fromarray(rgb[:max(20, int(0.55 * ih))])

            if is_corridor:
                min_furn_px = max(24, int(0.00015 * ih * iw))
                detected_furniture = []
                for f_kind, f_lut, max_n in (
                    ("bench", bench_lut, 3),
                    ("trash_can", trash_lut, 3),
                    ("mailbox", mailbox_lut, 2),
                    ("fire_hydrant", hydrant_lut, 2),
                ):
                    if not f_lut.any():
                        continue
                    for _, px0, py0, px1, py1 in _extract_boxes(f_lut[lab], min_furn_px, max_n):
                        detected_furniture.append({
                            "cx": round((px0 + px1) * 0.5 / iw, 4),
                            "cy": round((py0 + py1) * 0.5 / ih, 4),
                            "h": round((py1 - py0) / ih, 4),
                            "kind": f_kind,
                        })
                if detected_furniture:
                    row["detected_furniture"] = detected_furniture

                min_drain_px = max(20, int(0.00012 * ih * iw))
                detected_drains = []
                for d_kind, d_lut in (("storm_inlet", inlet_lut), ("manhole", manhole_lut)):
                    if not d_lut.any():
                        continue
                    for _, px0, py0, px1, py1 in _extract_boxes(d_lut[lab], min_drain_px, 4):
                        cy = (py0 + py1) * 0.5 / ih
                        if cy >= 0.52:
                            detected_drains.append({
                                "cx": round((px0 + px1) * 0.5 / iw, 4),
                                "cy": round(cy, 4),
                                "h": round((py1 - py0) / ih, 4),
                                "kind": d_kind,
                            })
                if detected_drains:
                    row["detected_drains"] = detected_drains

            results.append((img_path, out_path, im, row, facade_items, veg_crop, sign_crops, sky_crop, (ih, iw, aspect, is_pano)))

    with torch.inference_mode():
        used_bs = run_oom_safe(loaded, batch_size, run_chunk, dev)
    unload_cuda(sm, sp)
    return results, used_bs


def run_facade_parser(records, cfg, dev):
    items = []
    for _, _, _, row, facade_items, _, _, _, img_meta in records:
        if row.get("skip") or img_meta is None:
            continue
        ih, iw, aspect, is_pano = img_meta
        for f_idx, _, _, parser_crop, comp_local, crop_wb, box in facade_items:
            if parser_crop is not None:
                items.append((row, f_idx, parser_crop, comp_local, crop_wb, box, iw, ih, aspect, is_pano))
    if not items:
        return 0
    parser_id = cfg.get("facade_parser", "Xpitfire/segformer-finetuned-segments-cmp-facade")
    dtype = torch.float16 if dev == "cuda" else torch.float32
    fp = AutoImageProcessor.from_pretrained(parser_id)
    fm = AutoModelForSemanticSegmentation.from_pretrained(parser_id, dtype=dtype).to(dev).eval()
    id2label = {int(k): str(v).lower() for k, v in fm.config.id2label.items()}
    facade_id = next((k for k, v in id2label.items() if v == "facade"), 2)
    door_id = next((k for k, v in id2label.items() if v == "door"), 4)
    excl_lut = _bool_lut([k for k, v in id2label.items() if v in ("unknown", "background", "window", "door", "balcony", "blind")])
    batch_size = 32 if dev == "cuda" else 4

    def run_chunk(chunk):
        imgs = [it[2] for it in chunk]
        sizes = [(it[3].shape[0], it[3].shape[1]) for it in chunk]
        inputs = fp(images=imgs, return_tensors="pt").to(dev)
        if dev == "cuda":
            inputs["pixel_values"] = inputs["pixel_values"].to(dtype)
        with autocast_ctx(dev):
            out = fm(**inputs)
        labs = fp.post_process_semantic_segmentation(out, target_sizes=sizes)
        for (row, f_idx, _, comp_local, crop_wb, box, iw, ih, aspect, is_pano), lab_t in zip(chunk, labs):
            lab = lab_t.to(torch.uint8).cpu().numpy()
            ch, cw = comp_local.shape
            wall_mask = comp_local & (lab == facade_id)
            if int(wall_mask.sum()) < 24:
                wall_mask = comp_local & ~excl_lut[lab]
            if int(wall_mask.sum()) >= 12:
                wb_f = crop_wb.astype(np.float32)
                luma = 0.299 * wb_f[:, :, 0] + 0.587 * wb_f[:, :, 1] + 0.114 * wb_f[:, :, 2]
                clean = wall_mask & (luma >= 28.0) & (luma <= 245.0)
                sel = clean if int(clean.sum()) >= 16 else wall_mask
                row["facades"][f_idx]["colour"] = _hex(np.median(crop_wb[sel], axis=0))
                row["facades"][f_idx]["wall_px"] = int(sel.sum())
            door_mask = comp_local & (lab == door_id)
            min_door_px = max(12, int(0.002 * ch * cw))
            px0, py0, _, _ = box
            doors = []
            for cnt, dx0, dy0, dx1, dy1 in _extract_boxes(door_mask, min_door_px, 4, target_dim=256):
                bw = max(1, dx1 - dx0)
                bh = max(1, dy1 - dy0)
                if dy1 / max(1, ch) < 0.45 or bh < 0.65 * bw:
                    continue
                img_cx = (px0 + 0.5 * (dx0 + dx1)) / max(1, iw)
                img_cy = (py0 + 0.5 * (dy0 + dy1)) / max(1, ih)
                az_off = _azimuth_offset_deg(img_cx, aspect, is_pano)
                doors.append({
                    "cx": round(float(img_cx), 4),
                    "cy": round(float(img_cy), 4),
                    "az_offset_deg": round(float(az_off), 2),
                    "area_frac": round(float(cnt) / max(1, ch * cw), 4),
                })
                if len(doors) >= 3:
                    break
            if doors:
                row["facades"][f_idx]["doors"] = doors

    with torch.inference_mode():
        used_bs = run_oom_safe(items, batch_size, run_chunk, dev)
    unload_cuda(fm, fp)
    return used_bs


def run_clip(records, cfg, dev):
    active = [r for r in records if not r[3].get("skip")]
    if not active:
        return 0
    dtype = torch.float16 if dev == "cuda" else torch.float32
    cm = CLIPModel.from_pretrained(cfg["clip"], dtype=dtype).to(dev).eval()
    cp = CLIPProcessor.from_pretrained(cfg["clip"])
    vclasses = list(cfg["vegetation"].keys())
    vtexts = [cfg["vegetation"][k] for k in vclasses]
    mat_cfg = cfg.get("facade_materials", {})
    mclasses = list(mat_cfg.keys())
    mtexts = [mat_cfg[k] for k in mclasses]
    era_cfg = cfg.get("era", {})
    eclasses = list(era_cfg.keys())
    etexts = [era_cfg[k] for k in eclasses]
    roof_cfg = cfg.get("roof_cues", {
        "tile": "a building exterior with a visible clay tile roof",
        "slate": "a building exterior with a visible dark slate roof",
        "shingle": "a building exterior with a visible asphalt shingle roof",
        "metal": "a building exterior with a visible metal seam roof",
        "concrete": "a building exterior with a visible flat concrete roof",
        "none": "a vertical building wall facade with no roof visible",
    })
    rclasses = list(roof_cfg.keys())
    rtexts = [roof_cfg[k] for k in rclasses]
    none_idx = rclasses.index("none") if "none" in rclasses else None
    scene_prompts = [
        "an outdoor street-level photograph of buildings, sidewalks, roads, and trees",
        "an outdoor view of a storefront exterior, pavement, and street",
        "an indoor photograph inside a cafe, restaurant, kitchen, or shop",
        "a close-up photograph of food, drinks, plates, pastries, or a cafe counter",
        "a photograph of a printed menu, sign text, or chalkboard menu",
        "a tight architectural close-up photograph of a window, door, sign, plaque, statue, or building detail",
    ]
    sign_prompts = [
        ("stop_sign", "a close-up of a red octagonal stop sign"),
        ("yield_sign", "a close-up of a triangular yield or give way traffic sign"),
        ("speed_limit_sign", "a close-up of a speed limit traffic sign with numbers"),
        ("no_entry_sign", "a close-up of a red circular no entry traffic sign"),
        ("one_way_sign", "a close-up of a one way arrow street sign"),
        ("parking_sign", "a close-up of a parking regulation street sign"),
        ("crossing_sign", "a close-up of a pedestrian crosswalk warning traffic sign"),
        ("warning_sign", "a close-up of a diamond or triangular warning traffic sign"),
        ("street_name_sign", "a close-up of a street name plate or green highway directional sign"),
        ("sign", "a close-up of an informational or regulatory road traffic sign"),
    ]
    sf_prompts = [
        "a street-level ground-floor commercial shop storefront with display windows, signage, or awnings",
        "a residential house or apartment building facade without shopfronts",
    ]
    wire_prompts = [
        "overhead utility power lines or wires stretching across the sky",
        "a clear open sky above buildings and trees with no overhead power lines or wires",
    ]
    batch_size = 64 if dev == "cuda" else 4
    with torch.inference_mode():
        def encode_texts(texts):
            if not texts:
                return None
            inp = cp(text=texts, return_tensors="pt", padding=True).to(dev)
            with autocast_ctx(dev):
                feat = _tensor(cm.get_text_features(**inp)).float()
            return feat / feat.norm(dim=-1, keepdim=True)

        text_feat = encode_texts(vtexts)
        scene_feat = encode_texts(scene_prompts)
        mat_feat = encode_texts(mtexts)
        era_feat = encode_texts(etexts)
        sign_feat = encode_texts([t for _, t in sign_prompts])
        roof_feat = encode_texts(rtexts)
        sf_feat = encode_texts(sf_prompts)
        wire_feat = encode_texts(wire_prompts)
        logit_scale = cm.logit_scale.exp().float()

        def encode_images_batched(imgs):
            out_embs = []
            def run_b(chunk_imgs):
                inp = cp(images=chunk_imgs, return_tensors="pt").to(dev)
                if dev == "cuda":
                    inp["pixel_values"] = inp["pixel_values"].to(dtype)
                with autocast_ctx(dev):
                    emb = _tensor(cm.get_image_features(**inp)).float()
                out_embs.append(emb / emb.norm(dim=-1, keepdim=True))
            bs = run_oom_safe(imgs, batch_size, run_b, dev)
            return torch.cat(out_embs, dim=0), bs

        scene_imgs = [r[2] for r in active]
        s_embs, used_bs = encode_images_batched(scene_imgs)
        s_probs = (logit_scale * (s_embs @ scene_feat.T)).softmax(dim=-1).cpu().tolist()

        veg_pending = []
        era_pending = []
        mat_pending = []
        roof_pending = []
        sign_pending = []
        wire_pending = []

        for idx, ((_, _, _, row, facade_items, veg_crop, sign_crops, sky_crop, _), sp_row) in enumerate(zip(active, s_probs)):
            if sp_row[2] + sp_row[3] + sp_row[4] + sp_row[5] >= 0.45:
                row.clear()
                row["skip"] = True
                continue
            if sp_row[1] >= 0.28:
                row["storefront"] = True
            if text_feat is not None and veg_crop is not None:
                veg_pending.append((row, veg_crop))
            if era_feat is not None:
                era_pending.append((row, s_embs[idx]))
            for f_idx, bld_crop, rf_crop, _, _, _, _ in facade_items:
                if mat_feat is not None and bld_crop is not None:
                    mat_pending.append(((row, f_idx), bld_crop))
                if roof_feat is not None and rf_crop is not None:
                    roof_pending.append(((row, f_idx), rf_crop))
            for s_idx, s_crop in sign_crops:
                sign_pending.append(((row, s_idx), s_crop))
            if sky_crop is not None:
                wire_pending.append((row, sky_crop))

        if era_pending:
            e_feat = torch.stack([f for _, f in era_pending], dim=0)
            e_probs = (logit_scale * (e_feat @ era_feat.T)).softmax(dim=-1).cpu().tolist()
            for (row, _), p in zip(era_pending, e_probs):
                best_i = int(np.argmax(p))
                if p[best_i] >= 0.4:
                    row["era_regime"] = eclasses[best_i]

        crop_imgs = []
        slices = {}
        for name, pending in (("veg", veg_pending), ("mat", mat_pending), ("roof", roof_pending), ("sign", sign_pending), ("wire", wire_pending)):
            st_idx = len(crop_imgs)
            crop_imgs.extend(im for _, im in pending)
            slices[name] = (st_idx, len(crop_imgs))

        if crop_imgs:
            all_emb, c_bs = encode_images_batched(crop_imgs)
            used_bs = min(used_bs, c_bs) if used_bs > 0 else c_bs

            s0, s1 = slices["veg"]
            if s1 > s0:
                v_probs = (logit_scale * (all_emb[s0:s1] @ text_feat.T)).softmax(dim=-1).cpu().tolist()
                for (row, _), p in zip(veg_pending, v_probs):
                    row["vegetation"] = dict(zip(vclasses, p))

            s0, s1 = slices["mat"]
            if s1 > s0:
                b_emb = all_emb[s0:s1]
                m_probs = (logit_scale * (b_emb @ mat_feat.T)).softmax(dim=-1).cpu().tolist()
                sf_probs = (logit_scale * (b_emb @ sf_feat.T)).softmax(dim=-1).cpu().tolist()
                for ((row, f_idx), _), mp, sfp in zip(mat_pending, m_probs, sf_probs):
                    best_i = int(np.argmax(mp))
                    if mp[best_i] >= 0.22:
                        row["facades"][f_idx]["wall_material"] = mclasses[best_i]
                        row["facades"][f_idx]["mat_p"] = round(float(mp[best_i]), 4)
                    if sfp[0] >= 0.55:
                        row["facades"][f_idx]["storefront"] = True
                        row["facade_storefront"] = True

            s0, s1 = slices["roof"]
            if s1 > s0:
                r_probs = (logit_scale * (all_emb[s0:s1] @ roof_feat.T)).softmax(dim=-1).cpu().tolist()
                for ((row, f_idx), _), rp in zip(roof_pending, r_probs):
                    best_r = int(np.argmax(rp))
                    label = rclasses[best_r]
                    if label != "none" and rp[best_r] >= 0.32 and (none_idx is None or rp[best_r] >= rp[none_idx] + 0.06):
                        row["facades"][f_idx]["roof_cue"] = label
                        row["facades"][f_idx]["roof_cue_p"] = round(float(rp[best_r]), 4)
                        if rp[best_r] > row.get("_best_roof_p", 0.0):
                            row["_best_roof_p"] = float(rp[best_r])
                            row["facade_roof_cue"] = label

            s0, s1 = slices["sign"]
            if s1 > s0:
                sg_probs = (logit_scale * (all_emb[s0:s1] @ sign_feat.T)).softmax(dim=-1).cpu().tolist()
                for ((row, s_idx), _), p in zip(sign_pending, sg_probs):
                    best_i = int(np.argmax(p))
                    if p[best_i] >= 0.18:
                        row["detected_signs"][s_idx]["kind"] = sign_prompts[best_i][0]

            s0, s1 = slices["wire"]
            if s1 > s0:
                w_probs = (logit_scale * (all_emb[s0:s1] @ wire_feat.T)).softmax(dim=-1).cpu().tolist()
                for (row, _), wp in zip(wire_pending, w_probs):
                    if wp[0] >= 0.60:
                        row["overhead_wires"] = True

    unload_cuda(cm, cp)
    return used_bs


def main():
    t_wall0 = time.perf_counter()
    todo = json.load(open(sys.argv[1]))
    cfg = json.loads(sys.argv[2])
    dev = pick_device()
    reset_peak_vram(dev)
    loaded = _preload_images(todo)
    t_inf0 = time.perf_counter()
    records, seg_bs = run_mask2former(loaded, cfg, dev)
    fp_bs = run_facade_parser(records, cfg, dev)
    clip_bs = run_clip(records, cfg, dev)
    infer_s = time.perf_counter() - t_inf0
    for _, out_path, _, row, _, _, _, _, _ in records:
        row.pop("_best_roof_p", None)
        with open(out_path, "w") as f:
            json.dump(row, f)
    vram = peak_vram_mb(dev)
    bs_vals = [b for b in (seg_bs, fp_bs, clip_bs) if b > 0]
    emit_ml_stats({
        "wall_s": round(time.perf_counter() - t_wall0, 3),
        "infer_s": round(infer_s, 3),
        "peak_vram_mb": vram,
        "tiles_or_photos": len(todo),
        "batch_size": min(bs_vals) if bs_vals else seg_bs,
        "cache_hit": False,
    })
    print("ok")


if __name__ == "__main__":
    main()
