"""One site's samples for an image model: its input bytes and targets, or why it gives none."""
import numpy as np

from . import inputs, metrics, targets


def sharp_enough(m, dump):
    """a model with max_input_m needs one of its photo rasters at least that sharp"""
    lim = m.get("max_input_m")
    if not lim:
        return True, None
    rasters = {r for s in m["input"] if s.get("group") == "photo" for r in s.get("raster", s.get("flag", []))}
    got = {r: dump.rasters[r]["pixel_m"] for r in rasters if r in dump.rasters}
    if not got or min(got.values()) > lim:
        return False, f"no photo raster at {lim} m/px or finer here ({got or 'none'})"
    return True, None


def seg(m, dump, base):
    ok, why = sharp_enough(m, dump)
    if not ok:
        return {"ok": False, "why": why}
    x, present = inputs.build(dump, m["input"])
    t = targets.build(dump, m)
    if m["task"] == "partition":
        known = int((t["void"] == 0).sum())
        stats = {"lots": int(len(np.unique(t["lot"])) - 1), "known_share": round(known / t["void"].size, 3)}
        if stats["lots"] == 0:
            return {"ok": False, "why": "no parcel passing the filters", **stats}
    else:
        a = t["allowed"]
        known = int((a != 0).sum())
        one = metrics.popcount(a) == 1
        per = {c["name"]: int((one & ((a & np.uint32(1 << i)) != 0)).sum()) for i, c in enumerate(m["class"])}
        stats = {"known_share": round(known / a.size, 3), "class_px": {k: v for k, v in per.items() if v},
                 "mark_px": {mk["name"]: int(t["marks"][k].sum()) for k, mk in enumerate(m.get("mark", []))}}
        if known == 0:
            return {"ok": False, "why": "no labelled pixel", **stats}
    stats["inputs_present"] = [s["name"] for s, p in zip(m["input"], present) if p]
    np.savez_compressed(base + ".npz", x=x, present=np.array(present), **t)
    return {"ok": True, **stats}
