import json
import os
import pickle
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
from shapely import affinity
from shapely.geometry import LineString, Polygon, box
from shapely.ops import unary_union
from shapely.strtree import STRtree

sys.path.insert(0, str(Path(__file__).parent))
import targets
from data import N, RES, SIZE, sites

EXE = Path(os.environ.get("MAPGEN_EXE", Path(__file__).resolve().parents[2] / "target" / "release" / "mapgen.exe"))
MADE = {"driveway": "driveway", "patio": "patio", "deck": "deck", "pool": "pool", "shed": "outbuilding", "garage": "outbuilding", "house": "house", "terrace": "house", "apartments": "house", "shop": "house", "school": "house", "restaurant": "house", "other": "house"}
GROUND = {"green": ["lawn", "shrub", "canopy", "grassland", "bare", "wetland", "island", "deck", "patio", "steps", "court", "trampoline", "hottub", "planter", "playset", "water"], "building": ["house", "outbuilding"], "street": ["street"], "walk": ["walk"],
          "drive": ["driveway"], "parking": ["parking"], "water": ["pool", "water"]}
LINES = {"fence": ("Fence",), "hedge": ("Hedge", "Hedges"), "wall": ("Retaining Wall", "Stone Wall", "Wall (Other)")}
COVER = {13: 4, 15: 4, 14: 4, 10: 5, 18: 3, 19: 3, 20: 2, 21: 2, 22: 2, 23: 2, 24: 2, 25: 2, 100: 1, 101: 6}
LEAST = {"driveway": 8, "patio": 4, "deck": 4, "pool": 5, "outbuilding": 4, "house": 45}
NAMES = {"fx": set(LEAST) - {"outbuilding"}, "ct": {"house", "outbuilding", "driveway", "pool"}, "cc": set(LEAST), "kc": set(LEAST)}


def clean(g):
    g = g if g.is_valid else g.buffer(0)
    return g if not g.is_empty else None


def truth(s, place):
    z = pickle.load(open(s.dir / "labels.pkl", "rb"))
    rows = []
    paint = targets.paint
    targets.paint = lambda t, r: rows.extend(r)
    {"cape": targets.cape, "fairfax": targets.fairfax, "ct": targets.ct, "king": targets.king}[s.labels](z)
    targets.paint = paint
    name = {v: k for k, v in targets.A.items()}
    size, (cx, cy), out = place["size_m"], s.to_local(place["lon"], place["lat"]), {}
    ox, oy = cx - size / 2, cy - size / 2
    win = box(ox, oy, ox + size, oy + size)
    for g, v in rows:
        k = name.get(int(v))
        if k in LEAST and g is not None:
            for q in targets.rings(g if g.is_valid else targets.even_odd(g)):
                if win.contains(q.centroid) and q.area >= LEAST[k]:
                    out.setdefault(k, []).append(affinity.translate(q, -ox, -oy))
    return out


def described(a):
    for p in a["properties"]:
        for f in p["yard"]["features"]:
            yield f["kind"], f["outline"]
        for b in p["buildings"]:
            yield b["kind"], b["footprint"]
        for b in p["yard"]["barriers"]:
            yield b["kind"], b["line"]
    for b in a.get("barriers", []):
        yield b["kind"], b["line"]
    for f in a.get("features", []):
        yield f["kind"], f["outline"]
    for b in a.get("buildings", []):
        yield b["kind"], b["footprint"]


def mapped(path):
    with tempfile.TemporaryDirectory() as d:
        out = Path(d) / "m.json"
        subprocess.run([str(EXE), "objects", str(path), str(out)], check=True)
        return [(r["kind"], r["points"]) for r in json.load(open(out))]


def objects(rows):
    out = {}
    for k, pts in rows:
        k = MADE.get(k)
        if k and len(pts) >= 3:
            g = clean(Polygon(pts))
            if g is not None and g.area >= LEAST[k]:
                out.setdefault(k, []).append(g)
    return out


def covered(a, b, share=0.4):
    if not a or not b:
        return 0
    t = STRtree(b)
    return sum(sum(g.intersection(b[i]).area for i in t.query(g)) >= share * g.area for g in a)


def shift(want, got):
    w, g = unary_union(want.get("house", [])), unary_union(got.get("house", []))
    if w.is_empty or g.is_empty:
        return 0.0, 0.0
    return max(((x / 2, y / 2) for x in range(-8, 9) for y in range(-8, 9)), key=lambda d: affinity.translate(w, *d).intersection(g).area)


