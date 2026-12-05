import json
import math
import os
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

import numpy as np
import pyarrow.parquet as pq
from shapely import wkt
from sklearn.ensemble import HistGradientBoostingClassifier, HistGradientBoostingRegressor

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from env_cache import CLIMATE_FEATS, ClimateStore
from holdout_guard import is_train_clean
from ml_common import export_gbdt

DATA_DIR = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data")
DATA_IN = DATA_DIR / "interiors"
EXP_DIR = DATA_DIR / "expanded"
OUT_DIR = ROOT / "crates" / "mapgen" / "models"
METRICS_OUT = ROOT / "tmp" / "metrics_interior.json"
OUT_DIR.mkdir(parents=True, exist_ok=True)

PRIORS_FEATS = [
    "floor_m2", "footprint_m2", "storeys", "lot_m2", "lot_cover",
    "year_built", "lat", "lon", "abs_lat", "is_us",
    "is_detached", "is_terrace", "is_apartment",
] + CLIMATE_FEATS


def load_us_real_estate():
    p = EXP_DIR / "us_real_estate_sample.parquet"
    tb = pq.read_table(p)
    n = tb.num_rows
    states = tb["state"].to_pylist()
    splits = tb["split"].to_pylist()
    lats = np.asarray(tb["lat"].to_pylist(), float)
    lons = np.asarray(tb["lng"].to_pylist(), float)
    ptypes = tb["property_type"].to_pylist()
    beds = np.asarray([float(v) if v is not None else np.nan for v in tb["beds"].to_pylist()], float)
    baths = np.asarray([float(v) if v is not None else np.nan for v in tb["baths"].to_pylist()], float)
    sqfts = np.asarray([float(v) if v is not None else np.nan for v in tb["sqft"].to_pylist()], float)
    lots = np.asarray([float(v) if v is not None else np.nan for v in tb["lot_sqft"].to_pylist()], float)
    yrs = np.asarray([float(v) if v is not None else np.nan for v in tb["year_built"].to_pylist()], float)
    gars = np.asarray(tb["has_garage"].to_pylist(), int)
    bsms = np.asarray(tb["has_basement"].to_pylist(), int)
    floor_m2 = sqfts * 0.092903
    lot_m2 = lots * 0.092903
    lot_m2 = np.where((lot_m2 >= 40.0) & (lot_m2 <= 200000.0), lot_m2, np.nan)
    yrs = np.where((yrs >= 1750.0) & (yrs <= 2026.0), yrs, np.nan)
    baths = np.where((baths >= 0.5) & (baths <= 10.0), baths, np.nan)
    is_det = np.array([1.0 if t == "single_family" else 0.0 for t in ptypes], float)
    is_ter = np.array([1.0 if t == "townhouse" else 0.0 for t in ptypes], float)
    is_apt = np.array([1.0 if t in ("apartment", "condo", "multi_family") else 0.0 for t in ptypes], float)
    est_storeys = np.where(is_ter > 0.5, 2.0, np.where(floor_m2 > 185.0, 2.0, 1.0))
    fp_m2 = floor_m2 / est_storeys
    lot_cov = np.where(np.isfinite(lot_m2), fp_m2 / np.maximum(lot_m2, 1.0), np.nan)
    clim = ClimateStore()
    cmat = np.array([clim.vec(la, lo) for la, lo in zip(lats, lons)], float)
    keep = np.array([
        (sp != "train") or is_train_clean(float(la), float(lo))
        for sp, la, lo in zip(splits, lats, lons)
    ], bool)
    X = np.column_stack([
        floor_m2, fp_m2, est_storeys, lot_m2, lot_cov,
        yrs, lats, lons, np.abs(lats), np.ones(n, float),
        is_det, is_ter, is_apt,
        cmat,
    ])
    return (
        X[keep],
        [s for s, k in zip(states, keep) if k],
        [s for s, k in zip(splits, keep) if k],
        beds[keep], baths[keep], gars[keep], bsms[keep],
        int((~keep).sum()),
    )


