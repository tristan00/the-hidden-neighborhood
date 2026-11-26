"""Property JSON from every source a place has, with models filling only the gaps (the working file). Each value says where it
came from in `src`: a register or open dataset ("parcels", "gwr", "3dbag", "nrw_lod2", "osm", "av", "bgt", ...), a
measurement ("lidar": heights from the nDSM), or a model ("model:<run>").

  lots       parcels; the lot model only where no parcel covers a building
  buildings  register footprints, then Overture, then building blobs the scene model finds; floors, roof type, year
             built and use from the registers, else the models (roof: the model picks among sloped kinds where 3D BAG
             only says "sloped"); heights measured from the nDSM
  yard       objects the sources map (OSM, Swiss AV, BGT, BD TOPO), plus the scene model's where no source has one;
             trees from OSM and nDSM peaks; cover from NIR (or greenness) and height

While fusing, every place where a source and a model both say something is counted, so DATA/out/agreement.json shows
how far the models can be trusted where the sources are missing.

python tools/property/fuse.py --scene scene_v1 --lot lot_v1 [--place ID]   writes DATA/out/<place>.json
"""

import argparse
import datetime
import json
import pickle
import sys
import time
import warnings
from collections import Counter, defaultdict
from pathlib import Path

import cv2
import numpy as np
from scipy import ndimage as ndi
from shapely.geometry import Point, box
from shapely.ops import unary_union
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
from buildings import FEATS, Ctx, _mask, features  # noqa: E402
from common import DATA, PX, RES, SIZE, places  # noqa: E402
from export import INPUTS, line_xy, lot_instances, polys_from_labels, px_to_local, ring, skeleton_lines  # noqa: E402
from inputs import fill  # noqa: E402
from targets import LOT_RES, ROOFS, YARD  # noqa: E402

OUT = DATA / "out"
AREA = box(0, 0, SIZE, SIZE)
SLOPED = [r for r in ROOFS if r != "flat"]
OSM_SRC_TYPES = {"pool", "fence", "wall", "hedge", "shed", "garage", "carport_or_canopy", "greenhouse", "play_set", "trampoline", "tree"}
YARD_POLY = {"pool", "carport", "play_set", "trampoline", "greenhouse", "patio", "deck"}
YARD_LINE = {"fence", "wall", "hedge"}


def _t(msg, t0):
    print(f"  {msg} {time.time() - t0:.0f}s", flush=True)


# Withheld for the comparison with mapgen (compare.py): the truth sources mapgen does not read, so that on the novel
# places the models stand in for them and both can be scored against them.
WITHHOLD_ROOF = {"swissbuildings3d_faces", "nrw_lod2", "3dbag"}
WITHHOLD_FLOORS = {"gwr", "3dbag_estimate"}


def _withhold(src):
    for _, a in src["buildings"]:
        if a.get("roof_src") in WITHHOLD_ROOF:
            a["roof"], a["roof_src"] = None, None
        if a.get("floors_src") in WITHHOLD_FLOORS:
            a["floors"], a["floors_src"] = None, None
    src["yard"] = [(g, a) for g, a in src["yard"] if not (a["src"].startswith("bgt") or (a["src"].startswith("av") and a["type"] == "wall"))]
    return src


