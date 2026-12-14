"""Scripted review captures and contact sheets (SRC180, GAM252). Drives the viewer (mapview) through
its command line with fixed cameras and writes labelled contact sheets; values in defs/capture.toml.

  python tools/capture.py route MAP OUT       stops along the streets at set hours and camera modes
  python tools/capture.py buildings MAP OUT   roofs (top) and styles (street side) of drawn buildings
  python tools/capture.py corners MAP OUT     junctions from several sides
  python tools/capture.py studio OUT [kinds]  each figure kind alone from several sides, per gait and
                                              stride phase (the locomotion check)

MAP is a build directory or map.json. The places framed are a seeded random draw over the map's
own features (never a hand-picked list), so the sheets stand for the map. Frames are offline
(no window). A sheet is OUT/<name>.png, its frames in OUT/<name>/."""
import json, math, random, subprocess, sys, tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
D = tomllib.loads((ROOT / "defs/capture.toml").read_text(encoding="utf-8"))
EXE = ROOT / D["exe"]
if not EXE.exists():
    EXE = EXE.with_suffix(".exe")


def load(m):
    p = Path(m)
    p = p / "map.json" if p.is_dir() else p
    return p, json.loads(p.read_text(encoding="utf-8"))


def bearing(dx, dy):
    """the compass bearing of a direction (degrees clockwise from north)"""
    return math.degrees(math.atan2(dx, dy)) % 360


def shoot(map_path, poses, out, extra=()):
    """render the poses (each with "out", "cam" and the rest mapview --poses reads) offline"""
    out.mkdir(parents=True, exist_ok=True)
    lst = out / "poses.json"
    lst.write_text(json.dumps(poses), encoding="utf-8")
    w, h = D["size"]
    cmd = [str(EXE), str(map_path), "--poses", str(lst), "--size", f"{w}x{h}", *extra]
    subprocess.run(cmd, check=True, cwd=ROOT)


