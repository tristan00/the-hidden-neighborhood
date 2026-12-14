"""Measure the blur at which the street segmenter's labels stop being stable, for defs/photos.toml
[quality] min_sharpness. Development-site views only (never a test place).

args: views_dir out_json n accuracy_json...
views_dir: views of known pose cut from panoramas (out/cache/photos/panoramax/img, files
<panorama id>_known_*.jpg, written by `mapmaker photos-pose`); only the panoramas named in the given
development sites' pose_accuracy.json (out/sites/<id>/photos) are used. A seeded draw of n of them is
blurred by Gaussian kernels of increasing width; each version is segmented with the model of
defs/photos.toml [model], and its labels are compared with the sharp view's. The reference for
"stable" is the segmenter's own jitter: the share of labels that change when the sharp view is
shifted by one pixel. A blur level is harmful when it changes more labels than that jitter. The
sharpness (variance of the 4-neighbour Laplacian at [quality] sharp_width wide, as
crates/verify/src/photos/quality.rs) of each version is recorded with its label change, and the
output gives the sharpness below which the median view changes more labels than its own jitter.
"""
import json
import os
import random
import subprocess
import sys
import tempfile
import tomllib

import numpy as np
from PIL import Image, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def sharpness(im, width):
    g = im.convert("L")
    g = g.resize((width, round(g.height * width / g.width)), Image.BILINEAR)
    a = np.asarray(g, dtype=np.float64)
    c = a[1:-1, 1:-1]
    lap = (a[:-2, 1:-1] - c) + (a[2:, 1:-1] - c) + (a[1:-1, :-2] - c) + (a[1:-1, 2:] - c)
    return float(lap.var())


def main():
    views, out, n = sys.argv[1], sys.argv[2], int(sys.argv[3])
    ids = {c["id"] for a in sys.argv[4:] for c in json.load(open(a))["cases"]}
    d = tomllib.load(open(os.path.join(ROOT, "defs", "photos.toml"), "rb"))
    q, model, seed = d["quality"], d["model"], d["sample"]["seed"]
    files = sorted(f for f in os.listdir(views) if "_known_" in f and f.split("_known_")[0] in ids)
    random.Random(seed).shuffle(files)
    files = files[:n]
    # Gaussian radii in pixels of the view, from none to a blur that wipes out window detail
    radii = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0]
    tmp = tempfile.mkdtemp(prefix="blur_")
    items, meta = [], []
    for f in files:
        im = Image.open(os.path.join(views, f)).convert("RGB")
        shifted = im.transform(im.size, Image.AFFINE, (1, 0, -1, 0, 1, 0))
        for k, r in enumerate(["shift"] + radii):
            v = shifted if r == "shift" else (im if r == 0.0 else im.filter(ImageFilter.GaussianBlur(r)))
            p = os.path.join(tmp, f"{f}_{k}.png")
            v.save(p)
            items.append([p, p + ".seg"])
            meta.append((f, r, im.size, sharpness(v, q["sharp_width"])))
    lp = os.path.join(tmp, "list.json")
    json.dump(items, open(lp, "w"))
    env = dict(os.environ)
    subprocess.run([model["python"], os.path.join(ROOT, model["script"]), lp, json.dumps(model["params"])], check=True, env=env, stdout=subprocess.DEVNULL)
    rows = []
    for f in files:
        mine = [(i, m) for i, m in enumerate(meta) if m[0] == f]
        (w, h) = mine[0][1][2]
        lab = {m[1]: np.fromfile(items[i][1], dtype=np.uint8).reshape(h, w) for i, m in mine}
        sharp = lab[0.0]
        # the shifted view's labels moved back by the pixel, compared away from the edge column
        jitter = float((lab["shift"][:, 2:] != sharp[:, 1:-1]).mean())
        for i, m in mine:
            if m[1] in ("shift", 0.0):
                continue
            rows.append({"view": f, "radius_px": m[1], "sharpness": m[3], "changed": float((lab[m[1]] != sharp).mean()), "jitter": jitter})
        rows.append({"view": f, "radius_px": 0.0, "sharpness": next(m[3] for _, m in mine if m[1] == 0.0), "changed": 0.0, "jitter": jitter})
    by_r = {}
    for r in rows:
        by_r.setdefault(r["radius_px"], []).append(r)
    summary = []
    for r in sorted(by_r):
        v = by_r[r]
        summary.append({
            "radius_px": r,
            "median_sharpness": float(np.median([x["sharpness"] for x in v])),
            "median_changed": float(np.median([x["changed"] for x in v])),
            "median_jitter": float(np.median([x["jitter"] for x in v])),
            "share_of_views_changed_beyond_jitter": float(np.mean([x["changed"] > x["jitter"] for x in v])),
        })
    # the sharpness at the first blur where most views change more than their own jitter
    first = next((s for s in summary if s["share_of_views_changed_beyond_jitter"] > 0.5), None)
    res = {"views": len(files), "seed": seed, "summary": summary, "min_sharpness": first and first["median_sharpness"], "rows": rows}
    json.dump(res, open(out, "w"), indent=1)
    for s in summary:
        print(s)
    print("min_sharpness", res["min_sharpness"])


if __name__ == "__main__":
    main()
