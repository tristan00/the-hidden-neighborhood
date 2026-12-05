import argparse
import json
import os
import subprocess
import sys
import time
from collections import Counter
from concurrent.futures import ThreadPoolExecutor, as_completed
from datetime import datetime
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
IMG_EVAL_SRC = Path(os.environ.get("IMAGE_EVAL_SRC", r"D:\image_eval\src"))
if IMG_EVAL_SRC.exists():
    sys.path.insert(0, str(IMG_EVAL_SRC))

import config
import corpus
import interior_ref
import render as render_mod
import sources

DEFAULT_CORPUS = HERE / "corpus_20.json"
DEFAULT_VLM = HERE / "vlm_tier1.json"

STREET_EXTRACTORS = [
    "seg_street",
    "facade_parse",
    "place_pulse",
    "minc_material",
    "detect_open",
    "depth",
    "embed",
    "streetclip",
    "dreamsim",
]
AERIAL_EXTRACTORS = ["seg_aerial", "detect_open", "embed", "dreamsim"]
INTERIOR_EXTRACTORS = [
    "seg_indoor",
    "detect_open",
    "embed",
    "dreamsim",
    "minc_material",
    "home_decor",
    "room_cls",
    "interior_style",
]


def _default_work_dir() -> Path:
    base = Path(
        os.environ.get("HIDDEN_NEIGHBORHOOD_DATA")
        or os.environ.get("URBAN_LIFE_DATA")
        or (Path(os.environ.get("LOCALAPPDATA", ".")) / "hidden_neighborhood")
    )
    return base / "visual_eval_v4"


def _default_interior_ref_dir(work: Path) -> Path:
    env_dir = os.environ.get("HIDDEN_NEIGHBORHOOD_DATA") or os.environ.get("URBAN_LIFE_DATA")
    if env_dir:
        return Path(env_dir) / "interior_reference"
    return work.parent / "interior_reference"


def _mean(vals: list[float]) -> float | None:
    return round(sum(vals) / len(vals), 4) if vals else None


def _print_timing_table(title: str, rows: list[dict[str, Any]], extra: dict[str, Any] | None = None) -> None:
    print(f"\n=== {title} ===", flush=True)
    print(f"{'stage':22s} {'load_s':>7s} {'infer_s':>8s} {'tot_s':>7s} {'items':>6s} {'hits':>5s} {'ms/it':>7s} {'vram':>6s}  model", flush=True)
    tot_load = 0.0
    tot_inf = 0.0
    for r in rows:
        tot_load += float(r.get("load_s", 0.0))
        tot_inf += float(r.get("infer_s", 0.0))
        print(
            f"{str(r.get('stage', ''))[:22]:22s} "
            f"{float(r.get('load_s', 0.0)):7.2f} "
            f"{float(r.get('infer_s', 0.0)):8.2f} "
            f"{float(r.get('total_s', 0.0)):7.2f} "
            f"{int(r.get('items', 0)):6d} "
            f"{int(r.get('cache_hits', 0)):5d} "
            f"{float(r.get('ms_per_item', 0.0)):7.1f} "
            f"{float(r.get('peak_vram_gb', 0.0)):5.2f}G  "
            f"{r.get('model', '')}",
            flush=True,
        )
    print(f"{'TOTAL':22s} {tot_load:7.2f} {tot_inf:8.2f} {tot_load + tot_inf:7.2f}", flush=True)
    if extra:
        print("extra: " + ", ".join(f"{k}={v}" for k, v in extra.items()), flush=True)