def sheet(poses, labels, out):
    """the frames in a grid, each over its label"""
    from PIL import Image, ImageDraw
    w, h = D["size"]
    cols, lab = D["columns"], D["label"]
    rows = math.ceil(len(poses) / cols)
    img = Image.new("RGB", (cols * w, rows * (h + lab)), "white")
    dr = ImageDraw.Draw(img)
    for i, (p, t) in enumerate(zip(poses, labels)):
        x, y = (i % cols) * w, (i // cols) * (h + lab)
        f = Path(p["out"])
        if f.exists():
            img.paste(Image.open(f).convert("RGB"), (x, y))
        dr.text((x + lab // 4, y + h + lab // 4), t, fill="black")
    img.save(out)
    print("sheet", out, len(poses), "frames")


def run(name, map_path, poses, labels, out, extra=()):
    d = Path(out) / name
    for i, p in enumerate(poses):
        p["out"] = str(d / f"{i:03d}.png")
    shoot(map_path, poses, d, extra)
    sheet(poses, labels, Path(out) / f"{name}.png")


def route(m, out):
    p, mp = load(m)
    rng = random.Random(D["seed"])
    r = D["route"]
    streets = [s for s in mp.get("streets", []) if len(s.get("line", [])) >= 2]
    stops = rng.sample(streets, min(r["stops"], len(streets)))
    poses, labels = [], []
    for k, s in enumerate(stops):
        a, b = s["line"][0], s["line"][1]
        x, y = (a[0] + b[0]) / 2, (a[1] + b[1]) / 2
        yaw = bearing(b[0] - a[0], b[1] - a[1])
        for hour in r["hours"]:
            for mode in r["modes"]:
                if "span" in mode:
                    poses.append({"cam": [x, y, 0, -90], "top": mode["span"], "hour": hour})
                else:
                    poses.append({"cam": [x, y, yaw, mode["pitch"], mode["z"]], "hour": hour})
                labels.append(f"stop {k} {s.get('name', '')} {hour}h {mode['name']}")
    run("route", p, poses, labels, out)


def outer(b):
    return b["rings"][0] if b.get("rings") else []


def buildings(m, out):
    p, mp = load(m)
    rng = random.Random(D["seed"])
    c = D["buildings"]
    bs = [b for b in mp.get("buildings", []) if len(outer(b)) >= 3]
    pick = rng.sample(bs, min(c["count"], len(bs)))
    roofs, rl, styles, sl = [], [], [], []
    for k, b in enumerate(pick):
        r = outer(b)
        xs, ys = [q[0] for q in r], [q[1] for q in r]
        cx, cy = sum(xs) / len(xs), sum(ys) / len(ys)
        side = max(max(xs) - min(xs), max(ys) - min(ys))
        roofs.append({"cam": [cx, cy, 0, -90], "top": side * c["roof_span"], "hour": c["hour"]})
        rl.append(f"building {k} roof {b.get('roof_shape', '')}")
        # from its longest wall's outside, the wall's normal
        e = max(zip(r, r[1:]), key=lambda w: math.dist(w[0], w[1]))
        mx, my = (e[0][0] + e[1][0]) / 2, (e[0][1] + e[1][1]) / 2
        nx, ny = e[1][1] - e[0][1], -(e[1][0] - e[0][0])
        if (mx - cx) * nx + (my - cy) * ny < 0:
            nx, ny = -nx, -ny
        n = math.hypot(nx, ny) or 1
        back = max(b.get("height", 0), c["style_z"]) * c["style_back"]
        ex, ey = mx + nx / n * back, my + ny / n * back
        styles.append({"cam": [ex, ey, bearing(mx - ex, my - ey), c["style_pitch"], c["style_z"]], "hour": c["hour"]})
        sl.append(f"building {k} {b.get('kind', '')} {b.get('height', '')} m")
    run("roofs", p, roofs, rl, out)
    run("styles", p, styles, sl, out)


def corners(m, out):
    p, mp = load(m)
    rng = random.Random(D["seed"])
    c = D["corners"]
    ends = {}
    for s in mp.get("streets", []):
        for q in (s.get("line") or [])[:1] + (s.get("line") or [])[-1:]:
            ends.setdefault(tuple(q), []).append(s)
    junctions = [q for q, l in ends.items() if len(l) >= 3]
    pick = rng.sample(junctions, min(c["count"], len(junctions)))
    poses, labels = [], []
    for k, (x, y) in enumerate(pick):
        for i in range(c["sides"]):
            a = math.radians(360 * i / c["sides"])
            ex, ey = x + math.sin(a) * c["back"], y + math.cos(a) * c["back"]
            poses.append({"cam": [ex, ey, bearing(x - ex, y - ey), c["pitch"], c["z"]], "hour": c["hour"]})
            labels.append(f"junction {k} side {i}")
    run("corners", p, poses, labels, out)


def studio(out, kinds=None):
    s = D["studio"]
    all_kinds = list(tomllib.loads((ROOT / "defs/render/figures_kinds.toml").read_text(encoding="utf-8"))["kind"])
    kinds = kinds or all_kinds
    d = Path(out) / "studio"
    d.mkdir(parents=True, exist_ok=True)
    empty = d / "map.json"
    meta = {"lat": s["lat"], "lon": s["lon"], "half_size": s["half_size"], "label": "studio", "curb_height": 0.0, "generated_by": "tools/capture.py", "attribution": []}
    lists = ["streets", "surfaces", "curbs", "lots", "buildings", "barriers", "trees", "props", "markings", "bridges", "wires"]
    empty.write_text(json.dumps({"meta": meta, **{k: [] for k in lists}}), encoding="utf-8")
    for kind in kinds:
        size = s["person_size_m"] if kind == "person" else s["size_m"]
        for g in s["gaits"]:
            figs, poses, labels = [], [], []
            for ph in range(s["phases"]):
                t = ph / s["phases"]
                for i in range(s["angles"]):
                    a = math.radians(360 * i / s["angles"])
                    back = size * s["back"]
                    ex, ey = math.sin(a) * back, math.cos(a) * back
                    poses.append({"cam": [ex, ey, bearing(-ex, -ey), s["pitch"], size * s["lift"]], "hour": s["hour"], "absolute": True})
                    labels.append(f"{kind} {g['gait']} t={t:.2f} side {i}")
                figs.append(t)
            # one frame list per moment: the figure posed at that moment
            for ph, t in enumerate(figs):
                lst = d / f"{kind}_{g['gait']}_{ph}.json"
                lst.write_text(json.dumps([{"kind": kind, "age_years": s["age"], "height_m": 0.0, "mass_kg": 0.0, "position": [0.0, 0.0, 0.0], "yaw": 0.0, "speed": g["speed"], "gait": g["gait"], "time": t}]), encoding="utf-8")
                part = poses[ph * s["angles"]:(ph + 1) * s["angles"]]
                for i, q in enumerate(part):
                    q["out"] = str(d / f"{kind}_{g['gait']}_{ph}_{i}.png")
                shoot(empty, part, d / f"{kind}_{g['gait']}_{ph}", ("--figures", str(lst)))
            sheet(poses, labels, Path(out) / f"studio_{kind}_{g['gait']}.png")


if __name__ == "__main__":
    a = sys.argv[1:]
    if not a or a[0] not in ("route", "buildings", "corners", "studio"):
        sys.exit(__doc__)
    if a[0] == "studio":
        studio(a[1], a[2:] or None)
    else:
        globals()[a[0]](a[1], a[2])