def fuse(p, scene, lotrun, surf="surf_v2", withhold=False):
    t0 = time.time()
    runs = DATA / "runs"
    src = pickle.load(open(p.dir / "truth.pkl", "rb"))  # the place's registers and parcels, harmonised (truth.py)
    if withhold:
        src = _withhold(src)
    meta = json.load(open(p.dir / "in_meta.json"))
    nd = np.load(p.dir / "in_ndsm.npy").astype(np.float32)
    bprob = np.load(runs / scene / f"{p.id}_build.npy", mmap_mode="r")
    yprob = np.load(runs / scene / f"{p.id}_yard.npy", mmap_mode="r")
    floors_m = pickle.load(open(runs / scene / "floors.pkl", "rb"))["model"]
    ctx = Ctx(p, scene)
    agree = defaultdict(Counter)
    roofs_m = pickle.load(open(runs / "roofs_v1" / "model.pkl", "rb"))
    roles_m = pickle.load(open(runs / "structures_v1" / "model.pkl", "rb"))
    have_cloud = (p.dir / "cloud_off.npy").exists()
    if have_cloud:
        from clouds import Cloud

        cl = Cloud(p)
    rf_rows = {(round(r["x"], 2), round(r["y"], 2)): r for r in pickle.load(open(p.dir / "roof_feats.pkl", "rb"))} if (p.dir / "roof_feats.pkl").exists() else {}
    st_rows = {(round(r["x"], 2), round(r["y"], 2)): r for r in pickle.load(open(p.dir / "struct_feats.pkl", "rb"))} if (p.dir / "struct_feats.pkl").exists() else {}

    # ------------------------------------------------------------------ buildings
    reg = [(g.buffer(0), a) for g, a in src["buildings"] if g.area >= 2]
    reg = [(g, a) for g, a in reg if not g.is_empty and g.intersects(AREA)]
    B = []  # dicts with geom and fields
    for g, a in reg:
        B.append({"geom": g, "fp_src": a.get("src") or _reg_name(p.kind), "reg": a})
    rt = STRtree([b["geom"] for b in B]) if B else None
    ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
    for g, a in ov:
        g = g.buffer(0)
        if g.is_empty or g.area < 4 or not g.intersects(AREA):
            continue
        if rt is not None and any(B[j]["geom"].intersection(g).area > 0.3 * g.area for j in rt.query(g)):
            continue
        B.append({"geom": g, "fp_src": "overture:" + str(a.get("dataset") or "?"), "reg": {}, "ov": a})
    tmp = np.zeros((PX, PX), np.uint8)
    fill(tmp, [b["geom"] for b in B])
    extra = (np.asarray(bprob) > 153) & (tmp == 0) & (nd > 1.5)
    extra = cv2.morphologyEx(extra.astype(np.uint8), cv2.MORPH_OPEN, np.ones((5, 5), np.uint8))
    elab, _ = ndi.label(extra)
    # Structures a source maps as a yard object (AV shelters, BGT carports, OSM sheds and garages) are not new buildings.
    ys = [g for g, a in src["yard"] if a["type"] in ("carport_or_canopy", "shed", "garage", "greenhouse") and g.geom_type.endswith("Polygon")]
    yst = STRtree(ys) if ys else None
    dropped = 0
    for k, g in polys_from_labels(elab, RES, int(8 / RES ** 2), 0.3).items():
        if yst is not None and sum(ys[j].intersection(g).area for j in yst.query(g)) > 0.4 * g.area:
            dropped += 1
            continue
        B.append({"geom": g, "fp_src": f"model:{scene}", "reg": {}})
    del tmp, extra, elab
    _t(f"{len(B)} buildings ({dropped} model blobs dropped: a source maps them as yard structures)", t0)

    feats = [features(b["geom"], ctx) for b in B]
    # Roof type from the point cloud (roofs.py: trained on NRW LoD2 and swissBUILDINGS3D, 68-69 % exact and 87-92 %
    # flat vs sloped on the place it never saw), for every building; used where no register gives the type.
    from roofs import RF, cloud_feats as roof_cloud, vec as roof_vec

    roof_pc = []
    for b, f in zip(B, feats):
        c = b["geom"].representative_point()
        row = rf_rows.get((round(c.x, 2), round(c.y, 2)))
        if row is None:
            cf = roof_cloud(b["geom"], cl) if have_cloud else None
            row = {"cf": cf, "rf": {k: f[k] for k in RF}}
        if row["cf"] is None:
            roof_pc.append(None)
            continue
        pr = roofs_m["model"].predict_proba(np.array([roof_vec(row)]))[0]
        full = np.zeros(len(ROOFS))
        full[roofs_m["model"].classes_] = pr
        roof_pc.append(full)
    # Roles (structures.py): the register or Overture class where it names one, else the in-place classifier.
    from structures import role_from_source

    for b in B:
        c = b["geom"].representative_point()
        row = st_rows.get((round(c.x, 2), round(c.y, 2)))
        a = dict(b["reg"])
        if b.get("ov"):
            a["class"] = b["ov"].get("class")
        rs = role_from_source(p.kind, a)
        if rs:
            b["role"] = {"value": rs, "src": a.get("use_src") or ("overture" if b.get("ov") else b["fp_src"])}
        elif row is not None and row.get("role"):  # e.g. the Overture (OSM) class of a register footprint
            b["role"] = {"value": row["role"], "src": "overture"}
        elif row is not None:
            x = np.array([[row[k] for k in roles_m["feats"]] + [roles_m["places"].index(p.kind) if p.kind in roles_m["places"] else 0]], np.float32)
            q = roles_m["model"].predict_proba(x)[0]
            full = np.zeros(len(roles_m["roles"]))
            full[roles_m["model"].classes_] = q
            k = int(full.argmax())
            # Carports were checked only where a register names them (Uster, Houten, Hiltrup); elsewhere only sure calls.
            if roles_m["roles"][k] == "carport" and p.kind in ("needham_us", "tournefeuille_fr") and full[k] < 0.7:
                full[k] = 0
                k = int(full.argmax())
            b["role"] = {"value": roles_m["roles"][k], "src": "model:structures_v1", "conf": round(float(full[k]), 2)}
    X = np.array([[f[k] for k in FEATS] for f in feats]) if feats else np.zeros((0, len(FEATS)))
    fl_model = floors_m.predict(X) if len(X) else []
    is_us = p.kind.endswith("_us")
    roof_trained_here = any(a.get("roof") in ROOFS for _, a in reg)
    for b, f, fm, rpc in zip(B, feats, fl_model, roof_pc):
        a = b["reg"]
        g = b["geom"]
        roof_p = np.array([f[f"p_{r}"] for r in ROOFS])
        model_roof = ROOFS[int(roof_p.argmax())]
        # floors
        fm_v = float(np.clip(np.round(fm * 2) / 2 if is_us else np.round(fm), 1, 60))
        if a.get("floors") and a.get("floors_src") != "3dbag_estimate":
            b["floors"] = {"value": float(a["floors"]), "src": a["floors_src"]}
            agree["floors_model_vs_register"]["n"] += 1
            agree["floors_model_vs_register"]["exact"] += int(fm_v == float(a["floors"]))
            agree["floors_model_vs_register"]["within_1"] += int(abs(fm_v - float(a["floors"])) <= 1)
        elif a.get("floors"):
            b["floors"] = {"value": float(a["floors"]), "src": a["floors_src"], "note": "3D BAG counts an attic as a storey"}
        else:
            b["floors"] = {"value": fm_v, "src": f"model:{scene}", "raw": round(float(fm), 2)}
        if is_us and abs(b["floors"]["value"] % 1 - 0.5) < 0.01:
            b["floors"]["attic"] = True
        # roof
        r = a.get("roof")
        osm_r = (b.get("ov") or {}).get("roof_shape")
        lid_r = f.get("roof_lidar", "unknown")
        if r in ROOFS:
            b["roof"] = {"type": r, "src": a["roof_src"]}
            if rpc is not None:
                agree["roof_points_vs_register (in-sample in hiltrup/uster)"]["n"] += 1
                agree["roof_points_vs_register (in-sample in hiltrup/uster)"]["exact"] += int(ROOFS[int(rpc.argmax())] == r)
            agree["roof_lidar_rule_vs_register"]["n"] += 1
            agree["roof_lidar_rule_vs_register"]["exact"] += int(lid_r == r)
            agree["roof_lidar_rule_vs_register"]["flat_vs_sloped"] += int((lid_r == "flat") == (r == "flat"))
            agree["roof_model_vs_register"]["n"] += 1
            agree["roof_model_vs_register"]["exact"] += int(model_roof == r)
            agree["roof_model_vs_register"]["flat_vs_sloped"] += int((model_roof == "flat") == (r == "flat"))
        elif r == "sloped":
            pp = rpc if rpc is not None else roof_p
            k = int(np.argmax(pp[1:])) + 1
            b["roof"] = {"type": ROOFS[k], "src": "3dbag (sloped) + model:" + ("roofs_v1" if rpc is not None else scene), "conf": round(float(pp[k] / max(1e-6, pp[1:].sum())), 2)}
            agree["roof_points_vs_3dbag"]["n"] += 1
            agree["roof_points_vs_3dbag"]["sloped_ok"] += int(rpc is not None and rpc.argmax() != 0)
        elif osm_r and osm_r.replace("hipped", "hip").replace("gabled", "gable") in ROOFS:
            b["roof"] = {"type": osm_r.replace("hipped", "hip").replace("gabled", "gable"), "src": "osm"}
        elif rpc is not None:
            b["roof"] = {"type": ROOFS[int(rpc.argmax())], "src": "model:roofs_v1", "conf": round(float(rpc.max()), 2)}
        elif roof_trained_here:
            b["roof"] = {"type": model_roof, "src": f"model:{scene}", "conf": round(float(roof_p.max()), 2)}
        else:
            # A place the roof model never saw roofs of: it calls most pitched roofs "flat" there (Needham 56%), so
            # the lidar vetoes clear disagreements (held-out test: Tournefeuille flat 64% -> 7%, lidar alone 4%).
            t_, vetoed = model_roof, False
            if model_roof == "flat" and f["slope50"] > 12 and f["flat_share"] < 0.5:
                t_, vetoed = (lid_r if lid_r not in ("flat", "unknown") else "gable"), True
            elif model_roof != "flat" and f["flat_share"] > 0.85 and f["slope50"] < 6:
                t_, vetoed = "flat", True
            b["roof"] = {"type": t_, "src": f"model:{scene}" + ("+rule:lidar" if vetoed else ""), "conf": round(float(roof_p.max()), 2)}
        b["roof"]["pitch_deg"] = round(f["pitch"])
        b["roof"]["ridge_azimuth_deg"] = None if f["ridge_az"] is None else round(f["ridge_az"])
        # heights: measured
        b["height_m"] = {"eave": round(f["roof_h25"], 1), "ridge": round(f["roof_h98"], 1), "src": "lidar" if p.kind != "hiltrup_de" else "nrw_dom1"}
        if a.get("height"):
            b["height_m"]["register"] = round(float(a["height"]), 1)
            agree["height_lidar_vs_register"]["n"] += 1
            agree["height_lidar_vs_register"]["abs_err_sum"] += abs(f["roof_h98"] - float(a["height"]))
        if a.get("year"):
            b["year_built"] = {"value": int(float(a["year"])), "src": a["year_src"]}
        if a.get("use"):
            b["use"] = {"value": a["use"], "src": a["use_src"]}
        b["conf_building"] = round(float(np.asarray(bprob[_bb(g)]).mean() / 255), 2) if g.area > 1 else None
    _t("building attributes", t0)

    # ------------------------------------------------------------------ lots
    parcels = [(g, a) for g, a in src["lots"] if not g.is_empty]
    btree = STRtree([b["geom"] for b in B])
    L = []
    for g, a in parcels:
        has_b = any(B[j]["geom"].intersection(g).area > 0.5 * B[j]["geom"].area for j in btree.query(g))
        if a["is_lot"] or has_b:
            L.append({"geom": g, "src": "parcels", "id_src": a["id"]})
    covered = unary_union([l["geom"] for l in L]) if L else None
    lprob = np.load(runs / lotrun / f"{p.id}_lot.npy").astype(np.float32)
    lab = lot_instances(lprob)
    model_lots = polys_from_labels(lab, LOT_RES, int(30 / LOT_RES ** 2), 0.3)
    added = 0
    for k, g in model_lots.items():
        if covered is not None and g.intersection(covered).area > 0.4 * g.area:
            continue
        if any(B[j]["geom"].intersection(g).area > 0.5 * B[j]["geom"].area for j in btree.query(g)):
            L.append({"geom": g, "src": f"model:{lotrun}", "conf": round(float(1 - lprob[0][lab == k].mean()), 2)})
            added += 1
    del lprob, lab
    _t(f"{len(L)} lots ({added} from the model)", t0)

    # ------------------------------------------------------------------ yard objects
    O = []
    for g, a in src["yard"]:
        t = {"carport_or_canopy": "carport", "garage": None, "shed": None, "garden": None, "planted": None, "paved": None,
             "yard": None, "road": None}.get(a["type"], a["type"])
        if t is None or g.is_empty:
            continue
        O.append({"type": t, "geom": g, "src": a["src"].split(":")[0]})
    if (p.dir / "cosia_pools.npy").exists() and not withhold:
        # IGN CoSIA's pool class: a source (IGN's own model on its orthophotos), merged with OSM's pools.
        cp = np.load(p.dir / "cosia_pools.npy")
        cl_, _ = ndi.label(cv2.morphologyEx(cp, cv2.MORPH_OPEN, np.ones((3, 3), np.uint8)))
        osm_pools = [o for o in O if o["type"] == "pool"]
        opt = STRtree([o["geom"] for o in osm_pools]) if osm_pools else None
        for k, g in polys_from_labels(cl_, RES, int(4 / RES ** 2), 0.2).items():
            hit = [osm_pools[j] for j in opt.query(g) if osm_pools[j]["geom"].intersects(g)] if opt is not None else []
            if hit:
                for o in hit:
                    if "cosia" not in o["src"]:
                        o["src"] += "+cosia"
            else:
                O.append({"type": "pool", "geom": g, "src": "cosia"})
        del cp, cl_
    yp = {name: np.asarray(yprob[i]) for i, name in enumerate(YARD)}
    model_polys = []
    from targets import VALID as _V

    for name in ("pool", "carport"):
        # A scene class is used only in places like those it was trained on: carports were trained on Dutch BGT
        # alone and fire everywhere else (772 in Needham), pools on Swiss and French data and hold up elsewhere.
        if not any(name in v for v in _V.values()) or (name == "carport" and name not in _V[p.kind]):
            continue
        m = cv2.morphologyEx((yp[name] > 127).astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8))
        ol, _ = ndi.label(m)
        for k, g in polys_from_labels(ol, RES, int((3 if name == "pool" else 6) / RES ** 2), 0.2).items():
            model_polys.append({"type": name, "geom": g, "src": f"model:{scene}", "conf": round(float(yp[name][ol == k].mean()) / 255, 2)})
    src_by_type = defaultdict(list)
    for o in O:
        src_by_type[o["type"]].append(o)
    for o in model_polys:
        same = [s for s in src_by_type[o["type"]] if s["geom"].geom_type.endswith("Polygon") and s["geom"].intersects(o["geom"])]
        if same:
            for s in same:
                s["src"] = s["src"] + "+" + o["src"]
            agree[f"{o['type']}_model_found_by_source"]["yes"] += 1
        else:
            O.append(o)
            agree[f"{o['type']}_model_found_by_source"]["no"] += 1
    # Source pools the model missed (how often a source has one the model does not).
    for s in src_by_type["pool"]:
        if s["geom"].geom_type.endswith("Polygon"):
            agree["pool_source_found_by_model"]["yes" if "+model" in s["src"] else "no"] += 1
    building_m = np.zeros((PX, PX), np.uint8)
    fill(building_m, [b["geom"] for b in B])
    O += detections(p, O, building_m, agree)
    _t(f"{len(O)} yard objects after detections", t0)
    # Only yard classes the scene model was trained on somewhere (targets.VALID): its untrained outputs sit near 0.5.
    from targets import VALID

    trained = set(VALID[p.kind])  # only where the scene model saw this class: elsewhere it draws walls in Needham yards
    for name in [n for n in ("wall", "fence", "hedge") if n in trained]:
        near = [s["geom"].buffer(1.0) for s in src_by_type[name]]
        nt = STRtree(near) if near else None
        for g, length in skeleton_lines((yp[name] > 127) & (building_m == 0)):
            if nt is not None:
                hit = [near[j] for j in nt.query(g)]
                if hit and sum(g.intersection(h).length for h in hit) > 0.5 * g.length:
                    continue
            O.append({"type": name, "geom": g, "src": f"model:{scene}", "length_m": round(length, 1)})
    _t(f"{len(O)} yard objects before trees", t0)

    # Trees: OSM's, then nDSM peaks in vegetation more than 2 m from one.
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    r, gch, b_, nir = (np.asarray(ph[..., i], np.float32) for i in range(4))
    veg = ((nir - r) / (nir + r + 1e-3) > 0.15) if meta["nir"] else ((2 * gch - r - b_) / (r + gch + b_ + 1e-3) > 0.04)
    del gch, b_
    canopy = veg & (nd > 2.0)
    # One peak per crown: canopy height smoothed over ~1 m, peaks at least 4 m apart and 3 m high.
    sm = ndi.gaussian_filter(np.where(canopy, nd, 0).astype(np.float32), 1.0 / RES)
    pk = (sm == ndi.maximum_filter(sm, size=int(4 / RES))) & canopy & (sm > 3)
    dt = ndi.distance_transform_edt(canopy) * RES
    osm_trees = [o["geom"] for o in O if o["type"] == "tree" and o["geom"].geom_type == "Point"]
    tt = STRtree(osm_trees) if osm_trees else None
    for rr, c in zip(*np.nonzero(pk)):
        x, y = px_to_local(c + 0.5, rr + 0.5, RES)
        q = Point(x, y)
        if tt is not None and any(osm_trees[j].distance(q) < 2 for j in tt.query(q.buffer(2))):
            continue
        O.append({"type": "tree", "geom": q, "src": "lidar", "height_m": round(float(nd[rr, c]), 1), "crown_m": round(float(min(20, 2 * dt[rr, c])), 1)})
    del sm, pk, dt
    _t(f"{len(O)} yard objects", t0)

    # Cover rasters (shares per lot computed below).
    pool_m = np.zeros((PX, PX), np.uint8)
    fill(pool_m, [o["geom"] for o in O if o["type"] == "pool" and o["geom"].geom_type.endswith("Polygon")])
    ground = building_m == 0
    cover_cls = np.full((PX, PX), 255, np.uint8)  # 0 lawn 1 planted 2 tree_canopy 3 water 4 paved 5 bare
    cover_cls[ground] = 5
    # Ground surface from the surface model (net.py --task surf, trained on C-CAP, AV land cover, BGT and OSM): it
    # tells dormant lawn from paving in leaf-off and winter photos, where the old colour rule could not (yard pixels
    # right on the held-out quadrants: Needham 33 % -> 87 %, Uster 55 % -> 90 %, Houten 45 % -> 86 %).
    sp = np.load(runs / surf / f"{p.id}_surf.npy", mmap_mode="r")
    surf_cls = np.zeros((PX, PX), np.uint8)
    best = np.zeros((PX, PX), np.uint8)
    for i in range(4):
        q = np.asarray(sp[i])
        better = q > best
        surf_cls[better], best[better] = i, q[better]
    del best
    paved_m = surf_cls == 0
    # Water needs the lidar to agree: water returns few points, or is delivered as class 9. Without this, shaded
    # ground under leaf-off woods (unknown in the truth) came out as water on 154 Needham house lots.
    wet = np.zeros((PX, PX), bool)
    if have_cloud:
        n1 = int(SIZE)
        xy = np.asarray(cl.xy)
        ci = np.clip((SIZE - xy[:, 1]).astype(np.int64), 0, n1 - 1) * n1 + np.clip(xy[:, 0].astype(np.int64), 0, n1 - 1)
        del xy
        dens = np.bincount(ci, minlength=n1 * n1).reshape(n1, n1).astype(np.float32)
        w9 = np.bincount(ci, weights=(np.asarray(cl.c) == 9), minlength=n1 * n1).reshape(n1, n1)
        del ci
        med = np.median(dens[dens > 0])
        wet1 = (dens < 0.3 * med) | (w9 > 0.5 * np.maximum(dens, 1))
        wet = cv2.resize(wet1.astype(np.uint8), (PX, PX), interpolation=cv2.INTER_NEAREST) > 0
        del dens, w9, wet1
    cover_cls[ground & (surf_cls == 3)] = 5
    cover_cls[ground & paved_m] = 4  # a car or bin on the drive is still paving
    cover_cls[ground & (surf_cls == 1) & (nd <= 0.3)] = 0
    cover_cls[ground & (surf_cls == 1) & (nd > 0.3) & (nd <= 2.0)] = 1
    cover_cls[ground & ~paved_m & veg & (nd > 0.3) & (nd <= 2.0)] = 1
    # Anything over 2 m that is not a building is tree or hedge crown, green or not (leaf-off photos).
    cover_cls[ground & (canopy | (nd > 2.0))] = 2
    cover_cls[ground & ((pool_m > 0) | ((surf_cls == 2) & wet & (nd <= 0.5)))] = 3
    del surf_cls, paved_m, wet
    COVER = ["lawn", "planted", "tree_canopy", "water", "paved", "bare"]
    gy, gx = np.gradient(cv2.GaussianBlur(nd, (0, 0), 1.5))
    flat = np.hypot(gx, gy) / RES < 0.2
    del gy, gx
    paved_flat = (cover_cls == 4) & flat
    raised_flat = ground & ~veg & flat & (nd > 0.3) & (nd < 3.0) & (pool_m == 0)
    near_bld = ndi.distance_transform_edt(building_m == 0) * RES <= 1.0
    del flat
    from fences import lot_edges

    edges = lot_edges([l["geom"] for l in L], nd, veg, cl if have_cloud else None)
    src_lines = [(o["geom"], o["type"], o["src"]) for o in O if o["type"] in YARD_LINE and o["src"].split("+")[0] in ("osm", "av", "bgt", "bdtopo")]
    slt = STRtree([g.buffer(1.0) for g, _, _ in src_lines]) if src_lines else None
    for es in edges:
        for e in es:
            e["src"] = "lidar+photo"
            if slt is not None:
                for j in slt.query(e["line"]):
                    g, ty, sr = src_lines[j]
                    if e["line"].intersection(g.buffer(1.5)).length > 0.5 * e["line"].length:
                        agree["edge_lidar_vs_source"]["n"] += 1
                        agree["edge_lidar_vs_source"]["lidar_saw_it"] += int(e["kind"] != "none")
                        e["kind"] = "hedge" if ty == "hedge" else ("wall" if ty == "wall" else "fence")
                        e["src"] = sr
                        break
    _t("lot edges", t0)
    del veg, canopy, r, nir

    # ------------------------------------------------------------------ hierarchy
    lt = STRtree([l["geom"] for l in L])
    for b in B:
        g = b["geom"]
        best, ba = None, 0.0
        for j in lt.query(g):
            a = L[j]["geom"].intersection(g).area
            if a > ba:
                best, ba = j, a
        b["lot"] = best if best is not None and ba >= 0.5 * g.area else None
    for o in O:
        q = o["geom"].representative_point() if o["geom"].geom_type != "Point" else o["geom"]
        o["lot"] = next((j for j in lt.query(q) if L[j]["geom"].contains(q)), None)

    lot_ras = np.zeros((PX, PX), np.int32)
    from common import to_px

    for j, l in enumerate(L, start=1):
        for poly in getattr(l["geom"], "geoms", [l["geom"]]):
            if poly.geom_type != "Polygon":
                continue
            xy = np.asarray(poly.exterior.coords)
            c, rr = to_px(xy[:, 0], xy[:, 1])
            cv2.fillPoly(lot_ras, [np.round(np.stack([c, rr], 1) * 8).astype(np.int32)], j, shift=3)
    from inputs import lines as draw_lines, osm_geoms

    drive_m = np.zeros((PX, PX), np.uint8)
    draw_lines(drive_m, [g for t, g in osm_geoms(p) if t.get("service") == "driveway" and g.geom_type == "LineString"], 1, 2.0)
    O_rules = yard_rules(lot_ras, paved_flat, raised_flat, near_bld, building_m, drive_m > 0)
    del drive_m
    del paved_flat, raised_flat, near_bld
    np.save(p.dir / "cover.npy", cover_cls)  # per pixel, for compare.py (0 lawn 1 planted 2 canopy 3 water 4 paved 5 bare, 255 building)
    sel = cover_cls < 255
    cov = np.bincount(lot_ras[sel].astype(np.int64) * len(COVER) + cover_cls[sel], minlength=(len(L) + 1) * len(COVER))
    cov = cov.reshape(len(L) + 1, len(COVER))
    del lot_ras, cover_cls, building_m, pool_m
    _t("hierarchy", t0)

    props = []
    by_lot_b, by_lot_o = defaultdict(list), defaultdict(list)
    for b in B:
        by_lot_b[b["lot"]].append(b)
    for o in O + O_rules:
        by_lot_o[o["lot"]].append(o)
    for j, l in enumerate(L):
        pid = f"{p.id}/p{j:05d}"
        bs = sorted(by_lot_b[j], key=lambda b: -b["geom"].area)
        tot = cov[j + 1].sum()
        lot_d = {"polygon": ring(l["geom"]), "area_m2": round(l["geom"].area, 1), "src": l["src"],
                 "clipped": bool(not box(1, 1, SIZE - 1, SIZE - 1).contains(l["geom"]))}
        if "conf" in l:
            lot_d["conf"] = l["conf"]
        lot_d["edges"] = [{"line": line_xy(e["line"]), "kind": e["kind"], "height_m": e["height_m"], "src": e["src"],
                           "neighbour": None if e["neighbour"] is None else f"{p.id}/p{e['neighbour']:05d}"} for e in edges[j]]
        props.append({
            "id": pid, "lot": lot_d,
            "buildings": [_bjson(b, f"{pid}/b{i + 1}", i) for i, b in enumerate(bs)],
            "yard": {"area_m2": round(tot * RES * RES, 1),
                     "cover": {c: round(int(cov[j + 1][i]) / tot, 3) if tot else 0.0 for i, c in enumerate(COVER)}, "cover_src": f"model:{surf} + lidar",
                     "objects": [_ojson(o, f"{pid}/y{i + 1}") for i, o in enumerate(by_lot_o[j])]},
        })
    doc = {
        "schema": "urban_life.property/0.3",
        "place": {"id": p.id, "origin": [round(p.ll(0, 0)[0], 7), round(p.ll(0, 0)[1], 7)], "size_m": SIZE,
                  "made": datetime.date.today().isoformat(), "models": {"scene": scene, "lot": lotrun},
                  "inputs": {**INPUTS[p.kind], "footprints": "registers + Overture", "osm": "Overpass 2026-11"}},
        "properties": props,
        "unassigned": {"buildings": [_bjson(b, f"{p.id}/u/b{i + 1}", 1) for i, b in enumerate(by_lot_b[None])],
                       "objects": [_ojson(o, f"{p.id}/u/y{i + 1}") for i, o in enumerate(by_lot_o[None])]},
    }
    OUT.mkdir(parents=True, exist_ok=True)
    json.dump(doc, open(OUT / f"{p.id}.json", "w"), separators=(",", ":"))
    _t("written", t0)
    srcs = Counter()
    for pr in props:
        srcs["lot:" + pr["lot"]["src"]] += 1
        for b in pr["buildings"]:
            srcs["floors:" + b["floors"]["src"].split(":")[0]] += 1
            srcs["roof:" + b["roof"]["src"].split(" ")[0].split(":")[0]] += 1
        for o in pr["yard"]["objects"]:
            srcs[f"obj:{o['type']}:{o['src'].split(':')[0]}"] += 1
    return {"properties": len(props), "unassigned_buildings": len(by_lot_b[None]), "sources": dict(srcs.most_common()), "agreement": {k: dict(v) for k, v in agree.items()}}