def build_modes(
    street_rows: list[dict[str, Any]],
    aerial_rows: list[dict[str, Any]],
    interior_rows: list[dict[str, Any]],
    coherence_rows: list[dict[str, Any]],
) -> dict[str, dict[str, Any]]:
    return {
        "street": {
            "kind": "pair",
            "rows": street_rows,
            "extractors": list(STREET_EXTRACTORS),
            "detect_labels": config.EXTERIOR_LABELS,
            "zero_shot_groups": config.EXTERIOR_ZERO_SHOT,
            "streetclip_groups": config.STREETCLIP_VIBE_GROUPS,
            "vlm_tasks": config.VLM_TASKS_PAIR_STREET,
        },
        "aerial": {
            "kind": "pair",
            "rows": aerial_rows,
            "extractors": list(AERIAL_EXTRACTORS),
            "detect_labels": ["house", "road", "driveway", "tree", "swimming pool", "lawn", "parking lot", "warehouse"],
            "zero_shot_groups": {"roof_material": config.EXTERIOR_ZERO_SHOT["roof_material"]},
            "vlm_tasks": config.VLM_TASKS_PAIR_AERIAL,
        },
        "interior": {
            "kind": "single",
            "rows": interior_rows,
            "extractors": list(INTERIOR_EXTRACTORS),
            "detect_labels": config.INTERIOR_LABELS,
            "zero_shot_groups": config.INTERIOR_ZERO_SHOT,
            "home_decor_groups": config.INTERIOR_STYLE_PROMPTS,
            "vlm_tasks": config.VLM_TASKS_INTERIOR,
        },
        "coherence": {
            "kind": "multi",
            "rows": coherence_rows,
            "extractors": [],
            "vlm_tasks": config.VLM_TASKS_BUILDING_COHERENCE,
        },
    }


def _vlm_summary(records: list[dict[str, Any]], task: str, score_keys: list[str], bool_key: str | None = None) -> dict[str, Any]:
    parsed_rows = []
    for r in records:
        p = (r.get("vlm_tier1") or {}).get(task, {}).get("parsed")
        if isinstance(p, dict):
            parsed_rows.append(p)
    n_total = len(records)
    n_valid = len(parsed_rows)
    tags: Counter[str] = Counter()
    for p in parsed_rows:
        for t in set(str(x).strip().lower() for x in (p.get("defect_tags") or []) if str(x).strip()):
            tags[t] += 1
    out: dict[str, Any] = {
        "n": n_valid,
        "schema_valid_rate": round(n_valid / max(n_total, 1), 4),
        "defect_rates": {k: round(v / max(n_valid, 1), 4) for k, v in tags.most_common()},
    }
    for k in score_keys:
        out[k] = _mean([float(p[k]) for p in parsed_rows if isinstance(p.get(k), (int, float)) and not isinstance(p.get(k), bool)])
    if bool_key:
        vals = [1.0 if p.get(bool_key) else 0.0 for p in parsed_rows if isinstance(p.get(bool_key), bool)]
        out[f"{bool_key}_rate"] = _mean(vals)
    return out


def _pair_cv_summary(records: list[dict[str, Any]], extractors: list[str]) -> dict[str, Any]:
    out: dict[str, Any] = {"n": len(records), "composite": _mean([float(r["score"]) for r in records if isinstance(r.get("score"), (int, float))])}
    for ext in extractors:
        rows = [r.get("cv_metrics", {}).get(ext) for r in records]
        rows = [x for x in rows if isinstance(x, dict)]
        if not rows:
            continue
        sec: dict[str, Any] = {}
        scalar_keys = sorted({k for x in rows for k, v in x.items() if isinstance(v, (int, float)) and not isinstance(v, bool)})
        for k in scalar_keys:
            sec[k] = _mean([float(x[k]) for x in rows if isinstance(x.get(k), (int, float)) and not isinstance(x.get(k), bool)])
        bool_keys = sorted({k for x in rows for k, v in x.items() if isinstance(v, bool)})
        for k in bool_keys:
            sec[k] = _mean([1.0 if x[k] else 0.0 for x in rows if isinstance(x.get(k), bool)])
        if any(isinstance(x.get("zero_shot"), dict) for x in rows):
            zs_groups = sorted({g for x in rows for g in (x.get("zero_shot") or {})})
            sec["zero_shot_match"] = {
                g: _mean([1.0 if x["zero_shot"][g].get("match") else 0.0 for x in rows if g in (x.get("zero_shot") or {})])
                for g in zs_groups
            }
        if any(isinstance(x.get("per_axis"), dict) for x in rows):
            axes = sorted({a for x in rows for a in (x.get("per_axis") or {})})
            sec["axes"] = {
                a: {
                    m: _mean([float(x["per_axis"][a][m]) for x in rows if a in (x.get("per_axis") or {}) and isinstance(x["per_axis"][a].get(m), (int, float))])
                    for m in ("real", "render", "delta")
                }
                for a in axes
            }
        out[ext] = sec
    return out


