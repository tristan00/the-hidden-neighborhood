import json
import math
import os
import random
import shutil
import subprocess
import time
import tomllib
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(WORKSPACES[0]) if WORKSPACES else Path.cwd()
AUDITS_ROOT = ROOT / "out" / "audits"
STATE_PATH = Path(args.get("state_file", str(AUDITS_ROOT / "audit_state.json")))
HISTORY_PATH = AUDITS_ROOT / "history.jsonl"
TARGET_DIR = ROOT / "target"
HEADLESS_NOTE = "Run strictly headless (never open a GUI window or invoke GUI binaries without headless flags)."

MAP_AUDIT_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "structural_defects": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "title": {"type": "string"},
                    "category": {"type": "string"},
                    "severity": {"type": "string", "enum": ["critical", "major", "moderate"]},
                    "sites_affected": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "evidence": {"type": "string"},
                    "what_looks_wrong_vs_reality": {"type": "string"},
                },
                "required": ["title", "category", "severity", "sites_affected", "evidence", "what_looks_wrong_vs_reality"],
            },
        },
        "top_priorities": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": ["summary", "structural_defects", "top_priorities"],
}

GAMEPLAY_AUDIT_SCHEMA = {
    "type": "object",
    "properties": {
        "summary": {"type": "string"},
        "structural_defects": {
            "type": "array",
            "items": {
                "type": "object",
                "properties": {
                    "title": {"type": "string"},
                    "category": {"type": "string"},
                    "severity": {"type": "string", "enum": ["critical", "major", "moderate"]},
                    "sites_affected": {
                        "type": "array",
                        "items": {"type": "string"},
                    },
                    "evidence": {"type": "string"},
                    "why_loop_fails": {"type": "string"},
                },
                "required": ["title", "category", "severity", "sites_affected", "evidence", "why_loop_fails"],
            },
        },
        "top_priorities": {
            "type": "array",
            "items": {"type": "string"},
        },
    },
    "required": ["summary", "structural_defects", "top_priorities"],
}


def load_sites():
    with open(ROOT / "defs" / "site_list.toml", "rb") as f:
        return tomllib.load(f)["site"]


def load_state():
    if STATE_PATH.is_file():
        return json.loads(STATE_PATH.read_text(encoding="utf-8"))
    return {"run": 1, "used": [], "recent_countries": [], "recent_types": []}


def save_state(state):
    STATE_PATH.parent.mkdir(parents=True, exist_ok=True)
    STATE_PATH.write_text(json.dumps(state, indent=2), encoding="utf-8")


def append_history(entry):
    HISTORY_PATH.parent.mkdir(parents=True, exist_ok=True)
    with open(HISTORY_PATH, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")


def git_out(*git_args):
    r = subprocess.run(["git", *git_args], cwd=ROOT, capture_output=True, text=True)
    return r.stdout.strip() if r.returncode == 0 else ""


def sample_sites(sites, state, count, explicit_ids):
    if explicit_ids:
        by_id = {s["id"]: s for s in sites}
        picked = [by_id[sid] for sid in explicit_ids if sid in by_id]
        if not picked:
            raise ValueError(f"None of explicit site_ids found in defs/site_list.toml: {explicit_ids}")
        return picked
    picked = []
    batch_countries = set()
    batch_types = set()
    for _ in range(max(1, count)):
        used = set(state.get("used", []))
        pool = [s for s in sites if s["id"] not in used]
        if not pool:
            state["used"] = []
            pool = list(sites)
        recent_countries = set(state.get("recent_countries", [])[-10:]) | batch_countries
        recent_types = set(state.get("recent_types", [])[-5:]) | batch_types
        fresh_both = [s for s in pool if s["country"] not in recent_countries and s["type"] not in recent_types]
        fresh_batch_both = [s for s in pool if s["country"] not in batch_countries and s["type"] not in batch_types]
        fresh_country = [s for s in pool if s["country"] not in recent_countries]
        fresh_batch_country = [s for s in pool if s["country"] not in batch_countries]
        fresh_type = [s for s in pool if s["type"] not in recent_types]
        candidates = fresh_both or fresh_batch_both or fresh_country or fresh_batch_country or fresh_type or pool
        site = random.choice(candidates)
        picked.append(site)
        batch_countries.add(site["country"])
        batch_types.add(site["type"])
        state.setdefault("used", []).append(site["id"])
        state["recent_countries"] = (state.get("recent_countries", []) + [site["country"]])[-12:]
        state["recent_types"] = (state.get("recent_types", []) + [site["type"]])[-8:]
    return picked


def run_cmd(cmd, env=None, timeout=600):
    return subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True, timeout=timeout)


def find_vcvars64():
    for base in (Path(r"C:\Program Files (x86)\Microsoft Visual Studio"), Path(r"C:\Program Files\Microsoft Visual Studio")):
        if not base.is_dir():
            continue
        for p in sorted(base.glob("*/*/VC/Auxiliary/Build/vcvars64.bat"), reverse=True):
            if p.is_file():
                return p
    return None


