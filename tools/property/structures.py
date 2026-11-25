"""What each building on a lot is: main, garage, carport, shed, or another outbuilding.

Sources first (register use codes, Overture/OSM building classes, BGT "overkapping", Swiss AV "Unterstand"); for the
rest a classifier on size, height, roof, the point cloud (walls: oblique beams hit a garage's walls along its
outline; a carport's sides stay open, so few points stand 0.5-2 m high along it) and its place on the lot (touching
the main building, how far from the street). Trained on the places whose registers name roles, scored on the place
left out.

python tools/property/structures.py features   places/<id>/struct_feats.pkl
python tools/property/structures.py clip       adds RemoteCLIP scores (carport, garage, shed, house) to those rows
python tools/property/structures.py train      runs/structures_v1/model.pkl
"""

import argparse
import pickle
import sys
import time
import warnings
from collections import Counter
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).parent))
from common import DATA, SIZE, places  # noqa: E402

ROLES = ["main", "garage", "carport", "shed"]
RUN = DATA / "runs" / "structures_v1"
OV_ROLE = {"house": "main", "detached": "main", "apartments": "main", "semidetached_house": "main", "terrace": "main", "residential": "main",
           "bungalow": "main", "farm": "main", "garage": "garage", "garages": "garage", "shed": "shed", "carport": "carport", "roof": "carport"}


def role_from_source(pid, a):
    """Role a register or Overture class states, else None."""
    use = str(a.get("use") or "")
    if pid == "hiltrup_de" and "_" in use:
        fam, code = use.split("_", 1)
        c = int(code) if code.isdigit() else 0
        if fam == "51009" and c in (1610, 1611):
            return "carport"
        if fam == "31001":
            if 1000 <= c < 2000:
                return "main"
            if 2460 <= c <= 2465:
                return "garage"
    if pid == "uster_ch":
        if use in ("single-family house", "apartment building", "two-family house", "other collective housing"):
            return "main"
        if use == "garage":
            return "garage"
    if pid == "tournefeuille_fr" and use.startswith("R") and "sidentiel" in use:
        return "main"
    if pid == "needham_us" and "Residential" in use:
        return "main"
    cls = a.get("class") or a.get("ov_class")
    return OV_ROLE.get(cls)


SF = ["area", "compact", "elong", "h50", "h98", "flat_share", "wall_pts_per_m", "under_share", "touch_main", "rel_area", "dist_street",
      "rank", "n_on_lot", "clip_carport", "clip_garage", "clip_shed", "clip_house"]
CLIP_TEXT = {"carport": "an aerial photo of a carport, a roof over a parked car", "garage": "an aerial photo of a garage",
             "shed": "an aerial photo of a small garden shed", "house": "an aerial photo of a house"}


def clip(only=None):
    """RemoteCLIP zero-shot scores for each structure under 150 m2, from a 16 m crop of the place's aligned photo
    (the score minus the mean of the four)."""
    import cv2
    import open_clip
    import torch
    from huggingface_hub import hf_hub_download
    from PIL import Image

    from common import PX, RES

    ckpt = hf_hub_download("chendelong/RemoteCLIP", "RemoteCLIP-ViT-L-14.pt")
    model, _, pre = open_clip.create_model_and_transforms("ViT-L-14")
    model.load_state_dict(torch.load(ckpt, map_location="cpu"))
    model = model.to("cuda").half().eval()
    tok = open_clip.get_tokenizer("ViT-L-14")
    with torch.no_grad():
        tf = model.encode_text(tok(list(CLIP_TEXT.values())).to("cuda"))
        tf = tf / tf.norm(dim=-1, keepdim=True)
    for p in places(only):
        f = p.dir / "struct_feats.pkl"
        if not f.exists():
            continue
        rows = pickle.load(open(f, "rb"))
        ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
        todo = [r for r in rows if r["area"] < 150]
        for i0 in range(0, len(todo), 64):
            batch = []
            for r in todo[i0:i0 + 64]:
                h = int(8 / RES)
                c = min(max(int(r["x"] / RES), h), PX - h)  # footprints over the place's edge: crop at the edge
                rr = min(max(int((SIZE - r["y"]) / RES), h), PX - h)
                im = np.ascontiguousarray(ph[rr - h:rr + h, c - h:c + h, :3])
                batch.append(pre(Image.fromarray(cv2.resize(im, (224, 224), interpolation=cv2.INTER_CUBIC))))
            with torch.no_grad():
                fi = model.encode_image(torch.stack(batch).to("cuda").half())
                fi = fi / fi.norm(dim=-1, keepdim=True)
                sim = (fi @ tf.T).float().cpu().numpy()
            sim -= sim.mean(1, keepdims=True)
            for r, s_ in zip(todo[i0:i0 + 64], sim):
                for k, v in zip(CLIP_TEXT, s_):
                    r[f"clip_{k}"] = float(v)
        for r in rows:
            for k in CLIP_TEXT:
                r.setdefault(f"clip_{k}", np.nan)
        pickle.dump(rows, open(f, "wb"))
        print(p.id, len(todo), "structures scored", flush=True)