# Detection rules (bench.py on the gold chips; pools also calibrated on the places whose sources map every pool):
# a box becomes an object when the detector is sure enough on its own, or a second signal agrees.
RULES = {  # from review.py sheets: score bands where the boxes stop being right
    "pool": {"owl": 0.40, "or_rclip": 0.0, "or_water": 0.2, "min_owl": 0.08},
    "trampoline": {"owl": 0.30, "veto_water": 0.1},       # round above-ground pools are its main confusion
    "shed": {"owl": 0.20, "need_hut": 0.2, "max_m2": 40},  # boxes houses and benches too: needs lidar height 1.8-4.5 m
    "car": {"owl": 0.37},
    "greenhouse": {"owl": 0.30, "max_m2": 60},            # larger ones are commercial glasshouses
    "play_set": {"owl": 0.25, "max_m2": 60},
    "raised_bed": {"owl": 0.25, "max_m2": 15},
    # Unusable from the detector (review.py): "hot tub" fires on pools and trampolines, "patio" on public squares,
    # "deck" on lumber and allotments. Hot tubs are small pools; patios, decks and driveways come from rules (yard_rules).
}


def yard_rules(lot_ras, paved_flat, raised_flat, near_bld, building_m, osm_drive=None):
    """Patios, driveways and decks from the rasters, per lot (rules, not detectors: review.py found the detector's
    "patio" and "deck" unusable).
      driveway  flat paving touching the lot's outside (street side), at least 12 m2, or crossed by an OSM driveway
      patio     flat paving touching a building, 6-100 m2, not a driveway
      deck      a flat, not-green platform 0.3-3 m above ground touching a building but outside its footprint, 5-60 m2
    """
    out = []
    outside = ndi.binary_dilation(lot_ras == 0, iterations=int(1.0 / RES))
    for kind, mask in (("paved", paved_flat & (lot_ras > 0)), ("deck", raised_flat & (lot_ras > 0) & near_bld)):
        m = cv2.morphologyEx(mask.astype(np.uint8), cv2.MORPH_OPEN, np.ones((3, 3), np.uint8)) > 0
        # Split components at lot lines: label within each lot separately via lot id offsets.
        lab, n = ndi.label(m)
        if n == 0:
            continue
        idx = np.arange(1, n + 1)
        area = ndi.sum(m, lab, idx) * RES * RES
        lot_of = ndi.maximum(lot_ras, lab, idx).astype(int)
        touch_out = ndi.maximum(outside, lab, idx) > 0
        touch_b = ndi.sum(near_bld, lab, idx) * RES >= 2.0
        on_osm = ndi.sum(osm_drive, lab, idx) * RES * RES >= 2.0 if osm_drive is not None and kind == "paved" else np.zeros(n, bool)
        polys = polys_from_labels(lab, RES, int(5 / RES ** 2), 0.3)
        for k, g in polys.items():
            a, lj = area[k - 1], lot_of[k - 1]
            if lj <= 0:
                continue
            if kind == "deck":
                if 5 <= a <= 60:
                    out.append({"type": "deck", "geom": g, "src": "rule:lidar+photo", "lot": lj - 1})
            elif on_osm[k - 1]:
                out.append({"type": "driveway", "geom": g, "src": "osm+model:surf", "lot": lj - 1})
            elif touch_out[k - 1] and a >= 12:
                out.append({"type": "driveway", "geom": g, "src": "rule:model:surf+lidar", "lot": lj - 1})
            elif touch_b[k - 1] and 6 <= a <= 100:
                out.append({"type": "patio", "geom": g, "src": "rule:model:surf+lidar", "lot": lj - 1})
    return out