def ensure_binaries(rebuild):
    t0 = time.monotonic()
    bins = {name: TARGET_DIR / "debug" / f"{name}.exe" for name in ("mapmaker", "hidden_kingdom", "sim")}
    if not rebuild and all(p.is_file() for p in bins.values()):
        return bins, True, 0.0
    env = {**os.environ, "CARGO_TARGET_DIR": str(TARGET_DIR)}
    cargo_cmd = "cargo build --offline --bin mapmaker --bin hidden_kingdom --bin sim"
    vcvars = None if shutil.which("link.exe") else find_vcvars64()
    if vcvars is not None:
        r = run_cmd(["cmd", "/c", f'call "{vcvars}" >nul && {cargo_cmd}'], env=env, timeout=900)
    else:
        r = run_cmd(cargo_cmd.split(), env=env, timeout=900)
    ok = r.returncode == 0 and all(p.is_file() for p in bins.values())
    if not ok:
        log(f"Binary build failed: {(r.stderr or r.stdout).strip()[-600:]}")
    return bins, ok, round(time.monotonic() - t0, 1)


def build_site(site, bins, out_root, rebuild_sites):
    t0 = time.monotonic()
    site_dir = (out_root / "sites" / site["id"]) if rebuild_sites else (ROOT / "out" / "sites" / site["id"])
    if not rebuild_sites and (site_dir / "map.json").is_file() and (site_dir / "game.json").is_file():
        return site_dir, True, "", 0.0
    site_dir.mkdir(parents=True, exist_ok=True)
    r = run_cmd([str(bins["mapmaker"]), "build", "--site", site["id"], "--out", str(site_dir)], timeout=900)
    err = ""
    ok = r.returncode == 0 and (site_dir / "map.json").is_file()
    if not ok:
        err = f"mapmaker build failed (exit {r.returncode}): {(r.stderr or r.stdout).strip()[-600:]}"
    elif not (site_dir / "game.json").is_file():
        g = run_cmd([str(bins["mapmaker"]), "game", str(site_dir)], timeout=300)
        ok = g.returncode == 0 and (site_dir / "game.json").is_file()
        if not ok:
            err = f"mapmaker game failed (exit {g.returncode}): {(g.stderr or g.stdout).strip()[-600:]}"
    if not ok:
        log(f"CRITICAL site build failure for {site['id']}: {err}")
    return site_dir, ok, err, round(time.monotonic() - t0, 1)


def bearing_deg(dx, dy):
    return math.degrees(math.atan2(dx, dy)) % 360.0


def render_ortho_preview(site_dir, out_png):
    tifs = sorted(site_dir.glob("*ortho*.tif*")) + sorted((site_dir / "rasters").glob("*ortho*.tif*") if (site_dir / "rasters").is_dir() else [])
    if not tifs:
        return False
    try:
        from PIL import Image
        im = Image.open(tifs[0]).convert("RGB")
        im.thumbnail((1280, 1280))
        im.save(out_png)
        return True
    except Exception:
        return False


def pick_streets(mp):
    streets = [s for s in mp.get("streets", []) if len(s.get("line", [])) >= 2]
    if not streets:
        return []
    def rank(s):
        k = (s.get("kind") or "").lower()
        tier = 0 if k in ("secondary", "tertiary", "primary", "commercial", "residential", "living_street") else (1 if k in ("unclassified", "pedestrian") else 2)
        a, b = s["line"][0], s["line"][1]
        seg_len = math.hypot(b[0] - a[0], b[1] - a[1])
        dist = math.hypot(a[0], a[1])
        return (tier, -min(seg_len, 40.0), dist)
    streets.sort(key=rank)
    chosen = []
    for s in streets:
        p0 = s["line"][0]
        if all(math.hypot(p0[0] - c["line"][0][0], p0[1] - c["line"][0][1]) > 45.0 for c in chosen):
            chosen.append(s)
        if len(chosen) >= 3:
            break
    return chosen


def pick_interiors(mp):
    bldgs = mp.get("buildings", [])
    interiors = mp.get("interiors", [])
    scored = []
    for it in interiors:
        bi = it.get("building")
        if bi is None or bi >= len(bldgs):
            continue
        rooms = sum(len(l.get("rooms", [])) for l in it.get("levels", []))
        furn = sum(len(l.get("furniture", [])) for l in it.get("levels", []))
        bkind = (bldgs[bi].get("kind") or "").lower()
        is_shop = bkind in ("retail", "commercial", "shop", "supermarket", "restaurant", "cafe")
        scored.append((is_shop, rooms, furn, bi))
    if not scored:
        return []
    picks = []
    res = [x for x in scored if not x[0] and x[1] >= 3]
    res.sort(key=lambda x: (-x[2], -x[1]))
    if res:
        picks.append(res[0][3])
    shops = [x for x in scored if x[0] and x[1] >= 1]
    shops.sort(key=lambda x: (-x[2], -x[1]))
    if shops and shops[0][3] not in picks:
        picks.append(shops[0][3])
    if not picks:
        scored.sort(key=lambda x: (-x[2], -x[1]))
        picks.append(scored[0][3])
    return picks[:2]


