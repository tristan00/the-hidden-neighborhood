import collections, json, random, subprocess, sys, time, tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
D = tomllib.loads((ROOT / "defs/dev.toml").read_text(encoding="utf-8"))
OUT = ROOT / "out/dev"
EXE = ROOT / "target/release/mapmaker.exe"
if not EXE.exists():
    EXE = ROOT / "target/release/mapmaker"

def sites():
    return {s["id"]: s for s in tomllib.loads((ROOT / "defs/site_list.toml").read_text(encoding="utf-8"))["site"]}

def macros():
    d = tomllib.loads((ROOT / "defs/sites.toml").read_text(encoding="utf-8"))
    return {(d["country"][u["country"]]["name"], u["name"]): u["macro"] for u in d["unit"]}

MACROS = macros()

def macro(s):
    return MACROS[(s["country"], s["unit"])]

def varied_draw(pool, n, rng):
    pool = list(pool)
    rng.shuffle(pool)
    got, macros, types = [], set(), set()
    for strict in (2, 1, 0):
        for s in pool:
            if len(got) == n:
                return got
            if s in got:
                continue
            fresh = (macro(s) not in macros) + (s["type"] not in types)
            if fresh >= strict:
                got.append(s)
                macros.add(macro(s))
                types.add(s["type"])
    return got

def state():
    p = OUT / "state.json"
    return json.loads(p.read_text()) if p.exists() else {"working_set": [], "history": [], "used": []}

def save_state(st):
    OUT.mkdir(parents=True, exist_ok=True)
    (OUT / "state.json").write_text(json.dumps(st, indent=1))

def run_cmd(args, deadline):
    left = deadline - time.time()
    if left <= 0:
        return None, "over budget"
    try:
        p = subprocess.run([str(EXE), *args], cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=left)
        return p.returncode, (p.stdout + p.stderr).strip()
    except subprocess.TimeoutExpired:
        return None, "over budget"

def load(p):
    try:
        return json.loads(Path(p).read_text(encoding="utf-8"))
    except Exception:
        return None

def score(sid):
    d = ROOT / "out/sites" / sid
    sc = {}
    m = load(d / "map.json")
    if m:
        for k in ("streets", "buildings", "lots", "barriers", "trees", "surfaces", "props", "shrubs"):
            if isinstance(m.get(k), list):
                sc[f"n.{k}"] = len(m[k])
    L = load(d / "ledger.json")
    if L:
        sc["ledger.inferred"] = sum(L.get("inferred", {}).values())
        sc["ledger.observed"] = sum(L.get("observed", {}).values())
        sc["ledger.gaps"] = len(L.get("gaps", {}))
        sc["sources.failed"] = sorted(k for k, v in L["sources"].items() if v.get("status") == "failed")
        sc["sources.timed_out"] = sorted(k for k, v in L["sources"].items() if v.get("status") == "timed_out")
        sc["sources.used"] = sorted(k for k, v in L["sources"].items() if v.get("status") in ("cached", "fetched"))
        sc["build_s"] = round(sum(v for _, v in L.get("stages", [])), 1)
    c = load(d / "check.json")
    if c:
        rules = {k: v for k, v in c.items() if isinstance(v, dict)}
        sc["check.rules_failing"] = sum(1 for v in rules.values() if v.get("failed"))
        sc["check.failures"] = sum(v.get("failed", 0) for v in rules.values())
        sc["check.tested"] = sum(v.get("tested", 0) for v in rules.values())
    for rep in sorted((d / "photos").glob("*/report.json")) if (d / "photos").is_dir() else []:
        r = load(rep)
        svc = rep.parent.name
        if r and r.get("compared"):
            sc[f"photos.{svc}.compared"] = r["compared"]
            for g, v in r["groups"].items():
                for k, short in (("share_of_photo_the_map_also_shows", "p2m"), ("share_of_map_the_photo_also_shows", "m2p")):
                    if v.get(k) is not None and v.get("photo_px", 0) > 0 and v.get("map_px", 0) > 0:
                        sc[f"photos.{svc}.{g}.{short}"] = round(v[k], 3)
    v = load(d / "verify.json")
    if isinstance(v, list):
        for h in v:
            name = h.get("holdout")
            if not name or not h.get("withheld"):
                continue
            for metric in ("found", "right", "precise", "exact", "matched_share", "median_iou", "boundary_f1", "panoptic_quality", "median_abs_error", "median_offset_m"):
                val = h.get(metric)
                if isinstance(val, (int, float)):
                    sc[f"holdout.{name}.{metric}"] = round(val, 4) if isinstance(val, float) else val
    s1 = load(d / "stage1_scorecard.json")
    if isinstance(s1, dict):
        if isinstance(s1.get("holdout"), dict):
            for h in s1["holdout"].get("cases", []):
                name = h.get("holdout")
                if not name:
                    continue
                for metric in ("found", "right", "precise", "exact", "matched_share", "median_iou", "boundary_f1", "panoptic_quality", "median_abs_error", "median_offset_m", "coverage"):
                    val = h.get(metric)
                    if isinstance(val, (int, float)):
                        sc[f"stage1.holdout.{name}.{metric}"] = round(val, 4) if isinstance(val, float) else val
        if isinstance(s1.get("coverage"), dict):
            for k, cov in s1["coverage"].items():
                if isinstance(cov, dict) and isinstance(cov.get("share"), (int, float)):
                    sc[f"stage1.coverage.{k}"] = round(cov["share"], 4)
        if isinstance(s1.get("visual_gaps"), dict):
            vg = s1["visual_gaps"]
            if isinstance(vg.get("missing_datasets"), list):
                sc["stage1.missing_datasets"] = len(vg["missing_datasets"])
            if isinstance(vg.get("untracked_total_px"), (int, float)):
                sc["stage1.untracked_px"] = vg["untracked_total_px"]
    return sc

