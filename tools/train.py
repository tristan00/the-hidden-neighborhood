"""One trainer for every model in defs/models (driven by its file; the old train_*.py scripts are
rows there now).

usage: python tools/train.py <model> [--tiny] [--steps N] [--overfit] [--score] [--budget-s S] [--no-reference]
  --score     score the trained model (and the reference) on test sites not yet scored, then report
  --budget-s  stop scoring after this long (exit 3; rerun with --score to go on)

Trains on the training split of what tools/labels.py harvested, picks the checkpoint by validation
loss, writes it, then scores it on the test split (per class, never a composite) and, where the model file names an
old reference model, scores that on the same test tiles. Writes the model to models_dir with its
scores in the index (trainlib/export.py). --tiny trains on a couple of sites for a few steps to check
the whole path in seconds; such a model is marked tiny and refused by consumers.
"""
import argparse
import glob
import json
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import defs, export  # noqa: E402


def split_files(name, tiny):
    d = defs.data_dir(name)
    idx_p = os.path.join(d, "index.json")
    idx = json.load(open(idx_p)) if os.path.exists(idx_p) else {}
    files = {"train": [], "val": [], "test": []}
    for site, v in sorted(idx.items()):
        f = os.path.join(d, site + ".npz")
        if v.get("ok") and os.path.exists(f):
            files[v["split"]].append(f)
    if tiny and not files["train"]:
        # an end-to-end check before any harvest: a test place's check sample (labels.py --place),
        # used for the mechanics only; the model is marked tiny and never served
        chk = sorted(glob.glob(os.path.join(defs.data_dir("check", name), "*.npz")))
        files = {"train": chk, "val": chk, "test": chk}
    return files


OUT_OF_TIME = 3


def rescore(m, o, cfg, log):
    """--score: the written model (its best checkpoint) scored on the test sites not yet scored"""
    import torch
    from trainlib import unet

    run_dir = defs.data_dir("runs", m["name"] + ("_tiny" if o.tiny else ""))
    model = unet.build(m)
    best = os.path.join(run_dir, "best_ema.pt")
    model.load_state_dict(torch.load(best, weights_only=False))
    model.eval()
    e = export.index().get(m["name"])
    path = export.model_path(m["name"], "onnx")
    if not e or bool(e.get("tiny")) != bool(o.tiny) or not os.path.exists(path) or os.path.getmtime(path) < os.path.getmtime(best):
        # a run stopped after its checkpoint but before writing the model: write it now
        export.onnx_export(model, m, path)
        files = split_files(m["name"], o.tiny)
        ck = torch.load(os.path.join(run_dir, "ckpt.pt"), weights_only=False)
        export.record(m["name"], {"file": os.path.basename(path), "kind": "seg", "tiny": bool(o.tiny), "steps": ck["total"], "steps_run": ck["step"],
                                  "sites": {k: [os.path.basename(f)[:-4] for f in v] for k, v in files.items()}, "test_scores": {}})
    return score_seg(m, o, cfg, log, model, split_files(m["name"], o.tiny)["test"], run_dir)


def train_seg(m, o, cfg, log):
    from trainlib import seg

    files = split_files(m["name"], o.tiny)
    if o.tiny:
        n = cfg["tiny_sites"]
        files = {k: v[:n] for k, v in files.items()}
    if not files["train"]:
        raise SystemExit(f"{m['name']}: no harvested samples: run `python tools/labels.py {m['name']}` (or tools/setup.py)")
    log(f"{m['name']}: {len(files['train'])} train, {len(files['val'])} val, {len(files['test'])} test sites")
    tr, va, te = (seg.load(files[k], m["task"]) for k in ("train", "val", "test"))
    run_dir = defs.data_dir("runs", m["name"] + ("_tiny" if o.tiny else ""))
    if o.tiny:
        for f in glob.glob(os.path.join(run_dir, "*")):
            os.remove(f)
    t0 = time.time()
    steps = o.steps or (cfg["tiny_steps"] if o.tiny else None)
    crop = cfg["tiny_crop"] if o.tiny else None
    model = seg.train(m, tr, va, run_dir, cfg, steps=steps, crop_px=crop, overfit=o.overfit, log=log)
    secs = time.time() - t0
    path = export.model_path(m["name"], "onnx")
    export.onnx_export(model, m, path)
    entry = {"file": os.path.basename(path), "kind": "seg", "tiny": bool(o.tiny), "train_s": round(secs, 1), "steps": steps or m["train"]["steps"],
             "sites": {k: [os.path.basename(f)[:-4] for f in v] for k, v in files.items()}, "test_scores": {}}
    export.record(m["name"], entry)
    return score_seg(m, o, cfg, log, model, files["test"], run_dir)


