"""Predicted properties of a place as hierarchical JSON (the working file), from the models' outputs and the input rasters
only (no parcels or registers):

  lots        lot model (0.4 m): watershed on the predicted distance to the lot line, seeded at its peaks
  buildings   Overture footprints the scene model agrees are buildings, plus building blobs it finds that Overture
              lacks; roof type from the scene model; heights and pitch from the nDSM; floors from the floors model
  yard        pools, carports, walls, fences, hedges, sheds from the scene model; trees from nDSM peaks in vegetation;
              cover shares from NIR (or greenness where there is no NIR) and height

python tools/property/export.py --scene scene_v1 --lot lot_v1 [--place ID]   writes DATA/out/<place>.json
"""

import argparse
import datetime
import json
import pickle
import sys
import warnings
from pathlib import Path

import cv2
import numpy as np
from scipy import ndimage as ndi
from shapely.geometry import LineString, Point, Polygon, box
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from buildings import FEATS, Ctx, features  # noqa: E402
from common import DATA, PX, RES, SIZE, places  # noqa: E402
from targets import LOT_PX, LOT_RES, ROOFS, YARD  # noqa: E402

OUT = DATA / "out"
INPUTS = {
    "needham_us": {"photo": "MassGIS 2025 15 cm RGB + CIR", "elevation": "USGS 3DEP lidar (MA 2021)"},
    "houten_nl": {"photo": "PDOK 8 cm RGB + CIR", "elevation": "AHN 0.5 m DSM/DTM"},
    "uster_ch": {"photo": "SWISSIMAGE 10 cm RGB", "elevation": "swissSURFACE3D / swissALTI3D 0.5 m"},
    "hiltrup_de": {"photo": "NRW DOP 10 cm RGB + CIR", "elevation": "NRW DOM1 / DGM1"},
    "tournefeuille_fr": {"photo": "IGN BD ORTHO 20 cm RGB + IRC", "elevation": "IGN LiDAR HD MNS/MNT 0.5 m"},
}


def px_to_local(c, r, res):
    return c * res, SIZE - r * res


