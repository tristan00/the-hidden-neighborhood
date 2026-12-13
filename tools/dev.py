"""The development loop over the development sites (defs/site_list.toml).

  python tools/dev.py pick [--seed N]          draw a working set (varied: different macro regions and area types)
  python tools/dev.py run [ids...] [--tag T]   build and score the working set (or the ids given), compare with the last run
  python tools/dev.py sample [--seed N]        draw a quick-check sample of sites outside the working set, then run it
  python tools/dev.py show                     the working set and the history of its runs

Settings in defs/dev.toml. Every run stops at budget_s (the user's limit on run length) and reports
which sites it did not reach. Runs are kept in out/dev/runs/*.json.
"""
import json, os, random, subprocess, sys, time, tomllib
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
    """(country name, unit name) -> macro region, from the approved distribution in defs/sites.toml (the site list
    names a site's country and sampling unit by their names)"""
    d = tomllib.loads((ROOT / "defs/sites.toml").read_text(encoding="utf-8"))
    return {(d["country"][u["country"]]["name"], u["name"]): u["macro"] for u in d["unit"]}


MACROS = macros()


def macro(s):
    return MACROS[(s["country"], s["unit"])]


def varied_draw(pool, n, rng):
    """n sites, each from a macro region and an area type not yet in the draw while possible"""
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
        sc["sources.used"] = sorted(k for k, v in L["sources"].items() if v.get("status") in ("cached", "fetched"))
        sc["build_s"] = round(sum(v for _, v in L.get("stages", [])), 1)
    c = load(d / "check.json")
    if c:
        rules = {k: v for k, v in c.items() if isinstance(v, dict)}
        sc["check.rules_failing"] = sum(1 for v in rules.values() if v.get("failed"))
        sc["check.failures"] = sum(v.get("failed", 0) for v in rules.values())
        sc["check.tested"] = sum(v.get("tested", 0) for v in rules.values())
    # one report per photo service (photos/<service>/report.json); each service scored on its own,
    # never pooled (their cameras differ)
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
            if h.get("found") is not None and h.get("withheld"):
                sc[f"holdout.{h['holdout']}"] = h["found"]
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
    return k.startswith(("check.", "ledger.inferred", "ledger.gaps", "build_s"))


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


def run(ids, tag):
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
    st["history"].append({"run": stamp, "ids": ids, "tag": tag})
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
    return cur


def main():
    a = sys.argv[1:]
    cmd = a[0] if a else "show"
    seed = int(a[a.index("--seed") + 1]) if "--seed" in a else int(time.time())
    tag = a[a.index("--tag") + 1] if "--tag" in a else ""
    st = state()
    if cmd == "pick":
        S = sites()
        used = set(st["used"])
        pool = [s for i, s in S.items() if i not in used] or list(S.values())
        ws = varied_draw(pool, D["working_set"], random.Random(seed))
        st["working_set"] = [s["id"] for s in ws]
        st["used"] = sorted(used | set(st["working_set"]))
        st.setdefault("picks", []).append({"seed": seed, "ids": st["working_set"], "reason": tag})
        save_state(st)
        for s in ws:
            print(s["id"], s["type"], s["region"], s["country"], s["lat"], s["lon"])
    elif cmd == "run":
        ids = [x for x in a[1:] if not x.startswith("--") and x != tag] or st["working_set"]
        run(ids, tag or "working set")
    elif cmd == "sample":
        S = sites()
        pool = [s for i, s in S.items() if i not in st["working_set"]]
        ids = [s["id"] for s in varied_draw(pool, D["sample"], random.Random(seed))]
        print("quick-check sample (seed %d): %s" % (seed, " ".join(ids)))
        run(ids, tag or f"sample {seed}")
    elif cmd == "show":
        print(json.dumps({"working_set": st["working_set"], "history": st["history"][-10:]}, indent=1))


if __name__ == "__main__":
    main()
