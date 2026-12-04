import argparse
import json
import os
import sys
from concurrent.futures import ThreadPoolExecutor, as_completed
from pathlib import Path
from typing import Any

import numpy as np
import requests

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
IMG_EVAL_SRC = Path(os.environ.get("IMAGE_EVAL_SRC", r"D:\image_eval\src"))
if IMG_EVAL_SRC.exists():
    sys.path.insert(0, str(IMG_EVAL_SRC))

import config
import corpus
import render as render_mod
import sources


def _default_work_dir() -> Path:
    base = Path(os.environ.get("URBAN_LIFE_DATA") or (Path(os.environ.get("LOCALAPPDATA", ".")) / "urban_life"))
    return base / "visual_eval"


def _call_eval(
    mode: str,
    rows: list[dict[str, Any]],
    cfg_dict: dict[str, Any],
    out_jsonl: Path,
    out_parquet: Path | None,
    service_url: str | None,
) -> list[dict[str, Any]]:
    if service_url:
        ep = "/run-pairs" if mode == "pair" else "/run-singles"
        key = "pairs" if mode == "pair" else "items"
        payload = {
            "config": cfg_dict,
            key: rows,
            "out_jsonl": str(out_jsonl),
            "out_parquet": str(out_parquet) if out_parquet else None,
        }
        r = requests.post(service_url.rstrip("/") + ep, json=payload, timeout=7200)
        r.raise_for_status()
        return r.json()["records"]

    from image_eval.pipeline import run_pairs, run_singles
    from image_eval.schema import ImageItem, PairItem, PipelineConfig

    cfg = PipelineConfig.from_dict(cfg_dict)
    if mode == "pair":
        return run_pairs([PairItem(**r) for r in rows], cfg, out_jsonl, out_parquet)
    return run_singles([ImageItem(**r) for r in rows], cfg, out_jsonl, out_parquet)


def cmd_prepare(args: argparse.Namespace) -> None:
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

    def fetch_site_inputs(raw_site: dict[str, Any]) -> tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str]:
        site = snapped_cache.get(raw_site["id"], raw_site)
        if raw_site["id"] not in snapped_cache and args.snap_street:
            site = sources.snap_site_to_street(raw_site)
        st_photos = sources.fetch_street_photos(site, work / "photos", max_photos=args.max_street, vary_angles=True)
        ae_photo = sources.fetch_aerial_photo(site, work / "photos")
        err = ""
        try:
            render_mod.ensure_area(site, work / "sites")
        except Exception as exc:
            err = str(exc)[:300]
        return site, st_photos, ae_photo, err

    fetched: dict[str, tuple[dict[str, Any], list[sources.PhotoRecord], sources.PhotoRecord | None, str]] = {}
    workers = max(1, int(args.workers))
    if workers > 1 and len(sites) > 1:
        with ThreadPoolExecutor(max_workers=workers) as ex:
            futs = {ex.submit(fetch_site_inputs, s): s["id"] for s in sites}
            done = 0
            for fut in as_completed(futs):
                sid = futs[fut]
                site, st_p, ae_p, err = fut.result()
                fetched[sid] = (site, st_p, ae_p, err)
                snapped_cache[sid] = site
                done += 1
                if done % 15 == 0 or done == len(sites):
                    snapped_path.write_text(json.dumps(snapped_cache, indent=2), encoding="utf-8")
                    print(f"fetched {done}/{len(sites)} sites", flush=True)
    else:
        for s in sites:
            site, st_p, ae_p, err = fetch_site_inputs(s)
            fetched[s["id"]] = (site, st_p, ae_p, err)
            snapped_cache[s["id"]] = site
        snapped_path.write_text(json.dumps(snapped_cache, indent=2), encoding="utf-8")

    street_pairs: list[dict[str, Any]] = []
    aerial_pairs: list[dict[str, Any]] = []
    interior_singles: list[dict[str, Any]] = []
    provenance_map: dict[str, Any] = {}
    skipped: list[dict[str, str]] = []

    for i, raw_site in enumerate(sites, 1):
        site, st_photos, ae_photo, err = fetched[raw_site["id"]]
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
        print(
            f"[{i}/{len(sites)}] {site['id']} ({site.get('place_type','')}): "
            f"{len(res['street_pairs'])} street, {'1' if res['aerial_pair'] else '0'} aerial, {len(res['interior_singles'])} interior",
            flush=True,
        )

    (work / "street_pairs.json").write_text(json.dumps(street_pairs, indent=2), encoding="utf-8")
    (work / "aerial_pairs.json").write_text(json.dumps(aerial_pairs, indent=2), encoding="utf-8")
    (work / "interior_singles.json").write_text(json.dumps(interior_singles, indent=2), encoding="utf-8")
    (work / "sources_meta.json").write_text(json.dumps(provenance_map, indent=2), encoding="utf-8")
    (work / "skipped_sites.json").write_text(json.dumps(skipped, indent=2), encoding="utf-8")
    print(
        f"prepared: {len(provenance_map)}/{len(sites)} sites, "
        f"{len(street_pairs)} street pairs, {len(aerial_pairs)} aerial pairs, {len(interior_singles)} interior views",
        flush=True,
    )