def parse_resplan_templates(limit=4000):
    role_map = {
        "LIVING": "Living", "LIVINGROOM": "Living", "LIVING_ROOM": "Living",
        "KITCHEN": "Kitchen", "DINING": "Dining",
        "BEDROOM": "Bedroom", "ROOM": "Bedroom",
        "BATH": "Bathroom", "BATHROOM": "Bathroom", "TOILET": "Bathroom",
        "HALL": "Hall", "CORRIDOR": "Hall", "ENTRY": "Hall", "FOYER": "Hall",
        "STORAGE": "Storage", "STOREROOM": "Storage", "CLOSET": "Storage",
        "UTILITY": "Utility", "LAUNDRY": "Utility",
        "OFFICE": "Office", "STUDY": "Office",
        "GARAGE": "GarageBay", "PARKING": "GarageBay",
    }
    templates = []
    open_plan_rows = []
    for sp, fn in [("train", "train.jsonl"), ("test", "test.jsonl")]:
        fp = DATA_IN / "resplan" / fn
        if not fp.exists():
            continue
        cnt = 0
        with open(fp, encoding="utf-8") as f:
            for ln in f:
                if sp == "train" and cnt >= limit:
                    break
                d = json.loads(ln)
                gt = d.get("gt") or {}
                walls = {w["id"]: w for w in gt.get("walls", [])}
                rooms_raw = gt.get("rooms", [])
                if len(rooms_raw) < 3 or len(rooms_raw) > 14:
                    continue
                room_boxes = []
                xs_all, ys_all = [], []
                ext_doors = []
                for w in walls.values():
                    if w.get("type") == "exterior":
                        for op in w.get("openings", []):
                            if op.get("type") == "door":
                                s, e = w["start"], w["end"]
                                t = float(op.get("position", 0.5))
                                if t > 1.0:
                                    l = math.hypot(e[0] - s[0], e[1] - s[1])
                                    t = t / max(l, 1.0)
                                ext_doors.append((s[0] + (e[0] - s[0]) * t, s[1] + (e[1] - s[1]) * t))
                for rm in rooms_raw:
                    rk = role_map.get(str(rm.get("label", "")).upper())
                    if not rk:
                        continue
                    pts = []
                    for wid in rm.get("walls", []):
                        w = walls.get(wid)
                        if w:
                            pts.append(w["start"])
                            pts.append(w["end"])
                    if len(pts) < 4:
                        continue
                    xs = [p[0] for p in pts]
                    ys = [p[1] for p in pts]
                    x0, x1, y0, y1 = min(xs), max(xs), min(ys), max(ys)
                    if x1 - x0 < 15 or y1 - y0 < 15:
                        continue
                    room_boxes.append((rk, x0, y0, x1, y1))
                    xs_all.extend([x0, x1])
                    ys_all.extend([y0, y1])
                if len(room_boxes) < 3:
                    continue
                bx0, bx1, by0, by1 = min(xs_all), max(xs_all), min(ys_all), max(ys_all)
                bw, bh = max(bx1 - bx0, 1.0), max(by1 - by0, 1.0)
                front_side = 0
                if ext_doors:
                    dx, dy = ext_doors[0]
                    dists = [abs(dy - by0), abs(dy - by1), abs(dx - bx0), abs(dx - bx1)]
                    front_side = int(np.argmin(dists))
                norm_rooms = []
                for rk, x0, y0, x1, y1 in room_boxes:
                    u0, u1 = (x0 - bx0) / bw, (x1 - bx0) / bw
                    v0, v1 = (y0 - by0) / bh, (y1 - by0) / bh
                    if front_side == 1:
                        v0, v1 = 1.0 - v1, 1.0 - v0
                    elif front_side == 2:
                        u0, u1, v0, v1 = v0, v1, u0, u1
                    elif front_side == 3:
                        u0, u1, v0, v1 = v0, v1, 1.0 - u1, 1.0 - u0
                    norm_rooms.append((rk, round(u0, 3), round(v0, 3), round(u1, 3), round(v1, 3)))
                aspect = (bw / bh) if front_side in (0, 1) else (bh / bw)
                n_bed = sum(1 for r in norm_rooms if r[0] == "Bedroom")
                n_bath = sum(1 for r in norm_rooms if r[0] == "Bathroom")
                has_kit = any(r[0] == "Kitchen" for r in norm_rooms)
                has_liv = any(r[0] == "Living" for r in norm_rooms)
                if not (has_liv and n_bed >= 1):
                    continue
                is_open = int(not has_kit)
                open_plan_rows.append((sp, len(norm_rooms), aspect, n_bed, is_open))
                back_door = any(
                    (abs(dy - by1) < 0.08 * bh if front_side == 0 else
                     abs(dy - by0) < 0.08 * bh if front_side == 1 else
                     abs(dx - bx1) < 0.08 * bw if front_side == 2 else
                     abs(dx - bx0) < 0.08 * bw)
                    for dx, dy in ext_doors
                )
                templates.append({
                    "source": "resplan", "split": sp,
                    "aspect": round(float(aspect), 2),
                    "area_m2": round(float(max(35.0, len(norm_rooms) * 20.0)), 1),
                    "bedrooms": n_bed, "bathrooms": n_bath,
                    "has_garage": False, "open_plan": bool(is_open),
                    "back_door": bool(back_door),
                    "rooms": norm_rooms,
                })
                cnt += 1
    return templates, open_plan_rows