def barriers(s, place, dx, dy):
    z = pickle.load(open(s.dir / "labels.pkl", "rb")).get("line", [])
    cx, cy, h = *s.to_local(place["lon"], place["lat"]), place["size_m"] / 2
    win, out = box(0, 0, 2 * h, 2 * h), {}
    for k, names in LINES.items():
        g = unary_union([affinity.translate(g, h - cx + dx, h - cy + dy) for g, p in z if p.get("AMENTYPE", p.get("Type")) in names])
        out[k] = g.intersection(win)
    return out


def drawn(rows):
    out = {k: [] for k in LINES}
    for k, pts in rows:
        k = {"fence_line": "fence", "hedge_line": "hedge", "guard_rail": "fence", "retaining_wall": "wall"}.get(k, k)
        if k in out and len(pts) >= 2:
            out[k].append(LineString(pts))
    return {k: unary_union(v) for k, v in out.items()}


def ground(s, place, path, dx, dy):
    with tempfile.TemporaryDirectory() as d:
        out = Path(d) / "c.bin"
        subprocess.run([str(EXE), "cover", str(path), str(out)], check=True)
        raw = np.fromfile(out, np.uint8)
    n = int(len(raw) ** 0.5)
    made = np.vectorize(lambda v: COVER.get(v, 0), otypes=[np.uint8])(raw).reshape(n, n)
    cx, cy = s.to_local(place["lon"], place["lat"])
    at = (np.arange(n) + 0.5) * 0.5 - place["size_m"] / 2
    col, row = ((at + cx - dx) / RES).astype(int), ((SIZE - (at + cy - dy)) / RES).astype(int)
    t = np.load(s.dir / "y.npz")["t"][np.clip(row, 0, N - 1)][:, np.clip(col, 0, N - 1)]
    true = np.full((n, n), 255, np.uint8)
    for i, names in enumerate(GROUND.values()):
        bits = sum(targets.A[k] for k in names)
        true[(t > 0) & ((t & ~bits) == 0)] = i
    ok = true < 255
    c = np.zeros((len(GROUND),) * 2, int)
    np.add.at(c, (true[ok], made[ok]), 1)
    return c


def main():
    total, lines, cover = {}, {}, 0
    for arg in sys.argv[1:]:
        name, path = arg.split("=")
        s = sites(None, name)[0]
        a = json.load(open(path))
        want = truth(s, a["place"])
        dx, dy = shift(want, objects(described(a)))
        want = {k: [affinity.translate(q, dx, dy) for q in v] for k, v in want.items()}
        cover = cover + ground(s, a["place"], path, dx, dy)
        for stage, rows in (("described", list(described(a))), ("map", mapped(path))):
            if s.labels == "cape":
                real, made = barriers(s, a["place"], dx, dy), drawn(rows)
                for k in LINES:
                    near = lambda x, y: x.intersection(y.buffer(1.5)).length
                    lines[k, stage] = lines.get((k, stage), 0) + np.array([near(real[k], made[k]), real[k].length, near(made[k], real[k]), made[k].length])
            got = objects(rows)
            for k in NAMES[name[:2]]:
                w, g = want.get(k, []), got.get(k, [])
                inter = union = 0.0
                if w or g:
                    uw, ug = unary_union(w), unary_union(g)
                    inter, union = uw.intersection(ug).area, uw.union(ug).area
                t = total.setdefault((k, stage), np.zeros(6))
                t += [covered(w, g), len(w), covered(g, w), len(g), inter, union]
    for (k, stage), (hit, n, good, made, i, u) in sorted(total.items()):
        print(f"{k:12s} {stage:10s} found {hit / max(n, 1):4.0%} of {int(n):4d}   right {good / max(made, 1):4.0%} of {int(made):4d}   area IoU {i / max(u, 1):.2f}")
    for (k, stage), (hit, n, good, made) in sorted(lines.items()):
        print(f"{k:12s} {stage:10s} found {hit / max(n, 1):4.0%} of {n:5.0f} m  right {good / max(made, 1):4.0%} of {made:5.0f} m")
    print(f"ground right {np.trace(cover) / cover.sum():.1%}")
    for i, k in enumerate(GROUND):
        if cover[i].sum():
            print(f"{k:12s} found {cover[i, i] / cover[i].sum():4.0%}  right {cover[i, i] / max(cover[:, i].sum(), 1):4.0%}")


if __name__ == "__main__":
    main()
