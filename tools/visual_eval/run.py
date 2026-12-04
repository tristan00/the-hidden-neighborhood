import argparse
import json
import os
import sys
import time
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any

import requests

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
IMG_EVAL_SRC = Path(os.environ.get("IMAGE_EVAL_SRC", r"D:\image_eval\src"))
if IMG_EVAL_SRC.exists():
    sys.path.insert(0, str(IMG_EVAL_SRC))

import config
import corpus
import interior_ref
import render as render_mod
import sources


def _default_work_dir() -> Path:
    base = Path(os.environ.get("URBAN_LIFE_DATA") or (Path(os.environ.get("LOCALAPPDATA", ".")) / "urban_life"))
    return base / "visual_eval"


def _default_interior_ref_dir(work: Path) -> Path:
    env_dir = os.environ.get("URBAN_LIFE_DATA")
    if env_dir:
        return Path(env_dir) / "interior_reference"
    return work.parent / "interior_reference"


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
        parts = [f"{k}={v}" for k, v in extra.items()]
        print("extra: " + ", ".join(parts), flush=True)


def cmd_prepare(args: argparse.Namespace) -> None:
    t_all0 = time.perf_counter()
    cpath = Path(args.corpus)
    if not cpath.exists():
        corpus.save_corpus(cpath)
    sites = json.loads(cpath.read_text(encoding="utf-8"))
    if args.split != "all":
        sites = [s for s in sites if s["split"] == args.split]
    if args.regions:
        want = set(args.regions.split(","))
        sites = [s for s in sites if s["region"] in want]
    if args.per_region:
        picked: list[dict[str, Any]] = []
        counts: dict[str, int] = {}
        for s in sites:
            reg = s["region"]
            if counts.get(reg, 0) < args.per_region:
                picked.append(s)
                counts[reg] = counts.get(reg, 0) + 1
        sites = picked
    if args.limit:
        sites = sites[: args.limit]

    work = Path(args.work_dir)
    work.mkdir(parents=True, exist_ok=True)
    snapped_path = work / "snapped_sites.json"
    snapped_cache: dict[str, dict[str, Any]] = json.loads(snapped_path.read_text(encoding="utf-8")) if snapped_path.exists() else {}

    def fetch_site_inputs(
        raw_site: dict[str, Any],
    ) -> tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str, dict[str, float]]:
        ft: dict[str, float] = {}
        t0 = time.perf_counter()
        site = dict(snapped_cache.get(raw_site["id"], raw_site))
        if raw_site["id"] not in snapped_cache and args.snap_street:
            site = sources.snap_site_to_street(raw_site)
        ft["snap_s"] = round(time.perf_counter() - t0, 3)

        t0 = time.perf_counter()
        st_photos = sources.fetch_street_photos(site, work / "photos", max_photos=args.max_street, vary_angles=True)
        ft["street_photos_s"] = round(time.perf_counter() - t0, 3)

        t0 = time.perf_counter()
        ae_photo = sources.fetch_aerial_photo(site, work / "photos")
        ft["aerial_photo_s"] = round(time.perf_counter() - t0, 3)

        if args.adaptive_size and st_photos:
            site["size_m"] = render_mod.adaptive_size_m(st_photos, float(site.get("size_m", 250.0)))

        t0 = time.perf_counter()
        err = ""
        try:
            render_mod.ensure_area(site, work / "sites")
        except Exception as exc:
            err = str(exc)[:300]
        ft["area_describer_s"] = round(time.perf_counter() - t0, 3)
        return site, st_photos, ae_photo, err, ft

    t_fetch0 = time.perf_counter()
    fetched: dict[str, tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str, dict[str, float]]] = {}
    workers = max(1, int(args.workers))
    if workers > 1 and len(sites) > 1:
        with ThreadPoolExecutor(max_workers=workers) as ex:
            futs = {ex.submit(fetch_site_inputs, s): s["id"] for s in sites}
            done = 0
            for fut in as_completed(futs):
                sid = futs[fut]
                site, st_p, ae_p, err, ft = fut.result()
                fetched[sid] = (site, st_p, ae_p, err, ft)
                snapped_cache[sid] = site
                done += 1
                if done % 15 == 0 or done == len(sites):
                    snapped_path.write_text(json.dumps(snapped_cache, indent=2), encoding="utf-8")
                    print(f"fetched {done}/{len(sites)} sites", flush=True)
    else:
        for s in sites:
            site, st_p, ae_p, err, ft = fetch_site_inputs(s)
            fetched[s["id"]] = (site, st_p, ae_p, err, ft)
            snapped_cache[s["id"]] = site
        snapped_path.write_text(json.dumps(snapped_cache, indent=2), encoding="utf-8")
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
            res = render_mod.render_site(site, st_photos, ae_photo, work / "sites", max_interior_rooms=args.max_interiors)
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
            f"(mapgen={res['timing'].get('mapgen_s', 0):.1f}s render={res['timing'].get('urban_life_s', 0):.1f}s)",
            flush=True,
        )
    render_wall_s = round(time.perf_counter() - t_ren0, 3)

    prep_timing = {
        "total_wall_s": round(time.perf_counter() - t_all0, 3),
        "fetch_wall_s": fetch_wall_s,
        "render_wall_s": render_wall_s,
        "sites_ok": len(provenance_map),
        "sites_total": len(sites),
        "sum_snap_s": round(sum(v.get("snap_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_street_photos_s": round(sum(v.get("street_photos_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_aerial_photo_s": round(sum(v.get("aerial_photo_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_area_describer_s": round(sum(v.get("area_describer_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_mapgen_s": round(sum(v.get("mapgen_s", 0.0) for v in per_site_timing.values()), 3),
        "sum_urban_life_s": round(sum(v.get("urban_life_s", 0.0) for v in per_site_timing.values()), 3),
        "shots_rendered": int(sum(v.get("shots_rendered", 0) for v in per_site_timing.values())),
        "per_site": per_site_timing,
    }

    (work / "street_pairs.json").write_text(json.dumps(street_pairs, indent=2), encoding="utf-8")
    (work / "aerial_pairs.json").write_text(json.dumps(aerial_pairs, indent=2), encoding="utf-8")
    (work / "interior_singles.json").write_text(json.dumps(interior_singles, indent=2), encoding="utf-8")
    (work / "coherence_bundles.json").write_text(json.dumps(coherence_bundles, indent=2), encoding="utf-8")
    (work / "coherence_audit.json").write_text(json.dumps(coherence_audits, indent=2), encoding="utf-8")
    (work / "sources_meta.json").write_text(json.dumps(provenance_map, indent=2), encoding="utf-8")
    (work / "skipped_sites.json").write_text(json.dumps(skipped, indent=2), encoding="utf-8")
    (work / "prepare_timing.json").write_text(json.dumps(prep_timing, indent=2), encoding="utf-8")
    print(
        f"prepared: {len(provenance_map)}/{len(sites)} sites, {len(street_pairs)} street, "
        f"{len(aerial_pairs)} aerial, {len(interior_singles)} interior, {len(coherence_bundles)} coherence | "
        f"wall={prep_timing['total_wall_s']}s (fetch={fetch_wall_s}s, mapgen={prep_timing['sum_mapgen_s']}s, render={prep_timing['sum_urban_life_s']}s)",
        flush=True,
    )


def cmd_bakeoff(args: argparse.Namespace) -> None:
    from image_eval.schema import VlmSpec, VlmTask
    from image_eval.vlm import benchmark_vlms

    specs = [VlmSpec(**s) for s in json.loads(Path(args.specs).read_text(encoding="utf-8"))]
    raw = json.loads(Path(args.input).read_text(encoding="utf-8"))[: args.limit]
    task_map = {
        "street_diff": VlmTask(**config.VLM_TASKS_PAIR_STREET[0]),
        "aerial_diff": VlmTask(**config.VLM_TASKS_PAIR_AERIAL[0]),
        "interior_coherence": VlmTask(**config.VLM_TASKS_INTERIOR[0]),
        "building_coherence": VlmTask(**config.VLM_TASKS_BUILDING_COHERENCE[0]),
    }
    samples: list[tuple[str, list[str], VlmTask]] = []
    for r in raw:
        if "task" in r and "paths" in r:
            samples.append((r["id"], r["paths"], task_map[r["task"]]))
        else:
            samples.append((r["id"], [r["path_a"], r["path_b"]], task_map["street_diff"]))
    res = benchmark_vlms(specs, samples)
    Path(args.out).write_text(json.dumps(res, indent=2), encoding="utf-8")
    for r in res:
        print(
            f"{r['model']:34s} load={r['load_s']:5.1f}s infer={r['infer_s']:6.1f}s "
            f"mean={r['mean_s']:5.2f}s vram={r['peak_vram_gb']:4.1f}G "
            f"valid={r['schema_valid_rate']:.1%} degen5={r['degenerate_5_rate']:.1%} err={r['error'][:40]}"
        )


def _filter_split(rows: list[dict[str, Any]], split: str) -> list[dict[str, Any]]:
    if split == "all":
        return rows
    return [r for r in rows if r.get("meta", {}).get("split") == split]


def cmd_eval(args: argparse.Namespace) -> None:
    from image_eval.pipeline import run_suite
    from image_eval.report import cluster_findings, write_html_report

    t_eval0 = time.perf_counter()
    work = Path(args.work_dir)
    run_dir = work / "runs" / args.run_name
    run_dir.mkdir(parents=True, exist_ok=True)
    cache_dir = str(work / "cache")

    vlm1 = json.loads(Path(args.vlm_tier1).read_text(encoding="utf-8")) if args.vlm_tier1 else None
    vlm2 = json.loads(Path(args.vlm_tier2).read_text(encoding="utf-8")) if args.vlm_tier2 else None

    def _load(name: str) -> list[dict[str, Any]]:
        p = work / name
        if not p.exists():
            return []
        return _filter_split(json.loads(p.read_text(encoding="utf-8")), args.split)

    street_rows = _load("street_pairs.json")
    aerial_rows = _load("aerial_pairs.json")
    interior_rows = _load("interior_singles.json")
    coherence_rows = _load("coherence_bundles.json")

    ref_items: list[dict[str, Any]] = []
    if interior_rows and not args.no_interior_ref:
        ref_dir = Path(args.interior_ref_dir) if args.interior_ref_dir else _default_interior_ref_dir(work)
        manifest_p = interior_ref.ensure_interior_reference(ref_dir, per_room=30)
        ref_items = json.loads(manifest_p.read_text(encoding="utf-8"))

    modes: dict[str, dict[str, Any]] = {
        "street": {
            "kind": "pair",
            "rows": street_rows,
            "extractors": [
                "seg_street",
                "facade_parse",
                "place_pulse",
                "minc_material",
                "detect_open",
                "depth",
                "embed",
                "streetclip",
                "dreamsim",
            ],
            "detect_labels": config.EXTERIOR_LABELS,
            "zero_shot_groups": config.EXTERIOR_ZERO_SHOT,
            "streetclip_groups": config.STREETCLIP_VIBE_GROUPS,
            "vlm_tasks": config.VLM_TASKS_PAIR_STREET,
        },
        "aerial": {
            "kind": "pair",
            "rows": aerial_rows,
            "extractors": ["seg_aerial", "detect_open", "embed", "dreamsim"],
            "detect_labels": ["house", "road", "driveway", "tree", "swimming pool", "lawn", "parking lot", "warehouse"],
            "zero_shot_groups": {"roof_material": config.EXTERIOR_ZERO_SHOT["roof_material"]},
            "vlm_tasks": config.VLM_TASKS_PAIR_AERIAL,
        },
        "interior": {
            "kind": "single",
            "rows": interior_rows,
            "extractors": [
                "seg_indoor",
                "detect_open",
                "embed",
                "dreamsim",
                "minc_material",
                "home_decor",
                "room_cls",
                "interior_style",
            ],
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

    suite = run_suite(
        modes=modes,
        cache_dir=cache_dir,
        run_dir=run_dir,
        vlm_tier1=vlm1,
        vlm_tier2=vlm2,
        batch_size=args.batch_size,
        use_bf16=not args.fp32,
        interior_ref_items=ref_items,
        run_ref_vlm=not args.skip_ref_vlm,
    )
    all_records = suite["records"]

    t_rep0 = time.perf_counter()
    combined = run_dir / "results.jsonl"
    with open(combined, "w", encoding="utf-8") as f:
        for r in all_records:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    clusters = cluster_findings(all_records, group_key="group")
    (run_dir / "clusters.json").write_text(json.dumps(clusters, indent=2), encoding="utf-8")
    write_html_report(all_records, run_dir / "report.html", title=f"urban_life visual eval: {args.run_name}")
    report_s = round(time.perf_counter() - t_rep0, 3)

    eval_wall_s = round(time.perf_counter() - t_eval0, 3)
    prep_timing_p = work / "prepare_timing.json"
    prep_timing = json.loads(prep_timing_p.read_text(encoding="utf-8")) if prep_timing_p.exists() else {}
    timing_doc = {
        "run_name": args.run_name,
        "eval_wall_s": eval_wall_s,
        "report_s": report_s,
        "counts": {
            "street": len(street_rows),
            "aerial": len(aerial_rows),
            "interior": len(interior_rows),
            "interior_ref": len(ref_items),
            "coherence": len(coherence_rows),
        },
        "stages": suite["timings"],
        "prepare": {k: v for k, v in prep_timing.items() if k != "per_site"},
    }
    (run_dir / "timing.json").write_text(json.dumps(timing_doc, indent=2), encoding="utf-8")
    _print_timing_table(
        f"Evaluator Timing ({args.run_name})",
        suite["timings"],
        extra={"eval_wall_s": eval_wall_s, "report_s": report_s, "prep_wall_s": prep_timing.get("total_wall_s", "n/a")},
    )
    print(f"wrote {run_dir}: {len(all_records)} records, report.html, clusters.json, timing.json", flush=True)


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

    p_c = sub.add_parser("corpus")
    p_c.add_argument("--out", default=str(ROOT / "tools" / "visual_eval" / "corpus.json"))

    p_p = sub.add_parser("prepare")
    p_p.add_argument("--corpus", default=str(ROOT / "tools" / "visual_eval" / "corpus.json"))
    p_p.add_argument("--work-dir", default=str(_default_work_dir()))
    p_p.add_argument("--split", choices=["all", "discovery", "benchmark"], default="all")
    p_p.add_argument("--regions")
    p_p.add_argument("--per-region", type=int)
    p_p.add_argument("--limit", type=int)
    p_p.add_argument("--max-street", type=int, default=6)
    p_p.add_argument("--max-interiors", type=int, default=2)
    p_p.add_argument("--snap-street", action="store_true")
    p_p.add_argument("--adaptive-size", action="store_true")
    p_p.add_argument("--workers", type=int, default=3)

    p_b = sub.add_parser("bakeoff")
    p_b.add_argument("--specs", required=True)
    p_b.add_argument("--input", required=True)
    p_b.add_argument("--limit", type=int, default=60)
    p_b.add_argument("--out", required=True)

    p_e = sub.add_parser("eval")
    p_e.add_argument("--work-dir", default=str(_default_work_dir()))
    p_e.add_argument("--run-name", required=True)
    p_e.add_argument("--split", choices=["all", "discovery", "benchmark"], default="all")
    p_e.add_argument("--vlm-tier1")
    p_e.add_argument("--vlm-tier2")
    p_e.add_argument("--interior-ref-dir")
    p_e.add_argument("--no-interior-ref", action="store_true")
    p_e.add_argument("--skip-ref-vlm", action="store_true")
    p_e.add_argument("--batch-size", type=int, default=8)
    p_e.add_argument("--fp32", action="store_true")

    p_cmp = sub.add_parser("compare")
    p_cmp.add_argument("baseline")
    p_cmp.add_argument("candidate")
    p_cmp.add_argument("--split", default="benchmark")
    p_cmp.add_argument("--out")

    args = ap.parse_args()
    if args.cmd == "corpus":
        rows = corpus.save_corpus(args.out)
        print(f"wrote {args.out}: {len(rows)} sites")
    elif args.cmd == "prepare":
        cmd_prepare(args)
    elif args.cmd == "bakeoff":
        cmd_bakeoff(args)
    elif args.cmd == "eval":
        cmd_eval(args)
    elif args.cmd == "compare":
        cmd_compare(args)


if __name__ == "__main__":
    main()