def parse_msd_templates(limit=4000):
    rt_map = {
        "Livingroom": "Living", "Kitchen": "Kitchen", "Dining": "Dining",
        "Bedroom": "Bedroom", "Bathroom": "Bathroom", "Corridor": "Hall",
        "Storeroom": "Storage",
    }
    templates = []
    for sp, fn in [("train", "train-00000-of-00001.parquet"), ("test", "test-00000-of-00001.parquet")]:
        fp = DATA_IN / "msd" / "geometries" / fn
        if not fp.exists():
            continue
        tb = pq.read_table(fp, columns=["apartment_id", "entity_type", "entity_subtype", "roomtype", "geom"])
        by_apt = {}
        for aid, et, es, rt, gw in zip(
            tb["apartment_id"].to_pylist(), tb["entity_type"].to_pylist(),
            tb["entity_subtype"].to_pylist(), tb["roomtype"].to_pylist(), tb["geom"].to_pylist(),
        ):
            if not aid or not gw:
                continue
            by_apt.setdefault(aid, []).append((et, es, rt, gw))
        cnt = 0
        for aid, items in by_apt.items():
            if sp == "train" and cnt >= limit:
                break
            rooms_raw = []
            doors = []
            balconies = []
            tot_area = 0.0
            for et, es, rt, gw in items:
                try:
                    g = wkt.loads(gw)
                except Exception:
                    continue
                if es == "ENTRANCE_DOOR":
                    doors.append((g.centroid.x, g.centroid.y))
                elif es in ("BALCONY", "TERRACE"):
                    balconies.append((g.centroid.x, g.centroid.y))
                elif et == "area" and rt in rt_map and g.area >= 1.5:
                    x0, y0, x1, y1 = g.bounds
                    rooms_raw.append((rt_map[rt], x0, y0, x1, y1, g.area))
                    tot_area += g.area
            if len(rooms_raw) < 3 or len(rooms_raw) > 12 or not (25.0 <= tot_area <= 350.0):
                continue
            bx0 = min(r[1] for r in rooms_raw)
            by0 = min(r[2] for r in rooms_raw)
            bx1 = max(r[3] for r in rooms_raw)
            by1 = max(r[4] for r in rooms_raw)
            bw, bh = max(bx1 - bx0, 1.0), max(by1 - by0, 1.0)
            front_side = 0
            if doors:
                dx, dy = doors[0]
                front_side = int(np.argmin([abs(dy - by0), abs(dy - by1), abs(dx - bx0), abs(dx - bx1)]))
            norm_rooms = []
            for rk, x0, y0, x1, y1, _ in rooms_raw:
                u0, u1 = (x0 - bx0) / bw, (x1 - bx0) / bw
                v0, v1 = (y0 - by0) / bh, (y1 - by0) / bh
                if front_side == 1:
                    v0, v1 = 1.0 - v1, 1.0 - v0
                elif front_side == 2:
                    u0, u1, v0, v1 = v0, v1, u0, u1
                elif front_side == 3:
                    u0, u1, v0, v1 = v0, v1, 1.0 - u1, 1.0 - u0
                norm_rooms.append((rk, round(u0, 3), round(v0, 3), round(u1, 3), round(v1, 3)))
            aspect = (bw / bh) if front_side in (0, 1) else (bh / bw)
            n_bed = sum(1 for r in norm_rooms if r[0] == "Bedroom")
            n_bath = sum(1 for r in norm_rooms if r[0] == "Bathroom")
            if n_bed < 1 or n_bath < 1:
                continue
            has_kit = any(r[0] == "Kitchen" for r in norm_rooms)
            templates.append({
                "source": "msd", "split": sp,
                "aspect": round(float(aspect), 2),
                "area_m2": round(float(tot_area), 1),
                "bedrooms": n_bed, "bathrooms": n_bath,
                "has_garage": False, "open_plan": not has_kit,
                "back_door": len(balconies) > 0,
                "rooms": norm_rooms,
            })
            cnt += 1
    return templates