def run_site(sid, deadline):
    rec = {"id": sid, "steps": {}}
    for step in D["steps"]:
        args = {"build": ["build", "--site", sid], "verify": ["verify", "--site", sid], "check": ["check", f"out/sites/{sid}"], "photos": ["photos", f"out/sites/{sid}"]}[step]
        t = time.time()
        code, out = run_cmd(args, deadline)
        last = out.splitlines()[-1][:300] if out else ""
        rec["steps"][step] = {"ok": code == 0, "s": round(time.time() - t, 1), "last": last}
        if code != 0:
            rec["error"] = f"{step}: {last}"
            break
    rec["score"] = score(sid)
    return rec

def lower_is_better(k):
    return k.startswith(("check.", "ledger.gaps", "build_s", "stage1.missing", "stage1.untracked")) or any(
        k.endswith(s) for s in (".median_abs_error", ".median_offset_m")
    )

def compare(prev, cur):
    lines = []
    for sid, r in cur.items():
        p = prev.get(sid, {}).get("score", {}) if prev else {}
        s = r["score"]
        better, worse = [], []
        for k, v in s.items():
            if not isinstance(v, (int, float)) or k not in p or not isinstance(p[k], (int, float)) or k.startswith(("n.", "build_s")):
                continue
            dv = v - p[k]
            if abs(dv) <= D["noise"] * (1 if isinstance(v, float) and abs(v) <= 1 else max(1, abs(p[k]))):
                continue
            good = (dv < 0) if lower_is_better(k) else (dv > 0)
            (better if good else worse).append(f"{k} {p[k]}->{v}")
        lines.append((sid, better, worse))
    return lines

def stale_sources():
    if not EXE.exists():
        return [EXE.as_posix() + " (missing)"]
    built = EXE.stat().st_mtime
    files = [p for p in (ROOT / "crates").rglob("*") if p.is_file()] + [ROOT / "Cargo.toml", ROOT / "Cargo.lock"]
    newer = sorted((p for p in files if p.exists() and p.stat().st_mtime > built), key=lambda p: -p.stat().st_mtime)
    return [p.relative_to(ROOT).as_posix() for p in newer]