def _interior_summary(records: list[dict[str, Any]], interior_vs_real: dict[str, Any]) -> dict[str, Any]:
    room_matches = []
    plain_probs = []
    minc_counts: Counter[str] = Counter()
    for r in records:
        cv = r.get("cv") or {}
        rc = (cv.get("room_cls") or {}).get("top_label")
        meta_rt = str((r.get("meta") or {}).get("room_type", "")).lower().replace(" ", "_")
        if rc and meta_rt:
            room_matches.append(1.0 if str(rc).lower() == meta_rt else 0.0)
        hd = ((cv.get("home_decor") or {}).get("zero_shot") or {}).get("interior_style") or {}
        if "plain basic unfurnished 3d room" in hd:
            plain_probs.append(float(hd["plain basic unfurnished 3d room"]))
        ml = (cv.get("minc_material") or {}).get("top_label")
        if ml:
            minc_counts[str(ml)] += 1
    return {
        "n": len(records),
        "room_cls_acc": _mean(room_matches),
        "home_decor_plain_3d": _mean(plain_probs),
        "minc_top_materials": dict(minc_counts.most_common(10)),
        "interior_vs_real": interior_vs_real,
    }


def _audit_summary(audits: dict[str, Any]) -> dict[str, Any]:
    tot_b = sum(int(v.get("buildings_audited", 0)) for v in audits.values())
    w_match = sum(int(v.get("buildings_audited", 0)) * float(v.get("storey_match_rate", 0.0)) for v in audits.values())
    rates = [float(v["storey_match_rate"]) for v in audits.values() if isinstance(v.get("storey_match_rate"), (int, float))]
    return {
        "sites": len(audits),
        "buildings_total": tot_b,
        "storey_match_weighted": round(w_match / tot_b, 4) if tot_b else None,
        "storey_match_unweighted": _mean(rates),
    }