def parse_cubicasa_templates():
    svg_dir = DATA_IN / "cubicasa_svgs"
    if not svg_dir.exists():
        return []
    svgs = sorted(svg_dir.glob("*.svg"))
    if not svgs:
        return []
    cls_map = {
        "LivingRoom": "Living", "Kitchen": "Kitchen", "Dining": "Dining",
        "Bedroom": "Bedroom", "Bath": "Bathroom", "Toilet": "Bathroom",
        "Entry": "Hall", "Hall": "Hall", "DraughtLobby": "Hall",
        "Storage": "Storage", "Closet": "Storage", "WalkIn": "Storage",
        "Utility": "Utility", "Laundry": "Utility",
        "Office": "Office", "Study": "Office",
        "Garage": "GarageBay", "CarPort": "GarageBay",
    }
    templates = []
    for idx, p in enumerate(svgs):
        try:
            root = ET.parse(p).getroot()
        except Exception:
            continue
        rooms_raw = []
        doors = []
        for g in root.iter():
            tag = g.tag.split("}")[-1]
            if tag != "g":
                continue
            cls = g.attrib.get("class", "")
            parts = cls.split()
            if len(parts) >= 2 and parts[0] == "Space":
                rk = cls_map.get(parts[1])
                if not rk:
                    continue
                for poly in g.iter():
                    if poly.tag.split("}")[-1] == "polygon" and "points" in poly.attrib:
                        pts = []
                        for tok in poly.attrib["points"].strip().split():
                            if "," in tok:
                                x, y = tok.split(",")[:2]
                                pts.append((float(x), float(y)))
                        if len(pts) >= 3:
                            xs = [q[0] for q in pts]
                            ys = [q[1] for q in pts]
                            rooms_raw.append((rk, min(xs), min(ys), max(xs), max(ys)))
                            break
            elif "Door" in cls:
                for poly in g.iter():
                    if poly.tag.split("}")[-1] == "polygon" and "points" in poly.attrib:
                        pts = [tuple(map(float, tok.split(",")[:2])) for tok in poly.attrib["points"].strip().split() if "," in tok]
                        if pts:
                            doors.append((sum(q[0] for q in pts) / len(pts), sum(q[1] for q in pts) / len(pts)))
                            break
        if len(rooms_raw) < 3 or len(rooms_raw) > 14:
            continue
        bx0 = min(r[1] for r in rooms_raw)
        by0 = min(r[2] for r in rooms_raw)
        bx1 = max(r[3] for r in rooms_raw)
        by1 = max(r[4] for r in rooms_raw)
        bw, bh = max(bx1 - bx0, 1.0), max(by1 - by0, 1.0)
        area_m2 = (bw * bh) / 10000.0
        if not (25.0 <= area_m2 <= 450.0):
            area_m2 = max(40.0, len(rooms_raw) * 18.0)
        ext_doors = [
            (dx, dy) for dx, dy in doors
            if min(abs(dx - bx0), abs(dx - bx1), abs(dy - by0), abs(dy - by1)) < 0.08 * min(bw, bh)
        ]
        front_side = 0
        if ext_doors:
            dx, dy = ext_doors[0]
            front_side = int(np.argmin([abs(dy - by0), abs(dy - by1), abs(dx - bx0), abs(dx - bx1)]))
        norm_rooms = []
        for rk, x0, y0, x1, y1 in rooms_raw:
            u0, u1 = (x0 - bx0) / bw, (x1 - bx0) / bw
            v0, v1 = (y0 - by0) / bh, (y1 - by0) / bh
            if front_side == 1:
                v0, v1 = 1.0 - v1, 1.0 - v0
            elif front_side == 2:
                u0, u1, v0, v1 = v0, v1, u0, u1
            elif front_side == 3:
                u0, u1, v0, v1 = v0, v1, 1.0 - u1, 1.0 - u0
            norm_rooms.append((rk, round(u0, 3), round(v0, 3), round(u1, 3), round(v1, 3)))
        aspect = (bw / bh) if front_side in (0, 1) else (bh / bw)
        n_bed = sum(1 for r in norm_rooms if r[0] == "Bedroom")
        n_bath = sum(1 for r in norm_rooms if r[0] == "Bathroom")
        has_gar = any(r[0] == "GarageBay" for r in norm_rooms)
        back_door = len(ext_doors) >= 2
        if n_bed < 1:
            continue
        sp = "test" if idx % 5 == 0 else "train"
        templates.append({
            "source": "cubicasa", "split": sp,
            "aspect": round(float(aspect), 2),
            "area_m2": round(float(area_m2), 1),
            "bedrooms": n_bed, "bathrooms": n_bath,
            "has_garage": has_gar,
            "open_plan": not any(r[0] == "Kitchen" for r in norm_rooms),
            "back_door": back_door,
            "rooms": norm_rooms,
        })
    return templates