def run(ids, tag):
    stale = stale_sources()
    if stale:
        print(f"note: {EXE.as_posix()} is older than {len(stale)} source file(s); the scores are of that build. "
              f"Newer: " + ", ".join(stale), file=sys.stderr)
    st = state()
    S = sites()
    t0 = time.time()
    deadline = t0 + D["budget_s"]
    with ThreadPoolExecutor(D["parallel"]) as ex:
        recs = list(ex.map(lambda i: run_site(i, deadline), ids))
    cur = {r["id"]: r for r in recs}
    runs = OUT / "runs"
    runs.mkdir(parents=True, exist_ok=True)
    stamp = time.strftime("%Y%m%d_%H%M%S")
    out = {"tag": tag, "time": stamp, "seconds": round(time.time() - t0, 1), "sites": cur}
    (runs / f"{stamp}.json").write_text(json.dumps(out, indent=1))
    prev = None
    for h in reversed(st["history"]):
        if set(h["ids"]) == set(ids):
            prev = load(runs / f"{h['run']}.json")["sites"]
            break
    gain = any(better for _, better, _ in compare(prev, cur)) if prev else None
    st["history"].append({"run": stamp, "ids": ids, "tag": tag, "gain": gain})
    save_state(st)
    print(f"run {stamp} ({tag}) {out['seconds']} s of {D['budget_s']}")
    for sid, r in cur.items():
        s = S.get(sid, {})
        sc = r["score"]
        print(f"\n== {sid}  {s.get('type')} / {s.get('region')}, {s.get('country')}  {'ERROR ' + r['error'] if 'error' in r else ''}")
        print("   steps: " + ", ".join(f"{k} {v['s']}s{'' if v['ok'] else ' FAIL'}" for k, v in r["steps"].items()))
        keys = [k for k in sc if not k.startswith("photos.") or k.endswith(("road.p2m", "building.p2m", "vegetation.p2m", "sidewalk.p2m", "sky.p2m", "terrain.p2m", "compared"))]
        print("   " + "  ".join(f"{k}={sc[k]}" for k in keys))
    if prev:
        print("\nagainst the last run of the same sites:")
        for sid, better, worse in compare(prev, cur):
            print(f"  {sid}: better {len(better)}, worse {len(worse)}")
            for x in worse:
                print(f"     worse  {x}")
            for x in better:
                print(f"     better {x}")
    fast_hygiene(ids)
    return cur