def summarize_and_verify(
    by_mode: dict[str, list[dict[str, Any]]],
    interior_vs_real: dict[str, Any],
    coherence_audits: dict[str, Any],
    run_dir: Path,
    vlm_enabled: bool,
) -> dict[str, Any]:
    street = _pair_cv_summary(by_mode.get("street", []), STREET_EXTRACTORS)
    aerial = _pair_cv_summary(by_mode.get("aerial", []), AERIAL_EXTRACTORS)
    interior = _interior_summary(by_mode.get("interior", []), interior_vs_real)
    coherence: dict[str, Any] = {"n": len(by_mode.get("coherence", [])), "audit": _audit_summary(coherence_audits)}

    for name, sec in (("street", street), ("aerial", aerial)):
        rp = run_dir / f"{name}_retrieval.json"
        if rp.exists():
            sec["retrieval"] = json.loads(rp.read_text(encoding="utf-8"))

    if vlm_enabled:
        street["vlm"] = _vlm_summary(by_mode.get("street", []), "street_diff", ["geometry_score", "appearance_score", "overall_score"])
        aerial["vlm"] = _vlm_summary(by_mode.get("aerial", []), "aerial_diff", ["footprint_score", "ground_cover_score", "overall_score"])
        interior["vlm"] = _vlm_summary(by_mode.get("interior", []), "interior_coherence", ["coherence_score", "realism_score"])
        coherence["vlm"] = _vlm_summary(by_mode.get("coherence", []), "building_coherence", ["same_building_score"], bool_key="likely_same_building")

    missing: list[str] = []
    if street["n"] == 0:
        missing.append("street:records")
    for ext in STREET_EXTRACTORS:
        if ext not in street:
            missing.append(f"street:{ext}")
    if aerial["n"] == 0:
        missing.append("aerial:records")
    for ext in AERIAL_EXTRACTORS:
        if ext not in aerial:
            missing.append(f"aerial:{ext}")
    if interior["n"] == 0:
        missing.append("interior:records")
    else:
        present_int = {k for r in by_mode.get("interior", []) for k in (r.get("cv") or {})}
        for ext in INTERIOR_EXTRACTORS:
            if ext not in present_int:
                missing.append(f"interior:{ext}")
        if not interior_vs_real:
            missing.append("interior:interior_vs_real")
    if coherence["audit"]["buildings_total"] == 0:
        missing.append("coherence:storey_audit")
    if vlm_enabled:
        for mode_name, sec in (("street", street), ("aerial", aerial), ("interior", interior), ("coherence", coherence)):
            if (sec.get("vlm") or {}).get("n", 0) == 0:
                missing.append(f"{mode_name}:vlm")

    summary = {"street": street, "aerial": aerial, "interior": interior, "coherence": coherence, "vlm_enabled": vlm_enabled, "missing": missing}
    (run_dir / "summary.json").write_text(json.dumps(summary, indent=2), encoding="utf-8")
    if missing:
        raise RuntimeError("incomplete evaluation; missing metrics: " + ", ".join(missing))
    return summary


def _print_summary(summary: dict[str, Any]) -> None:
    st, ae, it, co = summary["street"], summary["aerial"], summary["interior"], summary["coherence"]
    print("\n=== Summary ===", flush=True)
    print(
        f"street (n={st['n']}): composite={st['composite']} dino={st['embed']['dino_cos']} "
        f"streetclip={st['streetclip']['cos']} surface_feel={st['streetclip']['zero_shot_match'].get('surface_feel')} "
        f"pp_mae={st['place_pulse']['mae']} owl_f1={st['detect_open']['presence_f1']}",
        flush=True,
    )
    print(f"aerial (n={ae['n']}): composite={ae['composite']} seg_iou={ae['seg_aerial']['mean_iou']} dino={ae['embed']['dino_cos']}", flush=True)
    print(f"interior (n={it['n']}): plain_3d={it['home_decor_plain_3d']} room_cls={it['room_cls_acc']}", flush=True)
    print(
        f"coherence (n={co['n']}): storey_w={co['audit']['storey_match_weighted']} "
        f"storey_u={co['audit']['storey_match_unweighted']} buildings={co['audit']['buildings_total']}",
        flush=True,
    )
    if summary.get("vlm_enabled"):
        print(
            f"vlm: street={st['vlm']['overall_score']} aerial={ae['vlm']['overall_score']} "
            f"interior={it['vlm']['coherence_score']} coherence_pass={co['vlm']['likely_same_building_rate']}",
            flush=True,
        )


