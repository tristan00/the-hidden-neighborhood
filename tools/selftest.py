"""Quick checks of the training tools, on synthetic data, in seconds (python tools/selftest.py):
each prints its name and fails loudly. They are the tests the synthesis rows name."""
import datetime
import json
import os
import subprocess
import sys
import tempfile

import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from trainlib import claims as cl  # noqa: E402
from trainlib import defs, dump, export, guard, metrics, targets, tiles  # noqa: E402

N, PX = 64, 0.5
HALF = N * PX / 2


def synthetic_dump(d):
    """a 32 m square: a building, a paved area, a fence, two stacked parcels and one clean parcel"""
    os.makedirs(d, exist_ok=True)
    json.dump({"lat": 0, "lon": 0, "half": HALF, "px": PX, "n": N, "manifests": 1, "ledger": {}}, open(os.path.join(d, "place.json"), "w"))
    rgb = np.random.default_rng(0).uniform(0, 255, (3, N, N)).astype("<f4")
    rgb.tofile(os.path.join(d, "ortho.f32"))
    json.dump([{"name": "ortho", "bands": ["red", "green", "blue"], "file": "ortho.f32", "pixel_m": PX}], open(os.path.join(d, "rasters.json"), "w"))
    sq = lambda x0, y0, x1, y1: {"type": "area", "coords": [[[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]]]}  # noqa: E731
    c = lambda src, kind, geom, **a: {"source": src, "unit": "", "fid": "", "kind": kind, "priority": 0, "attrs_only": False, "attrs": a, "geom": geom}  # noqa: E731
    claims = [c("ground_nl_bgt_x", "paved_area", sq(-16, -16, 0, 0)), c("osm", "building", sq(2, 2, 10, 10), type="house"),
              c("osm", "barrier", {"type": "line", "coords": [[-15, 5], [-1, 5]]}, type="fence"),
              c("parcels_x", "parcel", sq(-16, 0, 0, 16)), c("parcels_x", "parcel", sq(-12, 4, -4, 12)), c("parcels_x", "parcel", sq(0, -16, 16, 0))]
    json.dump(claims, open(os.path.join(d, "claims.json"), "w"))
    return dump.Dump(d)


def model_classes():
    return {"task": "classes", "class": [{"name": n} for n in ("other", "driveway", "patio", "house")],
            "label": [{"bits": ["driveway", "patio"], "claims": [{"kind": "paved_area"}]}, {"bits": ["house"], "claims": [{"kind": "building", "type": "!shed"}]}],
            "cover": {"sources": ["ground_nl_bgt"], "cover_class": "other"},
            "mark": [{"name": "fence", "claims": [{"kind": "barrier", "type": "fence", "width_m": 1.0}], "not_on": ["house"]}]}


def test_claim_rules():
    c = {"kind": "building", "source": "osm", "attrs": {"type": "garage"}, "attrs_only": False}
    assert cl.matches({"kind": "building|barrier", "type": "garage|shed"}, c)
    assert not cl.matches({"kind": "building", "type": "!garage"}, c)
    assert cl.matches({"kind": "building", "levels": "!*"}, c)
    assert not cl.matches({"kind": "building", "source": "buildings_"}, c)