def cmd_bakeoff(args: argparse.Namespace) -> None:
    from image_eval.schema import VlmSpec, VlmTask
    from image_eval.vlm import benchmark_vlms

    specs = [VlmSpec(**s) for s in json.loads(Path(args.specs).read_text(encoding="utf-8"))]
    rows = json.loads(Path(args.input).read_text(encoding="utf-8"))[: args.limit]
    task = VlmTask(**config.VLM_TASKS_PAIR_STREET[0])
    samples = [(r["id"], [r["path_a"], r["path_b"]]) for r in rows]
    res = benchmark_vlms(specs, samples, task)
    Path(args.out).write_text(json.dumps(res, indent=2), encoding="utf-8")
    for r in res:
        print(f"{r['model']}: {r['items_per_sec']} items/s ({r['mean_s']}s), valid_json={r['schema_valid_rate']:.1%}")


def cmd_eval(args: argparse.Namespace) -> None:
    from image_eval.cache import DiskCache
    from image_eval.cv import run_cv_stages
    from image_eval.metrics import distribution_distance
    from image_eval.report import cluster_findings, write_html_report
    from image_eval.schema import PipelineConfig

    work = Path(args.work_dir)
    run_dir = work / "runs" / args.run_name
    run_dir.mkdir(parents=True, exist_ok=True)
    cache_dir = str(work / "cache")

    vlm1 = json.loads(Path(args.vlm_tier1).read_text(encoding="utf-8")) if args.vlm_tier1 else None
    vlm2 = json.loads(Path(args.vlm_tier2).read_text(encoding="utf-8")) if args.vlm_tier2 else None

    all_records: list[dict[str, Any]] = []

    st_file = work / "street_pairs.json"
    if st_file.exists():
        rows = json.loads(st_file.read_text(encoding="utf-8"))
        if args.split != "all":
            rows = [r for r in rows if r["meta"]["split"] == args.split]
        if rows:
            cfg_st = {
                "extractors": ["seg_street", "detect_open", "depth", "embed", "streetclip", "dreamsim"],
                "detect_labels": config.EXTERIOR_LABELS,
                "zero_shot_groups": config.EXTERIOR_ZERO_SHOT,
                "streetclip_groups": config.STREETCLIP_VIBE_GROUPS,
                "vlm_tier1": vlm1,
                "vlm_tier2": vlm2,
                "vlm_tasks": config.VLM_TASKS_PAIR_STREET,
                "cache_dir": cache_dir,
                "batch_size": 8,
            }
            recs = _call_eval("pair", rows, cfg_st, run_dir / "street.jsonl", run_dir / "street_labels.parquet", args.service_url)
            all_records.extend(recs)
            print(f"street done: {len(recs)}", flush=True)

    ae_file = work / "aerial_pairs.json"
    if ae_file.exists():
        rows = json.loads(ae_file.read_text(encoding="utf-8"))
        if args.split != "all":
            rows = [r for r in rows if r["meta"]["split"] == args.split]
        if rows:
            cfg_ae = {
                "extractors": ["seg_aerial", "detect_open", "embed", "dreamsim"],
                "detect_labels": ["house", "road", "driveway", "tree", "swimming pool", "lawn", "parking lot", "warehouse"],
                "zero_shot_groups": {"roof_material": config.EXTERIOR_ZERO_SHOT["roof_material"]},
                "vlm_tier1": vlm1,
                "vlm_tier2": vlm2,
                "vlm_tasks": config.VLM_TASKS_PAIR_AERIAL,
                "cache_dir": cache_dir,
                "batch_size": 8,
            }
            recs = _call_eval("pair", rows, cfg_ae, run_dir / "aerial.jsonl", run_dir / "aerial_labels.parquet", args.service_url)
            all_records.extend(recs)
            print(f"aerial done: {len(recs)}", flush=True)

    in_file = work / "interior_singles.json"
    if in_file.exists():
        rows = json.loads(in_file.read_text(encoding="utf-8"))
        if args.split != "all":
            rows = [r for r in rows if r["meta"]["split"] == args.split]
        if rows:
            cfg_in = {
                "extractors": ["seg_indoor", "detect_open", "embed", "dreamsim"],
                "detect_labels": config.INTERIOR_LABELS,
                "zero_shot_groups": config.INTERIOR_ZERO_SHOT,
                "vlm_tier1": vlm1,
                "vlm_tier2": vlm2,
                "vlm_tasks": config.VLM_TASKS_INTERIOR,
                "cache_dir": cache_dir,
                "batch_size": 8,
            }
            recs = _call_eval("single", rows, cfg_in, run_dir / "interior.jsonl", run_dir / "interior_labels.parquet", args.service_url)
            all_records.extend(recs)
            print(f"interior done: {len(recs)}", flush=True)

            if args.interior_ref_dir or args.realestate_manifest:
                ref_photos = []
                if args.interior_ref_dir:
                    ref_photos.extend(sources.load_interior_dataset(args.interior_ref_dir))
                if args.realestate_manifest:
                    ref_photos.extend(sources.load_realestate_dataset(args.realestate_manifest))
                if ref_photos:
                    ecfg = PipelineConfig(extractors=["embed"], cache_dir=cache_dir)
                    cache = DiskCache(cache_dir)
                    gen_paths = [r["path"] for r in rows if r["meta"].get("room_type") != "floorplan"]
                    ref_paths = [p.image_path for p in ref_photos]
                    embs = run_cv_stages(gen_paths + ref_paths, cache, ecfg)["embed"]
                    g_sig = np.stack([embs[p][1]["siglip"] for p in gen_paths if p in embs])
                    r_sig = np.stack([embs[p][1]["siglip"] for p in ref_paths if p in embs])
                    dist = distribution_distance(r_sig, g_sig)
                    (run_dir / "interior_distribution.json").write_text(json.dumps(dist, indent=2), encoding="utf-8")

    combined = run_dir / "results.jsonl"
    with open(combined, "w", encoding="utf-8") as f:
        for r in all_records:
            f.write(json.dumps(r, ensure_ascii=False) + "\n")

    clusters = cluster_findings(all_records, group_key="group")
    (run_dir / "clusters.json").write_text(json.dumps(clusters, indent=2), encoding="utf-8")
    write_html_report(all_records, run_dir / "report.html", title=f"urban_life visual eval: {args.run_name}")
    print(f"wrote {run_dir}: {len(all_records)} records, report.html, clusters.json", flush=True)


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
    p_p.add_argument("--max-street", type=int, default=4)
    p_p.add_argument("--max-interiors", type=int, default=2)
    p_p.add_argument("--snap-street", action="store_true")
    p_p.add_argument("--workers", type=int, default=3)

    p_b = sub.add_parser("bakeoff")
    p_b.add_argument("--specs", required=True)
    p_b.add_argument("--input", required=True)
    p_b.add_argument("--limit", type=int, default=20)
    p_b.add_argument("--out", required=True)

    p_e = sub.add_parser("eval")
    p_e.add_argument("--work-dir", default=str(_default_work_dir()))
    p_e.add_argument("--run-name", required=True)
    p_e.add_argument("--split", choices=["all", "discovery", "benchmark"], default="all")
    p_e.add_argument("--vlm-tier1")
    p_e.add_argument("--vlm-tier2")
    p_e.add_argument("--service-url")
    p_e.add_argument("--interior-ref-dir")
    p_e.add_argument("--realestate-manifest")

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