def prepare_map_bundle(site_entries, bins, bundle_dir, build_failures):
    bundle_dir.mkdir(parents=True, exist_ok=True)
    site_manifests = []
    telemetry = {}
    total_images = 0

    for site, site_dir in site_entries:
        sid = site["id"]
        sdir = bundle_dir / sid
        sdir.mkdir(parents=True, exist_ok=True)
        items = []
        site_tel = []

        def add_if_exists(path, label, group):
            p = Path(path)
            if p.is_file() and p.stat().st_size > 1024:
                items.append({"path": str(p), "group": group, "label": label})

        sheet_dir = sdir / "photos_sheet"
        sheet_dir.mkdir(parents=True, exist_ok=True)
        try:
            r = run_cmd([str(bins["mapmaker"]), "photos-sheet", str(site_dir), "--out", str(sheet_dir), "--label", sid], timeout=300)
            if r.returncode == 0:
                for p in sorted(sheet_dir.glob("*.png"))[:4]:
                    add_if_exists(p, f"{sid}: Real street photo vs matched 3D render ({p.stem})", "street_photo_comparison")
        except Exception as exc:
            log(f"{sid} photos-sheet skipped: {exc}")

        plan_png = sdir / "plan_topdown.png"
        try:
            run_cmd([str(bins["mapmaker"]), "plan", str(site_dir / "map.json"), str(plan_png)], timeout=120)
            add_if_exists(plan_png, f"{sid}: Generated top-down map plan", "aerial_and_plan")
        except Exception:
            pass

        ortho_png = sdir / "real_aerial_ortho.png"
        if render_ortho_preview(site_dir, ortho_png):
            add_if_exists(ortho_png, f"{sid}: Real aerial orthophoto reference", "aerial_and_plan")

        mp = json.loads((site_dir / "map.json").read_text(encoding="utf-8"))
        chosen_streets = pick_streets(mp)
        street_poses = []
        for idx, s in enumerate(chosen_streets):
            a, b = s["line"][0], s["line"][1]
            dx, dy = b[0] - a[0], b[1] - a[1]
            seg = max(math.hypot(dx, dy), 1e-6)
            nx, ny = -dy / seg, dx / seg
            mx, my = (a[0] + b[0]) / 2.0 + nx * 2.2, (a[1] + b[1]) / 2.0 + ny * 2.2
            yaw = bearing_deg(dx, dy)
            street_poses.append({"out": str(sdir / f"street_{idx + 1}.png"), "cam": [mx, my, yaw, -4.0, 1.7], "hour": 15.8})
        if chosen_streets:
            a, b = chosen_streets[0]["line"][0], chosen_streets[0]["line"][1]
            mx, my = (a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0
            yaw = bearing_deg(b[0] - a[0], b[1] - a[1])
            street_poses.append({"out": str(sdir / "street_night.png"), "cam": [mx, my, yaw, -4.0, 1.7], "hour": 22.5})
            street_poses.append({"out": str(sdir / "street_rain.png"), "cam": [mx, my, yaw, -4.0, 1.7], "hour": 15.8, "weather": "rain"})

        drain_poses = []
        for n in mp.get("networks", []):
            if n.get("kind") == "storm_drain" and n.get("nodes") and n.get("links"):
                best_l = max(n["links"], key=lambda lk: lk.get("size", 0.0))
                na, nb = n["nodes"][best_l["a"]], n["nodes"][best_l["b"]]
                dx, dy = nb["p"][0] - na["p"][0], nb["p"][1] - na["p"][1]
                if math.hypot(dx, dy) > 1.0:
                    yaw = bearing_deg(dx, dy)
                    z_cam = best_l.get("from_z", -1.5) + max(best_l.get("size", 0.4) * 0.45, 0.22)
                    drain_poses.append({"out": str(sdir / "underground_drain.png"), "cam": [na["p"][0], na["p"][1], yaw, -4.0, z_cam], "hour": 14.0, "absolute": True})
                    break

        exterior_poses = street_poses + drain_poses + [
            {"out": str(sdir / "oblique_sw.png"), "cam": [-95.0, -95.0, 45.0, -26.0, 42.0], "hour": 15.8},
            {"out": str(sdir / "oblique_ne.png"), "cam": [95.0, 95.0, 225.0, -26.0, 42.0], "hour": 15.8},
            {"out": str(sdir / "top_3d.png"), "cam": [0.0, 0.0, 0.0, -90.0, 120.0], "top": 260.0, "hour": 15.8},
        ]
        ext_json = sdir / "exterior_poses.json"
        ext_json.write_text(json.dumps(exterior_poses, indent=2), encoding="utf-8")
        try:
            r = run_cmd([str(bins["hidden_kingdom"]), str(site_dir), "--poses", str(ext_json), "--size", "1280x720", "--bench", "15"], timeout=360)
            if r.stdout.strip():
                site_tel.extend(r.stdout.strip().splitlines())
            if r.returncode != 0:
                site_tel.append(f"ERROR hidden_kingdom exterior exit={r.returncode}: {r.stderr.strip()[-300:]}")
        except Exception as exc:
            site_tel.append(f"ERROR hidden_kingdom exterior exception: {exc}")
        for p in exterior_poses:
            grp = "underground" if "underground" in Path(p["out"]).stem else "exterior_3d"
            add_if_exists(p["out"], f"{sid}: 3D view ({Path(p['out']).stem})", grp)

        indoor_poses = []
        for bi in pick_interiors(mp):
            fp_png = sdir / f"floorplan_b{bi}.png"
            cams_json = sdir / f"indoor_cams_b{bi}.json"
            try:
                r = run_cmd([str(bins["mapmaker"]), "floorplan", str(site_dir), str(bi), str(fp_png), "--json", str(cams_json)], timeout=120)
                if r.returncode == 0:
                    add_if_exists(fp_png, f"{sid}: Interior floorplan (building {bi})", "interiors")
                    if cams_json.is_file():
                        raw_cams = json.loads(cams_json.read_text(encoding="utf-8"))
                        for ci, c in enumerate(raw_cams[:2]):
                            kind = c.get("kind", "room")
                            out_p = sdir / f"indoor_b{bi}_r{ci}_{kind}.png"
                            indoor_poses.append({"out": str(out_p), "cam": c["cam"], "fov": c.get("fov", 72.0), "hour": 15.8})
                else:
                    site_tel.append(f"ERROR floorplan b{bi} exit={r.returncode}: {r.stderr.strip()[-200:]}")
            except Exception as exc:
                site_tel.append(f"ERROR floorplan b{bi} exception: {exc}")
        if indoor_poses:
            in_json = sdir / "indoor_poses.json"
            in_json.write_text(json.dumps(indoor_poses, indent=2), encoding="utf-8")
            try:
                r = run_cmd([str(bins["hidden_kingdom"]), str(site_dir), "--poses", str(in_json), "--size", "1280x720"], timeout=240)
                if r.stdout.strip():
                    site_tel.extend(r.stdout.strip().splitlines())
            except Exception as exc:
                site_tel.append(f"ERROR hidden_kingdom indoor exception: {exc}")
            for p in indoor_poses:
                add_if_exists(p["out"], f"{sid}: 3D interior room ({Path(p['out']).stem})", "interiors")

        telemetry[sid] = site_tel
        total_images += len(items)
        site_manifests.append({
            "site": {k: site[k] for k in ("id", "country", "region", "type", "lat", "lon")},
            "images": items,
            "render_telemetry": site_tel,
        })

    figure_items = []
    studio_dir = bundle_dir / "studio"
    studio_dir.mkdir(parents=True, exist_ok=True)
    empty_map = studio_dir / "map.json"
    lists = ["streets", "surfaces", "curbs", "lots", "buildings", "barriers", "trees", "props", "markings", "bridges", "wires"]
    empty_map.write_text(
        json.dumps({"meta": {"lat": 45.0, "lon": 0.0, "half_size": 30.0, "label": "studio", "curb_height": 0.0, "generated_by": "audit_workflow", "attribution": []}, **{k: [] for k in lists}}),
        encoding="utf-8",
    )
    for kind, dist, lift in [
        ("raccoon", 1.35, 0.42),
        ("red_fox", 1.55, 0.52),
        ("grey_squirrel", 0.85, 0.28),
        ("feral_pigeon", 0.70, 0.24),
        ("cat", 1.15, 0.36),
        ("dog", 1.65, 0.58),
        ("european_hedgehog", 0.72, 0.22),
        ("person", 2.8, 1.35),
    ]:
        fig_json = studio_dir / f"{kind}_fig.json"
        fig_json.write_text(
            json.dumps([{"kind": kind, "age_years": 30.0 if kind == "person" else 3.0, "height_m": 0.0, "mass_kg": 0.0, "position": [0.0, 0.0, 0.0], "yaw": 35.0, "speed": 1.1, "gait": "walk", "time": 0.3}]),
            encoding="utf-8",
        )
        out_p = bundle_dir / f"figure_{kind}_closeup.png"
        pose_json = studio_dir / f"{kind}_pose.json"
        pose_json.write_text(
            json.dumps([{"out": str(out_p), "cam": [dist * 0.8, dist * 0.6, bearing_deg(-dist * 0.8, -dist * 0.6), -12.0, lift], "hour": 15.8, "absolute": True}]),
            encoding="utf-8",
        )
        try:
            run_cmd([str(bins["hidden_kingdom"]), str(empty_map), "--poses", str(pose_json), "--figures", str(fig_json), "--size", "960x720"], timeout=180)
            if out_p.is_file() and out_p.stat().st_size > 1024:
                figure_items.append({"path": str(out_p), "group": "figure_closeup", "label": f"Mid-stride close-up figure render ({kind})"})
        except Exception as exc:
            log(f"figure closeup {kind} skipped: {exc}")

    total_images += len(figure_items)
    manifest = {
        "build_failures": build_failures,
        "sites": site_manifests,
        "shared_figure_closeups": figure_items,
    }
    manifest_path = bundle_dir / "manifest.json"
    manifest_path.write_text(json.dumps(manifest, indent=2), encoding="utf-8")
    return manifest_path, total_images, telemetry


def prepare_gameplay_pack(site_entries, bins, pack_dir):
    pack_dir.mkdir(parents=True, exist_ok=True)
    (pack_dir / "custom").mkdir(parents=True, exist_ok=True)
    shots = []

    for idx, (site, site_dir) in enumerate(site_entries):
        sid = site["id"]
        sdir = pack_dir / sid
        sdir.mkdir(parents=True, exist_ok=True)

        presets = [
            ("raccoon", "start", ["--shot", str(sdir / "play_start_0s.png@0.5"), "--press", "1.0:KeyW:2.0", "--shot", str(sdir / "play_start_3s.png@3.2"), "--press", "3.5:KeyM", "--shot", str(sdir / "play_start_map.png@4.0")]),
            ("red_fox", "homestead", ["--shot", str(sdir / "play_homestead.png@0.8"), "--press", "1.2:KeyR", "--shot", str(sdir / "play_homestead_act.png@2.0")]),
            ("feral_pigeon", "start", ["--shot", str(sdir / "play_bird_0s.png@0.6"), "--press", "0.8:Space:0.4", "--shot", str(sdir / "play_bird_fly.png@1.8")]),
            ("raccoon", "questing", ["--shot", str(sdir / "play_questing.png@0.8"), "--press", "1.2:KeyM", "--shot", str(sdir / "play_questing_map.png@1.8")]),
            ("raccoon", "warden_raid", ["--shot", str(sdir / "play_raid_hud.png@0.8"), "--press", "1.2:Digit6", "--press", "1.5:KeyY", "--press", "1.8:Semicolon", "--shot", str(sdir / "play_raid_ordered.png@2.5")]),
            ("raccoon", "ruler", ["--shot", str(sdir / "play_ruler_hud.png@0.8"), "--press", "1.2:KeyM", "--shot", str(sdir / "play_ruler_map.png@1.8")]),
        ]
        if idx > 0:
            presets = [presets[0], presets[2], presets[4]]
        for species, preset, extra in presets:
            try:
                r = run_cmd([str(bins["hidden_kingdom"]), str(site_dir), "--play", "--headless", "--as", species, "--preset", preset, "--size", "1280x720", *extra, "--quit-at", "4.5"], timeout=180)
                (sdir / f"run_{species}_{preset}.log").write_text(f"exit={r.returncode}\n{r.stdout}\n{r.stderr}", encoding="utf-8")
            except Exception as exc:
                (sdir / f"run_{species}_{preset}.log").write_text(f"error: {exc}", encoding="utf-8")
        for p in sorted(sdir.glob("play_*.png")):
            if p.stat().st_size > 1024:
                shots.append(str(p))

    out_p = pack_dir / "menu_main.png"
    try:
        run_cmd([str(bins["hidden_kingdom"]), "--headless", "--shot", str(out_p)], timeout=120)
        if out_p.is_file() and out_p.stat().st_size > 1024:
            shots.append(str(out_p))
    except Exception:
        pass

    site_lines = "\n".join(
        f"  - {s['id']} ({s['region']}, {s['country']}, {s['type']}): {sd}"
        for s, sd in site_entries
    )
    guide = (
        f"SCRIPTED PLAYTEST & API RUNNER GUIDE (Multi-Site Sample)\n"
        f"Sampled sites for this audit:\n{site_lines}\n\n"
        f"Binaries (run strictly headless; write any custom scripts/logs/shots ONLY inside {pack_dir / 'custom'}):\n"
        f"  sim:            {bins['sim']}\n"
        f"  hidden_kingdom: {bins['hidden_kingdom']}\n\n"
        f"Playable wildlife species (`kind` / `--as`):\n"
        f"  raccoon, red_fox, brown_rat, grey_squirrel, red_squirrel, fox_squirrel,\n"
        f"  virginia_opossum, european_hedgehog, striped_skunk, stone_marten, eurasian_badger,\n"
        f"  brushtail_possum, ringtail_possum, dog, cat, feral_pigeon, house_sparrow, carrion_crow\n\n"
        f"Start presets (`preset` / `--preset`):\n"
        f"  start, homestead, questing, warden_raid, warden_skirmish, ruler\n\n"
        f"1. CLOSED-LOOP REACTIVE API (recommended for real playtesting):\n"
        f"   {bins['sim']} <site_dir> --api\n"
        f"   Protocol: newline-delimited JSON on stdin -> one JSON reply line per request on stdout.\n"
        f"   Requests:\n"
        f"   - Stage a run (must be sent first):\n"
        f"     {{\"op\":\"stage\",\"spec\":{{\"start\":\"2025-07-01 05:00:00\",\"seed\":1,\"player\":{{\"kind\":\"raccoon\",\"at\":[0.0,0.0],\"name\":\"you\"}}}},\"preset\":\"start\"}}\n"
        f"     Reply: {{\"ok\":true,\"t\":...,\"bodies\":N}}\n"
        f"   - Advance simulation:\n"
        f"     {{\"op\":\"step\",\"ticks\":20,\"commands\":[\"steer 1 0 walk\"]}}\n"
        f"   - Observe world bodies:\n"
        f"     {{\"op\":\"observe\"}}\n"
        f"   - Inspect player state, slots, skills, quests, kingdoms, journal, chronicle:\n"
        f"     {{\"op\":\"debug\"}}\n\n"
        f"2. VALID `sim` COMMANDS (for `--api` `commands` and `--play --press SECS:CMD`):\n"
        f"   Movement & basics:\n"
        f"     steer <x> <y> <still|sneak|walk|run>\n"
        f"     jump | drop | eat | drink | knock | swipe | threaten | greet | vocal | carry | stash | skip\n"
        f"   Dens, kingdoms & quests:\n"
        f"     claim_den | fortify | join_kingdom <k_idx> | leave_kingdom | accept_quest <k_idx>\n"
        f"     join_campaign <campaign_id> | start_campaign <skirmish|raid|defence> <target_k_idx>\n"
        f"     set_diplomacy <target_k_idx> <peace|tense|war>\n"
        f"   Tactical band orders:\n"
        f"     band_move <all|heavy|agile> <follow|advance|charge|hold|fallback|flank|loot>\n"
        f"     band_move <all|heavy|agile> move_to <x> <y>\n"
        f"     band_formation <all|heavy|agile> <loose|line|circle|wedge>\n"
        f"     band_stance <all|heavy|agile> <engage|stealth>\n\n"
        f"3. HEADLESS VISUAL + HUD INTERACTIVE PLAYTEST (`hidden_kingdom`):\n"
        f"   {bins['hidden_kingdom']} <site_dir> --play --headless --as <species> [--preset <preset>] [--hour <H>] [--weather <NAME>] --size 1280x720 [--press <SECS:KEY[:HOLD]>]... [--shot <FILE.png@SECS>]... [--quit-at <SECS>]\n"
    )
    guide_path = pack_dir / "runner_guide.txt"
    guide_path.write_text(guide, encoding="utf-8")
    return guide_path, shots


async def run_map_audit(run_label, site_entries, manifest_path):
    site_desc = ", ".join(f"`{s['id']}` ({s['region']}, {s['country']}, `{s['type']}`)" for s, _ in site_entries)
    prompt = (
        f"You are the BLIND READ-ONLY MAP REALISM & VISUAL DEFECT AUDITOR ({run_label}) across {len(site_entries)} diverse sampled neighborhoods: {site_desc}.\n\n"
        f"HARD BLINDNESS & READ-ONLY RULES (ZERO EXCEPTIONS):\n"
        f"- You are STRICTLY FORBIDDEN from reading ANY source code, Rust files, TOML defs, Python scripts, JSON schemas, or `map.json`.\n"
        f"- Read ONLY `{manifest_path}` and the image files listed inside it.\n"
        f"- PURE DEFECT EXTRACTION ONLY: Do NOT give a letter grade or score. Judge strictly against real-world street photography, real home interiors, real animals/people, and commercial 3D games. NEVER rationalize or praise amateur/toy/blocky visuals.\n\n"
        f"WHAT TO AUDIT (PRIORITIZE CROSS-SITE SYSTEMIC DEFECTS OVER SINGLE-MAP QUIRKS):\n"
        f"1. **Realism & object completeness:** Compare real street photos & aerials against 3D renders (day, night, rain, underground drain, oblique, top-down). List missing or wrong objects and infrastructure (roofs, windows, storefronts, overhead utility poles/wires, streetlights, storm drains/manholes, curb-parked cars, driveways, fences/walls/hedges, yard clutter, signage, foliage species, water).\n"
        f"2. **Neighborhood feel, materials, lighting & performance telemetry:** Call out flat plastic textures, pixelated close-ups, crushed shadows, night/rain flaws, underground sky leaks, stray markings, slope/plinth/staircase/curb/collision defects, AND any excessive triangle counts, slow frame times, or clipped pixels reported in `render_telemetry`.\n"
        f"3. **Indoor rooms & figure close-ups:** Inspect the interior room renders/floorplans and all 8 mid-stride wildlife/bird/person close-ups. Call out boxy furniture, Backrooms-like empty rooms, seam/lighting errors, and toy/blocky/pinched animal, bird, or human geometry/skinning.\n\n"
        f"List and rank ALL concrete structural defects (noting which sampled sites show each defect) and the top 2-3 highest-leverage systemic priorities."
    )
    a = agent(prompt=prompt, schema=MAP_AUDIT_SCHEMA, role=f"Map Audit ({len(site_entries)} sites)", type_name="research", workspace="inherit")
    res = await a
    return res, a.conversation_id


async def run_gameplay_audit(run_label, site_entries, guide_path, shots):
    site_desc = ", ".join(f"`{s['id']}` ({s['country']}, `{s['type']}`)" for s, _ in site_entries)
    shots_list = "\n".join(f"- `{s}`" for s in shots) if shots else "- (none pre-captured)"
    prompt = (
        f"You are the READ-ONLY GAMEPLAY LOOP DEFECT AUDITOR ({run_label}) across {len(site_entries)} diverse sampled neighborhoods: {site_desc}.\n\n"
        f"HARD SCOPE & READ-ONLY RULES (ZERO EXCEPTIONS):\n"
        f"- Do NOT edit any repository files. Write any custom playtest scripts, traces, or screenshots ONLY inside `{guide_path.parent / 'custom'}`.\n"
        f"- NO CODE OR DATA ACCESS BEYOND THE RUNNERS & API: You are STRICTLY FORBIDDEN from reading `crates/`, `defs/`, `sources/`, `tools/`, `map.json`, or `game.json`.\n"
        f"- You MAY ONLY read: `GAME_DESIGN.md`, `{guide_path}`, the screenshots listed below, and outputs/screenshots from runner/API playtests you execute yourself.\n"
        f"- {HEADLESS_NOTE}\n\n"
        f"PRE-CAPTURED PLAYTEST SCREENSHOTS:\n{shots_list}\n\n"
        f"WHAT TO AUDIT (PURE DEFECT EXTRACTION — NO GRADES OR SCORES):\n"
        f"1. Inspect the pre-captured screenshots across all sampled sites, species (`raccoon`, `red_fox`, `feral_pigeon`), presets, and launcher menus.\n"
        f"2. Write and run 2-4 focused custom playtests across at least 2 sampled sites (inside `custom/` per `{guide_path}`): include at least one closed-loop reactive playtest via `sim --api` testing real survival/traversal (including building entry, underground drains, bird flight, foraging/water, den homesteading, quests, kingdoms, and band orders) plus headless visual/HUD runs via `hidden_kingdom --play --headless`.\n"
        f"3. List and rank ALL concrete structural gameplay, traversal, simulation, and UX/HUD defects against `GAME_DESIGN.md` without grading or softening."
    )
    a = agent(prompt=prompt, schema=GAMEPLAY_AUDIT_SCHEMA, role=f"Gameplay Audit ({len(site_entries)} sites)", type_name="self", workspace="inherit")
    res = await a
    return res, a.conversation_id


def render_audit_md(title, run_id, head, site_entries, audit_data, detail_key, build_failures=None, telemetry=None):
    lines = [
        f"# {title}",
        "",
        f"- **Run ID:** `{run_id}`",
        f"- **Git HEAD:** `{head}`",
        "- **Sampled Sites:** " + ", ".join(f"`{s['id']}` ({s['region']}, {s['country']}, `{s['type']}`)" for s, _ in site_entries),
        "",
    ]
    if build_failures:
        lines.extend(["## Build Failures (CRITICAL)", ""])
        for bf in build_failures:
            lines.append(f"- `{bf['site']}`: {bf['error']}")
        lines.append("")
    if telemetry:
        lines.extend(["## Render Telemetry", ""])
        for sid, tel_lines in telemetry.items():
            lines.append(f"### `{sid}`")
            for tl in tel_lines[:12]:
                lines.append(f"- {tl}")
            lines.append("")
    lines.extend([
        "## Summary",
        "",
        audit_data.get("summary", "").strip(),
        "",
        "## Top Priorities",
        "",
    ])
    for idx, pri in enumerate(audit_data.get("top_priorities", []), 1):
        lines.append(f"{idx}. {pri}")
    lines.extend(["", "## Ranked Structural Defects", ""])
    for idx, d in enumerate(audit_data.get("structural_defects", []), 1):
        sites_str = ", ".join(f"`{x}`" for x in d.get("sites_affected", [])) or "general"
        lines.extend([
            f"### {idx}. [{d.get('severity', 'major').upper()}] {d.get('title', '')}",
            f"- **Category:** {d.get('category', '')}",
            f"- **Sites Affected:** {sites_str}",
            f"- **Evidence:** {d.get('evidence', '')}",
            f"- **Why It Fails:** {d.get(detail_key, '')}",
            "",
        ])
    return "\n".join(lines).rstrip() + "\n"


sites = load_sites()
state = load_state()
run_num = int(state.get("run", 1))
sites_per_run = int(args.get("sites_per_run", 3))
explicit_ids = args.get("site_ids") or []
rebuild_binaries = bool(args.get("rebuild_binaries", True))
rebuild_sites = bool(args.get("rebuild_sites", True))

t0 = time.monotonic()
head = git_out("rev-parse", "--short", "HEAD")
stamp = datetime.now(timezone.utc).strftime("%Y%m%d_%H%M%S")
run_id = f"audit_{run_num:03d}_{stamp}_{head}"
run_root = AUDITS_ROOT / run_id
run_root.mkdir(parents=True, exist_ok=True)

picked_sites = sample_sites(sites, state, sites_per_run, explicit_ids)
if not explicit_ids:
    state["run"] = run_num + 1
    save_state(state)

phase(f"Audit {run_id}: Baseline ({len(picked_sites)} sites)")
log("Sampled sites: " + ", ".join(f"{s['id']} ({s['country']}, {s['type']})" for s in picked_sites))
bins, bins_ok, bins_s = ensure_binaries(rebuild_binaries)
if not bins_ok:
    raise RuntimeError("Baseline binary build failed")

site_entries = []
build_failures = []
build_s_total = 0.0
for s in picked_sites:
    sdir, ok, err, bs = build_site(s, bins, run_root, rebuild_sites)
    build_s_total += bs
    if ok:
        site_entries.append((s, sdir))
    else:
        build_failures.append({"site": s["id"], "error": err})

if build_failures:
    fail_summary = "; ".join(f"{f['site']}: {f['error']}" for f in build_failures)
    (run_root / "build_failures.json").write_text(json.dumps(build_failures, indent=2), encoding="utf-8")
    raise RuntimeError(f"CRITICAL: {len(build_failures)}/{len(picked_sites)} sampled site builds failed: {fail_summary}")

manifest_path, img_count, telemetry = prepare_map_bundle(site_entries, bins, run_root / "map_bundle", build_failures)
guide_path, gp_shots = prepare_gameplay_pack(site_entries, bins, run_root / "gameplay_pack")
log(f"Prepared {len(site_entries)}/{len(picked_sites)} sites in {bins_s + build_s_total:.1f}s | map images={img_count} | gameplay shots={len(gp_shots)}")

phase(f"Audit {run_id}: Read-Only Dual Audits")
audit_results = await parallel(
    ["map", "gameplay"],
    lambda kind, rl=run_id, se=site_entries, mp=manifest_path, gp=guide_path, gs=gp_shots: (
        run_map_audit(rl, se, mp) if kind == "map" else run_gameplay_audit(rl, se, gp, gs)
    ),
)
(map_audit, map_cid), (gameplay_audit, gameplay_cid) = audit_results

phase(f"Audit {run_id}: Write Reports")
map_json_path = run_root / "map_audit.json"
map_md_path = run_root / "map_audit.md"
gp_json_path = run_root / "gameplay_audit.json"
gp_md_path = run_root / "gameplay_audit.md"

map_json_path.write_text(json.dumps(map_audit, indent=2), encoding="utf-8")
gp_json_path.write_text(json.dumps(gameplay_audit, indent=2), encoding="utf-8")
map_md = render_audit_md("Blind Map Realism & Visual Defect Audit", run_id, head, site_entries, map_audit, "what_looks_wrong_vs_reality", build_failures=build_failures, telemetry=telemetry)
gp_md = render_audit_md("Scripted Gameplay Loop Defect Audit", run_id, head, site_entries, gameplay_audit, "why_loop_fails")
map_md_path.write_text(map_md, encoding="utf-8")
gp_md_path.write_text(gp_md, encoding="utf-8")

(AUDITS_ROOT / "latest_map_audit.md").write_text(map_md, encoding="utf-8")
(AUDITS_ROOT / "latest_gameplay_audit.md").write_text(gp_md, encoding="utf-8")

append_history({
    "run_id": run_id,
    "head": head,
    "elapsed_s": round(time.monotonic() - t0, 1),
    "sites": [{k: s[k] for k in ("id", "country", "region", "type")} for s, _ in site_entries],
    "map_audit": {"conversation_id": map_cid, "md": str(map_md_path), "json": str(map_json_path), "defects": len(map_audit.get("structural_defects", [])), "top_priorities": map_audit.get("top_priorities")},
    "gameplay_audit": {"conversation_id": gameplay_cid, "md": str(gp_md_path), "json": str(gp_json_path), "defects": len(gameplay_audit.get("structural_defects", [])), "top_priorities": gameplay_audit.get("top_priorities")},
})

log(f"Map Audit Report: {map_md_path}")
log(f"Map Top Priorities: {map_audit.get('top_priorities')}")
log(f"Gameplay Audit Report: {gp_md_path}")
log(f"Gameplay Top Priorities: {gameplay_audit.get('top_priorities')}")
log(f"Latest aliases updated: {AUDITS_ROOT / 'latest_map_audit.md'} & {AUDITS_ROOT / 'latest_gameplay_audit.md'}")
