"""One trainer for every model in defs/models (driven by its file; the old train_*.py scripts are
rows there now).

usage: python tools/train.py <model> [--tiny] [--steps N] [--overfit] [--eval-only] [--no-reference]

Trains on the training split of what tools/labels.py harvested, picks the checkpoint by validation
loss, scores it on the test split (per class, never a composite) and, where the model file names an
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


def train_seg(m, o, cfg, log):
    from trainlib import reference, seg, metrics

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
    win = cfg["window"]
    dev = seg.device(cfg)
    scores = {"model": metrics.report(seg.score(seg.torch_prob_fn(model.to(dev), m, dev, win), te, m, metrics.Counts()))}
    if not o.no_reference and reference.available(m):
        scores["reference"] = metrics.report(seg.score(reference.prob_fn(m, win), te, m, metrics.Counts()))
    path = export.model_path(m["name"], "onnx")
    export.onnx_export(model, m, path)
    entry = {"file": os.path.basename(path), "kind": "seg", "tiny": bool(o.tiny), "train_s": round(secs, 1), "steps": steps or m["train"]["steps"],
             "sites": {k: [os.path.basename(f)[:-4] for f in v] for k, v in files.items()}, "test_scores": scores}
    export.record(m["name"], entry)
    return entry


def main():
    a = argparse.ArgumentParser()
    a.add_argument("model")
    a.add_argument("--tiny", action="store_true")
    a.add_argument("--steps", type=int)
    a.add_argument("--overfit", action="store_true")
    a.add_argument("--no-reference", action="store_true")
    o = a.parse_args()
    m = defs.model(o.model)
    cfg = defs.setup()["train"]
    log = lambda s: print(s, flush=True)  # noqa: E731
    if m["kind"] == "seg":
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
