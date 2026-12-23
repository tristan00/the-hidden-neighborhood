import argparse
import collections
import json
import math
import os
import statistics
import subprocess
import sys
import time
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load_json(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except Exception:
        return None


def mean_med(vals):
    if not vals:
        return None, None
    return round(sum(vals) / len(vals), 4), round(statistics.median(vals), 4)


import re

def ortho_info(site_dir):
    info = {"present": False, "width": None, "height": None, "px_per_m": None, "m_per_px": None, "coarse": False, "source": None}
    ledger = load_json(site_dir / "ledger.json")
    if ledger and isinstance(ledger.get("sources"), dict):
        cands = []
        for k, v in ledger["sources"].items():
            if v.get("status") not in ("fetched", "cached"):
                continue
            if k == "ortho" or k.startswith("ortho_") or k in ("naip", "naip_fpac"):
                note = v.get("note") or ""
                m = re.search(r"(\d+)x(\d+)\s*px(?:,\s*([\d.]+)\s*m/px)?", note)
                if m:
                    w, h = int(m.group(1)), int(m.group(2))
                    mpp = float(m.group(3)) if m.group(3) else None
                    cands.append((max(w, h), k, w, h, mpp))
        if cands:
            cands.sort(reverse=True)
            _, k, w, h, mpp = cands[0]
            info["present"] = True
            info["source"] = k
            info["width"] = w
            info["height"] = h
            info["m_per_px"] = mpp
    if not info["present"]:
        tifs = sorted(site_dir.glob("*ortho*.tif*"))
        rdir = site_dir / "rasters"
        if rdir.is_dir():
            tifs.extend(sorted(rdir.glob("*ortho*.tif*")))
        if tifs:
            try:
                from PIL import Image
                Image.MAX_IMAGE_PIXELS = None
                with Image.open(tifs[0]) as im:
                    info["present"] = True
                    info["width"], info["height"] = im.size
            except Exception:
                pass
    if info["present"] and info["width"] and info["height"]:
        m_dim = max(info["width"], info["height"])
        info["px_per_m"] = round(m_dim / 500.0, 3)
        info["coarse"] = m_dim < 1500
    return info


def classify_source(src):
    if not src:
        return "unknown"
    s = src.lower()
    if s in ("lidar", "lidar.height", "lidar_profile", "canopy", "canopy.height", "dem", "dem.height", "dem.slope", "dtm") or s.startswith(("dem_", "lidar_", "dem.", "lidar.")):
        return "lidar_dem"
    if s in ("ortho", "imagery", "roof_imagery", "ridge_aerial", "facade", "street_read", "street_photos", "street_photo", "owl_ortho", "seg_ortho", "land_cover_flair", "pools_sentinel2", "tcd_trees", "aerial_cover"):
        return "ortho_ml"
    if any(k in s for k in ("heuristic", "inferred", "derived", "rule", "backdrop_class", "width_class", "landuse", "footprint", "site_class_width", "streets_class")):
        return "stage1_heuristic"
    return "register_osm"


def stage1_provenance(area):
    buckets = collections.defaultdict(lambda: collections.Counter())
    if not area:
        return {}
    blds = area.get("buildings") or []
    for b in blds:
        bsrc = b.get("source") or ""
        asrc = b.get("attr_sources") or {}
        for f in ("class", "kind", "base", "eave", "ridge", "levels", "roof", "roof_dir", "roof_material", "roof_colour", "wall_material", "wall_colour", "year", "use"):
            val = b.get(f)
            if val is not None and val != "" and val != []:
                s = asrc.get(f, bsrc)
                buckets[f"buildings.{f}"][classify_source(s)] += 1
        if b.get("doors"):
            s = asrc.get("doors", bsrc)
            buckets["buildings.doors"][classify_source(s)] += 1
        if b.get("parts"):
            s = asrc.get("parts", bsrc)
            buckets["buildings.parts"][classify_source(s)] += 1
    sts = area.get("streets") or []
    for st in sts:
        ssrc = st.get("source") or ""
        asrc = st.get("attr_sources") or {}
        for f in ("name", "lanes", "oneway", "surface", "curbed"):
            if st.get(f) is not None:
                buckets[f"streets.{f}"][classify_source(asrc.get(f, ssrc))] += 1
        if st.get("half", [None, None])[0] is not None:
            buckets["streets.half_0"][classify_source(asrc.get("half_0", ssrc))] += 1
        if st.get("sidewalk", [None, None])[0] is not None:
            buckets["streets.sidewalk_0"][classify_source(asrc.get("sidewalk_0", ssrc))] += 1
        sp = st.get("sidewalk_present") or [None, None]
        if sp[0] is not None or sp[1] is not None:
            buckets["streets.sidewalk_present"][classify_source(asrc.get("sidewalk_present", ssrc))] += 1
    for br in (area.get("barriers") or []):
        bs = br.get("source") or ""
        asrc = br.get("attr_sources") or {}
        for f in ("height", "form", "material", "colour", "lot"):
            if br.get(f) is not None:
                buckets[f"barriers.{f}"][classify_source(asrc.get(f, bs))] += 1
    for tr in (area.get("trees") or []):
        ts = tr.get("source") or ""
        asrc = tr.get("attr_sources") or {}
        for f in ("height", "crown", "crown_base", "trunk", "genus", "leaf", "leaf_cycle", "form"):
            if tr.get(f) is not None:
                buckets[f"trees.{f}"][classify_source(asrc.get(f, ts))] += 1
    for rd in ((area.get("backdrop") or {}).get("roads") or []):
        if rd.get("width") is not None:
            buckets["backdrop.roads"][classify_source(rd.get("source") or "")] += 1
    return {k: dict(v) for k, v in sorted(buckets.items())}


def fill_contributions(area, m):
    out = {}
    if not m:
        return out

    def count_layer(items, total, checks):
        for fname, is_obs_fn, is_fill_fn in checks:
            obs = 0
            filled = 0
            for it in items:
                if is_obs_fn(it):
                    obs += 1
                elif is_fill_fn(it):
                    filled += 1
            out[fname] = {
                "total": total,
                "observed": obs,
                "filled": filled,
                "missing": max(0, total - obs - filled),
                "observed_share": round(obs / total, 4) if total else None,
                "filled_share": round(filled / total, 4) if total else None,
            }

    blds = m.get("buildings") or []
    ablds = (area or {}).get("buildings") or []
    ab_by_idx = {i: b for i, b in enumerate(ablds)}
    b_total = len(blds)
    b_checks = []
    for f, akey in (
        ("buildings.base", "base"),
        ("buildings.class", "class"),
        ("buildings.kind", "kind"),
        ("buildings.eave", "eave"),
        ("buildings.ridge", "ridge"),
        ("buildings.levels", "levels"),
        ("buildings.roof", "roof"),
        ("buildings.roof_material", "roof_material"),
        ("buildings.roof_colour", "roof_colour"),
        ("buildings.wall_material", "wall_material"),
        ("buildings.wall_colour", "wall_colour"),
        ("buildings.typology", "typology"),
    ):
        def make_fns(fld, ak):
            def is_present(x):
                v = x.get(fld.split(".")[1])
                return v is not None and v != "" and v != []
            def is_obs(pair):
                idx, b = pair
                inf = set(b.get("inferred") or [])
                fl = set(b.get("filled") or [])
                key = fld.split(".")[1]
                if key in inf or key in fl:
                    return False
                ab = ab_by_idx.get(idx)
                if ab is not None:
                    av = ab.get(ak)
                    return av is not None and av != "" and av != []
                return is_present(b)
            def is_fill(pair):
                _, b = pair
                return is_present(b) and not is_obs(pair)
            return is_obs, is_fill
        o_fn, f_fn = make_fns(f, akey)
        b_checks.append((f, o_fn, f_fn))

    def doors_obs(pair):
        _, b = pair
        drs = b.get("doors") or []
        return any(not d.get("inferred", False) and not d.get("filled_by") for d in drs)
    def doors_fill(pair):
        _, b = pair
        drs = b.get("doors") or []
        return bool(drs) and not doors_obs(pair)
    b_checks.append(("buildings.doors", doors_obs, doors_fill))
    count_layer(list(enumerate(blds)), b_total, b_checks)

    sts = m.get("streets") or []
    asts = (area or {}).get("streets") or []
    as_by_idx = {i: s for i, s in enumerate(asts)}
    s_total = len(sts)
    s_checks = []
    for f, inf_keys, check_fn, a_obs_fn in (
        ("streets.lanes", ("lanes",), lambda s: bool(s.get("lanes")), lambda a: a.get("lanes") is not None),
        ("streets.surface", ("surface",), lambda s: bool(s.get("surface")), lambda a: bool(a.get("surface"))),
        ("streets.half_0", ("half", "half_0", "width"), lambda s: (s.get("half") or [0])[0] > 0, lambda a: (a.get("half") or [None])[0] is not None),
        ("streets.sidewalk_0", ("sidewalk", "sidewalk_0"), lambda s: (s.get("sidewalk") or [0])[0] > 0, lambda a: (a.get("sidewalk") or [None])[0] is not None),
    ):
        def make_s_fns(iks, cfn, afn):
            def is_obs(pair):
                idx, s = pair
                inf = set(s.get("inferred") or []) | set(s.get("filled") or [])
                if any(k in inf for k in iks):
                    return False
                ast = as_by_idx.get(idx)
                if ast is not None:
                    return afn(ast)
                return cfn(s)
            def is_fill(pair):
                _, s = pair
                return cfn(s) and not is_obs(pair)
            return is_obs, is_fill
        o_fn, f_fn = make_s_fns(inf_keys, check_fn, a_obs_fn)
        s_checks.append((f, o_fn, f_fn))
    count_layer(list(enumerate(sts)), s_total, s_checks)

    brs = m.get("barriers") or []
    br_total = len(brs)
    is_filled_bar = lambda b: bool(b.get("inferred", False)) or bool(b.get("filled_by"))
    count_layer(
        brs,
        br_total,
        [
            ("barriers.all", lambda b: not is_filled_bar(b), is_filled_bar),
            ("barriers.colour", lambda b: bool(b.get("colour")) and not is_filled_bar(b), lambda b: bool(b.get("colour")) and is_filled_bar(b)),
        ],
    )

    trs = m.get("trees") or []
    tr_total = len(trs)
    count_layer(
        trs,
        tr_total,
        [
            ("trees.all", lambda t: not t.get("inferred", False), lambda t: bool(t.get("inferred", False))),
            ("trees.form", lambda t: bool(t.get("form")) and t.get("form_from") not in ("", "fill", "fill/complete", "inferred") and not t.get("inferred", False), lambda t: bool(t.get("form")) and (t.get("form_from") in ("", "fill", "fill/complete", "inferred") or bool(t.get("inferred", False)))),
        ],
    )

    bk_roads = (m.get("backdrop") or {}).get("roads") or []
    abk_roads = ((area or {}).get("backdrop") or {}).get("roads") or []
    if bk_roads:
        count_layer(
            list(enumerate(bk_roads)),
            len(bk_roads),
            [
                (
                    "backdrop.roads",
                    lambda pair: pair[0] < len(abk_roads) and abk_roads[pair[0]].get("width") is not None,
                    lambda pair: (pair[1].get("width") or 0) > 0 and not (pair[0] < len(abk_roads) and abk_roads[pair[0]].get("width") is not None),
                ),
            ],
        )

    lots = m.get("lots") or []
    l_total = len(lots)
    count_layer(
        lots,
        l_total,
        [
            ("lots.land_use", lambda l: bool(l.get("use")) and "land_use" not in (l.get("filled") or []) and "use" not in (l.get("filled") or []), lambda l: bool(l.get("use")) and ("land_use" in (l.get("filled") or []) or "use" in (l.get("filled") or []))),
            ("lots.yards", lambda l: False, lambda l: bool(l.get("yards"))),
        ],
    )
    return out


def cmd_sample(args):
    old = load_json(Path(args.exclude))
    excl = set(old.get("excluded_seen") or []) | {s["id"] for s in (old.get("sites") or [])}
    all_sites = tomllib.loads((ROOT / "defs" / "site_list.toml").read_text(encoding="utf-8"))["site"]
    pool = [s for s in all_sites if s["id"] not in excl]

    import random
    rng = random.Random(args.seed)
    rng.shuffle(pool)

    macro_quota = {"western_europe": 8, "north_america": 7, "other": 5}
    all_types = sorted({s["type"] for s in pool})
    country_cap = {"United States": 5, "Canada": 2}

    picked = []
    macro_cnt = collections.Counter()
    type_cnt = collections.Counter()
    country_cnt = collections.Counter()

    def can_pick(s, enforce_type_cap=True, enforce_country_cap=True):
        if s in picked:
            return False
        if macro_cnt[s["macro"]] >= macro_quota[s["macro"]]:
            return False
        cap = country_cap.get(s["country"], 1) if enforce_country_cap else 99
        if country_cnt[s["country"]] >= cap:
            return False
        if enforce_type_cap and type_cnt[s["type"]] >= 2:
            return False
        return True

    for t in all_types:
        cands = [s for s in pool if s["type"] == t and can_pick(s)]
        if not cands:
            cands = [s for s in pool if s["type"] == t and can_pick(s, enforce_type_cap=False)]
        if cands:
            cands.sort(key=lambda s: (macro_cnt[s["macro"]] / macro_quota[s["macro"]], country_cnt[s["country"]]))
            s = cands[0]
            picked.append(s)
            macro_cnt[s["macro"]] += 1
            type_cnt[s["type"]] += 1
            country_cnt[s["country"]] += 1

    while len(picked) < 20:
        cands = [s for s in pool if can_pick(s)]
        if not cands:
            cands = [s for s in pool if can_pick(s, enforce_type_cap=False)]
        if not cands:
            cands = [s for s in pool if can_pick(s, enforce_type_cap=False, enforce_country_cap=False)]
        cands.sort(key=lambda s: (type_cnt[s["type"]], country_cnt[s["country"]], macro_cnt[s["macro"]] / macro_quota[s["macro"]]))
        s = cands[0]
        picked.append(s)
        macro_cnt[s["macro"]] += 1
        type_cnt[s["type"]] += 1
        country_cnt[s["country"]] += 1

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    doc = {
        "seed": args.seed,
        "excluded_seen_count": len(excl),
        "excluded_seen": sorted(excl),
        "macro_counts": dict(macro_cnt),
        "type_counts": dict(type_cnt),
        "country_counts": dict(country_cnt),
        "sites": picked,
    }
    out_path.write_text(json.dumps(doc, indent=2), encoding="utf-8")
    print(f"wrote {len(picked)} sites -> {out_path}")
    print("macro_counts:", dict(macro_cnt))
    print("type_counts:", dict(type_cnt))
    print("country_counts:", dict(country_cnt))
    for s in picked:
        print(f"  {s['id']:12s} {s['macro']:16s} {s['type']:20s} {s['country']:16s} {s['region']}")


def run_step(cmd, timeout=900):
    t0 = time.monotonic()
    try:
        p = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
        return {
            "ok": p.returncode == 0,
            "rc": p.returncode,
            "s": round(time.monotonic() - t0, 2),
            "tail": "\n".join((p.stdout + "\n" + p.stderr).strip().splitlines()[-15:]),
        }
    except subprocess.TimeoutExpired:
        return {"ok": False, "rc": -1, "s": round(time.monotonic() - t0, 2), "tail": f"timed out after {timeout}s"}


def find_exe():
    for rel in ("target/release/mapmaker.exe", "target/debug/mapmaker.exe", "target/release/mapmaker", "target/debug/mapmaker"):
        p = ROOT / rel
        if p.is_file():
            return p
    raise FileNotFoundError("mapmaker binary not found under target/{debug,release}")


def run_one_site(exe, site, wave_dir, timeout_s):
    sid = site["id"]
    sdir = wave_dir / sid
    sdir.mkdir(parents=True, exist_ok=True)
    steps = {}
    steps["build"] = run_step([str(exe), "build", "--site", sid, "--out", str(sdir)], timeout=timeout_s)
    if (sdir / "map.json").is_file():
        steps["photos"] = run_step([str(exe), "photos", str(sdir)], timeout=timeout_s)
        steps["stage1"] = run_step([str(exe), "stage1", "--site", sid, "--out", str(sdir)], timeout=timeout_s)
        steps["plan"] = run_step([str(exe), "plan", str(sdir / "map.json"), str(sdir / "plan.png")], timeout=120)
    else:
        steps["photos"] = {"ok": False, "rc": -1, "s": 0.0, "tail": "skipped (no map.json)"}
        steps["stage1"] = {"ok": False, "rc": -1, "s": 0.0, "tail": "skipped (no map.json)"}
        steps["plan"] = {"ok": False, "rc": -1, "s": 0.0, "tail": "skipped (no map.json)"}
    return {
        "id": sid,
        "type": site["type"],
        "country": site["country"],
        "macro": site["macro"],
        "region": site.get("region", ""),
        "steps": steps,
    }


def cmd_run(args):
    sites_path = Path(args.sites).resolve()
    sites_doc = load_json(sites_path)
    sites = sites_doc["sites"]
    if args.only:
        want = set(args.only.split(","))
        sites = [s for s in sites if s["id"] in want]
    exe = find_exe()
    wave_dir = Path(args.wave_dir).resolve()
    wave_dir.mkdir(parents=True, exist_ok=True)
    log_path = wave_dir / "run_log.jsonl"
    existing = {}
    if args.resume and log_path.is_file():
        for line in log_path.read_text(encoding="utf-8").splitlines():
            if line.strip():
                rec = json.loads(line)
                existing[rec["id"]] = rec
    todo = [s for s in sites if s["id"] not in existing]
    results = dict(existing)
    if todo:
        with ThreadPoolExecutor(max_workers=args.parallel) as ex:
            for rec in ex.map(lambda s: run_one_site(exe, s, wave_dir, args.timeout), todo):
                results[rec["id"]] = rec
                ordered = [results[s["id"]] for s in sites_doc["sites"] if s["id"] in results]
                log_path.write_text("\n".join(json.dumps(r) for r in ordered) + "\n", encoding="utf-8")
                b = rec["steps"]["build"]
                ph = rec["steps"]["photos"]
                s1 = rec["steps"]["stage1"]
                pl = rec["steps"]["plan"]
                print(
                    f"[{rec['id']}] build={b['ok']}({b['s']}s) photos={ph['ok']}({ph['s']}s) stage1={s1['ok']}({s1['s']}s) plan={pl['ok']}({pl['s']}s)",
                    flush=True,
                )
    ordered = [results[s["id"]] for s in sites_doc["sites"] if s["id"] in results]
    log_path.write_text("\n".join(json.dumps(r) for r in ordered) + "\n", encoding="utf-8")
    summarize(sites_path, wave_dir, Path(args.baseline).resolve() if args.baseline else None)


def summarize(sites_path, wave_dir, baseline_path=None):
    sites_doc = load_json(sites_path)
    sites = sites_doc["sites"]
    log_path = wave_dir / "run_log.jsonl"
    logs = {}
    if log_path.is_file():
        for line in log_path.read_text(encoding="utf-8").splitlines():
            if line.strip():
                r = json.loads(line)
                logs[r["id"]] = r

    per_site = []
    stage1_cov_vals = collections.defaultdict(list)
    stage1_cov_srcs = collections.defaultdict(collections.Counter)
    prov_buckets = collections.defaultdict(collections.Counter)
    fill_agg = collections.defaultdict(lambda: {"observed": [], "filled": [], "obs_n": 0, "fill_n": 0, "miss_n": 0})
    holdout_agg = collections.defaultdict(lambda: collections.defaultdict(list))
    photo_g_agg = collections.defaultdict(lambda: {"p2m": [], "m2p": []})
    photo_only_agg = collections.Counter()
    ml_agg = collections.defaultdict(lambda: {"ran": 0, "cached": 0, "missing": 0, "wall_s": [], "infer_s": []})
    src_status = collections.defaultdict(collections.Counter)
    src_fail_examples = {}
    stage_wall = collections.defaultdict(list)
    ledger_stage_wall = collections.defaultdict(list)

    built_n = 0
    stage1_n = 0
    photos_n = 0
    plan_n = 0
    plan_failures = []
    ortho_missing = []
    ortho_coarse = []
    ortho_ok = 0

    for s in sites:
        sid = s["id"]
        sdir = wave_dir / sid
        rec = logs.get(sid, {"steps": {}})
        steps = rec.get("steps", {})
        m = load_json(sdir / "map.json")
        area = load_json(sdir / "area.json")
        sc = load_json(sdir / "stage1_scorecard.json")
        ledger = load_json(sdir / "ledger.json")
        oinfo = ortho_info(sdir)

        build_ok = bool(steps.get("build", {}).get("ok")) and m is not None
        s1_ok = bool(steps.get("stage1", {}).get("ok")) and sc is not None
        ph_ok = bool(steps.get("photos", {}).get("ok"))
        pl_ok = bool(steps.get("plan", {}).get("ok")) and (sdir / "plan.png").is_file()
        if build_ok:
            built_n += 1
        if s1_ok:
            stage1_n += 1
        if ph_ok:
            photos_n += 1
        if pl_ok:
            plan_n += 1
        else:
            plan_failures.append({"id": sid, "err": steps.get("plan", {}).get("tail", "plan failed")})

        for st_name in ("build", "photos", "stage1", "plan"):
            if st_name in steps and isinstance(steps[st_name].get("s"), (int, float)):
                stage_wall[st_name].append(float(steps[st_name]["s"]))

        if not oinfo["present"]:
            ortho_missing.append(sid)
        elif oinfo["coarse"]:
            ortho_coarse.append({"id": sid, "size": f"{oinfo['width']}x{oinfo['height']}", "source": oinfo["source"]})
        else:
            ortho_ok += 1

        posed_photos = 0
        pdir = sdir / "photos"
        if pdir.is_dir():
            for rep_p in sorted(pdir.glob("*/report.json")):
                rep = load_json(rep_p)
                if not rep:
                    continue
                posed_photos += int(rep.get("compared") or 0)
                for cls, g in (rep.get("groups") or {}).items():
                    if (g.get("photo_px") or 0) > 0 and (g.get("map_px") or 0) > 0:
                        if isinstance(g.get("share_of_photo_the_map_also_shows"), (int, float)):
                            photo_g_agg[cls]["p2m"].append(float(g["share_of_photo_the_map_also_shows"]))
                        if isinstance(g.get("share_of_map_the_photo_also_shows"), (int, float)):
                            photo_g_agg[cls]["m2p"].append(float(g["share_of_map_the_photo_also_shows"]))
                for cls, px in (rep.get("photo_classes_the_map_has_no_counterpart_for_px") or {}).items():
                    photo_only_agg[cls] += int(px or 0)

        if ledger:
            for st_name, sec in (ledger.get("stages") or []):
                if isinstance(sec, (int, float)):
                    ledger_stage_wall[st_name].append(float(sec))
            for src_id, srec in (ledger.get("sources") or {}).items():
                stt = srec.get("status") or "unknown"
                src_status[src_id][stt] += 1
                if stt in ("failed", "timed_out") and src_id not in src_fail_examples:
                    src_fail_examples[src_id] = srec.get("error") or srec.get("message") or ""

        prov = stage1_provenance(area)
        for fld, bmap in prov.items():
            for b, cnt in bmap.items():
                prov_buckets[fld][b] += cnt

        fcov = fill_contributions(area, m)
        for fld, d in fcov.items():
            if d["observed_share"] is not None:
                fill_agg[fld]["observed"].append(d["observed_share"])
            if d["filled_share"] is not None:
                fill_agg[fld]["filled"].append(d["filled_share"])
            fill_agg[fld]["obs_n"] += d["observed"]
            fill_agg[fld]["fill_n"] += d["filled"]
            fill_agg[fld]["miss_n"] += d["missing"]

        if sc:
            cov = sc.get("coverage") or {}
            for grp, gval in cov.items():
                if isinstance(gval, dict) and "share" in gval and isinstance(gval["share"], (int, float)):
                    stage1_cov_vals[grp].append(float(gval["share"]))
                elif isinstance(gval, dict):
                    for fld, fval in gval.items():
                        if isinstance(fval, dict) and isinstance(fval.get("share"), (int, float)):
                            stage1_cov_vals[f"{grp}.{fld}"].append(float(fval["share"]))
                        if isinstance(fval, dict) and isinstance(fval.get("sources"), dict):
                            for sk, scnt in fval["sources"].items():
                                stage1_cov_srcs[f"{grp}.{fld}"][sk] += int(scnt)

            for c in (sc.get("holdout") or {}).get("cases") or []:
                hname = c.get("holdout")
                if not hname or c.get("result") == "no truth here":
                    continue
                for mk in ("found", "right", "precise", "exact", "within_one", "matched_share", "median_iou", "boundary_f1", "panoptic_quality", "median_abs_error", "median_offset_m", "coverage"):
                    mv = c.get(mk)
                    if isinstance(mv, (int, float)):
                        holdout_agg[hname][mk].append(float(mv))

            mls = (sc.get("ml_stats") or {}).get("models") or {}
            lstages = dict(ledger.get("stages") or []) if ledger else {}
            for mname in ("land_cover_flair", "owl_ortho", "pools_sentinel2", "roof_imagery", "seg_ortho", "street_read", "tcd_trees"):
                if mname in mls:
                    st = mls[mname]
                    ml_agg[mname]["ran"] += 1
                    if st.get("cache_hit"):
                        ml_agg[mname]["cached"] += 1
                    if isinstance(st.get("wall_s"), (int, float)):
                        ml_agg[mname]["wall_s"].append(float(st["wall_s"]))
                    if isinstance(st.get("infer_s"), (int, float)):
                        ml_agg[mname]["infer_s"].append(float(st["infer_s"]))
                elif mname == "roof_imagery" and isinstance(lstages.get("roof_imagery"), (int, float)) and ledger and isinstance((ledger.get("output") or {}).get("roof_imagery"), dict):
                    ml_agg[mname]["ran"] += 1
                    ml_agg[mname]["wall_s"].append(float(lstages["roof_imagery"]))
                else:
                    ml_agg[mname]["missing"] += 1

        counts = {}
        if m:
            for k in ("buildings", "streets", "lots", "barriers", "trees", "shrubs", "props", "surfaces"):
                counts[k] = len(m.get(k) or [])
            counts["yards"] = sum(len(l.get("yards") or []) for l in (m.get("lots") or []))

        per_site.append({
            "id": sid,
            "macro": s["macro"],
            "type": s["type"],
            "country": s["country"],
            "build_ok": build_ok,
            "stage1_ok": s1_ok,
            "photos_ok": ph_ok,
            "plan_ok": pl_ok,
            "ortho": oinfo,
            "counts": counts,
            "posed_photos": posed_photos,
            "wall_s": {k: steps.get(k, {}).get("s") for k in ("build", "photos", "stage1", "plan")},
        })

    cov_summary = {}
    for k, vals in sorted(stage1_cov_vals.items()):
        mn, md = mean_med(vals)
        cov_summary[k] = {
            "n": len(vals),
            "mean": mn,
            "med": md,
            "min": round(min(vals), 4) if vals else None,
            "max": round(max(vals), 4) if vals else None,
            "top_sources": dict(stage1_cov_srcs[k].most_common(6)),
            "provenance_buckets": dict(prov_buckets.get(k, {})),
        }

    fill_summary = {}
    for k, d in sorted(fill_agg.items()):
        obs_mn, obs_md = mean_med(d["observed"])
        fill_mn, fill_md = mean_med(d["filled"])
        fill_summary[k] = {
            "n": len(d["observed"]),
            "direct_observed_mean": obs_mn,
            "stage2_fill_mean": fill_mn,
            "total_covered_mean": round((obs_mn or 0.0) + (fill_mn or 0.0), 4) if obs_mn is not None else None,
            "counts": {"observed": d["obs_n"], "filled": d["fill_n"], "missing": d["miss_n"]},
        }

    holdout_summary = {}
    for hname, metrics in sorted(holdout_agg.items()):
        holdout_summary[hname] = {}
        for mk, vals in sorted(metrics.items()):
            mn, md = mean_med(vals)
            holdout_summary[hname][mk] = {"n": len(vals), "mean": mn, "med": md, "min": round(min(vals), 4), "max": round(max(vals), 4)}

    photo_g_summary = {}
    for cls, d in sorted(photo_g_agg.items()):
        p_mn, p_md = mean_med(d["p2m"])
        m_mn, m_md = mean_med(d["m2p"])
        photo_g_summary[cls] = {"n": len(d["p2m"]), "p2m_mean": p_mn, "p2m_med": p_md, "m2p_mean": m_mn, "m2p_med": m_md}

    ml_summary = {}
    for mname, d in sorted(ml_agg.items()):
        w_mn, w_md = mean_med(d["wall_s"])
        i_mn, i_md = mean_med(d["infer_s"])
        ml_summary[mname] = {"ran": d["ran"], "cached": d["cached"], "missing": d["missing"], "wall_mean_s": w_mn, "wall_med_s": w_md, "infer_mean_s": i_mn}

    failing_sources = {}
    for sid, st in sorted(src_status.items()):
        bad = st.get("failed", 0) + st.get("timed_out", 0)
        if bad > 0:
            failing_sources[sid] = {"counts": dict(st), "example": src_fail_examples.get(sid, "")[:200]}

    wall_summary = {}
    for k, vals in sorted(stage_wall.items()):
        mn, md = mean_med(vals)
        wall_summary[k] = {"n": len(vals), "mean_s": mn, "med_s": md, "total_s": round(sum(vals), 1)}

    ledger_wall_summary = {}
    for k, vals in sorted(ledger_stage_wall.items()):
        mn, md = mean_med(vals)
        ledger_wall_summary[k] = {"n": len(vals), "mean_s": mn, "total_s": round(sum(vals), 1)}

    summary = {
        "counts": {
            "total": len(sites),
            "built": built_n,
            "stage1_ok": stage1_n,
            "photos_ok": photos_n,
            "plan_ok": plan_n,
        },
        "ortho_health": {
            "ok": ortho_ok,
            "missing_count": len(ortho_missing),
            "missing_sites": ortho_missing,
            "coarse_count": len(ortho_coarse),
            "coarse_sites": ortho_coarse,
        },
        "per_site": per_site,
        "direct_observed_coverage": cov_summary,
        "stage2_fill_split": fill_summary,
        "holdouts": holdout_summary,
        "photo_g": photo_g_summary,
        "photo_only_px": dict(photo_only_agg.most_common()),
        "ml_stats": ml_summary,
        "failing_sources": failing_sources,
        "plan_failures": plan_failures,
        "stage_wall_s": wall_summary,
        "ledger_stage_wall_s": ledger_wall_summary,
    }

    base = load_json(baseline_path) if baseline_path else None
    lines = []
    lines.append(f"=== SITES built={built_n}/{len(sites)} stage1={stage1_n}/{len(sites)} photos={photos_n}/{len(sites)} plan_ok={plan_n}/{len(sites)} ===")
    lines.append(f"=== ORTHO HEALTH ok={ortho_ok} missing={len(ortho_missing)} ({','.join(ortho_missing)}) coarse(<1500px)={len(ortho_coarse)} ===")
    lines.append("")
    lines.append("SITE         MACRO           TYPE                COUNTRY          ORTHO         BLD  STR  LOT  BAR  TREE  SHRB PROP  PH  BLD_S  STG1_S PLAN")
    for p in per_site:
        o = p["ortho"]
        ores = f"{o['width']}x{o['height']}" if o["present"] and o["width"] else "NONE"
        if o["coarse"]:
            ores += "*"
        c = p["counts"]
        ws = p["wall_s"]
        lines.append(
            f"{p['id']:12s} {p['macro']:15s} {p['type']:19s} {p['country']:16s} {ores:13s} "
            f"{c.get('buildings',0):4d} {c.get('streets',0):4d} {c.get('lots',0):4d} {c.get('barriers',0):4d} "
            f"{c.get('trees',0):5d} {c.get('shrubs',0):5d} {c.get('props',0):4d} {p['posed_photos']:3d} "
            f"{(ws.get('build') or 0):6.1f} {(ws.get('stage1') or 0):6.1f} {'OK' if p['plan_ok'] else 'FAIL'}"
        )

    lines.append("\n=== DIRECT-OBSERVED vs STAGE 2 FILL COVERAGE ===")
    b_fill = (base or {}).get("stage2_fill_split", {})
    for k, d in sorted(fill_summary.items()):
        obs = d["direct_observed_mean"]
        fl = d["stage2_fill_mean"]
        tot = d["total_covered_mean"]
        delta_str = ""
        if k in b_fill and b_fill[k].get("direct_observed_mean") is not None and obs is not None:
            d_obs = round(obs - b_fill[k]["direct_observed_mean"], 4)
            d_fl = round((fl or 0) - (b_fill[k].get("stage2_fill_mean") or 0), 4)
            delta_str = f"  [d_obs={d_obs:+.4f} d_fill={d_fl:+.4f}]"
        prov = prov_buckets.get(k, {})
        pstr = f"  prov={dict(prov)}" if prov else ""
        lines.append(f"  {k:28s} n={d['n']:2d}  obs={obs if obs is not None else -1:.4f}  fill={fl if fl is not None else -1:.4f}  tot={tot if tot is not None else -1:.4f}{delta_str}{pstr}")

    lines.append("\n=== ALL DIRECT-OBSERVED STAGE 1 FIELDS ===")
    b_cov = (base or {}).get("direct_observed_coverage", {})
    for k, d in sorted(cov_summary.items()):
        dstr = ""
        if k in b_cov and b_cov[k].get("mean") is not None and d["mean"] is not None:
            dstr = f"  [delta={d['mean'] - b_cov[k]['mean']:+.4f}]"
        lines.append(f"  {k:28s} n={d['n']:2d}  mean={d['mean'] if d['mean'] is not None else -1:.4f}  med={d['med'] if d['med'] is not None else -1:.4f}{dstr}  src={d['top_sources']}")

    lines.append("\n=== HOLDOUTS ===")
    b_ho = (base or {}).get("holdouts", {})
    for hname, metrics in sorted(holdout_summary.items()):
        n_val = next(iter(metrics.values()))["n"] if metrics else 0
        lines.append(f"  {hname} (n={n_val}):")
        for mk, mv in sorted(metrics.items()):
            dstr = ""
            if hname in b_ho and mk in b_ho[hname] and b_ho[hname][mk].get("mean") is not None:
                dstr = f"  [delta={mv['mean'] - b_ho[hname][mk]['mean']:+.4f}]"
            lines.append(f"    {mk:20s}: mean={mv['mean']:.4f} (min={mv['min']:.4f}, max={mv['max']:.4f}){dstr}")

    lines.append("\n=== PHOTO_G ===")
    b_pg = (base or {}).get("photo_g", {})
    for cls, d in sorted(photo_g_summary.items()):
        dstr = ""
        if cls in b_pg and b_pg[cls].get("p2m_mean") is not None and d["p2m_mean"] is not None:
            dp = d["p2m_mean"] - b_pg[cls]["p2m_mean"]
            dm = (d["m2p_mean"] or 0) - (b_pg[cls].get("m2p_mean") or 0)
            dstr = f"  [d_p2m={dp:+.4f} d_m2p={dm:+.4f}]"
        lines.append(f"  {cls:14s} n={d['n']:2d}  p2m={d['p2m_mean']} (med={d['p2m_med']})  m2p={d['m2p_mean']} (med={d['m2p_med']}){dstr}")

    lines.append("\n=== PHOTO_ONLY (untracked px) ===")
    for cls, px in photo_only_agg.most_common(15):
        lines.append(f"  {cls:28s}: {px}")

    lines.append("\n=== ML STATS & WALL TIMES ===")
    for mname, d in sorted(ml_summary.items()):
        lines.append(f"  {mname:20s}: ran={d['ran']:2d} cached={d['cached']:2d} missing={d['missing']:2d}  wall_mean={d['wall_mean_s']}s  infer_mean={d['infer_mean_s']}s")

    lines.append("\n=== STAGE WALL TIMES ===")
    for k, d in sorted(wall_summary.items()):
        lines.append(f"  {k:12s}: n={d['n']:2d} mean={d['mean_s']}s med={d['med_s']}s total={d['total_s']}s")

    lines.append("\n=== FAILING / TIMED OUT SOURCES ===")
    for sid, d in sorted(failing_sources.items()):
        lines.append(f"  {sid:36s}: {d['counts']}  ex={d['example']}")

    if plan_failures:
        lines.append("\n=== PLAN FAILURES ===")
        for pf in plan_failures:
            lines.append(f"  {pf['id']}: {pf['err']}")

    (wave_dir / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    (wave_dir / "summary.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print(f"wrote summary -> {wave_dir / 'summary.txt'}")
    return summary


def cmd_summarize(args):
    summarize(Path(args.sites), Path(args.wave_dir), Path(args.baseline) if args.baseline else None)


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)

    sp_s = sub.add_parser("sample")
    sp_s.add_argument("--exclude", required=True)
    sp_s.add_argument("--out", required=True)
    sp_s.add_argument("--seed", type=int, default=20261222)
    sp_s.set_defaults(func=cmd_sample)

    sp_r = sub.add_parser("run")
    sp_r.add_argument("--sites", required=True)
    sp_r.add_argument("--wave-dir", required=True)
    sp_r.add_argument("--parallel", type=int, default=2)
    sp_r.add_argument("--timeout", type=int, default=900)
    sp_r.add_argument("--only", default=None)
    sp_r.add_argument("--resume", action="store_true")
    sp_r.add_argument("--baseline", default=None)
    sp_r.set_defaults(func=cmd_run)

    sp_sum = sub.add_parser("summarize")
    sp_sum.add_argument("--sites", required=True)
    sp_sum.add_argument("--wave-dir", required=True)
    sp_sum.add_argument("--baseline", default=None)
    sp_sum.set_defaults(func=cmd_summarize)

    a = ap.parse_args()
    a.func(a)


if __name__ == "__main__":
    main()
