"""A small gold set of yard chips for choosing a vision model, labelled cheaply: contact sheets of many yards per
image, one presence label set per chip (which object types are clearly visible), plus free positives from registers.

  python tools/property/gold.py sample [--per-place 30]   yard chips (32 m, 0.1 m photo + nDSM) -> DATA/gold/chips/
  python tools/property/gold.py sheets                    contact sheets of 24 chips -> DATA/gold/sheet_<k>.jpg

Labels: DATA/gold/labels.json {"<chip id>": ["pool", "trampoline", ...]} ("?" = unsure, chip left out). Types in
CLASSES; a chip with none of them gets []. Register truth adds per-chip presence for pools and sheds where a register
maps them (gold.register_presence).
"""

import argparse
import json
import pickle
import random
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, RES, SIZE, places, split_of  # noqa: E402
from label import photo_crop  # noqa: E402

GOLD = DATA / "gold"
CHIP_M = 32.0
CRES = 0.1
CLASSES = ["pool", "trampoline", "play_set", "shed", "greenhouse", "deck", "patio", "raised_bed", "hot_tub", "car"]


def sample(per_place, seed=1):
    from shapely.ops import polylabel, unary_union
    from shapely.strtree import STRtree

    rng = random.Random(seed)
    (GOLD / "chips").mkdir(parents=True, exist_ok=True)
    index = {}
    for p in places():
        t = pickle.load(open(p.dir / "truth.pkl", "rb"))
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        fps = [g.buffer(0) for g, _ in ov]
        tree = STRtree(fps)
        meta = json.load(open(p.dir / "in_meta.json"))
        sdx, sdy = meta.get("shift_photo_m", [0, 0])
        cand = []
        for g, a in t["lots"]:
            if not a["is_lot"] or not 200 <= g.area <= 2500:
                continue
            b = g.bounds
            if b[0] < 30 or b[1] < 30 or b[2] > SIZE - 30 or b[3] > SIZE - 30:
                continue
            on = [fps[j] for j in tree.query(g) if fps[j].intersection(g).area > 0.6 * fps[j].area]
            mains = [h for h in on if 60 <= h.area <= 400]
            if len(mains) != 1 or sum(h.area for h in on) > 0.6 * g.area:
                continue
            yard = g.difference(unary_union(on)).buffer(-1.0)
            if yard.is_empty or yard.area < 60:
                continue
            biggest = max(getattr(yard, "geoms", [yard]), key=lambda q: q.area)
            c = polylabel(biggest, 0.5)
            cand.append((a["id"], c.x, c.y))
        pick = rng.sample(cand, min(per_place, len(cand)))
        nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
        for lid, cx, cy in pick:
            cid = f"{p.id}_{lid}"
            x0, y0, x1, y1 = cx - CHIP_M / 2, cy - CHIP_M / 2, cx + CHIP_M / 2, cy + CHIP_M / 2
            img = photo_crop(p, x0 - sdx, y0 - sdy, x1 - sdx, y1 - sdy, CRES)
            c0, r0 = int(x0 / RES), int((SIZE - y1) / RES)
            n = int(CHIP_M / RES)
            h = np.asarray(nd[r0:r0 + n, c0:c0 + n], np.float32)
            np.savez_compressed(GOLD / "chips" / f"{cid}.npz", rgb=img, ndsm=h, box=np.array([x0, y0, x1, y1]))
            index[cid] = {"place": p.id, "lot": lid, "split": split_of(cx, cy), "box": [x0, y0, x1, y1]}
        print(p.id, len(pick), "of", len(cand), flush=True)
    json.dump(index, open(GOLD / "index.json", "w"), indent=1)


def sheets(per=24, cols=6, tile=300):
    index = json.load(open(GOLD / "index.json"))
    ids = sorted(index, key=lambda k: (hash(k) % 997, k))  # mix places on each sheet
    font = cv2.FONT_HERSHEY_SIMPLEX
    order = {}
    for s in range(0, len(ids), per):
        part = ids[s:s + per]
        rows = (len(part) + cols - 1) // cols
        sheet = np.full((rows * (tile + 4), cols * (tile + 4), 3), 255, np.uint8)
        for i, cid in enumerate(part):
            z = np.load(GOLD / "chips" / f"{cid}.npz")
            im = cv2.resize(z["rgb"], (tile, tile), interpolation=cv2.INTER_AREA)
            r, c = divmod(i, cols)
            sheet[r * (tile + 4):r * (tile + 4) + tile, c * (tile + 4):c * (tile + 4) + tile] = im
            k = s + i
            cv2.putText(sheet, str(k), (c * (tile + 4) + 4, r * (tile + 4) + 24), font, 0.8, (0, 0, 0), 4, cv2.LINE_AA)
            cv2.putText(sheet, str(k), (c * (tile + 4) + 4, r * (tile + 4) + 24), font, 0.8, (255, 255, 0), 2, cv2.LINE_AA)
            order[str(k)] = cid
        cv2.imwrite(str(GOLD / f"sheet_{s // per}.jpg"), cv2.cvtColor(sheet, cv2.COLOR_RGB2BGR), [cv2.IMWRITE_JPEG_QUALITY, 85])
    json.dump(order, open(GOLD / "sheet_order.json", "w"), indent=1)
    print(len(ids), "chips on", (len(ids) + per - 1) // per, "sheets")


def register_presence():
    """Per chip, pools and sheds the registers map inside its box (only in places where they are complete)."""
    from shapely.geometry import box

    from targets import VALID

    index = json.load(open(GOLD / "index.json"))
    out = {}
    for p in places():
        t = pickle.load(open(p.dir / "truth.pkl", "rb"))
        ys = [(g, a["type"]) for g, a in t["yard"]]
        for cid, m in index.items():
            if m["place"] != p.id:
                continue
            b = box(*m["box"]).buffer(-1)
            have = {}
            for cls in ("pool", "shed"):
                if cls in VALID[p.id]:
                    have[cls] = any(ty == cls and g.intersects(b) and g.intersection(b).area > 2 for g, ty in ys if g.geom_type.endswith("Polygon"))
            out[cid] = have
    return out


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["sample", "sheets"])
    ap.add_argument("--per-place", type=int, default=30)
    a = ap.parse_args()
    sample(a.per_place) if a.step == "sample" else sheets()