def detections(p, O, building_m, agree):
    """OWLv2-large boxes (detect.py) that pass RULES and no source object of the same type already covers."""
    path = p.dir / "detections.pkl"
    if not path.exists():
        return []
    from cues import cue_maps
    from shapely.geometry import box as sbox

    dets = pickle.load(open(path, "rb"))
    # Pools: the verifier (pools.py: water at ground level, from the cloud, nDSM and photo; 92 % right / 66 % found in
    # Tournefeuille and 49 / 59 in Uster when trained on the other) decides, not the detector's score alone.
    pv = {tuple(np.round(r["box"], 2)): r["p"] for r in pickle.load(open(p.dir / "pool_feats.pkl", "rb"))} if (p.dir / "pool_feats.pkl").exists() else None
    ph = np.load(p.dir / "in_photo.npy", mmap_mode="r")
    nd = np.load(p.dir / "in_ndsm.npy", mmap_mode="r")
    nir_ok = json.load(open(p.dir / "in_meta.json"))["nir"]
    existing = defaultdict(list)
    for o in O:
        existing[o["type"]].append(o)
    out = []
    for d in dets:
        r = RULES.get(d["cls"])
        if r is None or d["owl"] < r.get("min_owl", r["owl"]):
            continue
        x0, y0, x1, y1 = d["box"]
        g = sbox(x0, y0, x1, y1)
        c0, r0 = max(0, int(x0 / RES) - 10), max(0, int((SIZE - y1) / RES) - 10)
        c1, r1 = min(PX, int(x1 / RES) + 10), min(PX, int((SIZE - y0) / RES) + 10)
        if c1 <= c0 or r1 <= r0:
            continue
        inner = (slice(10, -10 if r1 - r0 > 20 else None), slice(10, -10 if c1 - c0 > 20 else None))
        if "max_m2" in r and g.area > r["max_m2"]:
            continue
        votes = ["owl"] if d["owl"] >= r["owl"] else []
        if d["cls"] == "pool" and pv is not None:
            q = pv.get(tuple(np.round(d["box"], 2)))
            if q is None or q < 0.5:
                continue
            votes, r = ["owl", "pools_v1"], {}
        if "or_rclip" in r and (d.get("rclip") if d.get("rclip") is not None else -1) >= r["or_rclip"]:
            votes.append("rclip")
        if any(k in r for k in ("or_water", "veto_water", "need_hut")):
            cm = cue_maps(np.asarray(ph[r0:r1, c0:c1]), np.asarray(nd[r0:r1, c0:c1], np.float32), nir_ok)
            wat = cm["water"][inner].mean()
            if "or_water" in r and wat >= r["or_water"]:
                votes.append("water")
            if "veto_water" in r and wat >= r["veto_water"]:
                continue
            if "need_hut" in r:
                if cm["hut"][inner].mean() < r["need_hut"]:
                    continue
                votes.append("lidar")
        if not votes:
            continue
        # Inside a building footprint: a shed or greenhouse box only confirms that building; other classes are not
        # yard objects there.
        bm = building_m[max(0, int((SIZE - y1) / RES)):int((SIZE - y0) / RES) + 1, max(0, int(x0 / RES)):int(x1 / RES) + 1]
        if bm.size and bm.mean() > 0.5 and d["cls"] not in ("car",):
            continue
        same = [o for o in existing[d["cls"]] if o["geom"].intersects(g)]
        if same:
            for o in same:
                if "owlv2l" not in o["src"]:
                    o["src"] += "+model:owlv2l"
            agree[f"{d['cls']}_detector_matches_source"]["yes"] += 1
            continue
        agree[f"{d['cls']}_detector_matches_source"]["no"] += 1
        cls = "hot_tub" if d["cls"] == "pool" and g.area <= 8 else d["cls"]
        o = {"type": cls, "geom": g, "src": "model:owlv2l" + "".join("+" + (v if v != "pools_v1" else "model:pools_v1") for v in votes if v != "owl"),
             "conf": round(pv[tuple(np.round(d["box"], 2))] if d["cls"] == "pool" and pv is not None else d["owl"], 2)}
        out.append(o)
        existing[d["cls"]].append(o)
    return out


