import argparse
import importlib.util
import json
import math
import os
import pickle
import shutil
import subprocess
import sys
import tempfile
import time
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import cv2
import numpy as np
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union
from shapely.strtree import STRtree

ROOT = Path(__file__).resolve().parents[1]
DATA = Path(os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA") or r"D:\hidden_neighborhood_data")
EVAL_WORK = ROOT / "target" / "eval"
PACKS = EVAL_WORK / "packs"
OUT_DIR = EVAL_WORK / "out"
HISTORY = EVAL_WORK / "history.jsonl"
WORK = ROOT / "target" / "eval_runner"
RUNNER = ROOT / "target" / "release" / "eval_runner.exe"
MAPGEN = ROOT / "target" / "release" / "mapgen.exe"
R_EARTH = 6371008.8

sys.path.insert(0, str(ROOT / "tools"))
from pick_test_places import TEST_PLACES

FORBIDDEN = [(lat, lon, name) for name, _, lat, lon, _ in TEST_PLACES] + [
    (37.27897, -121.97914, "user_campbell_600"),
    (37.28706, -121.94488, "user_campbell_200"),
    (37.67192, -121.75556, "user_livermore_400"),
]

PROP_EVAL = ("lexington_us", "zeist_nl", "winterthur_ch", "paderborn_de", "balma_fr")
YARD_EVAL = ("cc_chatham", "fx_forthunt", "ct_hamden", "kc_sammamish")
LOTS_EVAL = ("be_mechelen", "us_austin", "us_nyc_rego")

ROOF_4 = {"flat": "flat", "shed": "shed", "gable": "gable", "hip": "hip"}
SURF_MAP = {"Asphalt": "asphalt", "Concrete": "concrete", "Gravel": "gravel", "Shell": "gravel", "Brickpaver": "paving_stones", "Cobblestone": "paving_stones", "Dirt": "dirt"}
COVER_CODE = {13: 4, 15: 4, 14: 4, 10: 5, 18: 3, 19: 3, 20: 2, 21: 2, 22: 2, 23: 2, 24: 2, 25: 2, 100: 1, 101: 6}
TRUTH_CODE = {"building": 1, "pavement": 2, "road": 2, "bridge": 2, "sidewalk": 3, "driveway": 4, "parking": 5, "swimming_pool": 6}
DC_CODE = {"Road": 2, "Intersection": 2, "Alley": 2, "Paved Drive": 4, "Parking Lot": 5, "Sidewalk": 3, "Stairs": 3}


def load_mod(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def haversine_km(lat1, lon1, lat2, lon2):
    p1, p2 = math.radians(lat1), math.radians(lat2)
    dp, dl = math.radians(lat2 - lat1), math.radians(lon2 - lon1)
    a = math.sin(dp / 2) ** 2 + math.cos(p1) * math.cos(p2) * math.sin(dl / 2) ** 2
    return 2 * 6371.0 * math.asin(math.sqrt(min(1.0, a)))


def assert_holdout_safe(label, lat, lon):
    for flat, flon, fname in FORBIDDEN:
        d = haversine_km(lat, lon, flat, flon)
        if d < 10.0:
            raise RuntimeError(f"HOLDOUT VIOLATION: {label} ({lat},{lon}) is {d:.2f} km from {fname}")


def build_runner(force=False):
    src = ROOT / "crates" / "area_describer"
    runner_rs = ROOT / "tools" / "eval_runner.rs"
    if not force and RUNNER.exists():
        rt = RUNNER.stat().st_mtime
        newest = max([runner_rs.stat().st_mtime] + [f.stat().st_mtime for sub in ("src", "models") for f in (src / sub).rglob("*") if f.is_file()])
        if rt > newest:
            return
    for sub in ("src", "models"):
        shutil.rmtree(WORK / sub, ignore_errors=True)
        shutil.copytree(src / sub, WORK / sub)
    (WORK / "src" / "main.rs").write_text("fn main() {\n    eval_runner::eval_runner::main();\n}\n", encoding="utf-8")
    shutil.copy(runner_rs, WORK / "src" / "eval_runner.rs")
    lib = WORK / "src" / "lib.rs"
    lib.write_text("pub mod eval_runner;\n" + lib.read_text(encoding="utf-8"), encoding="utf-8")
    toml = (src / "Cargo.toml").read_text(encoding="utf-8")
    toml = toml.replace('name = "area_describer"', 'name = "eval_runner"').replace("version.workspace = true", 'version = "0.0.0"')
    toml = toml.replace("edition.workspace = true", 'edition = "2021"').replace("publish.workspace = true", "publish = false")
    toml = toml.replace('path = "../area"', f'path = "{(ROOT / "crates" / "area").as_posix()}"')
    (WORK / "Cargo.toml").write_text(toml + "\n[workspace]\n", encoding="utf-8")
    shutil.copy(ROOT / "Cargo.lock", WORK / "Cargo.lock")
    env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target"))
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=WORK, env=env, check=True)


def poly_of(pts):
    if len(pts) < 3:
        return None
    g = Polygon(pts).buffer(0)
    return None if g.is_empty else g


def to_area_xy(lat0, lon0, size, lon, lat):
    ky = R_EARTH * math.pi / 180.0
    kx = ky * math.cos(math.radians(lat0))
    return (lon - lon0) * kx + size / 2.0, (lat - lat0) * ky + size / 2.0


def area_to_place(p, size):
    ky = R_EARTH * math.pi / 180.0
    kx = ky * math.cos(math.radians(p.lat))
    def f(xy):
        a = np.asarray(xy, float).reshape(-1, 2)
        lon = p.lon + (a[:, 0] - size / 2.0) / kx
        lat = p.lat + (a[:, 1] - size / 2.0) / ky
        x, y = p.to_local(lon, lat)
        return np.stack([x, y], 1)
    return f


def pack_property(p, size=600.0):
    d = PACKS / "prop" / p.id
    d.mkdir(parents=True, exist_ok=True)
    done = d / "ready_v1.flag"
    if done.exists():
        return d
    half = size / 2.0
    x0, y0, x1, y1 = 1000.0 - half, 1000.0 - half, 1000.0 + half, 1000.0 + half
    res = 0.2
    c0, c1 = int(round(x0 / res)), int(round(x1 / res))
    r0, r1 = int(round((2000.0 - y1) / res)), int(round((2000.0 - y0) / res))
    ph = np.array(np.load(p.dir / "photo.npy", mmap_mode="r")[r0:r1, c0:c1])
    has_nir = (p.dir / "nir.npy").exists()
    if has_nir:
        nir = np.array(np.load(p.dir / "nir.npy", mmap_mode="r")[r0:r1, c0:c1])
        sharp = np.concatenate([ph, nir[..., None]], 2)
    else:
        sharp = ph
    sharp.astype(np.uint8).tofile(d / "sharp.bin")
    cw = int(round(size / 0.6))
    coarse = cv2.resize(sharp, (cw, cw), interpolation=cv2.INTER_AREA)
    coarse.astype(np.uint8).tofile(d / "coarse.bin")
    ov = pickle.load(open(p.dir / "overture.pkl", "rb"))["buildings"]
    ov_out = []
    roi = box(x0 - 20, y0 - 20, x1 + 20, y1 + 20)
    for g, props in ov:
        if g is None or g.is_empty or not g.intersects(roi):
            continue
        poly = max(getattr(g, "geoms", [g]), key=lambda q: q.area) if g.geom_type != "Polygon" else g
        if poly.geom_type != "Polygon":
            continue
        ring = [list(p.ll(x, y)) for x, y in list(poly.exterior.coords)[:-1]]
        if len(ring) < 3:
            continue
        ov_out.append({
            "ring": ring,
            "class": props.get("class") or "",
            "subtype": props.get("subtype") or "",
            "source": props.get("dataset") or "overture",
            "floors": props.get("num_floors"),
            "height_m": props.get("height"),
            "roof_shape": props.get("roof_shape") or "",
            "roof_height_m": props.get("roof_height"),
            "roof_material": "",
            "facade_material": "",
            "height_source": "",
        })
    (d / "overture.json").write_text(json.dumps(ov_out), encoding="utf-8")
    pad = 12.0
    xy = np.load(p.dir / "cloud_xy.npy", mmap_mode="r")
    ch = np.load(p.dir / "cloud_h.npy", mmap_mode="r")
    cc = np.load(p.dir / "cloud_c.npy", mmap_mode="r")
    cr = np.load(p.dir / "cloud_r.npy", mmap_mode="r")
    off = np.load(p.dir / "cloud_off.npy")
    dtm = np.load(p.dir / "dtm.npy", mmap_mode="r")
    nc = 200
    cell = 10.0
    cc0, cc1 = max(0, int((x0 - pad) // cell)), min(nc - 1, int((x1 + pad) // cell))
    cr0, cr1 = max(0, int((y0 - pad) // cell)), min(nc - 1, int((y1 + pad) // cell))
    idxs = [np.arange(off[r * nc + cc0], off[r * nc + cc1 + 1]) for r in range(cr0, cr1 + 1)]
    idx = np.concatenate(idxs) if idxs else np.zeros(0, np.int64)
    cxy = np.asarray(xy[idx])
    keep = (cxy[:, 0] >= x0 - pad) & (cxy[:, 0] <= x1 + pad) & (cxy[:, 1] >= y0 - pad) & (cxy[:, 1] <= y1 + pad)
    idx = idx[keep]
    cxy = cxy[keep]
    px_c = np.clip((cxy[:, 0] / res).astype(np.int32), 0, 9999)
    px_r = np.clip(((2000.0 - cxy[:, 1]) / res).astype(np.int32), 0, 9999)
    base_z = np.nan_to_num(dtm[px_r, px_c].astype(np.float32), nan=0.0)
    z = base_z + np.asarray(ch[idx], np.float32) / 100.0
    cls = np.asarray(cc[idx], np.uint8)
    rr = np.asarray(cr[idx], np.uint8)
    rec = np.zeros(len(idx), dtype=[("x", "<f4"), ("y", "<f4"), ("z", "<f4"), ("c", "u1"), ("ret", "u1"), ("nret", "u1"), ("pad", "u1")])
    rec["x"] = cxy[:, 0] - x0
    rec["y"] = cxy[:, 1] - y0
    rec["z"] = z
    rec["c"] = cls
    rec["ret"] = rr & 15
    rec["nret"] = rr >> 4
    rec.tofile(d / "cloud.bin")
    meta_info = {"w_sharp": sharp.shape[1], "h_sharp": sharp.shape[0], "w_coarse": cw, "h_coarse": cw, "has_nir": has_nir, "cloud_n": len(idx)}
    (d / "info.json").write_text(json.dumps(meta_info), encoding="utf-8")
    done.write_text("ok", encoding="utf-8")
    return d


def pack_yard(s, size=600.0):
    d = PACKS / "yard" / s.id
    d.mkdir(parents=True, exist_ok=True)
    done = d / "ready_v3.flag"
    if done.exists():
        return d
    full = 1000.0
    m0 = (full - size) / 2.0
    ph = np.load(s.dir / "photo.npy", mmap_mode="r")
    pmpp = full / ph.shape[0]
    p0, p1 = int(round(m0 / pmpp)), int(round((full - m0) / pmpp))
    ph_c = np.array(ph[p0:p1, p0:p1])
    has_nir_s = bool(ph_c.shape[2] >= 4 and ph_c[..., 3].any())
    (ph_c[..., :4] if has_nir_s else ph_c[..., :3]).astype(np.uint8).tofile(d / "sharp.bin")
    np_im = np.load(s.dir / "naip.npy", mmap_mode="r")
    nmpp = full / np_im.shape[0]
    n0, n1 = int(round(m0 / nmpp)), int(round((full - m0) / nmpp))
    np_c = np.array(np_im[n0:n1, n0:n1])
    has_nir_c = bool(np_c.shape[2] >= 4 and np_c[..., 3].any())
    (np_c[..., :4] if has_nir_c else np_c[..., :3]).astype(np.uint8).tofile(d / "coarse.bin")
    hag = np.load(s.dir / "hag.npy", mmap_mode="r")
    hmpp = full / hag.shape[0]
    h0 = max(0, int(round((m0 - 10.0) / hmpp)))
    h1 = min(hag.shape[0], int(round((full - m0 + 10.0) / hmpp)))
    hag_c = np.nan_to_num(np.array(hag[h0:h1, h0:h1], np.float32), nan=0.0)
    hag_c.astype("<f4").tofile(d / "hag.bin")
    info = {
        "w_sharp": ph_c.shape[1], "h_sharp": ph_c.shape[0], "nir_sharp": has_nir_s,
        "w_coarse": np_c.shape[1], "h_coarse": np_c.shape[0], "nir_coarse": has_nir_c,
        "w_hag": hag_c.shape[1], "h_hag": hag_c.shape[0],
    }
    (d / "info.json").write_text(json.dumps(info), encoding="utf-8")
    done.write_text("ok", encoding="utf-8")
    return d


def pack_lots(a, size=600.0):
    d = PACKS / "lots" / a.id
    d.mkdir(parents=True, exist_ok=True)
    done = d / "ready_v1.flag"
    if done.exists():
        return d
    im = np.load(a.dir / "rgbn.npy", mmap_mode="r")
    mpp = a.size / im.shape[0]
    half = size / 2.0
    c0, c1 = int(round((a.size / 2.0 - half) / mpp)), int(round((a.size / 2.0 + half) / mpp))
    crop = np.array(im[c0:c1, c0:c1])
    has_nir = bool(crop.shape[2] >= 4 and crop[..., 3].any())
    (crop[..., :4] if has_nir else crop[..., :3]).astype(np.uint8).tofile(d / "photo.bin")
    info = {"w": crop.shape[1], "h": crop.shape[0], "has_nir": has_nir, "has_hag": False}
    if (a.dir / "hag.npy").exists():
        hag = np.load(a.dir / "hag.npy", mmap_mode="r")
        hmpp = a.size / hag.shape[0]
        hc0 = max(0, int(round((a.size / 2.0 - half - 10.0) / hmpp)))
        hc1 = min(hag.shape[0], int(round((a.size / 2.0 + half + 10.0) / hmpp)))
        hc = np.nan_to_num(np.array(hag[hc0:hc1, hc0:hc1], np.float32), nan=0.0)
        hc.astype("<f4").tofile(d / "hag.bin")
        info["has_hag"] = True
        info["w_hag"] = hc.shape[1]
        info["h_hag"] = hc.shape[0]
    (d / "info.json").write_text(json.dumps(info), encoding="utf-8")
    done.write_text("ok", encoding="utf-8")
    return d


def run_job(job_id, meta, out_json):
    jp = out_json.with_suffix(".job.json")
    jp.write_text(json.dumps(meta), encoding="utf-8")
    t0 = time.time()
    r = subprocess.run([str(RUNNER), str(jp), str(out_json)], capture_output=True, text=True)
    if r.returncode != 0:
        raise RuntimeError(f"{job_id} failed: {r.stderr[-600:]}")
    return job_id, time.time() - t0


def best_match(g, cands, tree, thr=0.5):
    best, ba = None, 0.0
    for j in tree.query(g):
        a = cands[j].intersection(g).area
        if a > ba:
            best, ba = j, a
    return best if best is not None and ba >= thr * min(g.area, cands[best].area) else None


def macro_f1(y_true, y_pred, labels=None):
    if not y_true:
        return None
    labs = sorted(set(y_true)) if labels is None else labels
    f1s = []
    for c in labs:
        tp = sum(1 for t, p in zip(y_true, y_pred) if t == c and p == c)
        fp = sum(1 for t, p in zip(y_true, y_pred) if t != c and p == c)
        fn = sum(1 for t, p in zip(y_true, y_pred) if t == c and p != c)
        if tp + fn == 0:
            continue
        f1s.append(2 * tp / max(1, 2 * tp + fp + fn))
    return float(np.mean(f1s)) if f1s else None


def area_buildings(a):
    return [b for p in a["properties"] for b in p["buildings"]] + list(a["buildings"])


def score_property_site(p, area_json, size=600.0):
    a = json.load(open(area_json, encoding="utf-8"))
    tr = pickle.load(open(p.dir / "truth.pkl", "rb"))
    T = area_to_place(p, size)
    roi = box(1000.0 - size / 2.0 + 30.0, 1000.0 - size / 2.0 + 30.0, 1000.0 + size / 2.0 - 30.0, 1000.0 + size / 2.0 - 30.0)
    blds_raw = area_buildings(a)
    mb = []
    for b in blds_raw:
        g = poly_of(T(b["footprint"]))
        if g is not None:
            mb.append((g, b))
    mgg = [g for g, _ in mb]
    mt = STRtree(mgg) if mgg else None
    reg = [(g.buffer(0), attrs) for g, attrs in tr["buildings"] if g is not None and not g.is_empty and g.area >= 20.0 and roi.contains(g.representative_point())]
    out = {"site": p.id, "n_truth_blds": len(reg), "n_pred_blds": sum(1 for g in mgg if roi.contains(g.representative_point()))}
    matched_t = 0
    matched_p = set()
    eaves_err, ridge_err, ridge_bias, st_err, st_ex = [], [], [], [], []
    roof_t, roof_p, roof_fs = [], [], []
    rm_t, rm_p, sty_t, sty_p = [], [], [], []
    incons_flat = incons_slope = 0
    faces_n = 0
    for _, b in mb:
        e, r, sh = b.get("eaves_m"), b.get("ridge_m"), (b.get("roof") or {}).get("shape")
        if b.get("roof_faces"):
            faces_n += 1
        if e is not None and r is not None:
            if sh == "flat" and abs(r - e) > 0.05:
                incons_flat += 1
            if sh not in (None, "flat") and r < e - 0.05:
                incons_slope += 1
    out["incons_flat"] = incons_flat
    out["incons_slope"] = incons_slope
    out["roof_faces"] = faces_n
    for g, attrs in reg:
        j = best_match(g, mgg, mt) if mt is not None else None
        if j is None:
            continue
        matched_t += 1
        matched_p.add(j)
        b = mb[j][1]
        r_true = attrs.get("roof")
        if r_true in ("flat", "shed", "gable", "hip", "half_hip", "mansard", "pyramid", "complex", "sloped"):
            mr = (b.get("roof") or {}).get("shape") or "unknown"
            roof_fs.append(int((mr == "flat") == (r_true == "flat")))
            if r_true != "sloped":
                roof_t.append(ROOF_4.get(r_true, "other"))
                roof_p.append(ROOF_4.get(mr, "other"))
        if attrs.get("floors") is not None and b.get("storeys") is not None:
            try:
                ft = float(attrs["floors"])
                if 1.0 <= ft <= 15.0:
                    fp_ = float(b["storeys"])
                    st_err.append(abs(fp_ - ft))
                    st_ex.append(int(round(fp_) == round(ft)))
            except (TypeError, ValueError):
                pass
        if attrs.get("height") is not None:
            ht = float(attrs["height"])
            me, mr_ = b.get("eaves_m"), b.get("ridge_m")
            if p.id == "balma_fr" and me is not None:
                eaves_err.append(abs(me - ht))
            elif p.id in ("winterthur_ch", "paderborn_de", "zeist_nl") and me is not None and mr_ is not None:
                f70 = 0.7 if p.id == "zeist_nl" else 1.0
                pred_h = me + f70 * (mr_ - me)
                ridge_err.append(abs(pred_h - ht))
                ridge_bias.append(pred_h - ht)
        if attrs.get("roof_material"):
            raw_rm = str(attrs["roof_material"]).strip().lower()
            fd = next((c for c in raw_rm if c.isdigit() and c != "0"), None)
            rt_ = {"1": "clay_tile", "2": "slate", "3": "metal", "4": "bitumen"}.get(fd)
            if rt_ is None:
                rt_ = {"tuile": "clay_tile", "ardoise": "slate", "zinc": "metal", "beton": "bitumen", "clay_tile": "clay_tile", "slate": "slate", "metal": "metal", "bitumen": "bitumen", "shingle": "shingle"}.get(raw_rm)
            if rt_:
                rm_t.append(rt_)
                rm_p.append((b.get("roof") or {}).get("material") or "none")
        if attrs.get("style"):
            st_l = str(attrs["style"]).lower()
            sm = next((v for k, v in [("raised ranch", "raised_ranch"), ("split", "split_level"), ("multi level", "split_level"), ("ranch", "ranch"), ("cape", "cape"), ("colonial", "colonial"), ("col.", "colonial"), ("contemp", "contemporary"), ("contp", "contemporary"), ("townh", "townhouse"), ("bungalow", "bungalow"), ("conventional", "conventional"), ("conv.", "conventional")] if k in st_l), None)
            if sm:
                sty_t.append(sm)
                sty_p.append(b.get("style") or "none")
    out["fp_recall"] = matched_t / max(1, len(reg))
    out["fp_prec"] = len(matched_p) / max(1, out["n_pred_blds"])
    if eaves_err:
        out["eaves_mae"] = float(np.mean(eaves_err))
    if ridge_err:
        out["ridge_mae"] = float(np.mean(ridge_err))
        out["ridge_bias"] = float(np.mean(ridge_bias))
    if st_err:
        out["storeys_mae"] = float(np.mean(st_err))
        out["storeys_ex"] = float(np.mean(st_ex))
    if roof_fs:
        out["roof_fs"] = float(np.mean(roof_fs))
    if roof_t:
        out["roof_acc"] = float(np.mean([t == pr for t, pr in zip(roof_t, roof_p)]))
        out["roof_f1"] = macro_f1(roof_t, roof_p)
    if rm_t:
        out["rm_acc"] = float(np.mean([t == pr for t, pr in zip(rm_t, rm_p)]))
        out["rm_f1"] = macro_f1(rm_t, rm_p)
        out["rm_other"] = float(np.mean([pr == "other" for pr in rm_p]))
    if sty_t:
        out["style_acc"] = float(np.mean([t == pr for t, pr in zip(sty_t, sty_p)]))
        out["style_f1"] = macro_f1(sty_t, sty_p)
    lots_t = [g.buffer(0) for g, _ in tr.get("lots", []) if g is not None and not g.is_empty and 30.0 <= g.area <= 15000.0 and roi.contains(g.representative_point())]
    lots_p = [poly_of(T(pr["lot"]["boundary"])) for pr in a["properties"]]
    lots_p = [g for g in lots_p if g is not None and 30.0 <= g.area <= 15000.0 and roi.contains(g.representative_point())]
    if lots_t and lots_p:
        lt = STRtree(lots_p)
        used = set()
        ious = []
        for g in lots_t:
            best_j, best_iou = None, 0.0
            for j in lt.query(g):
                if j in used:
                    continue
                inter = g.intersection(lots_p[j]).area
                iou = inter / max(1e-6, g.area + lots_p[j].area - inter)
                if iou > best_iou:
                    best_j, best_iou = j, iou
            if best_j is not None and best_iou >= 0.5:
                used.add(best_j)
                ious.append(best_iou)
        tp = len(ious)
        pq = (sum(ious) / (tp + 0.5 * (len(lots_t) - tp) + 0.5 * (len(lots_p) - tp))) if (lots_t or lots_p) else 0.0
        out["lot_pq"] = float(pq)
    if (p.dir / "tg_surf.npy").exists() and p.id != "paderborn_de":
        res = 0.2
        x0, y0 = 1000.0 - size / 2.0, 1000.0 - size / 2.0
        px_n = int(round(size / res))
        c0, r0 = int(round(x0 / res)), int(round((2000.0 - (y0 + size)) / res))
        tg = np.array(np.load(p.dir / "tg_surf.npy", mmap_mode="r")[r0:r0 + px_n, c0:c0 + px_n])
        pred_s = np.full((px_n, px_n), 255, np.uint8)
        def paint_local(arr, rings, val):
            for ring in rings:
                if len(ring) < 3:
                    continue
                q = np.asarray(ring, np.float32)
                pts = np.round(np.stack([q[:, 0] / res, (size - q[:, 1]) / res], 1)).astype(np.int32)
                cv2.fillPoly(arr, [pts], val)
        for g in a["ground"]:
            k = g["kind"]
            v = 1 if k in ("garden", "park", "field", "grass", "wood", "planting", "shrubs", "bare") else 0 if k in ("paved", "carriageway", "footway", "cycleway", "car_park", "parking_bay", "pitch", "playground") else 2 if k in ("water", "wetland") else None
            if v is not None:
                paint_local(pred_s, [g["outline"]], v)
        for pr in a["properties"]:
            paint_local(pred_s, [pr["lot"]["boundary"]], 1)
        for g in a["ground"]:
            if g["kind"] in ("paved", "carriageway", "footway", "cycleway", "car_park", "parking_bay"):
                paint_local(pred_s, [g["outline"]], 0)
            elif g["kind"] in ("water", "wetland"):
                paint_local(pred_s, [g["outline"]], 2)
        for s_road in a["streets"]:
            if s_road["kind"] in ("road", "service", "alley") and len(s_road["line"]) >= 2:
                q = np.asarray(s_road["line"], np.float32)
                pts = np.round(np.stack([q[:, 0] / res, (size - q[:, 1]) / res], 1)).astype(np.int32)
                w = float(s_road.get("width_m") or 6.0)
                cv2.polylines(pred_s, [pts], False, 0, max(1, int(round(w / res))))
        for pr in a["properties"]:
            for f in pr["yard"]["features"]:
                fk = f["kind"]
                v = 0 if fk in ("driveway", "patio", "deck", "parking", "walk") else 1 if fk in ("garden_bed", "raised_bed", "shrub") else 2 if fk in ("pool", "hot_tub") else None
                if v is not None:
                    paint_local(pred_s, [f["outline"]], v)
        for f in a.get("features", []):
            fk = f["kind"]
            v = 0 if fk in ("driveway", "patio", "deck", "parking", "walk") else 2 if fk in ("pool", "hot_tub") else None
            if v is not None:
                paint_local(pred_s, [f["outline"]], v)
        bm = np.zeros((px_n, px_n), np.uint8)
        paint_local(bm, [b["footprint"] for b in blds_raw], 1)
        pred_s[bm > 0] = 255
        lot_m = np.zeros((px_n, px_n), np.uint8)
        for g, _ in tr.get("lots", []):
            if g is not None and not g.is_empty and g.area < 5000 and g.intersects(roi):
                for poly in getattr(g, "geoms", [g]):
                    if poly.geom_type == "Polygon":
                        xy = np.asarray(poly.exterior.coords, np.float32)
                        pts = np.round(np.stack([(xy[:, 0] - x0) / res, (y0 + size - xy[:, 1]) / res], 1)).astype(np.int32)
                        cv2.fillPoly(lot_m, [pts], 1)
        pad_px = int(round(30.0 / res))
        roi_m = np.zeros((px_n, px_n), bool)
        roi_m[pad_px:px_n - pad_px, pad_px:px_n - pad_px] = True
        k = roi_m & (lot_m > 0) & (tg != 255) & (tg != 3) & (bm == 0)
        if k.sum() > 100:
            out["surf_acc"] = float((pred_s[k] == tg[k]).mean())
            a0, b0 = (tg == 0) & k, (pred_s == 0) & k
            out["surf_paved_iou"] = float((a0 & b0).sum() / max(1, (a0 | b0).sum()))
            a1, b1 = (tg == 1) & k, (pred_s == 1) & k
            out["surf_green_iou"] = float((a1 & b1).sum() / max(1, (a1 | b1).sum()))
    trees = [t for pr in a["properties"] for t in pr["yard"]["trees"]] + list(a["trees"])
    if trees:
        road_geoms = [LineString(s["line"]).buffer(float(s.get("width_m") or 6.0) * 0.4) for s in a["streets"] if s["kind"] in ("road", "service") and len(s["line"]) >= 2]
        bld_geoms = [poly_of(b["footprint"]) for b in blds_raw]
        bld_geoms = [g for g in bld_geoms if g is not None]
        rtree = STRtree(road_geoms) if road_geoms else None
        btree = STRtree(bld_geoms) if bld_geoms else None
        bad = 0
        for t in trees:
            pt = Point(t["position"])
            in_b = btree is not None and any(bld_geoms[j].contains(pt) for j in btree.query(pt))
            in_r = rtree is not None and any(road_geoms[j].contains(pt) for j in rtree.query(pt))
            bad += int(in_b or in_r)
        out["trees_n"] = len(trees)
        out["trees_bad"] = bad / len(trees)
    if (p.dir / "reg_yard.pkl").exists() and p.id in ("zeist_nl", "winterthur_ch"):
        reg_y = pickle.load(open(p.dir / "reg_yard.pkl", "rb"))
        if p.id == "zeist_nl":
            tlines = [g for g, at in reg_y if (at["src"] == "bgt:scheiding_lijn" and at["kind"] in ("hek", "muur")) or at["src"] == "bgt:vegetatieobject_lijn"]
        else:
            tlines = [g for g, at in reg_y if at["kind"] == "Mauer" and at["src"] in ("av:SOLI", "av:SOSF")]
        tlines = [g.intersection(roi) for g in tlines]
        tlines = [g for g in tlines if not g.is_empty and g.length > 0]
        tot_l = sum(g.length for g in tlines)
        if tot_l >= 50:
            plines = [LineString(T(bar["line"])) for pr in a["properties"] for bar in pr["yard"]["barriers"] if len(bar["line"]) >= 2]
            plines += [LineString(T(sd["line"])) for pr in a["properties"] for sd in pr["lot"]["sides"] if sd["barrier"] and len(sd["line"]) >= 2]
            plines += [LineString(T(bar["line"])) for bar in a["barriers"] if len(bar["line"]) >= 2]
            plines = [g for g in plines if g.intersects(roi)]
            if plines:
                ptree = STRtree(plines)
                cov = 0.0
                for g in tlines:
                    near = [plines[j].buffer(1.5) for j in ptree.query(g.buffer(1.5))]
                    if near:
                        cov += g.intersection(unary_union(near)).length
                out["barrier_rec"] = float(cov / tot_l)
            else:
                out["barrier_rec"] = 0.0
    gp = DATA / "lots" / "areas" / p.id / "g.npz"
    if gp.exists():
        st_m = score_streets_g(a, np.load(gp)["t"], 2000.0, size, offset=(1000.0 - size / 2.0, 1000.0 - size / 2.0))
        out.update(st_m)
    return out


def profile_g(t, big_size, x0, y0, nx, ny):
    n = t.shape[0]
    mpp = big_size / n
    step = 0.25
    k = 64
    ds = (np.arange(k) + 0.5) * step
    q = np.floor((x0 + nx * ds) / mpp).astype(int)
    r = np.floor((big_size - (y0 + ny * ds)) / mpp).astype(int)
    ok = (q >= 0) & (r >= 0) & (q < n) & (r < n)
    v = np.full(k, 255, np.uint16)
    v[ok] = t[r[ok], q[ok]]
    cw = v == 1
    starts = np.flatnonzero(cw)
    if len(starts) == 0 or starts[0] * step > 2.5:
        return None
    i = last = int(starts[0])
    while i < k and i - last <= 3:
        if cw[i]:
            last = i
        i += 1
    if last + 1 >= k or v[last + 1] in (0, 255):
        return None
    edge = (last + 1) * step
    near = v[last + 1:min(k, last + 1 + 32)]
    sw_pos = np.flatnonzero(near == 4)
    allowed = (near == 1) | (near == 2) | (near == 4) | (near == 8) | (near == 32)
    blk = np.flatnonzero(~allowed)
    walk = 0.0
    if len(sw_pos) and (len(blk) == 0 or sw_pos[0] < blk[0]):
        w0 = int(sw_pos[0])
        w = 0
        while w0 + w < len(near) and near[w0 + w] == 4:
            w += 1
        walk = w * step
    return edge, walk if walk >= 0.75 else 0.0


def score_streets_g(a, t, big_size, size, offset):
    ox, oy = offset
    roads = [s for s in a["streets"] if s["kind"] == "road" and len(s["line"]) >= 2]
    rgeoms = [LineString([(x + ox, y + oy) for x, y in s["line"]]) for s in roads]
    w_err, sw_t, sw_p = [], [], []
    for i, (s, ln) in enumerate(zip(roads, rgeoms)):
        if ln.length < 25.0:
            continue
        others = [rgeoms[j] for j in range(len(rgeoms)) if j != i and rgeoms[j].distance(ln) < 12.0]
        lt, rt = [], []
        n_st = max(2, int(ln.length // 4.0))
        for si in range(n_st):
            pos = (si + 0.5) * 4.0
            if pos >= ln.length:
                break
            q0, q1 = ln.interpolate(max(0.0, pos - 0.5)), ln.interpolate(min(ln.length, pos + 0.5))
            dx, dy = q1.x - q0.x, q1.y - q0.y
            ll = math.hypot(dx, dy)
            if ll < 0.1:
                continue
            ux, uy = dx / ll, dy / ll
            c = ln.interpolate(pos)
            if any(c.distance(o) < 9.0 for o in others):
                continue
            pl = profile_g(t, big_size, c.x, c.y, -uy, ux)
            pr = profile_g(t, big_size, c.x, c.y, uy, -ux)
            if pl is not None:
                lt.append(pl)
            if pr is not None:
                rt.append(pr)
        if len(lt) < 3 or len(rt) < 3:
            continue
        tw = float(np.median([q[0] for q in lt]) + np.median([q[0] for q in rt]))
        if s.get("width_m") is not None:
            w_err.append(abs(float(s["width_m"]) - tw))
        has_t = (sum(q[1] > 0 for q in lt) * 2 >= len(lt)) or (sum(q[1] > 0 for q in rt) * 2 >= len(rt))
        has_p = (s.get("sidewalk_m") or 0.0) > 0.0
        sw_t.append(int(has_t))
        sw_p.append(int(has_p))
    out = {}
    if w_err:
        out["st_w_mae"] = float(np.mean(w_err))
        out["st_n"] = len(w_err)
    if sw_t:
        out["sw_acc"] = float(np.mean([x == y for x, y in zip(sw_t, sw_p)]))
        out["sw_f1"] = macro_f1(sw_t, sw_p, [0, 1])
    return out


def score_yard_site(s, area_json, house_mod, size=600.0):
    from shapely.affinity import translate

    a = json.load(open(area_json, encoding="utf-8"))
    z = pickle.load(open(s.dir / "labels.pkl", "rb"))
    off = (1000.0 - size) / 2.0
    sh = lambda g: translate(g.buffer(0), xoff=-off, yoff=-off)
    roi = box(30.0, 30.0, size - 30.0, size - 30.0)
    truth_objs = defaultdict(list)
    if s.labels == "cape":
        for g, p in z.get("street", []):
            k = {"Driveway": "driveway", "Parking Lot": "parking", "Walking Path": "walk"}.get(p.get("SURFUSE"))
            if k and g is not None and not g.is_empty:
                truth_objs[k].append(sh(g))
        for g, _ in z.get("walk", []):
            if g is not None and not g.is_empty:
                truth_objs["walk"].append(sh(g))
        for g, p in z.get("poly", []):
            k = {"Patio": "patio", "Deck": "deck", "Pool (In Ground)": "pool", "Pool (Above Ground)": "pool"}.get(p.get("AMENTYPE"))
            if k and g is not None and not g.is_empty:
                truth_objs[k].append(sh(g))
        for g, _ in z.get("bld", []):
            if g is not None and not g.is_empty and 4.0 <= g.area < 45.0:
                truth_objs["outbuilding"].append(sh(g))
    elif s.labels == "fairfax":
        sub = {"Paved Driveway": "driveway", "Unpaved Driveway": "driveway", "Paved Shared Drive": "driveway", "Unpaved Shared Drive": "driveway", "Paved Parking Lot": "parking", "Unpaved Parking Lot": "parking", "Deck": "deck", "Patio": "patio", "Pool": "pool", "Apron": "patio", "Pathway": "walk"}
        for g, p in z.get("imp", []):
            k = sub.get(p.get("IMPERVIOUS_SUBTYPE")) or {"Sidewalk": "walk", "Community Pool": "pool"}.get(p.get("IMPERVIOUS_TYPE"))
            if k and g is not None and not g.is_empty:
                truth_objs[k].append(sh(g))
            elif p.get("IMPERVIOUS_TYPE") == "Building" and g is not None and not g.is_empty and 4.0 <= g.area < 45.0:
                truth_objs["outbuilding"].append(sh(g))
    elif s.labels == "ct":
        mp = {"driveway": "driveway", "parking": "parking", "sidewalk": "walk", "swimming_pool": "pool"}
        for g, p in z.get("cover", []):
            k = mp.get(p.get("CateTitle"))
            if k and g is not None and not g.is_empty:
                truth_objs[k].append(sh(g))
            elif p.get("CateTitle") == "building" and g is not None and not g.is_empty and 4.0 <= g.area < 45.0:
                truth_objs["outbuilding"].append(sh(g))
    elif s.labels == "king":
        mp = {"driveway": "driveway", "unpaved_driveway": "driveway", "parking": "parking", "sidewalk": "walk", "concrete_patio": "patio", "deck": "deck", "swimming_pool": "pool", "above_ground_swim": "pool"}
        for g, p in z.get("cover", []):
            k = mp.get(p.get("Category"))
            if k and g is not None and not g.is_empty:
                truth_objs[k].append(sh(g))
            elif p.get("Category") == "building" and g is not None and not g.is_empty and 4.0 <= g.area < 45.0:
                truth_objs["outbuilding"].append(sh(g))
    pred_objs = defaultdict(list)
    for pr in a["properties"]:
        for f in pr["yard"]["features"]:
            g = poly_of(f["outline"])
            if g is not None:
                pred_objs[f["kind"]].append((g, f))
    for f in a.get("features", []):
        g = poly_of(f["outline"])
        if g is not None:
            pred_objs[f["kind"]].append((g, f))
    for g in a["ground"]:
        if g["kind"] == "car_park":
            pg = poly_of(g["outline"])
            if pg is not None:
                pred_objs["parking"].append((pg, g))
        elif g["kind"] == "footway":
            pg = poly_of(g["outline"])
            if pg is not None:
                pred_objs["walk"].append((pg, g))
    blds_raw = area_buildings(a)
    for b in blds_raw:
        if b["kind"] in ("shed", "garage", "greenhouse"):
            pg = poly_of(b["footprint"])
            if pg is not None:
                pred_objs["outbuilding"].append((pg, b))
    out = {"site": s.id}
    for kind in ("driveway", "patio", "deck", "pool", "outbuilding"):
        tl = [g for g in truth_objs.get(kind, []) if roi.contains(g.representative_point()) and g.area >= 4.0]
        pl = [g for g, _ in pred_objs.get(kind, []) if roi.contains(g.representative_point()) and g.area >= 4.0]
        if not tl and not pl:
            continue
        if tl and pl:
            pt = STRtree(pl)
            used = set()
            tp = 0
            for g in tl:
                best_j, best_ov = None, 0.0
                for j in pt.query(g):
                    if j in used:
                        continue
                    ov = g.intersection(pl[j]).area / max(1e-6, min(g.area, pl[j].area))
                    if ov > best_ov:
                        best_j, best_ov = j, ov
                if best_j is not None and best_ov >= 0.5:
                    used.add(best_j)
                    tp += 1
            prec = tp / max(1, len(pl))
            rec = tp / max(1, len(tl))
            f1 = 2 * prec * rec / max(1e-6, prec + rec)
        else:
            prec = rec = f1 = 0.0
        out[f"obj_{kind}_f1"] = f1
        out[f"obj_{kind}_n"] = len(tl)
    if s.labels == "cape":
        surf_t, surf_p = [], []
        pred_s_geoms = [(g, f.get("surface")) for k in ("driveway", "patio", "walk") for g, f in pred_objs.get(k, []) if f.get("surface")]
        if pred_s_geoms:
            st = STRtree([g for g, _ in pred_s_geoms])
            for g, p in z.get("street", []):
                if p.get("SURFUSE") in ("Driveway", "Parking Lot") and SURF_MAP.get(p.get("SURFTYPE")) and g is not None and not g.is_empty:
                    gs = sh(g)
                    if not roi.contains(gs.representative_point()):
                        continue
                    j = best_match(gs, [q[0] for q in pred_s_geoms], st, 0.4)
                    if j is not None:
                        surf_t.append(SURF_MAP[p["SURFTYPE"]])
                        surf_p.append(pred_s_geoms[j][1])
            if surf_t:
                out["surf_mat_acc"] = float(np.mean([x == y for x, y in zip(surf_t, surf_p)]))
                out["surf_mat_n"] = len(surf_t)
    if z.get("record") and s.labels in ("ct", "fairfax", "cape"):
        key = {"ct": ("cover", lambda p: p["CateTitle"] == "building"), "fairfax": ("imp", lambda p: p["IMPERVIOUS_TYPE"] == "Building"), "cape": ("bld", lambda p: True)}[s.labels]
        tb = [sh(g) for g, p in z[key[0]] if key[1](p) and g is not None and not g.is_empty and g.area >= 40.0]
        if tb:
            tbt = STRtree(tb)
            mb = [(poly_of(b["footprint"]), b) for b in blds_raw]
            mb = [(g, b) for g, b in mb if g is not None]
            mt = STRtree([g for g, _ in mb]) if mb else None
            w_t, w_p, rm_t, rm_p, rf_t, rf_p, sty_t, sty_p, st_err = [], [], [], [], [], [], [], [], []
            for rg, r in z["record"]:
                if rg is None or rg.is_empty:
                    continue
                rg = sh(rg)
                if not roi.contains(rg.representative_point()):
                    continue
                own = [i for i in tbt.query(rg) if tb[i].centroid.within(rg)]
                if not own or len(own) > 3:
                    continue
                bg = tb[max(own, key=lambda i: tb[i].area)]
                j = best_match(bg, [g for g, _ in mb], mt) if mt is not None else None
                if j is None:
                    continue
                b = mb[j][1]
                at = house_mod.attributes(s, r)
                if at["wall"]:
                    wm = {"siding": "wood", "brick": "brick", "stucco": "plaster", "stone": "stone"}[at["wall"]]
                    w_t.append(wm)
                    w_p.append(b.get("wall") or "none")
                if at["cover"]:
                    cm = {"asphalt": "shingle", "tar": "bitumen", "wood": "wood", "slate": "slate", "metal": "metal", "tile": "clay_tile"}[at["cover"]]
                    rm_t.append(cm)
                    rm_p.append((b.get("roof") or {}).get("material") or "none")
                if at["roof"]:
                    rf_t.append(ROOF_4.get(at["roof"], "other"))
                    rf_p.append(ROOF_4.get((b.get("roof") or {}).get("shape") or "unknown", "other"))
                if at["style"]:
                    sm = "split_level" if at["style"] == "split" else at["style"]
                    sty_t.append(sm)
                    sty_p.append(b.get("style") or "none")
                if at["storeys"] and b.get("storeys") is not None:
                    st_err.append(abs(float(b["storeys"]) - float(at["storeys"])))
            if w_t:
                out["us_wall_acc"] = float(np.mean([x == y for x, y in zip(w_t, w_p)]))
                out["us_wall_f1"] = macro_f1(w_t, w_p)
            if rm_t:
                out["us_rm_acc"] = float(np.mean([x == y for x, y in zip(rm_t, rm_p)]))
                out["us_rm_other"] = float(np.mean([y == "other" for y in rm_p]))
            if rf_t:
                out["us_roof_acc"] = float(np.mean([x == y for x, y in zip(rf_t, rf_p)]))
                out["us_roof_f1"] = macro_f1(rf_t, rf_p)
            if sty_t:
                out["us_style_acc"] = float(np.mean([x == y for x, y in zip(sty_t, sty_p)]))
                out["us_style_f1"] = macro_f1(sty_t, sty_p)
            if st_err:
                out["us_storeys_mae"] = float(np.mean(st_err))
    return out


def score_mapgen_survival(area_jsons, ground_pairs):
    out = {}
    if not MAPGEN.exists():
        return out
    totals = {}
    def one_homes(path):
        a = json.load(open(path, encoding="utf-8"))
        homes = [b for p in a["properties"] for b in p["buildings"] if b["kind"] in ("house", "terrace")]
        if not homes:
            return []
        with tempfile.TemporaryDirectory() as td:
            mjson = Path(td) / "homes.json"
            r = subprocess.run([str(MAPGEN), "homes", str(path), str(mjson)], capture_output=True, text=True)
            if r.returncode != 0:
                return []
            built = {tuple(h["at"]): h for h in json.load(open(mjson, encoding="utf-8"))}
        if not built:
            return []
        rows = []
        for b in homes:
            at = tuple(round(sum(c) / len(b["footprint"]), 1) for c in zip(*b["footprint"]))
            m = min(built.values(), key=lambda h: abs(h["at"][0] - at[0]) + abs(h["at"][1] - at[1]))
            rows.append((b, m))
        return rows
    with ThreadPoolExecutor(max_workers=4) as ex:
        for pairs in ex.map(one_homes, area_jsons):
            for b, m in pairs:
                for k, v in (("wall", b["wall"]), ("roof", b["roof"]["material"] if b["roof"]["material"] != "other" else None), ("storeys", b["storeys"])):
                    t = totals.setdefault(k, [0, 0, 0])
                    t[0] += 1
                    if v is None:
                        continue
                    t[1] += 1
                    got = m[k]
                    t[2] += int(got == v if k in ("wall", "roof") else got is not None and abs(got - v) < 0.6)
    for k, (n, known, kept) in totals.items():
        out[f"surv_{k}_cov"] = known / max(1, n)
        out[f"surv_{k}_kept"] = kept / max(1, known)
    if ground_pairs:
        cm = np.zeros((7, 7), int)
        def one_cover(item):
            gp_path, _, area_path = item
            if not gp_path.exists():
                return None
            with tempfile.TemporaryDirectory() as td:
                cbin = Path(td) / "c.bin"
                r = subprocess.run([str(MAPGEN), "cover", str(area_path), str(cbin)], capture_output=True, text=True)
                if r.returncode != 0:
                    return None
                raw = np.fromfile(cbin, np.uint8)
            n = int(round(len(raw) ** 0.5))
            m = np.vectorize(lambda v: COVER_CODE.get(v, 0), otypes=[np.uint8])(raw).reshape(n, n)[::-1]
            tg = np.load(gp_path)["t"]
            gn = tg.shape[0]
            h = gn // 2
            tr_raw = tg[h - n // 2:h + n // 2, h - n // 2:h + n // 2]
            t = np.full((n, n), 255, np.uint8)
            t[(tr_raw & 32) > 0] = 0
            t[(tr_raw & 64) > 0] = 6
            t[(tr_raw & 1) > 0] = 2
            t[(tr_raw & 2) > 0] = 5
            t[(tr_raw & 4) > 0] = 3
            t[(tr_raw & 8192) > 0] = 4
            t[(tr_raw & 7936) > 0] = 1
            ok = t < 7
            c = np.zeros((7, 7), int)
            np.add.at(c, (t[ok].ravel(), m[ok].ravel()), 1)
            return c
        with ThreadPoolExecutor(max_workers=3) as ex:
            for c in ex.map(one_cover, ground_pairs):
                if c is not None:
                    cm += c
        if cm.sum() > 0:
            out["map_cover_acc"] = float(np.trace(cm) / cm.sum())
            for i, nm in enumerate(("green", "building", "road", "sidewalk", "drive", "parking", "water")):
                u = cm[i].sum() + cm[:, i].sum() - cm[i, i]
                if u > 0:
                    out[f"map_iou_{nm}"] = float(cm[i, i] / u)
    return out


def mean_of(rows, key):
    vs = [r[key] for r in rows if key in r and r[key] is not None]
    return float(np.mean(vs)) if vs else None


def fmt(v, kind="pct"):
    if v is None:
        return "   --  "
    if kind == "pct":
        return f"{v * 100:6.1f}%"
    if kind == "m":
        return f"{v:6.2f}m"
    if kind == "f":
        return f"{v:6.3f}"
    return f"{v:6.1f}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tag", default="run")
    ap.add_argument("--regimes", default="full,coarse,osm_only")
    ap.add_argument("--rebuild", action="store_true")
    ap.add_argument("--no-mapgen", action="store_true")
    ap.add_argument("--score-only", action="store_true")
    ap.add_argument("--only-missing", action="store_true")
    ap.add_argument("--workers", type=int, default=2)
    args = ap.parse_args()
    regimes = [r.strip() for r in args.regimes.split(",") if r.strip()]
    t0 = time.time()
    if not args.score_only:
        build_runner(force=args.rebuild)
    prop_mod = load_mod("prop_common", ROOT / "tools" / "property" / "common.py")
    lots_mod = load_mod("lots_common", ROOT / "tools" / "lots" / "common.py")
    sys.path.insert(0, str(ROOT / "tools" / "yard"))
    from data import sites as yard_sites
    import house as house_mod

    p_sites = [prop_mod.Place(k, *prop_mod.EVAL[k]) for k in PROP_EVAL]
    y_sites = [s for s in yard_sites("test") if s.id in YARD_EVAL]
    l_sites = [a for a in lots_mod.areas("test") if a.id in LOTS_EVAL]
    for p in p_sites:
        assert_holdout_safe(f"prop:{p.id}", p.lat, p.lon)
    for s in y_sites:
        assert_holdout_safe(f"yard:{s.id}", s.lat, s.lon)
    for a in l_sites:
        assert_holdout_safe(f"lots:{a.id}", a.lat, a.lon)

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    jobs = []
    for p in p_sites:
        pd = pack_property(p)
        info = json.load(open(pd / "info.json", encoding="utf-8"))
        for reg in regimes:
            meta = {"lat": p.lat, "lon": p.lon, "size": 600.0, "osm": str(p.dir / "osm.json"), "overture": str(pd / "overture.json")}
            if reg == "full":
                meta["photo"] = {"path": str(pd / "sharp.bin"), "w": info["w_sharp"], "h": info["h_sharp"], "has_nir": info["has_nir"], "date": "2022", "items": "offline_sharp"}
                meta["cloud"] = {"path": str(pd / "cloud.bin"), "work_unit": "offline", "year": 2020}
            elif reg == "coarse":
                meta["photo"] = {"path": str(pd / "coarse.bin"), "w": info["w_coarse"], "h": info["h_coarse"], "has_nir": info["has_nir"], "date": "2022", "items": "offline_coarse"}
            out_j = OUT_DIR / f"prop_{p.id}_{reg}.json"
            jobs.append((f"prop:{p.id}:{reg}", meta, out_j))

    for s in y_sites:
        yd = pack_yard(s)
        info = json.load(open(yd / "info.json", encoding="utf-8"))
        for reg in [r for r in regimes if r in ("full", "coarse")]:
            meta = {"lat": s.lat, "lon": s.lon, "size": 600.0, "osm": str(s.dir / "osm.json"), "overture": str(s.dir / "overture.json")}
            if reg == "full":
                meta["photo"] = {"path": str(yd / "sharp.bin"), "w": info["w_sharp"], "h": info["h_sharp"], "has_nir": info["nir_sharp"], "date": "2022", "items": "offline_sharp"}
                meta["hag"] = {"path": str(yd / "hag.bin"), "w": info["w_hag"], "h": info["h_hag"]}
            else:
                meta["photo"] = {"path": str(yd / "coarse.bin"), "w": info["w_coarse"], "h": info["h_coarse"], "has_nir": info["nir_coarse"], "date": "2022", "items": "offline_coarse"}
            out_j = OUT_DIR / f"yard_{s.id}_{reg}.json"
            jobs.append((f"yard:{s.id}:{reg}", meta, out_j))

    for a in l_sites:
        ld = pack_lots(a)
        info = json.load(open(ld / "info.json", encoding="utf-8"))
        if "full" in regimes:
            meta = {"lat": a.lat, "lon": a.lon, "size": 600.0, "osm": str(a.dir / "osm.json"), "overture": str(a.dir / "overture.json")}
            meta["photo"] = {"path": str(ld / "photo.bin"), "w": info["w"], "h": info["h"], "has_nir": info["has_nir"], "date": "2022", "items": "offline"}
            if info["has_hag"]:
                meta["hag"] = {"path": str(ld / "hag.bin"), "w": info["w_hag"], "h": info["h_hag"]}
            out_j = OUT_DIR / f"lots_{a.id}_full.json"
            jobs.append((f"lots:{a.id}:full", meta, out_j))

    if not args.score_only:
        todo = [j for j in jobs if not (args.only_missing and j[2].exists())]
        print(f"Running {len(todo)} fresh Rust area_describer jobs (tag={args.tag})...", flush=True)
        with ThreadPoolExecutor(max_workers=args.workers) as ex:
            res = list(ex.map(lambda j: run_job(*j), todo))
        print(f"Finished {len(res)} Rust jobs in {time.time() - t0:.1f}s", flush=True)

    summary = {"tag": args.tag, "ts": time.strftime("%Y-%m-%d %H:%M:%S"), "regimes": {}}
    for reg in regimes:
        prows = [score_property_site(p, OUT_DIR / f"prop_{p.id}_{reg}.json") for p in p_sites]
        yrows = [score_yard_site(s, OUT_DIR / f"yard_{s.id}_{reg}.json", house_mod) for s in y_sites] if reg in ("full", "coarse") else []
        lrows = []
        if reg == "full":
            for a in l_sites:
                aj = json.load(open(OUT_DIR / f"lots_{a.id}_full.json", encoding="utf-8"))
                lr = {"site": a.id}
                if (a.dir / "g.npz").exists():
                    lr.update(score_streets_g(aj, np.load(a.dir / "g.npz")["t"], a.size, 600.0, (a.size / 2.0 - 300.0, a.size / 2.0 - 300.0)))
                lrows.append(lr)
        st_rows = prows + lrows
        agg = {
            "fp_recall": mean_of(prows, "fp_recall"),
            "fp_prec": mean_of(prows, "fp_prec"),
            "lot_pq": mean_of(prows, "lot_pq"),
            "st_w_mae": mean_of(st_rows, "st_w_mae"),
            "sw_acc": mean_of(st_rows, "sw_acc"),
            "sw_f1": mean_of(st_rows, "sw_f1"),
            "eaves_mae": mean_of(prows, "eaves_mae"),
            "ridge_mae": mean_of(prows, "ridge_mae"),
            "ridge_bias": mean_of(prows, "ridge_bias"),
            "storeys_mae": mean_of(prows, "storeys_mae"),
            "storeys_ex": mean_of(prows, "storeys_ex"),
            "roof_fs": mean_of(prows, "roof_fs"),
            "roof_acc": mean_of(prows, "roof_acc"),
            "roof_f1": mean_of(prows, "roof_f1"),
            "rm_acc": mean_of(prows, "rm_acc"),
            "rm_f1": mean_of(prows, "rm_f1"),
            "rm_other": mean_of(prows, "rm_other"),
            "style_acc": mean_of(prows, "style_acc"),
            "style_f1": mean_of(prows, "style_f1"),
            "incons_flat": sum(r.get("incons_flat", 0) for r in prows),
            "incons_slope": sum(r.get("incons_slope", 0) for r in prows),
            "roof_faces": sum(r.get("roof_faces", 0) for r in prows),
            "surf_acc": mean_of(prows, "surf_acc"),
            "surf_paved_iou": mean_of(prows, "surf_paved_iou"),
            "surf_green_iou": mean_of(prows, "surf_green_iou"),
            "barrier_rec": mean_of(prows, "barrier_rec"),
            "trees_bad": mean_of(prows, "trees_bad"),
            "us_driveway_f1": mean_of(yrows, "obj_driveway_f1"),
            "us_patio_f1": mean_of(yrows, "obj_patio_f1"),
            "us_deck_f1": mean_of(yrows, "obj_deck_f1"),
            "us_pool_f1": mean_of(yrows, "obj_pool_f1"),
            "us_outbld_f1": mean_of(yrows, "obj_outbuilding_f1"),
            "us_surf_mat_acc": mean_of(yrows, "surf_mat_acc"),
            "us_wall_acc": mean_of(yrows, "us_wall_acc"),
            "us_wall_f1": mean_of(yrows, "us_wall_f1"),
            "us_rm_acc": mean_of(yrows, "us_rm_acc"),
            "us_rm_other": mean_of(yrows, "us_rm_other"),
            "us_roof_acc": mean_of(yrows, "us_roof_acc"),
            "us_style_acc": mean_of(yrows, "us_style_acc"),
            "us_storeys_mae": mean_of(yrows, "us_storeys_mae"),
        }
        if reg == "full" and not args.no_mapgen:
            all_jsons = [OUT_DIR / f"prop_{p.id}_full.json" for p in p_sites] + [OUT_DIR / f"yard_{s.id}_full.json" for s in y_sites]
            g_pairs = [
                (DATA / "lots" / "areas" / "zeist_nl" / "g.npz", 2000.0, OUT_DIR / "prop_zeist_nl_full.json"),
                (DATA / "lots" / "areas" / "winterthur_ch" / "g.npz", 2000.0, OUT_DIR / "prop_winterthur_ch_full.json"),
                (DATA / "lots" / "areas" / "us_hamden" / "g.npz", 2000.0, OUT_DIR / "yard_ct_hamden_full.json"),
            ]
            agg.update(score_mapgen_survival(all_jsons, g_pairs))
        summary["regimes"][reg] = {"agg": agg, "prop": prows, "yard": yrows, "lots": lrows}

    prev = None
    if HISTORY.exists():
        lines = [ln for ln in HISTORY.read_text(encoding="utf-8").splitlines() if ln.strip()]
        if lines:
            prev = json.loads(lines[0])
    with open(HISTORY, "a", encoding="utf-8") as f:
        f.write(json.dumps(summary) + "\n")

    print("\n================ AREA_DESCRIBER SCOREBOARD ================")
    for reg in regimes:
        a = summary["regimes"][reg]["agg"]
        pa = prev["regimes"].get(reg, {}).get("agg", {}) if prev else {}
        def row(name, key, kind="pct", lower=False):
            v, pv = a.get(key), pa.get(key)
            ds = ""
            if v is not None and pv is not None:
                d = v - pv
                if abs(d) > 1e-4:
                    good = (d < 0) if lower else (d > 0)
                    sign = "+" if d > 0 else ""
                    ds = f" ({sign}{d*100:.1f}pp)" if kind == "pct" else f" ({sign}{d:.2f})"
                    if good:
                        ds += " *"
            print(f"  {name:24s}: {fmt(v, kind)}{ds}")
        print(f"\n--- REGIME: {reg.upper()} ---")
        row("Footprint recall", "fp_recall")
        row("Footprint precision", "fp_prec")
        row("Lot PQ (un-surveyed)", "lot_pq", "f")
        row("Street width MAE", "st_w_mae", "m", lower=True)
        row("Sidewalk acc / F1", "sw_acc")
        row("Sidewalk macro-F1", "sw_f1", "f")
        row("Eaves MAE (FR)", "eaves_mae", "m", lower=True)
        row("Ridge/70% MAE (CH/DE/NL)", "ridge_mae", "m", lower=True)
        row("Ridge bias", "ridge_bias", "m")
        row("Storeys MAE (EU+US)", "storeys_mae", "f", lower=True)
        row("Storeys exact %", "storeys_ex")
        row("Roof flat/sloped %", "roof_fs")
        row("Roof 4-cls acc", "roof_acc")
        row("Roof 4-cls macro-F1", "roof_f1", "f")
        row("Roof mat acc (FR)", "rm_acc")
        row("Roof mat 'other' % (FR)", "rm_other", "pct", lower=True)
        row("Style acc (Lex US)", "style_acc")
        print(f"  {'Height inconsist (F/S)':24s}: flat={a['incons_flat']} sloped={a['incons_slope']} faces={a['roof_faces']}")
        row("Yard surf acc (EU+US)", "surf_acc")
        row("Yard paved IoU", "surf_paved_iou", "f")
        row("Yard green IoU", "surf_green_iou", "f")
        row("Barrier recall (NL/CH)", "barrier_rec")
        row("Trees in bld/road %", "trees_bad", "pct", lower=True)
        if reg in ("full", "coarse"):
            row("US Driveway F1", "us_driveway_f1", "f")
            row("US Patio F1", "us_patio_f1", "f")
            row("US Deck F1", "us_deck_f1", "f")
            row("US Pool F1", "us_pool_f1", "f")
            row("US Outbuilding F1", "us_outbld_f1", "f")
            row("US Surface mat acc", "us_surf_mat_acc")
            row("US Wall acc", "us_wall_acc")
            row("US Wall macro-F1", "us_wall_f1", "f")
            row("US Roof mat acc", "us_rm_acc")
            row("US Roof mat 'other' %", "us_rm_other", "pct", lower=True)
            row("US Roof 4-cls acc", "us_roof_acc")
            row("US Style acc", "us_style_acc")
            row("US Storeys MAE", "us_storeys_mae", "f", lower=True)
        if reg == "full" and not args.no_mapgen:
            row("Mapgen cover acc", "map_cover_acc")
            row("Mapgen road IoU", "map_iou_road", "f")
            row("Mapgen sidewalk IoU", "map_iou_sidewalk", "f")
            row("Mapgen drive IoU", "map_iou_drive", "f")
            row("Surv wall cov / kept", "surv_wall_cov")
            row("Surv wall kept %", "surv_wall_kept")
            row("Surv roof cov %", "surv_roof_cov")
            row("Surv roof kept %", "surv_roof_kept")
            row("Surv storeys cov %", "surv_storeys_cov")
            row("Surv storeys kept %", "surv_storeys_kept")


if __name__ == "__main__":
    main()