def select_prototypes(templates):
    tr = [t for t in templates if t["split"] == "train" and 0.45 <= t["aspect"] <= 2.4]
    te = [t for t in templates if t["split"] == "test" and 0.45 <= t["aspect"] <= 2.4]
    buckets = {}
    for t in tr:
        n_rooms = len(t["rooms"])
        if not (3 <= n_rooms <= 11):
            continue
        cov = sum(max(0.0, r[3] - r[1]) * max(0.0, r[4] - r[2]) for r in t["rooms"])
        if not (0.55 <= cov <= 1.25):
            continue
        ab = 0 if t["aspect"] < 0.8 else (1 if t["aspect"] < 1.25 else 2)
        bb = min(t["bedrooms"], 4)
        gb = int(t["has_garage"])
        sb = 0 if t["source"] == "msd" else 1
        key = (sb, gb, bb, ab)
        buckets.setdefault(key, []).append((abs(cov - 0.92), t))
    picked = []
    for key, lst in sorted(buckets.items()):
        lst.sort(key=lambda x: x[0])
        for _, t in lst[:4]:
            picked.append({
                "source": t["source"],
                "aspect": t["aspect"],
                "area_m2": t["area_m2"],
                "bedrooms": t["bedrooms"],
                "bathrooms": t["bathrooms"],
                "has_garage": t["has_garage"],
                "open_plan": t["open_plan"],
                "back_door": t["back_door"],
                "rooms": t["rooms"],
            })
    if te and picked:
        bed_err = []
        room_err = []
        for t in te[:1000]:
            best = min(
                picked,
                key=lambda p: abs(math.log(max(p["aspect"], 0.2) / max(t["aspect"], 0.2))) * 2.0
                + abs(p["bedrooms"] - t["bedrooms"]) * 0.8
                + (2.0 if p["has_garage"] != t["has_garage"] else 0.0),
            )
            bed_err.append(abs(best["bedrooms"] - t["bedrooms"]))
            room_err.append(abs(len(best["rooms"]) - len(t["rooms"])))
        print(f"templates picked={len(picked)} (from train={len(tr)}, eval test={len(te)}): bed_MAE={np.mean(bed_err):.2f}, room_cnt_MAE={np.mean(room_err):.2f}", flush=True)
    return picked