def _reg_name(pid):
    return {"needham_us": "massgis_structures", "houten_nl": "3dbag", "uster_ch": "av", "hiltrup_de": "nrw_lod2", "tournefeuille_fr": "bdtopo"}[pid]


def _bb(g):
    x0, y0, x1, y1 = g.bounds
    return slice(max(0, int((SIZE - y1) / RES)), min(PX, int((SIZE - y0) / RES) + 1)), slice(max(0, int(x0 / RES)), min(PX, int(x1 / RES) + 1))


def _bjson(b, bid, i):
    g = b["geom"]
    area = g.area
    if "role" in b:
        role, role_src = b["role"]["value"], b["role"]
    else:
        role = "main" if i == 0 and area >= 30 else ("shed" if area < 25 else "garage" if area < 60 else "outbuilding")
        role_src = {"value": role, "src": "rule:size"}
    d = {"id": bid, "role": role, "role_src": {k: v for k, v in role_src.items() if k != "value"}, "footprint": ring(g), "area_m2": round(area, 1), "footprint_src": b["fp_src"],
         "height_m": b["height_m"], "floors": b["floors"], "roof": b["roof"]}
    for k in ("year_built", "use"):
        if k in b:
            d[k] = b[k]
    return d


def _ojson(o, oid):
    g = o["geom"]
    d = {"id": oid, "type": o["type"], "src": o["src"]}
    if "conf" in o:
        d["conf"] = o["conf"]
    if g.geom_type.endswith("Polygon"):
        d["polygon"], d["area_m2"] = ring(g), round(g.area, 1)
    elif g.geom_type in ("LineString", "MultiLineString"):
        gl = g if g.geom_type == "LineString" else max(g.geoms, key=lambda q: q.length)
        d["line"], d["length_m"] = line_xy(gl), round(g.length, 1)
    else:
        d["point"] = [round(g.x, 2), round(g.y, 2)]
        for k in ("height_m", "crown_m"):
            if k in o:
                d[k] = o[k]
    return d


if __name__ == "__main__":
    warnings.filterwarnings("ignore")
    ap = argparse.ArgumentParser()
    ap.add_argument("--scene", required=True)
    ap.add_argument("--lot", required=True)
    ap.add_argument("--place")
    ap.add_argument("--withhold", action="store_true", help="leave out the truth sources mapgen does not read (compare.py)")
    a = ap.parse_args()
    allr = {}
    for p in places(a.place):
        allr[p.id] = fuse(p, a.scene, a.lot, withhold=a.withhold)
        print(p.id, json.dumps(allr[p.id]), flush=True)
    prev = json.load(open(OUT / "agreement.json")) if (OUT / "agreement.json").exists() else {}
    prev.update(allr)
    json.dump(prev, open(OUT / "agreement.json", "w"), indent=1)