def _prepare_run(args: argparse.Namespace, work: Path, run_dir: Path) -> dict[str, Any]:
    t_all0 = time.perf_counter()
    cpath = Path(args.corpus)
    sites = json.loads(cpath.read_text(encoding="utf-8"))
    if args.limit:
        sites = sites[: args.limit]

    work.mkdir(parents=True, exist_ok=True)
    render_root = run_dir / "renders"
    area_root = (work / "sites") if args.reuse_areas else render_root
    snapped_path = work / "snapped_sites.json"
    snapped_cache: dict[str, dict[str, Any]] = json.loads(snapped_path.read_text(encoding="utf-8")) if snapped_path.exists() else {}

    def fetch_site_inputs(
        raw_site: dict[str, Any],
    ) -> tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str, dict[str, float]]:
        ft: dict[str, float] = {}
        t0 = time.perf_counter()
        site = dict(snapped_cache.get(raw_site["id"], raw_site))
        if raw_site["id"] not in snapped_cache:
            site = sources.snap_site_to_street(raw_site)
        ft["snap_s"] = round(time.perf_counter() - t0, 3)

        t0 = time.perf_counter()
        st_photos = sources.fetch_street_photos(site, work / "photos", max_photos=args.max_street, vary_angles=True)
        ft["street_photos_s"] = round(time.perf_counter() - t0, 3)

        t0 = time.perf_counter()
        ae_photo = sources.fetch_aerial_photo(site, work / "photos")
        ft["aerial_photo_s"] = round(time.perf_counter() - t0, 3)

        if st_photos:
            site["size_m"] = render_mod.adaptive_size_m(st_photos, float(site.get("size_m", 250.0)))

        t0 = time.perf_counter()
        err = ""
        try:
            render_mod.ensure_area(site, area_root)
        except Exception as exc:
            err = str(exc)[:300]
        ft["area_describer_s"] = round(time.perf_counter() - t0, 3)
        return site, st_photos, ae_photo, err, ft

    t_fetch0 = time.perf_counter()
    fetched: dict[str, tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str, dict[str, float]]] = {}
    with ThreadPoolExecutor(max_workers=max(1, int(args.workers))) as ex:
        futs = {ex.submit(fetch_site_inputs, s): s["id"] for s in sites}
        for done, fut in enumerate(as_completed(futs), 1):
            sid = futs[fut]
            site, st_p, ae_p, err, ft = fut.result()
            fetched[sid] = (site, st_p, ae_p, err, ft)
            snapped_cache[sid] = site
            if done % 10 == 0 or done == len(sites):
                snapped_path.write_text(json.dumps(snapped_cache, indent=2), encoding="utf-8")
                print(f"fetched {done}/{len(sites)} sites", flush=True)
    fetch_wall_s = round(time.perf_counter() - t_fetch0, 3)

    street_pairs: list[dict[str, Any]] = []
    aerial_pairs: list[dict[str, Any]] = []
    interior_singles: list[dict[str, Any]] = []
    coherence_bundles: list[dict[str, Any]] = []
    coherence_audits: dict[str, Any] = {}
    provenance_map: dict[str, Any] = {}
    skipped: list[dict[str, str]] = []
    per_site_timing: dict[str, Any] = {}

    t_ren0 = time.perf_counter()
    for i, raw_site in enumerate(sites, 1):
        site, st_photos, ae_photo, err, ft = fetched[raw_site["id"]]
        if err:
            skipped.append({"id": site["id"], "stage": "area_describer", "error": err})
            print(f"[{i}/{len(sites)}] skip {site['id']} (area_describer): {err}", flush=True)
            continue
        try:
            res = render_mod.render_site(
                site,
                st_photos,
                ae_photo,
                area_root,
                max_interior_rooms=args.max_interiors,
                render_dir=render_root,
            )
        except Exception as exc:
            skipped.append({"id": site["id"], "stage": "render", "error": str(exc)[:300]})
            print(f"[{i}/{len(sites)}] skip {site['id']} (render): {exc}", flush=True)
            continue
        provenance_map[site["id"]] = res["provenance"]
        street_pairs.extend(res["street_pairs"])
        if res["aerial_pair"]:
            aerial_pairs.append(res["aerial_pair"])
        interior_singles.extend(res["interior_singles"])
        coherence_bundles.extend(res.get("coherence_bundles") or [])
        if res["provenance"].get("coherence_audit"):
            coherence_audits[site["id"]] = res["provenance"]["coherence_audit"]
        per_site_timing[site["id"]] = {**(res.get("timing") or {}), **ft}
        print(
            f"[{i}/{len(sites)}] {site['id']} ({site.get('place_type', '')}): "
            f"{len(res['street_pairs'])} street, {'1' if res['aerial_pair'] else '0'} aerial, "
            f"{len(res['interior_singles'])} interior, {len(res.get('coherence_bundles') or [])} coh "
            f"(mapgen={res['timing'].get('mapgen_s', 0):.1f}s render={res['timing'].get('hidden_neighborhood_s', 0):.1f}s)",
            flush=True,
        )
    render_wall_s = round(time.perf_counter() - t_ren0, 3)

    prep_timing = {
        "total_wall_s": round(time.perf_counter() - t_all0, 3),
        "fetch_wall_s": fetch_wall_s,
        "render_wall_s": render_wall_s,
        "sites_ok": len(provenance_map),
        "sites_total": len(sites),
        "sum_mapgen_s": round(sum(v.get("mapgen_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_hidden_neighborhood_s": round(sum(v.get("hidden_neighborhood_s", 0.0) for v in per_site_timing.values()), 3),
        "shots_rendered": int(sum(v.get("shots_rendered", 0) for v in per_site_timing.values())),
        "per_site": per_site_timing,
    }

    for fname, obj in (
        ("street_pairs.json", street_pairs),
        ("aerial_pairs.json", aerial_pairs),
        ("interior_singles.json", interior_singles),
        ("coherence_bundles.json", coherence_bundles),
        ("coherence_audit.json", coherence_audits),
        ("sources_meta.json", provenance_map),
        ("skipped_sites.json", skipped),
        ("prepare_timing.json", prep_timing),
    ):
        (run_dir / fname).write_text(json.dumps(obj, indent=2), encoding="utf-8")

    return {
        "street_pairs": street_pairs,
        "aerial_pairs": aerial_pairs,
        "interior_singles": interior_singles,
        "coherence_bundles": coherence_bundles,
        "coherence_audits": coherence_audits,
        "prep_timing": prep_timing,
    }


def cmd_run(args: argparse.Namespace) -> None:
    from image_eval.pipeline import run_suite
    from image_eval.report import cluster_findings, compare_runs, write_html_report

    t0 = time.perf_counter()
    if not args.no_build:
        subprocess.run(
            ["cargo", "build", "--release", "-p", "area_describer", "-p", "mapgen", "-p", "hidden_neighborhood"],
            cwd=str(ROOT),
            check=True,
        )

    work = Path(args.work_dir)
    run_name = args.name or datetime.now().strftime("run_%Y%m%d_%H%M%S")
    run_dir = work / "runs" / run_name
    run_dir.mkdir(parents=True, exist_ok=True)

    prep = _prepare_run(args, work, run_dir)
    vlm1 = None if args.no_vlm else json.loads(Path(args.vlm_tier1).read_text(encoding="utf-8"))

    ref_items: list[dict[str, Any]] = []
    if prep["interior_singles"]:
        ref_dir = Path(args.interior_ref_dir) if args.interior_ref_dir else _default_interior_ref_dir(work)
        ref_items = json.loads(interior_ref.ensure_interior_reference(ref_dir, per_room=30).read_text(encoding="utf-8"))

    modes = build_modes(
        prep["street_pairs"],
        prep["aerial_pairs"],
        prep["interior_singles"],
        prep["coherence_bundles"],
    )

    t_eval0 = time.perf_counter()
    suite = run_suite(
        modes=modes,
        cache_dir=str(work / "cache"),
        run_dir=run_dir,
        vlm_tier1=vlm1,
        vlm_tier2=None,
        batch_size=args.batch_size,
        use_bf16=not args.fp32,
        interior_ref_items=ref_items,
        run_ref_vlm=args.with_ref_vlm,
    )
    all_records = suite["records"]

    t_rep0 = time.perf_counter()
    with open(run_dir / "results.jsonl", "w", encoding="utf-8") as f:
        for r in all_records:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")
    clusters = cluster_findings(all_records, group_key="group")
    (run_dir / "clusters.json").write_text(json.dumps(clusters, indent=2), encoding="utf-8")
    write_html_report(all_records, run_dir / "report.html", title=f"hidden_neighborhood visual eval: {run_name}")
    report_s = round(time.perf_counter() - t_rep0, 3)

    summary = summarize_and_verify(
        suite["by_mode"],
        suite["interior_vs_real"],
        prep["coherence_audits"],
        run_dir,
        vlm_enabled=vlm1 is not None,
    )

    if args.baseline:
        diff = compare_runs(args.baseline, run_dir / "results.jsonl", split_filter=None, group_key="group")
        (run_dir / "compare.json").write_text(json.dumps(diff, indent=2), encoding="utf-8")

    eval_wall_s = round(time.perf_counter() - t_eval0, 3)
    timing_doc = {
        "run_name": run_name,
        "total_wall_s": round(time.perf_counter() - t0, 3),
        "eval_wall_s": eval_wall_s,
        "report_s": report_s,
        "counts": {k: len(v["rows"]) for k, v in modes.items()} | {"interior_ref": len(ref_items)},
        "stages": suite["timings"],
        "prepare": {k: v for k, v in prep["prep_timing"].items() if k != "per_site"},
    }
    (run_dir / "timing.json").write_text(json.dumps(timing_doc, indent=2), encoding="utf-8")
    _print_timing_table(
        f"Evaluator Timing ({run_name})",
        suite["timings"],
        extra={"eval_wall_s": eval_wall_s, "report_s": report_s, "prep_wall_s": prep["prep_timing"]["total_wall_s"]},
    )
    _print_summary(summary)
    print(f"wrote {run_dir}: {len(all_records)} records, summary.json, report.html, clusters.json, timing.json", flush=True)


def cmd_compare(args: argparse.Namespace) -> None:
    from image_eval.report import compare_runs

    diff = compare_runs(args.baseline, args.candidate, split_filter=args.split, group_key="group")
    text = json.dumps(diff, indent=2)
    if args.out:
        Path(args.out).write_text(text, encoding="utf-8")
    print(text)


def main() -> None:
    ap = argparse.ArgumentParser(prog="visual_eval")
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_r = sub.add_parser("run")
    p_r.add_argument("name", nargs="?")
    p_r.add_argument("--corpus", default=str(DEFAULT_CORPUS))
    p_r.add_argument("--work-dir", default=str(_default_work_dir()))
    p_r.add_argument("--vlm-tier1", default=str(DEFAULT_VLM))
    p_r.add_argument("--no-vlm", action="store_true")
    p_r.add_argument("--with-ref-vlm", action="store_true")
    p_r.add_argument("--no-build", action="store_true")
    p_r.add_argument("--reuse-areas", action="store_true")
    p_r.add_argument("--baseline")
    p_r.add_argument("--interior-ref-dir")
    p_r.add_argument("--max-street", type=int, default=6)
    p_r.add_argument("--max-interiors", type=int, default=2)
    p_r.add_argument("--limit", type=int)
    p_r.add_argument("--workers", type=int, default=3)
    p_r.add_argument("--batch-size", type=int, default=8)
    p_r.add_argument("--fp32", action="store_true")

    p_cmp = sub.add_parser("compare")
    p_cmp.add_argument("baseline")
    p_cmp.add_argument("candidate")
    p_cmp.add_argument("--split")
    p_cmp.add_argument("--out")

    p_c = sub.add_parser("corpus")
    p_c.add_argument("--out", default=str(HERE / "corpus.json"))

    args = ap.parse_args()
    if args.cmd == "run":
        cmd_run(args)
    elif args.cmd == "compare":
        cmd_compare(args)
    elif args.cmd == "corpus":
        rows = corpus.save_corpus(args.out)
        print(f"wrote {args.out}: {len(rows)} sites")


if __name__ == "__main__":
    main()