def polys_from_labels(lab, res, min_px, tol):
    """{label: shapely polygon (local metres)} from an int label raster."""
    out = {}
    for k, sl in enumerate(ndi.find_objects(lab), start=1):
        if sl is None:
            continue
        m = (lab[sl] == k).astype(np.uint8)
        if m.sum() < min_px:
            continue
        cs, _ = cv2.findContours(np.pad(m, 1), cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        best = None
        for cnt in cs:
            cnt = cnt[:, 0].astype(float) - 1
            if len(cnt) < 3:
                continue
            x, y = px_to_local(cnt[:, 0] + sl[1].start + 0.5, cnt[:, 1] + sl[0].start + 0.5, res)
            g = Polygon(np.stack([x, y], 1)).buffer(0)
            if best is None or g.area > best.area:
                best = g
        if best is not None and not best.is_empty:
            out[k] = best.simplify(tol)
    return out


def lot_instances(prob, h=0.6):
    from skimage.morphology import h_maxima
    from skimage.segmentation import watershed

    lot = prob[0] < 0.5
    d = ndi.gaussian_filter(prob[3].astype(np.float32), 1.0)
    mk, _ = ndi.label(h_maxima(d, h) & lot)
    return watershed(-d, mk, mask=lot).astype(np.int32)


def ring(g):
    gs = sorted(getattr(g, "geoms", [g]), key=lambda q: -q.area)
    q = gs[0]
    return [[[round(x, 2), round(y, 2)] for x, y in q.exterior.coords]] + [[[round(x, 2), round(y, 2)] for x, y in i.coords] for i in q.interiors]


def line_xy(g):
    return [[round(x, 2), round(y, 2)] for x, y in g.coords]


def skeleton_lines(mask, min_len_m=2.0):
    """Polylines (local metres) along the skeleton of each component of a thin-object mask."""
    from skimage.morphology import skeletonize

    sk = skeletonize(mask)
    lab, n = ndi.label(sk, structure=np.ones((3, 3)))
    out = []
    for k, sl in enumerate(ndi.find_objects(lab), start=1):
        if sl is None:
            continue
        m = lab[sl] == k
        if m.sum() * RES < min_len_m:
            continue
        rr, cc = np.nonzero(m)
        # Order points along the main axis (fine for the mostly straight runs of fences and walls).
        pts = np.stack([cc + sl[1].start, rr + sl[0].start], 1).astype(float)
        c = pts.mean(0)
        u, s, vt = np.linalg.svd(pts - c, full_matrices=False)
        order = np.argsort((pts - c) @ vt[0])
        pts = pts[order]
        x, y = px_to_local(pts[:, 0] + 0.5, pts[:, 1] + 0.5, RES)
        g = LineString(np.stack([x, y], 1)).simplify(0.5)
        out.append((g, float(m.sum() * RES)))
    return out


def export(p, scene, lotrun):
    runs = DATA / "runs"
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    nd = np.load(p.dir / "in_ndsm.npy").astype(np.float32)
    meta = json.load(open(p.dir / "in_meta.json"))
    bprob = np.load(runs / scene / f"{p.id}_build.npy").astype(np.float32) / 255
    yprob = np.load(runs / scene / f"{p.id}_yard.npy", mmap_mode="r")
    lprob = np.load(runs / lotrun / f"{p.id}_lot.npy").astype(np.float32)
    floors = pickle.load(open(runs / scene / "floors.pkl", "rb"))

    # ---- lots
    lab = lot_instances(lprob)
    lots = polys_from_labels(lab, LOT_RES, int(30 / LOT_RES ** 2), 0.3)
    lot_ids = list(lots)
    lot_polys = [lots[k] for k in lot_ids]
    ltree = STRtree(lot_polys)
    conf_lot = {}
    for k in lot_ids:
        sel = lab == k
        conf_lot[k] = float(1 - lprob[0][sel].mean())

    # ---- buildings
    ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
    ctx = Ctx(p, scene)
    bld = []
    cover = np.zeros((PX, PX), bool)
    from inputs import fill

    for g, a in ov:
        g = g.buffer(0)
        if g.is_empty or not g.intersects(box(0, 0, SIZE, SIZE)) or g.area < 4:
            continue
        m = np.zeros((1, 1))
        f = features(g, ctx)
        from buildings import _mask

        mk, r0, c0 = _mask(g, 0)
        pb = bprob[r0:r0 + mk.shape[0], c0:c0 + mk.shape[1]][mk > 0]
        conf = float(pb.mean()) if pb.size else 0.0
        if conf < 0.25:
            continue
        bld.append((g, f, conf, "overture"))
    tmp = np.zeros((PX, PX), np.uint8)
    fill(tmp, [g for g, *_ in bld])
    extra = (bprob > 0.6) & (tmp == 0) & (nd > 1.5)
    extra = cv2.morphologyEx(extra.astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
    elab, _ = ndi.label(extra)
    for k, g in polys_from_labels(elab, RES, int(8 / RES ** 2), 0.3).items():
        bld.append((g, features(g, ctx), float(bprob[elab == k].mean()), "model"))
    X = np.array([[f[k] for k in FEATS] for _, f, _, _ in bld]) if bld else np.zeros((0, len(FEATS)))
    fl = floors["model"].predict(X) if len(X) else []

    # ---- yard rasters
    r, gch, b, nir = (ph[..., i].astype(np.float32) for i in range(4))
    if meta["nir"]:
        veg = (nir - r) / (nir + r + 1e-3) > 0.15
    else:
        veg = (2 * gch - r - b) / (r + gch + b + 1e-3) > 0.04
    yp = {name: np.asarray(yprob[i], np.float32) / 255 for i, name in enumerate(YARD)}
    pool = yp["pool"] > 0.5
    building_m = np.zeros((PX, PX), np.uint8)
    fill(building_m, [g for g, *_ in bld])
    ground = (building_m == 0)
    canopy = veg & (nd > 2.0)
    covers = {"lawn": veg & (nd <= 0.3) & ground, "planted": veg & (nd > 0.3) & (nd <= 2.0) & ground, "tree_canopy": canopy & ground,
              "water": pool & ground, "paved": ~veg & ~pool & (nd <= 0.5) & ground}
    covers["bare"] = ground & ~np.any(np.stack(list(covers.values())), 0)

    objects = []
    for name, typ, min_m2 in (("pool", "pool", 3), ("carport", "carport", 6)):
        m = cv2.morphologyEx((yp[name] > 0.5).astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8))
        ol, _ = ndi.label(m)
        for k, g in polys_from_labels(ol, RES, int(min_m2 / RES ** 2), 0.2).items():
            objects.append({"type": typ, "geom": g, "conf": float(yp[name][ol == k].mean())})
    for name in ("wall", "fence", "hedge"):
        m = (yp[name] > 0.5) & (building_m == 0)
        for g, length in skeleton_lines(m):
            mid = g.interpolate(0.5, normalized=True)
            c, rr = int(mid.x / RES), int((SIZE - mid.y) / RES)
            hgt = float(np.percentile(nd[max(0, rr - 3):rr + 4, max(0, c - 3):c + 4], 90))
            objects.append({"type": name, "geom": g, "conf": float(yp[name][min(PX - 1, rr), min(PX - 1, c)]), "length_m": round(length, 1),
                            "height_m": round(max(0.0, hgt), 1)})
    # Trees: peaks of the smoothed nDSM in canopy over 3 m, at least 3 m apart.
    sm = ndi.gaussian_filter(np.where(canopy, nd, 0), 1.0 / RES * 0.5)
    pk = (sm == ndi.maximum_filter(sm, size=int(3 / RES))) & canopy & (sm > 3)
    dt = ndi.distance_transform_edt(canopy) * RES
    for rr, c in zip(*np.nonzero(pk)):
        x, y = px_to_local(c + 0.5, rr + 0.5, RES)
        objects.append({"type": "tree", "geom": Point(x, y), "conf": 0.7, "height_m": round(float(nd[rr, c]), 1),
                        "crown_m": round(float(min(20, 2 * dt[rr, c])), 1)})

    # ---- hierarchy
    props = {k: {"id": f"{p.id}/p{i:05d}", "lot": lots[k], "buildings": [], "objects": []} for i, k in enumerate(lot_ids)}
    unassigned = {"buildings": [], "objects": []}

    def owner(g, by_centre):
        best, best_a = None, 0.0
        q = g.representative_point() if by_centre else g
        for j in ltree.query(q):
            lp = lot_polys[j]
            a = lp.contains(q) if by_centre else lp.intersection(g).area
            if a and (by_centre or a > best_a):
                best, best_a = lot_ids[j], float(a)
                if by_centre:
                    break
        if not by_centre and best is not None and best_a < 0.5 * g.area:
            return None
        return best

    for i, (g, f, conf, src) in enumerate(bld):
        k = owner(g, False)
        fv = float(fl[i])
        roof_p = np.array([f[f"p_{r}"] for r in ROOFS])
        rt = ROOFS[int(roof_p.argmax())] if roof_p.sum() > 0 else "unknown"
        b = {"footprint": ring(g), "area_m2": round(g.area, 1), "source": src, "conf": round(conf, 2),
             "height_m": {"eave": round(f["h25"], 1), "ridge": round(f["h98"], 1), "conf": 0.8},
             # US assessors count half storeys (1.5, 2.5: an attic or cape storey); European registers whole ones.
             "floors": {"value": float(np.clip(np.round(fv * 2) / 2 if ctx.is_us else np.round(fv), 1, 40)), "raw": round(fv, 2),
                        "attic": bool(ctx.is_us and abs(fv - np.floor(fv) - 0.5) < 0.25)},
             "roof": {"type": rt, "conf": round(float(roof_p.max()), 2), "pitch_deg": round(f["pitch"]),
                      "ridge_azimuth_deg": None if f["ridge_az"] is None else round(f["ridge_az"])}}
        (props[k]["buildings"] if k is not None else unassigned["buildings"]).append(b)
    for o in objects:
        k = owner(o["geom"], True)
        (props[k]["objects"] if k is not None else unassigned["objects"]).append(o)

    def obj_json(o, pid, j):
        g = o["geom"]
        d = {"id": f"{pid}/y{j}", "type": o["type"], "conf": round(o["conf"], 2)}
        if g.geom_type == "Polygon":
            d["polygon"], d["area_m2"] = ring(g), round(g.area, 1)
        elif g.geom_type == "LineString":
            d["line"], d["length_m"] = line_xy(g), o.get("length_m")
            d["height_m"] = o.get("height_m")
        else:
            d["point"] = [round(g.x, 2), round(g.y, 2)]
            d["height_m"], d["crown_m"] = o.get("height_m"), o.get("crown_m")
        return d

    lab_hi = cv2.resize(lab.astype(np.float32), (PX, PX), interpolation=cv2.INTER_NEAREST).astype(np.int32)
    cov_px = {name: np.bincount(lab_hi[m], minlength=lab.max() + 1) for name, m in covers.items()}
    out_props = []
    for k in lot_ids:
        pr = props[k]
        pr["buildings"].sort(key=lambda b: -b["area_m2"])
        for j, b in enumerate(pr["buildings"]):
            b["id"] = f"{pr['id']}/b{j + 1}"
            b["role"] = "main" if j == 0 and b["area_m2"] >= 30 else ("shed" if b["area_m2"] < 25 else "garage" if b["area_m2"] < 60 else "outbuilding")
        tot = sum(int(cov_px[n][k]) for n in covers)
        yard_area = tot * RES * RES
        g = pr["lot"]
        out_props.append({
            "id": pr["id"],
            "lot": {"polygon": ring(g), "area_m2": round(g.area, 1), "conf": round(conf_lot[k], 2),
                    "clipped": bool(not box(1, 1, SIZE - 1, SIZE - 1).contains(g))},
            "buildings": pr["buildings"],
            "yard": {"area_m2": round(yard_area, 1),
                     "cover": {n: round(int(cov_px[n][k]) / tot, 3) if tot else 0.0 for n in covers},
                     "objects": [obj_json(o, pr["id"], j + 1) for j, o in enumerate(pr["objects"])]},
        })
    for j, b in enumerate(unassigned["buildings"]):
        b["id"] = f"{p.id}/u/b{j + 1}"
    doc = {
        "schema": "urban_life.property/0.1",
        "place": {"id": p.id, "origin": [round(p.ll(0, 0)[0], 7), round(p.ll(0, 0)[1], 7)], "size_m": SIZE,
                  "made": datetime.date.today().isoformat(),
                  "inputs": {**INPUTS[p.id], "footprints": "Overture " + pickle.load(open(p.dir / "overture.pkl", "rb"))["release"], "osm": "Overpass, 2026-11"},
                  "models": {"scene": scene, "lot": lotrun},
                  "not_predicted_yet": ["deck", "patio", "driveway", "hot_tub", "raised_bed", "trampoline", "play_set", "greenhouse"]},
        "properties": out_props,
        "unassigned": {"buildings": unassigned["buildings"], "objects": [obj_json(o, f"{p.id}/u", j + 1) for j, o in enumerate(unassigned["objects"])]},
    }
    OUT.mkdir(parents=True, exist_ok=True)
    json.dump(doc, open(OUT / f"{p.id}.json", "w"), separators=(",", ":"))
    nb = sum(len(q["buildings"]) for q in out_props)
    no = sum(len(q["yard"]["objects"]) for q in out_props)
    return f"{len(out_props)} properties, {nb} buildings, {no} yard objects; unassigned {len(unassigned['buildings'])} buildings, {len(unassigned['objects'])} objects"


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--scene", required=True)
    ap.add_argument("--lot", required=True)
    ap.add_argument("--place")
    a = ap.parse_args()
    for p in places(a.place):
        print(p.id, export(p, a.scene, a.lot), flush=True)
