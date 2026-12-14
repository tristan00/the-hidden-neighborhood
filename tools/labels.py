"""Training labels, harvested per model from what the sources give at development sites.

usage: python tools/labels.py <model> [--sites N] [--site ID ...] [--budget-s S] [--place ID]

For each development site outside the holdout guard (trainlib/guard.py), in a fixed order, this
runs `mapmaker dump` (the build's own manifests and cache) and writes the model's samples:
  image models (kind seg): out/train/<model>/<site>.npz with the input bytes and the targets of the
    model's task (trainlib/targets.py: yard and ground classes, lot partitions)
  tabular models (kind gbdt): out/train/<model>/<site>.jsonl rows (trainlib/features.py)
  chip models (kind chips): out/train/<model>/<site>.npz chips with their attribute labels
  floor plans (kind plans): the plan corpora (trainlib/plans.py)
and out/train/<model>/index.json: per site its split, what it gave and why a site gave nothing.
--place ID dumps a test place: only to check a model end to end, never written as training data.
Stops cleanly when --budget-s runs out (exit 3) and resumes from what is on disk.
"""
import argparse
import glob
import hashlib
import json
import os
import sys
import time
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import defs, dump, guard  # noqa: E402

OUT_OF_TIME = 3


def harvester(m):
    k = m["kind"]
    if k == "seg":
        from trainlib import samples
        return samples.seg
    if k == "gbdt":
        from trainlib import features
        return features.rows
    if k == "chips":
        from trainlib import chips
        return chips.harvest
    raise SystemExit(f"{m['name']}: kind {k} has no per-site harvest")


def index_path(name):
    return os.path.join(defs.data_dir(name), "index.json")


def load_index(name):
    p = index_path(name)
    return json.load(open(p)) if os.path.exists(p) else {}


def save_index(name, idx):
    p = index_path(name)
    with open(p + ".part", "w") as f:
        json.dump(idx, f, indent=1, sort_keys=True)
    os.replace(p + ".part", p)


def kinds_in(v):
    """every claim kind a manifest's rules name"""
    if isinstance(v, dict):
        return ({v["kind"]} if isinstance(v.get("kind"), str) else set()) | set().union(*map(kinds_in, v.values()))
    if isinstance(v, list):
        return set().union(*map(kinds_in, v))
    return set()


def covered(m, sites, half_m):
    """the sites some manifest giving the model's label objects covers (by its coverage boxes); all
    sites when the label kinds come from a manifest of global coverage or the model names none"""
    want = {o if isinstance(o, str) else o.get("kind") for o in m.get("objects", [])} - {None}
    if not want:
        return sites
    boxes = []
    for f in glob.glob(os.path.join(defs.ROOT, "sources", "*.json")):
        try:
            mf = json.load(open(f, encoding="utf-8"))
        except ValueError:
            continue
        if mf.get("role") in ("verification", "game") or not (kinds_in(mf.get("rules", [])) | kinds_in(mf.get("params", {}))) & want:
            continue
        cov = mf.get("coverage")
        if cov == "global" or not isinstance(cov, list):
            return sites
        boxes += [b for b in cov if isinstance(b, list) and len(b) == 4]
    if not boxes:
        return sites
    d = half_m / 111_000.0
    return [s for s in sites if any(b[0] - d <= s["lat"] <= b[2] + d and b[1] - d <= s["lon"] <= b[3] + d for b in boxes)]


def harvest(name, n_sites=None, only=None, budget_s=None, log=lambda x: print(x, flush=True)):
    """samples for up to n_sites sites; returns the index"""
    m = defs.model(name)
    if m["kind"] == "plans":
        from trainlib import plans
        return plans.prepare(m, budget_s=budget_s, log=log)
    st = defs.setup()
    hv = st["harvest"]
    fn = harvester(m)
    idx = load_index(name)
    sites, removed = guard.training_sites()
    if only:
        sites = [s for s in sites if s["id"] in only]
        missing = set(only) - {s["id"] for s in sites}
        if missing:
            raise SystemExit(f"not training sites (unknown or within the holdout guard): {sorted(missing)}")
    else:
        n_all = len(sites)
        sites = covered(m, sites, hv["half_m"])
        if len(sites) < n_all:
            log(f"{name}: {len(sites)} of {n_all} sites lie where a source gives its labels")
        # a fixed order that mixes countries and area types (a hash of the id)
        sites.sort(key=lambda s: hashlib.sha256(("order " + s["id"]).encode()).hexdigest())
    got = sum(1 for v in idx.values() if v.get("ok"))
    want = n_sites or hv["sites"]
    retry = lambda e: e.get("retry") and e.get("tries", 0) < hv["max_tries"]  # noqa: E731
    # sites not tried yet first, then those whose sources did not answer last time
    todo = [s for s in sites if s["id"] not in idx] + [s for s in sites if s["id"] in idx and retry(idx[s["id"]])]
    t0 = time.time()
    # dumps run side by side (they wait on the network); each round is bounded by the dump timeout
    with ThreadPoolExecutor(hv["parallel"]) as pool:
        for k in range(0, len(todo), hv["parallel"]):
            # until `want` sites gave samples (a site may have no labels for this model): more sites
            # are dumped until then, or until every site was tried
            if not only and got >= want:
                break
            if budget_s is not None and k and time.time() - t0 > budget_s:
                save_index(name, idx)
                log(f"{name}: time budget spent; {got} sites with samples so far; rerun to continue")
                sys.exit(OUT_OF_TIME)
            chunk = todo[k:k + hv["parallel"]]
            def job(s):
                d, err = dump.run(s["id"], m["px"], m["sources"], hv["half_m"], hv["timeout_s"])
                return err, (None if err else fn(m, dump.Dump(d), os.path.join(defs.data_dir(name), s["id"])))

            for s, (err, r) in zip(chunk, pool.map(job, chunk)):
                if err:
                    # sources that did not answer (a timeout, a server down): tried again on later runs,
                    # up to max_tries; what was fetched stays cached
                    tries = idx.get(s["id"], {}).get("tries", 0) + 1
                    idx[s["id"]] = {"split": s["split"], "ok": False, "retry": True, "tries": tries, "why": f"dump failed: {err}"}
                    log(f"{s['id']}: dump failed (try {tries} of {hv['max_tries']}): {err[:300]}")
                    continue
                idx[s["id"]] = dict(r, split=s["split"])
                got += bool(r.get("ok"))
                log(f"{s['id']} ({s['split']}): {r}")
            save_index(name, idx)
    save_index(name, idx)
    return idx


def main():
    a = argparse.ArgumentParser()
    a.add_argument("model")
    a.add_argument("--sites", type=int)
    a.add_argument("--site", nargs="*")
    a.add_argument("--budget-s", type=float)
    a.add_argument("--place", help="dump a test place and write its samples to out/train/check/ (never training data)")
    o = a.parse_args()
    if o.place:
        m = defs.model(o.model)
        hv = defs.setup()["harvest"]
        d, err = dump.run(o.place, m["px"], m["sources"], hv["half_m"], hv["timeout_s"], place=True)
        if err:
            raise SystemExit(err)
        res = harvester(m)(m, dump.Dump(d), os.path.join(defs.data_dir("check", o.model), o.place))
        print(json.dumps(res))
        return
    idx = harvest(o.model, o.sites, o.site, o.budget_s)
    ok = [k for k, v in idx.items() if v.get("ok")]
    print(f"{o.model}: {len(ok)} sites with samples of {len(idx)} tried")


if __name__ == "__main__":
    main()
