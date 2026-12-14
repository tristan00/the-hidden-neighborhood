"""Per-pixel labels from a dump's claims, as a model file says.

task = "classes" (YardNet, the ground net): each pixel gets a bitmask of the area classes it may be
  (bit i = class i; several bits where a source is ambiguous, e.g. a building whose roof shape no
  source states may be any roof class; 0 = unknown, never a loss). `[[label]]` entries paint in
  order, later over earlier: `bits` (class names) and `claims` (rules). Where a `cover` source (one
  that partitions the ground completely) answered, a pixel no label reached is `cover_class`;
  elsewhere it stays unknown (SRC148: each class learns only where its sources are complete).
  `[[mark]]` entries are thin things (fences, hedges, walls, kerbs) learnt as separate yes/no maps:
  known everywhere at a site where one of the mark's `complete` sources answered, else known yes at
  the mark and known no only on area classes it cannot stand on (`not_on`).
task = "partition" (the lot net): lot ids from parcels passing the model file's filters; void where
  parcels overlap or a parcel fails a filter; outside (0) where none lies, at sites where a parcel
  source answered.
"""
import numpy as np
from shapely.ops import unary_union

from . import claims as cl
from . import draw


def _shapes(dump, rules):
    out = []
    for c, rule in cl.select(rules, dump.claims):
        out.append(draw.shape(c["geom"], width_m=rule.get("width_m"), radius_m=rule.get("radius_m")))
    return [s for s in out if s is not None and not s.is_empty]


def answered(dump, prefixes):
    return any(any(s.startswith(p) for p in prefixes) for s in dump.sources())


def classes(dump, m):
    names = [c["name"] for c in m["class"]]
    bit = {n: 1 << i for i, n in enumerate(names)}
    n = dump.n
    allowed = np.zeros((n, n), np.uint32)
    for lab in m["label"]:
        v = 0
        for b in lab["bits"]:
            v |= bit[b]
        shapes = _shapes(dump, lab["claims"])
        if shapes:
            draw.burn(shapes, n, dump.half, dump.px, values=[v] * len(shapes), out=allowed)
    cov = m.get("cover", {})
    if cov and answered(dump, cov["sources"]):
        allowed[allowed == 0] = bit[cov["cover_class"]]
    marks = np.zeros((len(m.get("mark", [])), n, n), np.uint8)
    known = np.zeros_like(marks)
    for k, mk in enumerate(m.get("mark", [])):
        shapes = _shapes(dump, mk["claims"])
        if shapes:
            draw.burn(shapes, n, dump.half, dump.px, out=marks[k], all_touched=True)
        if answered(dump, mk.get("complete", [])):
            known[k] = 1
        else:
            off = 0
            for b in mk.get("not_on", []):
                off |= bit[b]
            known[k] = ((allowed & off) != 0) & (allowed != 0) & (marks[k] == 0)
            known[k] |= marks[k]
    return {"allowed": allowed, "marks": marks, "mark_known": known}


def compactness(p):
    """isoperimetric quotient 4 pi A / P^2 (1 for a disc)"""
    return 4 * np.pi * p.area / max(p.length, np.finfo(float).eps) ** 2


def partition(dump, m):
    f = m["parcels"]
    n = dump.n
    ids = np.zeros((n, n), np.int32)
    void = np.zeros((n, n), np.uint8)
    if not answered(dump, f["sources"]):
        void[:] = 1
        return {"lot": ids, "void": void}
    good, bad = [], []
    for c, _ in cl.select(f["claims"], dump.claims):
        s = draw.shape(c["geom"])
        if s is None or s.is_empty:
            continue
        ok = f["min_m2"] <= s.area <= f["max_m2"] and compactness(s) >= f["min_compactness"]
        (good if ok else bad).append(s)
    # stacked parcels: count each shape on its own (rasterising overwrites, so add)
    count = np.zeros((n, n), np.int32)
    for s in good + bad:
        count += draw.burn([s], n, dump.half, dump.px, dtype=np.int32)
    draw.burn(good, n, dump.half, dump.px, values=list(range(1, len(good) + 1)), out=ids)
    if bad:
        void |= draw.burn([unary_union(bad)], n, dump.half, dump.px)
    void |= (count > 1).astype(np.uint8)
    ids[void > 0] = 0
    return {"lot": ids, "void": void}


def build(dump, m):
    return partition(dump, m) if m["task"] == "partition" else classes(dump, m)