def _wall_feats(poly, cl):
    """Points 0.5-2 m above ground within 0.4 m of the outline, per metre of outline; and the share of points inside
    the footprint that are under 1 m (ground and cars seen through or under an open roof)."""
    from shapely import contains_xy

    x0, y0, x1, y1 = poly.buffer(0.5).bounds
    xy, h, c, _, _ = cl.window(x0, y0, x1, y1)
    if len(h) == 0:
        return 0.0, 0.0
    ring = poly.exterior
    from shapely import distance, points

    d = distance(points(xy[:, 0], xy[:, 1]), ring)
    wall = (d <= 0.4) & (h >= 0.5) & (h <= 2.0)
    inside = contains_xy(poly.buffer(-0.4), xy[:, 0], xy[:, 1]) if poly.area > 4 else np.zeros(len(h), bool)
    under = float(np.mean(h[inside] < 1.0)) if inside.sum() >= 5 else 0.0
    return float(wall.sum() / max(1.0, ring.length)), under


def features(only=None):
    from buildings import Ctx, features as rfeat
    from clouds import Cloud
    from shapely.geometry import box
    from shapely.strtree import STRtree

    AREA = box(0, 0, SIZE, SIZE)
    for p in places(only):
        if not (p.dir / "cloud_off.npy").exists():
            print(p.id, "no cloud yet")
            continue
        t0 = time.time()
        tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
        ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
        cl, ctx = Cloud(p), Ctx(p)
        B = []
        for g, a in tr["buildings"]:
            g = g.buffer(0)
            if not g.is_empty and g.area >= 4 and g.intersects(AREA):
                B.append((g, dict(a)))
        # Overture class onto register footprints (it carries OSM building=*), and Overture-only buildings.
        bt = STRtree([g for g, _ in B])
        for g, a in ov:
            g = g.buffer(0)
            if g.is_empty or g.area < 4 or not g.intersects(AREA):
                continue
            hit = [j for j in bt.query(g) if B[j][0].intersection(g).area > 0.5 * min(g.area, B[j][0].area)]
            if hit:
                for j in hit:
                    B[j][1].setdefault("ov_class", a.get("class"))
            else:
                B.append((g, {"ov_class": a.get("class"), "src": "overture"}))
        # Source carports that are not buildings in the registers (BGT overkapping, AV Unterstand).
        for g, a in tr["yard"]:
            if a["type"] in ("carport_or_canopy",) and g.geom_type.endswith("Polygon") and g.area >= 6:
                if not any(B[j][0].intersection(g).area > 0.5 * g.area for j in bt.query(g)):
                    B.append((g, {"src": a["src"], "role_src": "carport"}))
        lots = [g for g, _ in tr["lots"] if not g.is_empty]
        lt = STRtree(lots)
        bt = STRtree([g for g, _ in B])
        osm_roads = [g for g, a in tr["yard"] if a["type"] == "road"]
        rows = []
        for i, (g, a) in enumerate(B):
            c = g.representative_point()
            lot = next((lots[j] for j in lt.query(c) if lots[j].contains(c)), None)
            on_lot = [j for j in bt.query(lot)] if lot is not None else [i]
            on_lot = [j for j in on_lot if lot is None or lot.contains(B[j][0].representative_point())]
            areas = sorted((B[j][0].area for j in on_lot), reverse=True)
            main_j = max(on_lot, key=lambda j: B[j][0].area)
            f = rfeat(g, ctx)
            mrr = np.asarray(g.minimum_rotated_rectangle.exterior.coords)[:3]
            e = sorted([np.hypot(*(mrr[1] - mrr[0])), np.hypot(*(mrr[2] - mrr[1]))])
            wall, under = _wall_feats(g if g.geom_type == "Polygon" else max(g.geoms, key=lambda q: q.area), cl)
            ds = lot.boundary.distance(g) if lot is not None else 0.0
            row = {"x": c.x, "y": c.y, "area": g.area, "compact": f["compact"], "elong": e[1] / max(0.1, e[0]), "h50": f["h50"], "h98": f["h98"],
                   "flat_share": f["flat_share"], "wall_pts_per_m": wall, "under_share": under,
                   "touch_main": float(main_j != i and B[main_j][0].distance(g) < 0.5), "rel_area": g.area / areas[0] if areas else 1.0,
                   "dist_street": float(min([g.distance(r) for r in osm_roads if r.distance(g) < 60] or [60.0])), "rank": float(areas.index(g.area) if g.area in areas else 0),
                   "n_on_lot": float(len(on_lot)), "edge_dist": ds}
            row["role"] = a.get("role_src") or role_from_source(p.kind, a)
            row["src"] = a.get("src")
            rows.append(row)
        pickle.dump(rows, open(p.dir / "struct_feats.pkl", "wb"))
        print(p.id, len(rows), Counter(r["role"] for r in rows), f"{time.time() - t0:.0f}s", flush=True)


