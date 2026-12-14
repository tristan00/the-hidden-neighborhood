"""Setup: installs the pinned packages, fetches training data and trains every model listed in
defs/models/ (D3: the project's models are trained here, quickly and without a big GPU; no hosted
weights; models stay out of git and out of GitHub Releases). Easy to rerun: every step resumes from
what is on disk (files get deleted; 12-12).

usage: python tools/setup.py [--model NAME ...] [--sites N] [--tiny] [--check] [--budget-s S]
  --model   only these models (default: every file in defs/models)
  --sites   development sites harvested per model (default defs/models/setup.toml [harvest] sites)
  --tiny    a couple of sites and steps per model: checks the whole path in seconds; the models it
            writes are marked tiny and every consumer refuses them
  --check   train nothing: list each model's state and exit 1 when any is missing, tiny or stale
  --budget-s stop the harvest after this long (exit 3; rerun to continue)

A model with no label source yet (no manifest gives its labels at any harvested site) is reported
and skipped, never faked.
"""
import argparse
import importlib
import json
import os
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import defs, export  # noqa: E402

MISSING = 1


def install(st):
    """install pinned packages the interpreter cannot import yet"""
    for mod, req in st["packages"].items():
        try:
            importlib.import_module(mod)
        except ImportError:
            print(f"installing {req}", flush=True)
            subprocess.run([sys.executable, "-m", "pip", "install", "--user", req], check=True)


def state(name):
    e = export.index().get(name)
    if not e:
        return "missing"
    if not os.path.exists(os.path.join(defs.models_dir(), e["file"])):
        return "missing (file deleted)"
    if e.get("tiny"):
        return "tiny (check only)"
    if e["def_sha"] != export.def_hash(name):
        return "stale (defs changed)"
    return "trained " + e["trained"]


def check(names):
    bad = 0
    for n in names:
        s = state(n)
        print(f"{n:18s} {s}")
        bad += not s.startswith("trained")
    return bad


def main():
    a = argparse.ArgumentParser()
    a.add_argument("--model", nargs="*")
    a.add_argument("--sites", type=int)
    a.add_argument("--tiny", action="store_true")
    a.add_argument("--check", action="store_true")
    a.add_argument("--budget-s", type=float)
    o = a.parse_args()
    names = o.model or defs.names()
    if o.check:
        sys.exit(MISSING if check(names) else 0)
    st = defs.setup()
    install(st)
    import labels
    import train as trainer

    report = {}
    for n in names:
        m = defs.model(n)
        print(f"== {n} ({m['kind']})", flush=True)
        if not o.tiny or m["kind"] == "plans":
            idx = labels.harvest(n, st["train"]["tiny_sites"] if o.tiny else o.sites, None, o.budget_s)
            if m["kind"] != "plans" and not any(v.get("ok") for v in idx.values()):
                report[n] = "skipped: no harvested site gave labels (" + "; ".join(sorted({v.get("why", "") for v in idx.values()}))[:300] + ")"
                print(report[n], flush=True)
                continue
        args = argparse.Namespace(tiny=o.tiny, steps=None, overfit=False, no_reference=False)
        try:
            if m["kind"] == "seg":
                e = trainer.train_seg(m, args, st["train"], lambda s: print(s, flush=True))
            elif m["kind"] == "gbdt":
                from trainlib import gbdt
                e = gbdt.train(m, args, print)
            elif m["kind"] == "chips":
                from trainlib import chips
                e = chips.train(m, args, st["train"], print)
            else:
                from trainlib import plans
                e = plans.train(m, args, print)
            report[n] = "trained" + (" (tiny)" if o.tiny else "")
            print(json.dumps(e.get("test_scores"), default=str)[:2000], flush=True)
        except SystemExit as err:
            report[n] = f"skipped: {err}"
            print(report[n], flush=True)
    print(json.dumps(report, indent=1))


if __name__ == "__main__":
    main()