def score_seg(m, o, cfg, log, model, test_files, run_dir):
    """score each test site once (per site counts kept, so a rerun goes on where it stopped; the
    reference's counts are kept across trainings, it never changes), then sum them"""
    from trainlib import metrics, reference, seg

    win, dev = cfg["window"], seg.device(cfg)
    t0 = time.time()
    entry = export.index()[m["name"]]
    who = {"model": (entry["trained"], lambda: seg.torch_prob_fn(model.to(dev), m, dev, win), run_dir)}
    if not o.no_reference and reference.available(m):
        ref_key = f"{export.def_hash(m['name'])} {os.path.getmtime(m['reference']['onnx'])}"
        who["reference"] = (ref_key, lambda: reference.prob_fn(m, win), defs.data_dir("runs", m["name"] + "_reference"))
    fns, totals, done = {}, {}, {}
    for name, (key, make, d) in who.items():
        totals[name], done[name] = metrics.Counts(), 0
        for f in test_files:
            site = os.path.basename(f)[:-4]
            cp = os.path.join(d, "scores", site + ".json")
            got = json.load(open(cp)) if os.path.exists(cp) else None
            if got is None or got["key"] != key:
                if o.budget_s is not None and time.time() - t0 > o.budget_s:
                    continue
                if name not in fns:
                    fns[name] = make()
                c = seg.score(fns[name], seg.load([f], m["task"]), m, metrics.Counts())
                os.makedirs(os.path.dirname(cp), exist_ok=True)
                got = {"key": key, "counts": c.c}
                json.dump(got, open(cp, "w"))
                log(f"scored {name} on {site} ({time.time() - t0:.0f} s)")
            for k, v in got["counts"].items():
                totals[name].add(k, **v)
            done[name] += 1
    entry["test_scores"] = {name: metrics.report(c) for name, c in totals.items()}
    entry["test_sites_scored"] = done
    export.record(m["name"], entry, stamp=False)
    if any(n < len(test_files) for n in done.values()):
        log(f"scored {done} of {len(test_files)} test sites: rerun with --score to go on")
        sys.exit(OUT_OF_TIME)
    return entry


def main():
    a = argparse.ArgumentParser()
    a.add_argument("model")
    a.add_argument("--tiny", action="store_true")
    a.add_argument("--steps", type=int)
    a.add_argument("--overfit", action="store_true")
    a.add_argument("--no-reference", action="store_true")
    a.add_argument("--score", action="store_true")
    a.add_argument("--budget-s", type=float)
    o = a.parse_args()
    m = defs.model(o.model)
    cfg = defs.setup()["train"]
    log = lambda s: print(s, flush=True)  # noqa: E731
    if m["kind"] == "seg" and o.score:
        e = rescore(m, o, cfg, log)
    elif m["kind"] == "seg":
        e = train_seg(m, o, cfg, log)
    elif m["kind"] == "gbdt":
        from trainlib import gbdt
        e = gbdt.train(m, o, log)
    elif m["kind"] == "chips":
        from trainlib import chips
        e = chips.train(m, o, cfg, log)
    elif m["kind"] == "plans":
        from trainlib import plans
        e = plans.train(m, o, log)
    else:
        raise SystemExit(f"{o.model}: unknown kind {m['kind']}")
    print(json.dumps({k: v for k, v in e.items() if k != "sites"}, indent=1, default=str))


if __name__ == "__main__":
    main()