def train():
    from sklearn.ensemble import HistGradientBoostingClassifier

    data = {p.id: pickle.load(open(p.dir / "struct_feats.pkl", "rb")) for p in places() if (p.dir / "struct_feats.pkl").exists()}
    RUN.mkdir(parents=True, exist_ok=True)
    X_ = lambda rows: np.array([[r[k] for k in SF] for r in rows], np.float32)  # noqa: E731

    def fit(ids):
        rows = [r for pid in ids for r in data[pid] if r["role"] in ROLES]
        y = np.array([ROLES.index(r["role"]) for r in rows])
        return HistGradientBoostingClassifier(max_iter=300, learning_rate=0.05, class_weight="balanced", random_state=0).fit(X_(rows), y)

    def size_rule(r):
        return "main" if r["rank"] == 0 and r["area"] >= 30 else ("shed" if r["area"] < 25 else "garage")

    for pid in data:
        rows = [r for r in data[pid] if r["role"] in ROLES]
        if len(Counter(r["role"] for r in rows)) < 2:
            continue
        m = fit([q for q in data if q != pid])
        pr = [ROLES[m.classes_[k]] for k in m.predict_proba(X_(rows)).argmax(1)]
        y = [r["role"] for r in rows]
        old = [size_rule(r) for r in rows]
        line = []
        for c in ROLES:
            n = sum(t == c for t in y)
            if n:
                line.append(f"{c} {sum(a == b == c for a, b in zip(pr, y)) / n:.0%} (old {sum(a == b == c for a, b in zip(old, y)) / n:.0%}) n={n}")
        prec_cp = sum(a == b == "carport" for a, b in zip(pr, y)) / max(1, sum(a == "carport" for a in pr))
        print(f"{pid:18s} held out: exact {np.mean(np.array(pr) == np.array(y)):.0%} (size rule {np.mean(np.array(old) == np.array(y)):.0%}) | " + ", ".join(line) + f" | carport precision {prec_cp:.0%}")
    # The model fuse.py uses is trained in place: every place's labelled structures, with the place as a feature
    # (registers name roles differently: Hiltrup's carports include terrace roofs, Houten's sheds are garden sheds).
    # On the test quadrants: Uster carports 97 % found / 85 % right, Houten 65 / 77, Hiltrup 74 / 64; garages in
    # Hiltrup 84 / 61; main buildings 92-100 % / 85-100 %.
    order = list(data)
    rows = [(pid, r) for pid in data for r in data[pid] if r["role"] in ROLES]
    X = np.array([[r[k] for k in SF] + [order.index(pid)] for pid, r in rows], np.float32)
    m = HistGradientBoostingClassifier(max_iter=300, learning_rate=0.05, class_weight="balanced", random_state=0,
                                       categorical_features=[len(SF)]).fit(X, [ROLES.index(r["role"]) for _, r in rows])
    pickle.dump({"model": m, "feats": SF, "roles": ROLES, "places": order}, open(RUN / "model.pkl", "wb"))


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("step", choices=["features", "clip", "train"])
    ap.add_argument("--place")
    a = ap.parse_args()
    {"features": lambda: features(a.place), "clip": lambda: clip(a.place), "train": train}[a.step]()