def fast_hygiene(ids=None):
    sites_dir = ROOT / "out/sites"
    if not ids and sites_dir.is_dir():
        ids = sorted(p.name for p in sites_dir.iterdir() if p.is_dir())
    non_ooc_fb = 0
    silent_sites = collections.defaultdict(set)
    src_secs = collections.Counter()
    loaded = 0
    for sid in ids or []:
        pr = load(sites_dir / sid / "path_report.json")
        lg = load(sites_dir / sid / "ledger.json")
        if not pr:
            continue
        loaded += 1
        seen_norm = set()
        for k, e in pr.get("paths", {}).items():
            non_ooc_fb += e.get("fallback_count", 0)
            if e.get("silent_default_count", 0) > 0:
                norm = k.removeprefix("fill::")
                if norm not in seen_norm:
                    seen_norm.add(norm)
                    silent_sites[norm].add(sid)
        if lg:
            for src_id, rec in lg.get("sources", {}).items():
                if rec.get("status") != "out_of_coverage":
                    src_secs[src_id] += float(rec.get("seconds", 0.0))

    unused_deps = []
    try:
        pm = subprocess.run(["cargo", "machete", "--skip-target-dir"], check=False, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30)
        cur_crate = None
        for ln in pm.stdout.splitlines():
            if " -- " in ln and ln.strip().endswith(":"):
                cur_crate = ln.strip().split(" -- ", 1)[0]
            elif ln.startswith("\t") and cur_crate and ln.strip():
                unused_deps.append(f"{cur_crate}:{ln.strip()}")
    except (OSError, subprocess.SubprocessError):
        unused_deps = None

    ruff_issues = []
    try:
        pr_r = subprocess.run([sys.executable, "-m", "ruff", "check", "--select", "F,E9,B", "--extend-exclude", "*_workflow.py", "tools", "--output-format=concise"], check=False, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=30)
        ruff_issues = [ln for ln in pr_r.stdout.splitlines() if ":" in ln and not ln.startswith("Found ")]
    except (OSError, subprocess.SubprocessError):
        ruff_issues = None

    print("\nhygiene (advisory):")
    if unused_deps is None:
        print("  cargo machete: unavailable")
    else:
        print(f"  cargo machete: {len(unused_deps)} unused dep(s)" + (f" -> {', '.join(unused_deps[:8])}" if unused_deps else " (clean)"))
    if ruff_issues is None:
        print("  ruff tools/: unavailable")
    else:
        print(f"  ruff tools/: {len(ruff_issues)} issue(s)" + (f" (first: {ruff_issues[0]})" if ruff_issues else " (clean)"))
    if loaded:
        all_silent = [k for k, sids in sorted(silent_sites.items()) if len(sids) == loaded]
        top_src = ", ".join(f"{s} {sec:.1f}s" for s, sec in src_secs.most_common(3))
        print(f"  sites ({loaded}): non_ooc_fb={non_ooc_fb}, 100%-site_silent_defaults={len(all_silent)}" + (f" ({', '.join(all_silent[:4])})" if all_silent else ""))
        if top_src:
            print(f"  slowest sources: {top_src}")

def pick(st, seed, reason):
    S = sites()
    used = set(st["used"])
    pool = [s for i, s in S.items() if i not in used] or list(S.values())
    ws = varied_draw(pool, D["working_set"], random.Random(seed))
    st["working_set"] = [s["id"] for s in ws]
    st["used"] = sorted(used | set(st["working_set"]))
    st.setdefault("picks", []).append({"seed": seed, "ids": st["working_set"], "reason": reason})
    save_state(st)
    for s in ws:
        print(s["id"], s["type"], s["region"], s["country"], s["lat"], s["lon"])

def keep(st, seed):
    ws = set(st["working_set"])
    mine = [h for h in st["history"] if set(h["ids"]) == ws]
    if not mine:
        return
    mine[-1]["kept"] = True
    streak = 0
    for h in reversed([h for h in mine if h.get("kept")]):
        if h.get("gain") is not False:
            break
        streak += 1
    save_state(st)
    if streak >= D["plateau_changes"]:
        print(f"the last {streak} kept changes brought no gain on the working set: replacing it")
        pick(st, seed, f"plateau after {streak} kept changes")

def main():
    a = sys.argv[1:]
    cmd = a[0] if a else "show"
    seed = int(a[a.index("--seed") + 1]) if "--seed" in a else int(time.time())
    tag = a[a.index("--tag") + 1] if "--tag" in a else ""
    st = state()
    if cmd == "pick":
        pick(st, seed, tag)
    elif cmd == "run":
        ids = [x for x in a[1:] if not x.startswith("--") and x != tag] or st["working_set"]
        run(ids, tag or "working set")
    elif cmd == "sample":
        S = sites()
        pool = [s for i, s in S.items() if i not in st["working_set"]]
        ids = [s["id"] for s in varied_draw(pool, D["sample"], random.Random(seed))]
        print("quick-check sample (seed %d): %s" % (seed, " ".join(ids)))
        run(ids, tag or f"sample {seed}")
        keep(state(), seed)
    elif cmd == "hygiene":
        ids = [x for x in a[1:] if not x.startswith("--")]
        fast_hygiene(ids or None)
    elif cmd == "show":
        print(json.dumps({"working_set": st["working_set"], "history": st["history"][-10:]}, indent=1))

if __name__ == "__main__":
    main()