def main():
    X, states, splits, beds, baths, gars, bsms, dropped = load_us_real_estate()
    tr_mask = np.array([s == "train" for s in splits])
    te_mask = np.array([s == "test" for s in splits])
    clim_nan = float(np.isnan(X[:, -len(CLIMATE_FEATS):]).mean())
    print(f"US real estate loaded: total={len(X)} (dropped_holdout={dropped}) train={tr_mask.sum()} (15 states) test={te_mask.sum()} (5 unseen states) clim_nan={clim_nan:.4%}", flush=True)
    models = {}
    metrics = {
        "source": "US Real Estate 20 states + NASA POWER Climatology",
        "dropped_holdout_rows": dropped,
        "train_n": int(tr_mask.sum()),
        "test_n": int(te_mask.sum()),
        "climate_nan_rate": clim_nan,
        "targets": {},
    }

    for name, y, kind, use_clim in [
        ("bedrooms", beds, "reg", False),
        ("bathrooms", baths, "reg", True),
        ("has_basement", bsms, "clf", True),
        ("has_garage", gars, "clf", True),
    ]:
        ok = np.isfinite(y)
        tr = tr_mask & ok
        te = te_mask & ok
        fcols = list(range(len(PRIORS_FEATS))) if use_clim else list(range(13))
        fnames = [PRIORS_FEATS[i] for i in fcols]
        Xtr0 = X[tr][:, fcols]
        ytr0 = y[tr]
        if use_clim:
            Xd = Xtr0.copy()
            Xd[:, -len(CLIMATE_FEATS):] = np.nan
            Xtr = np.vstack([Xtr0, Xd])
            ytr = np.concatenate([ytr0, ytr0])
            sw = np.concatenate([np.ones(len(Xtr0), float), np.full(len(Xd), 0.25, float)])
        else:
            Xtr, ytr, sw = Xtr0, ytr0, None
        Xte = X[te][:, fcols]
        Xte_no_c = Xte.copy()
        if use_clim:
            Xte_no_c[:, -len(CLIMATE_FEATS):] = np.nan
        if kind == "reg":
            m = HistGradientBoostingRegressor(max_iter=200, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=2.5, random_state=0).fit(Xtr, ytr, sample_weight=sw)
            p = m.predict(Xte)
            p0 = m.predict(Xte_no_c)
            med = float(np.median(ytr0))
            mae = float(np.mean(np.abs(p - y[te])))
            mae0 = float(np.mean(np.abs(p0 - y[te])))
            bmae = float(np.mean(np.abs(med - y[te])))
            print(f"  {name:14s} (unseen 5-state test n={te.sum()}): MAE={mae:.4f} (no_clim={mae0:.4f}) vs median={bmae:.4f}", flush=True)
            metrics["targets"][name] = {"test_n": int(te.sum()), "mae": round(mae, 4), "mae_no_climate": round(mae0, 4), "baseline_mae": round(bmae, 4)}
            models[name] = export_gbdt(m, fnames)
        else:
            m = HistGradientBoostingClassifier(max_iter=200, learning_rate=0.05, max_leaf_nodes=31, l2_regularization=2.5, random_state=0).fit(Xtr, ytr.astype(int), sample_weight=sw)
            p = m.predict(Xte)
            p0 = m.predict(Xte_no_c)
            maj = Counter(ytr0.astype(int)).most_common(1)[0][0]
            acc = float(np.mean(p == y[te]))
            acc0 = float(np.mean(p0 == y[te]))
            bacc = float(np.mean(y[te] == maj))
            print(f"  {name:14s} (unseen 5-state test n={te.sum()}): acc={acc:.2%} (no_clim={acc0:.2%}) vs maj-{maj}={bacc:.2%}", flush=True)
            metrics["targets"][name] = {"test_n": int(te.sum()), "acc": round(acc, 4), "acc_no_climate": round(acc0, 4), "baseline_acc": round(bacc, 4)}
            models[name] = export_gbdt(m, fnames, m.classes_)

    METRICS_OUT.parent.mkdir(parents=True, exist_ok=True)
    METRICS_OUT.write_text(json.dumps(metrics, indent=2), encoding="utf-8")

    rp_t, _ = parse_resplan_templates(limit=6000)
    msd_t = parse_msd_templates(limit=6000)
    cc_t = parse_cubicasa_templates()
    all_t = rp_t + msd_t + cc_t
    print(f"floorplan corpus: resplan={len(rp_t)} msd={len(msd_t)} cubicasa={len(cc_t)} total={len(all_t)}", flush=True)
    back_rate_house = float(np.mean([t["back_door"] for t in (cc_t or all_t)]))
    open_rate = float(np.mean([t["open_plan"] for t in all_t]))
    print(f"empirical stats: back_door_rate={back_rate_house:.1%}, open_plan_rate={open_rate:.1%}", flush=True)

    picked = select_prototypes(all_t)
    (OUT_DIR / "interior_priors.json").write_text(json.dumps({
        "models": models,
        "stats": {"back_door_rate": round(back_rate_house, 3), "open_plan_rate": round(open_rate, 3)},
    }, separators=(",", ":")))
    (OUT_DIR / "interior_templates.json").write_text(json.dumps({"templates": picked}, separators=(",", ":")))
    print(f"exported interior_priors.json ({(OUT_DIR / 'interior_priors.json').stat().st_size // 1024} KB) and interior_templates.json ({(OUT_DIR / 'interior_templates.json').stat().st_size // 1024} KB)", flush=True)


if __name__ == "__main__":
    main()