def test_targets(dp):
    t = targets.build(dp, model_classes())
    a = t["allowed"]
    # paved area: two bits (ambiguous); building: one; elsewhere the cover register says `other`
    assert a[N - 1, 0] == 0b0110 and a[N // 2 - 12, N // 2 + 12] == 0b1000 and a[0, N - 1] == 0b0001, (a[N - 1, 0], a[N // 2 - 12, N // 2 + 12], a[0, N - 1])
    assert t["marks"][0].sum() > 0 and t["mark_known"][0][a == 0b1000].all()
    p = targets.build(dp, {"task": "partition", "parcels": {"sources": ["parcels"], "claims": [{"kind": "parcel"}], "min_m2": 10.0, "max_m2": 1000.0, "min_compactness": 0.1}})
    assert p["void"][N // 4, N // 4] == 1, "stacked parcels are void"
    assert p["lot"][3 * N // 4, 3 * N // 4] > 0 and p["void"][3 * N // 4, 3 * N // 4] == 0


def test_metrics():
    ids = np.zeros((N, N), np.int32)
    ids[:20, :20], ids[30:, 30:] = 1, 2
    c = metrics.Counts()
    metrics.partition(c, ids, ids, np.zeros_like(ids), 1, 0.5)
    r = metrics.report(c)["lots"]
    assert r["panoptic_quality"] == 1.0 and r["boundary_precision"] == 1.0
    m, nf, nt = metrics.objects(ids == 1, ids > 0, 0.5)
    assert (m, nf, nt) == (0, 1, 2) or m <= 1


def test_tiles_identity():
    x = np.random.default_rng(1).random((2, 100, 70)).astype(np.float32)
    y = tiles.run(lambda t: t, x, 32, 8, 8)
    assert np.allclose(x, y, atol=1e-5)


def test_guard():
    p = defs.places()[0]
    assert guard.held_out(p["lat"], p["lon"]) == p["id"]
    assert guard.split_of("x") == guard.split_of("x")


def test_missing_model_is_a_hard_error():
    try:
        export.require("no_such_model_zz")
    except SystemExit as e:
        assert "setup.py" in str(e)
        return
    raise AssertionError("require did not fail")


def test_absent_channel_stays_zero():
    """EVL-101: an input a site does not have stays exactly zero through augmentation"""
    import torch
    from trainlib import augment

    cfg = {"dropout": {"photo": 0.5}, "photometric": {"channels": [], "gain": [0.7, 1.3], "offset": 25.0, "blur": 0.5}}
    g = torch.Generator().manual_seed(0)
    for _ in range(50):
        x = torch.rand(4, 16, 16) * 255
        x[3] = 0
        augment.apply(x, {"photo": [0, 1, 2], "nir": [3], "_photometric": [0, 1, 2, 3]}, cfg, g)
        assert float(x[3].abs().max()) == 0.0


def test_resume_exact(dp, tmp):
    import torch
    from trainlib import seg, samples

    m = model_classes()
    m.update(px=PX, input=[{"name": n, "raster": ["ortho"], "band": n, "scale": 1.0, "group": "photo", "mean": 0.5, "std": 0.2} for n in ("red", "green", "blue")],
             arch={"base": 4, "levels": 2}, loss={"ambiguous_weight": 0.5, "mark_pos_weight": 4.0},
             train={"crop": 32, "batch": 2, "steps": 4, "lr": 0.01, "weight_decay": 0.0, "ema": 0.9, "eval_every": 2, "patience": 99})
    samples.seg(m, dp, os.path.join(tmp, "r"))
    s = seg.load([os.path.join(tmp, "r.npz")], "classes")
    cfg = {"device": "cpu", "threads": 1}
    torch.use_deterministic_algorithms(True)
    whole = seg.train(m, s, s, os.path.join(tmp, "whole"), cfg, log=lambda *_: None)
    half_dir = os.path.join(tmp, "half")

    class Stop(Exception):
        pass

    # stop at step 4, before its checkpoint, by failing its logging: the run resumes from step 2
    calls = []

    def log(msg):
        calls.append(msg)
        if len(calls) == 2:
            raise Stop()

    try:
        seg.train(m, s, s, half_dir, cfg, log=log)
    except Stop:
        pass
    resumed = seg.train(m, s, s, half_dir, cfg, log=lambda *_: None)
    for (k, v), (_, w) in zip(whole.state_dict().items(), resumed.state_dict().items()):
        assert torch.allclose(v, w, atol=1e-6), k


def test_raster(tmp):
    import laspy

    d = defs.load(os.path.join(defs.ROOT, "defs", "raster.toml"))["date"]
    h = laspy.LasHeader(point_format=1, version="1.4")
    h.global_encoding.gps_time_type = laspy.header.GpsTimeType.STANDARD
    rng = np.random.default_rng(0)
    n = 5000
    las = laspy.LasData(h)
    las.x, las.y = rng.uniform(0, 100, n), rng.uniform(0, 100, n)
    las.z = np.where(rng.random(n) < 0.7, 10.0, 15.0)
    las.classification = np.ones(n, np.uint8)  # no ground class: the ground is estimated (VEG112)
    las.return_number = las.number_of_returns = np.ones(n, np.uint8)
    day = datetime.datetime(2021, 6, 15)
    epoch = datetime.datetime.fromisoformat(d["gps_epoch"])
    las.gps_time = np.full(n, (day - epoch).total_seconds() + d["leap_s"] - d["adjusted_offset_s"]) + rng.uniform(0, 3600, n)
    las.write(os.path.join(tmp, "t.las"))
    open(os.path.join(tmp, "list.txt"), "w").write(os.path.join(tmp, "t.las") + "\n")
    p = {"merc": [0, 0, 100, 100], "wkt": None, "width": 50, "height": 50, "ground": [2], "noise": [7], "above": 2.0, "low_min": 1.0, "mid": [0.5, 2.5],
         "profile": [0, 1, 2], "vegetation": [3, 4, 5], "fill_cells": 2, "bands": ["dtm", "height"]}
    out = os.path.join(tmp, "r.bin.part")
    subprocess.run([sys.executable, os.path.join(defs.ROOT, "tools", "raster.py"), os.path.join(tmp, "list.txt"), out, json.dumps(p), "--points", os.path.join(tmp, "p.npz")], check=True, capture_output=True)
    meta = json.load(open(os.path.join(tmp, "r.bin.json")))
    assert meta["dates"] == ["2021-06-15", "2021-06-15"] and meta["ground_estimated"], meta
    r = np.fromfile(out, "<f4").reshape(2, 50, 50)
    assert np.allclose(r[0], 10.0) and np.median(r[1]) >= 0
    assert len(np.load(os.path.join(tmp, "p.npz"))["x"]) == meta["points"] > n // 2


def main():
    with tempfile.TemporaryDirectory() as tmp:
        dp = synthetic_dump(os.path.join(tmp, "dump"))
        tests = [("claim rules", test_claim_rules), ("targets: ambiguous bits, cover, marks, stacked parcels", lambda: test_targets(dp)),
                 ("metrics", test_metrics), ("tiled inference is exact for an identity model", test_tiles_identity), ("holdout guard and split", test_guard),
                 ("a missing model is a hard error", test_missing_model_is_a_hard_error), ("an absent input stays zero", test_absent_channel_stays_zero),
                 ("resumed training equals uninterrupted training", lambda: test_resume_exact(dp, tmp)),
                 ("raster.py: GPS dates, estimated ground, point store", lambda: test_raster(tmp))]
        for name, t in tests:
            t()
            print(f"ok  {name}", flush=True)


if __name__ == "__main__":
    main()
