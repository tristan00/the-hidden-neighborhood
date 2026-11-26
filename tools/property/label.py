"""Labeling pass for yard objects: segment-and-classify.

  python tools/property/label.py sample [--per-place 10]   pick lots to label (stratified by split), labels/lots.json
  python tools/property/label.py render [--place ID]       per lot: 0.1 m photo, SAM masks, numbered overlay + height panel
  python tools/property/label.py build                     labels/<place>.json (mask -> type) to labels/yard_truth.pkl

The reviewer (a person, or Claude reading the rendered images) writes, per lot, which numbered segment is which yard
object type (the working file); unlisted segments are "none". Masks come from SAM on the photo, so outlines follow the photo's
edges; the class is the reviewer's. Files in DATA/labels/.
"""

import argparse
import io
import json
import math
import pickle
import random
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np
from PIL import Image

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, PX, RES, SIZE, get, places, split_of  # noqa: E402

LAB = DATA / "labels"
LRES = 0.1  # label photo, metres per pixel
TYPES = ["deck", "patio", "driveway", "path", "pool", "hot_tub", "raised_bed", "trampoline", "play_set", "greenhouse", "shed",
         "carport", "lawn", "planted", "tree", "hedge", "fence", "wall", "car", "furniture", "other"]


# ---------------------------------------------------------------------------------------------------- sample
def sample(per_place, seed=0):
    import pickle

    from shapely.strtree import STRtree

    rng = random.Random(seed)
    out = {}
    for p in places():
        t = pickle.load(open(p.dir / "truth.pkl", "rb"))
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        fps = [g for g, _ in ov]
        tree = STRtree(fps)
        cand = {"train": [], "val": [], "test": []}
        for g, a in t["lots"]:
            if not a["is_lot"] or not 150 <= g.area <= 3000:
                continue
            b = g.bounds
            if b[0] < 20 or b[1] < 20 or b[2] > SIZE - 20 or b[3] > SIZE - 20 or max(b[2] - b[0], b[3] - b[1]) > 90:
                continue
            houses = [fps[j] for j in tree.query(g) if 40 <= fps[j].area <= 500 and fps[j].intersection(g).area > 0.6 * fps[j].area]
            if len(houses) != 1:
                continue
            yard = g.area - sum(h.intersection(g).area for h in houses)
            if yard < 0.3 * g.area:
                continue
            c = g.representative_point()
            cand[split_of(c.x, c.y)].append(a["id"])
        n = {"test": per_place // 2, "val": per_place // 5, "train": per_place - per_place // 2 - per_place // 5}
        out[p.id] = {s: sorted(rng.sample(cand[s], min(n[s], len(cand[s])))) for s in n}
        print(p.id, {s: f"{len(out[p.id][s])}/{len(cand[s])}" for s in n})
    LAB.mkdir(parents=True, exist_ok=True)
    json.dump(out, open(LAB / "lots.json", "w"), indent=1)


# ---------------------------------------------------------------------------------------------------- photo at 0.1 m
WMS = {
    "houten_nl": ("https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0", "Actueel_orthoHR"),
    "uster_ch": ("https://wms.geo.admin.ch/", "ch.swisstopo.swissimage"),
    "hiltrup_de": ("https://www.wms.nrw.de/geobasis/wms_nw_dop", "nw_dop_rgb"),
    "tournefeuille_fr": ("https://data.geopf.fr/wms-r/wms", "ORTHOIMAGERY.ORTHOPHOTOS"),
}


def photo_crop(p, x0, y0, x1, y1, res=LRES):
    """RGB of a local box at `res` m/px (row 0 north)."""
    w, h = int(round((x1 - x0) / res)), int(round((y1 - y0) / res))
    s, wl, n, e = p.bbox(x0, y0, x1, y1)
    if p.kind in WMS:
        url, layer = WMS[p.kind]
        q = {"SERVICE": "WMS", "VERSION": "1.3.0", "REQUEST": "GetMap", "LAYERS": layer, "STYLES": "", "CRS": "EPSG:4326",
             "BBOX": f"{s:.8},{wl:.8},{n:.8},{e:.8}", "WIDTH": w, "HEIGHT": h, "FORMAT": "image/jpeg"}
        return np.asarray(Image.open(io.BytesIO(get(url, q, tries=5))).convert("RGB").resize((w, h)))
    # MassGIS tile cache, z20 (0.11 m here)
    z = 20
    nt = 2 ** z
    mx = lambda lon: (lon + 180) / 360 * nt * 256
    my = lambda lat: (1 - np.arcsinh(np.tan(np.radians(lat))) / math.pi) / 2 * nt * 256
    tx0, tx1, ty0, ty1 = int(mx(wl) // 256), int(mx(e) // 256), int(my(n) // 256), int(my(s) // 256)
    mos = np.zeros(((ty1 - ty0 + 1) * 256, (tx1 - tx0 + 1) * 256, 3), np.uint8)
    url = "https://tiles.arcgis.com/tiles/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Aerial_Imagery_2025/MapServer/tile/{z}/{y}/{x}"
    for ty in range(ty0, ty1 + 1):
        for tx in range(tx0, tx1 + 1):
            im = np.asarray(Image.open(io.BytesIO(get(url.format(z=z, y=ty, x=tx), tries=6))).convert("RGB"))
            mos[(ty - ty0) * 256:(ty - ty0 + 1) * 256, (tx - tx0) * 256:(tx - tx0 + 1) * 256] = im
    xs = x0 + (np.arange(w) + 0.5) * res
    ys = y1 - (np.arange(h) + 0.5) * res
    lon = p.lon + (xs - SIZE / 2) / p.kx
    lat = p.lat + (ys - SIZE / 2) / p.ky
    MX = np.broadcast_to((mx(lon.astype(np.float64)) - tx0 * 256).astype(np.float32)[None, :], (h, w)).copy()
    MY = np.broadcast_to((my(lat.astype(np.float64)) - ty0 * 256).astype(np.float32)[:, None], (h, w)).copy()
    return cv2.remap(mos, MX, MY, cv2.INTER_LINEAR)


# ---------------------------------------------------------------------------------------------------- render
_sam = {}


def sam_masks(img):
    from transformers import pipeline

    if "g" not in _sam:
        _sam["g"] = pipeline("mask-generation", model="facebook/sam-vit-base", device=0)
    out = _sam["g"](Image.fromarray(img), points_per_batch=256, points_per_crop=48, pred_iou_thresh=0.8, stability_score_thresh=0.86, crops_n_layers=1)
    return [np.asarray(m, bool) for m in out["masks"]], list(map(float, out["scores"]))


def _poly_px(g, x0, y1, res):
    xy = np.asarray(g.exterior.coords)
    return np.round(np.stack([(xy[:, 0] - x0) / res, (y1 - xy[:, 1]) / res], 1)).astype(np.int32)


def render(only=None):
    from shapely.strtree import STRtree

    lots = json.load(open(LAB / "lots.json"))
    font = cv2.FONT_HERSHEY_SIMPLEX
    for p in places(only):
        t = pickle.load(open(p.dir / "truth.pkl", "rb"))
        lot_by = {a["id"]: g for g, a in t["lots"]}
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        fps = [g for g, _ in ov]
        tree = STRtree(fps)
        nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r") if (p.dir / "in_ndsm.npy").exists() else None
        for split, ids in lots[p.id].items():
            for lid in ids:
                d = LAB / p.id / f"{split}_{lid}"
                if (d / "view.jpg").exists():
                    continue
                d.mkdir(parents=True, exist_ok=True)
                g = lot_by[lid]
                bx0, by0, bx1, by1 = g.bounds
                x0, y0, x1, y1 = bx0 - 4, by0 - 4, bx1 + 4, by1 + 4
                # The photo moved onto the footprints' frame (inputs.py measured the shift).
                sdx, sdy = json.load(open(p.dir / "in_meta.json")).get("shift_photo_m", [0, 0])
                img = np.ascontiguousarray(photo_crop(p, x0 - sdx, y0 - sdy, x1 - sdx, y1 - sdy)).copy()
                H, W = img.shape[:2]
                lot_m = np.zeros((H, W), np.uint8)
                for poly in getattr(g, "geoms", [g]):
                    cv2.fillPoly(lot_m, [_poly_px(poly, x0, y1, LRES)], 1)
                bld = np.zeros((H, W), np.uint8)
                for j in tree.query(g.buffer(4)):
                    for poly in getattr(fps[j], "geoms", [fps[j]]):
                        if poly.geom_type == "Polygon":
                            cv2.fillPoly(bld, [_poly_px(poly, x0, y1, LRES)], 1)
                masks, scores = sam_masks(img)
                keep = []
                for m, sc in sorted(zip(masks, scores), key=lambda t: -t[1]):
                    a = m.sum()
                    if a < 40 or a > 0.7 * H * W:
                        continue
                    if (m & (lot_m > 0)).sum() < 0.5 * a or (m & (bld > 0)).sum() > 0.6 * a:
                        continue
                    if any((m & k).sum() > 0.7 * min(a, k.sum()) for k in keep):
                        continue
                    keep.append(m)
                keep.sort(key=lambda m: -m.sum())
                np.savez_compressed(d / "masks.npz", masks=np.array(keep, bool) if keep else np.zeros((0, H, W), bool),
                                    box=np.array([x0, y0, x1, y1]), res=LRES)
                ovl = img.copy()
                rng = np.random.default_rng(1)
                for i, m in enumerate(keep):
                    col = rng.integers(40, 255, 3)
                    ovl[m] = (0.55 * ovl[m] + 0.45 * col).astype(np.uint8)
                    cs, _ = cv2.findContours(m.astype(np.uint8), cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
                    cv2.drawContours(ovl, cs, -1, (255, 255, 255), 1)
                for i, m in enumerate(keep):
                    ys, xs = np.nonzero(m)
                    dt = cv2.distanceTransform(m.astype(np.uint8), cv2.DIST_L2, 3)
                    yy, xx = np.unravel_index(dt.argmax(), dt.shape)
                    sc = 0.4 if W < 500 else 0.5
                    cv2.putText(ovl, str(i), (int(xx) - 6, int(yy) + 5), font, sc, (0, 0, 0), 3, cv2.LINE_AA)
                    cv2.putText(ovl, str(i), (int(xx) - 6, int(yy) + 5), font, sc, (255, 255, 0), 1, cv2.LINE_AA)
                for poly in getattr(g, "geoms", [g]):
                    cv2.polylines(img, [_poly_px(poly, x0, y1, LRES)], True, (255, 60, 60), 1)
                    cv2.polylines(ovl, [_poly_px(poly, x0, y1, LRES)], True, (255, 60, 60), 1)
                # A 5 m grid on the clean panel, columns A, B, ... west to east and rows 1, 2, ... north to south, so a
                # reviewer can name objects no segment covers ("missed": [["raised_bed", "C3"], ...]).
                step = int(5 / LRES)
                for k, gx in enumerate(range(0, W, step)):
                    cv2.line(img, (gx, 0), (gx, H - 1), (255, 255, 255), 1)
                    cv2.putText(img, chr(65 + k), (gx + 2, 11), font, 0.35, (255, 255, 0), 1, cv2.LINE_AA)
                for k, gy in enumerate(range(0, H, step)):
                    cv2.line(img, (0, gy), (W - 1, gy), (255, 255, 255), 1)
                    cv2.putText(img, str(k + 1), (2, gy + 22), font, 0.35, (255, 255, 0), 1, cv2.LINE_AA)
                panels = [img, ovl]
                if nd is not None:
                    c0, r0 = int(x0 / RES), int((SIZE - y1) / RES)
                    c1, r1 = int(x1 / RES), int((SIZE - y0) / RES)
                    h = np.asarray(nd[max(0, r0):r1, max(0, c0):c1], np.float32)
                    h = cv2.resize(h, (W, H), interpolation=cv2.INTER_NEAREST)
                    hm = cv2.applyColorMap(np.clip(h / 8 * 255, 0, 255).astype(np.uint8), cv2.COLORMAP_TURBO)[..., ::-1].copy()
                    for poly in getattr(g, "geoms", [g]):
                        cv2.polylines(hm, [_poly_px(poly, x0, y1, LRES)], True, (255, 255, 255), 1)
                    panels.append(hm)
                # Panels enlarged so the lot's long side is about 700 px (small row-house lots are otherwise unreadable).
                k = min(3.0, 700 / max(H, W))
                if k > 1.05:
                    panels = [cv2.resize(q, None, fx=k, fy=k, interpolation=cv2.INTER_CUBIC) for q in panels]
                view = np.concatenate(panels, 1)
                if view.shape[1] > 2400:
                    k = 2400 / view.shape[1]
                    view = cv2.resize(view, None, fx=k, fy=k, interpolation=cv2.INTER_AREA)
                cv2.imwrite(str(d / "view.jpg"), cv2.cvtColor(view, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 88])
                print(p.id, split, lid, f"{W}x{H}px", len(keep), "masks", flush=True)


# ---------------------------------------------------------------------------------------------------- build
def build():
    """labels/<place>.json: {"<split>_<lot id>": {"<mask>": "<type>", ...}} to yard_truth.pkl: per labelled lot its
    box, resolution, lot id, split and a type-per-pixel raster (-1 = unlabelled segment-free pixel, 255 = not a yard
    object / none)."""
    out = {}
    for p in places():
        f = LAB / f"{p.id}.json"
        if not f.exists():
            continue
        lab = json.load(open(f))
        for key, m2t in lab.items():
            d = LAB / p.id / key
            z = np.load(d / "masks.npz")
            masks = z["masks"]
            ras = np.full(masks.shape[1:], 255, np.uint8)
            for k, t in sorted(m2t.items(), key=lambda kv: -masks[int(kv[0])].sum()):
                if t in TYPES:
                    ras[masks[int(k)]] = TYPES.index(t)
            split, lid = key.split("_", 1)
            out[(p.id, key)] = {"box": z["box"], "res": float(z["res"]), "lot": int(lid), "split": split, "types": ras,
                                "objects": [(t, masks[int(k)]) for k, t in m2t.items() if t in TYPES]}
    pickle.dump({"types": TYPES, "lots": out}, open(LAB / "yard_truth.pkl", "wb"))
    print(len(out), "labelled lots")


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["sample", "render", "build"])
    ap.add_argument("--per-place", type=int, default=10)
    ap.add_argument("--place")
    a = ap.parse_args()
    if a.step == "sample":
        sample(a.per_place)
    elif a.step == "render":
        render(a.place)
    else:
        build()
