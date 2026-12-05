import argparse
import csv
import re
import subprocess
import sys
from pathlib import Path

import numpy as np

HILL = ["--sandbox", "--map", "latlon:39.42321,-81.4585", "--size", "200"]
CREEK = ["--sandbox", "--map", "latlon:37.67192,-121.75556", "--size", "600"]
COURSE = ["--sandbox"]
GAME = ["--place", "latlon:39.42321,-81.4585", "--size", "200", "--seed", "3", "--species", "raccoon"]
FPS = 75
SETTLED_S = 0.5
LANDING_S = 0.3
WORDS = ("state", "kind")
FEET = ("lf", "rf", "lh", "rh")


def press(*tape):
    return [a for p in tape for a in ("--press", p)]


SCENES = {
    "flat": HILL + ["--at", "120,60", "--heading", "0", "--cam-yaw", "0", "--quit-after", "15"]
    + press("1-3:W", "4-5.5:W+SHIFT", "6.5-7.5:W+SHIFT", "7.5-9:S+SHIFT", "9-10:D+SHIFT", "10-11:W", "11-12:A", "12.5:SPACE", "13.2-14.4:W+SHIFT", "13.8:SPACE"),
    "slope": HILL + ["--at", "150,172", "--heading", "90", "--cam-yaw", "0", "--quit-after", "12"] + press("1-3.5:W", "4-7:S", "8-9:W+SHIFT", "9.3-10.3:S+SHIFT"),
    "steps": HILL + ["--at", "170,185", "--heading", "180", "--quit-after", "14"]
    + press("1-4:W", "4-6:S", "6-7.5:W+SHIFT", "7.5-9:S+SHIFT", "9-11:D", "11-12:A+SHIFT"),
    "kerb": HILL + ["--at", "60,75", "--heading", "45", "--quit-after", "12"] + press("1-5:W", "5-7:S+SHIFT", "7-11:A"),
    "creek": CREEK + ["--at", "94,158", "--heading", "180", "--quit-after", "16"]
    + press("1-5:W", "5-7:W+SHIFT", "7.2-9:S+SHIFT", "9-11:A+SHIFT", "11-12:D", "12.5:SPACE", "13.5-15:W+SHIFT", "14:SPACE"),
    "squad": ["--dev-level", "garden", "--place", "latlon:42.444,-71.228", "--script", "decoy", "--quit-after", "20"],
    "look": HILL + ["--at", "120,50", "--heading", "0", "--quit-after", "9"] + press("1-8:W+SHIFT", "2-2.5:LOOK1200,0", "3.5-4:LOOK-1600,200", "5-5.2:LOOK2000,-400"),
    "fence": HILL + ["--at", "168,168", "--heading", "0", "--quit-after", "8"] + press("1-3:W", "3-5:W+D", "5-7:W+A+SHIFT"),
    "sneak": HILL + ["--at", "120,60", "--heading", "0", "--cam-yaw", "0", "--quit-after", "9"] + press("1-8:W+CONTROL"),
    "jump": HILL + ["--at", "120,60", "--heading", "0", "--cam-yaw", "0", "--quit-after", "8"] + press("2:SPACE", "4-4.5:SPACE", "6-7:W+SHIFT"),
    "climb": COURSE + ["--script", "climb", "--quit-after", "11"],
    "balance": COURSE + ["--script", "balance", "--quit-after", "15"],
    "game": GAME + ["--quit-after", "11"] + press("2-3.5:W", "4.5-5.5:W+SHIFT", "6.5-7.5:W+SHIFT", "7.5-9:S+SHIFT", "9-10:D", "10.2:SPACE"),
}

KEYED = {"flat": ((1, 3), (4, 5.5), 7.5), "game": ((2, 3.5), (4.5, 5.5), 7.5)}


def load(path):
    rows = list(csv.DictReader(open(path)))
    out = {}
    for w in {r["who"] for r in rows}:
        mine = [r for r in rows if r["who"] == w and r["tailyaw"] not in (None, "")]
        if not mine:
            continue
        d = {k: np.array([r[k] for r in mine]) if k in WORDS else np.array([float(r[k]) for r in mine]) for k in mine[0]}
        cut = np.flatnonzero(np.hypot(np.diff(d["x"]), np.diff(d["z"])) > 2.0)
        keep = (d["t"] > SETTLED_S) & (np.arange(len(d["t"])) < (cut[0] - 1 if len(cut) else len(d["t"])))
        out[w] = {k: v[keep] for k, v in d.items()}
    return out


def wrap(a):
    return (a + np.pi) % (2 * np.pi) - np.pi


def pct(a, q):
    a = np.abs(a[np.isfinite(a)])
    return float(np.percentile(a, q)) if len(a) else float("nan")


def low(a, q=0):
    a = a[np.isfinite(a)]
    return float(np.percentile(a, q)) if len(a) else float("nan")


def high(a, q=100):
    return low(a, q)


def steady(d):
    v = np.hypot(np.gradient(d["x"], d["t"]), np.gradient(d["z"], d["t"]))
    w = np.abs(np.gradient(np.unwrap(d["yaw"]), d["t"]))
    n = 30
    out = np.zeros(len(v), bool)
    for i in range(n, len(v) - n):
        s = slice(i - n, i + n)
        out[i] = v[s].min() > 0.25 and np.ptp(v[s]) < 0.1 * v[i] + 0.05 and w[s].max() < 0.4 and len(set(d["kind"][s])) == 1 and (d["mode"][s] == 0).all()
    return out


def rhythm(d):
    ok, t = steady(d), d["t"]
    stance, period, off = {}, {}, {}
    for f in FEET:
        p = d[f + "_plant"] > 0.5
        down = [i for i in range(1, len(p)) if p[i] and not p[i - 1]]
        for a, b in zip(down, down[1:]):
            if ok[a] and ok[b]:
                k = (d["kind"][a], round(d["freq"][a], 1))
                up = a + int(np.argmin(p[a:b]))
                period.setdefault(k, []).append(t[b] - t[a])
                stance.setdefault(k, []).append(t[up] - t[a])
                off.setdefault(k, []).append((t[up] - t[a]) / (t[b] - t[a]) - d["duty"][a])
    cv = lambda g: max((100 * max(0.0, np.std(v) - 1.0 / FPS * 0.41) / np.mean(v) for v in g.values() if len(v) >= 8), default=float("nan"))
    err = max((abs(float(np.mean(v))) for v in off.values() if len(v) >= 8), default=float("nan"))
    return cv(period), cv(stance), err


def metrics(d):
    t = d["t"]
    dt = np.median(np.diff(t))
    body = np.stack([d["bx"], d["by"], d["bz"]], 1)
    cam = np.stack([d["cx"], d["cy"], d["cz"]], 1)
    v = np.diff(body, axis=0) / dt
    dv = np.diff(v, axis=0)
    on = np.isin(d["state"], ["Idle", "Walk", "Run", "Sneak"]) & (d["mode"] == 0)
    lands = np.convolve(~on, np.ones(round(LANDING_S / dt)), "full")[: len(on)] > 0.5
    ground = on & ~lands
    g = ground[1:-1] & ground[2:] & ground[:-2]
    m = {}
    spd = np.hypot(v[:, 0], v[:, 2])
    moving = spd > 0.3
    flat = np.abs(d["npitch"]) < np.radians(1.5)
    busy = d["speed"][1:] > 0.5
    m["frozen frames while moving %"] = 100.0 * float(np.mean(spd[busy] < 0.02)) if busy.any() else 0.0
    m["body step dv horizontal max m/s"] = pct(np.hypot(dv[:, 0], dv[:, 2])[g], 100)
    m["body step dv vertical max m/s"] = pct(dv[:, 1][g], 100)
    sim = np.stack([d["simx"], d["simz"]], 1)
    sv = np.diff(sim, axis=0) / dt
    win = np.ones(9) / 9
    sv = np.stack([np.convolve(sv[:, k], win, "same") for k in (0, 1)], 1)
    n = round(0.05 / dt)
    root = np.stack([d["x"], d["z"]], 1)
    push = np.linalg.norm(root[2 * n:] - 2 * root[n:-n] + root[:-2 * n], axis=1) / (n * dt) ** 2 / 9.81
    m["peak acceleration g"] = pct(push[ground[n:-n]], 99.8)
    m["root rise max cm/frame"] = 100 * pct(np.diff(d["y"])[(d["mode"] != 2)[1:] & (d["mode"] != 2)[:-1]], 100) * FPS * dt
    rate = wrap(np.diff(d["yaw"])) / dt
    m["turn rate max deg/s"] = np.degrees(pct(rate, 100))
    m["turn rate step max deg/s"] = np.degrees(pct(np.diff(rate), 100))
    fast = np.hypot(sv[:, 0], sv[:, 1]) > 3.2
    m["turn rate above 3 m/s deg/s"] = np.degrees(pct(rate[fast], 100))
    m["body pitch step max deg"] = np.degrees(pct(np.diff(d["bpitch"])[ground[1:] & ground[:-1]], 100))
    win = np.ones(23) / 23
    spot = {f: np.stack([d[f + "_x"], d[f + "_ground"], d[f + "_z"]], 1) for f in FEET}
    fore, hind = 0.5 * (spot["lf"] + spot["rf"]), 0.5 * (spot["lh"] + spot["rh"])
    reach = np.maximum(np.hypot(*(fore - hind)[:, [0, 2]].T), 0.05)
    under = np.arctan((fore - hind)[:, 1] / reach)
    bp, np_ = (np.convolve(np.nan_to_num(c), win, "same") for c in (d["bpitch"], under))
    k = (np.abs(np_[:-1]) > np.radians(4)) & (np.abs(np_[:-1]) < np.radians(25)) & ground[:-1] & moving & (np.abs(np.gradient(d["speed"], t)) < 1.0)[:-1]
    m["body pitch error on slopes mean deg"] = np.degrees(float(np.mean(np.abs(bp - np_)[:-1][k]))) if k.sum() > 60 else float("nan")
    if k.sum() > 100 and np.ptp(np_[:-1][k]) > np.radians(15):
        m["slope pitch gain"] = float(np.polyfit(np_[:-1][k], bp[:-1][k], 1)[0])
    flat &= np.abs(np_) < np.radians(2)
    even = flat & ground & (steady(d) | (d["speed"] < 0.05))
    calm = np.convolve(d["speed"] < 0.05, np.ones(75) / 75, "full")[: len(t)] > 0.999
    for name, want in (("idle", calm), ("walk", (d["kind"] == "Walk") & (d["speed"] > 0.3)), ("gallop", d["kind"] == "Gallop")):
        s = even & want & (np.abs(d["headpitch"]) < np.radians(20))
        m[f"flat pitch {name} mean deg"] = abs(np.degrees(float((np.median if name == "idle" else np.mean)(d["bpitch"][s])))) if s.sum() > 60 else float("nan")
    s = even & (d["kind"] == "Walk") & (d["speed"] > 0.3)
    if s.sum() > 60:
        m["head pitch sd in walk deg"] = np.degrees(float(np.std(d["headpitch"][s])))
        m["nose below chest in walk cm"] = 100 * max(0.0, -low((d["nose"] - d["chest"])[s], 2))
        m["tail elevation in walk high deg"] = np.degrees(high(d["tail"][s], 95))
    s = even & (d["kind"] == "Gallop")
    if s.sum() > 60:
        m["tail elevation in gallop high deg"] = np.degrees(high(d["tail"][s], 95))
    m["period CV %"], m["stance CV %"], m["duty error"] = rhythm(d)
    m["belly clearance min cm"] = 100 * low(d["belly"][ground])
    m["limb in torso frames %"] = 100 * float(np.mean(d["inside"][on] > 0)) if on.any() else 0.0
    wet = np.isfinite(d["water"])
    wet &= np.convolve(wet, np.ones(60) / 60, "full")[: len(wet)] > 0.99
    if wet.sum() > 60:
        m["chin under water frames %"] = 100 * float(np.mean((d["nose"] - d["water"])[wet] < 0))
        m["swim speed max m/s"] = pct(spd[wet[1:]], 99)
    hung = d["mode"] == 1
    if hung.sum() > 20:
        m["climb speed max m/s"] = pct(np.diff(d["y"])[hung[1:] & hung[:-1]] / dt, 98)
        held = sum((d[f + "_plant"] > 0.5).astype(int) for f in FEET)
        m["climb limbs held min"] = low(held[hung].astype(float), 2)
    err = np.abs(wrap(np.arctan2(-sv[:, 1], sv[:, 0]) - d["simh"][1:]))
    off = (np.hypot(sv[:, 0], sv[:, 1]) > 0.6) & ground[1:] & (np.degrees(err) > 30)
    m["heading off velocity s"] = float(np.sum(off)) * dt
    roll = d["broll"] - d["nroll"]
    centre = np.degrees(np.arctan(np.gradient(np.unwrap(d["yaw"]), t)[1:] * np.hypot(sv[:, 0], sv[:, 1]) / 9.81))
    soft = np.convolve(centre, np.ones(9) / 9, "same")
    i = int(np.argmax(np.abs(soft) * ground[1:] * (np.hypot(sv[:, 0], sv[:, 1]) > 1.5)))
    if np.abs(soft[i]) > 15 and 45 < i < len(soft) - 45:
        a, b = np.clip(soft, -38, 38), np.degrees(roll[1:])
        fit = [float(np.dot(a[i - 25:i + 25], b[i - 25 + k:i + 25 + k])) for k in range(-4, 16)]
        m["lean lag ms"] = 1000 * dt * (int(np.argmax(np.abs(fit))) - 4)
        m["lean peak deg"] = pct(b[i - 25:i + 25], 100)
    slips, errs, pen = [], [], []
    for f in FEET:
        p = np.stack([d[f + "_x"], d[f + "_z"]], 1)
        held = (d[f + "_plant"] > 0.5) & ground
        s = np.hypot(*np.diff(p, axis=0).T)
        both = held[1:] & held[:-1]
        slips.append(s[both])
        errs.append((d[f + "_y"] - d[f + "_ground"])[held & (np.abs(d["y"] - d["ground"]) < 0.3)])
        pen.append((d[f + "_ground"] - d[f + "_y"])[ground])
    slips, errs, pen = map(np.concatenate, (slips, errs, pen))
    m["planted foot slip max cm/frame"] = 100 * pct(slips, 100)
    m["planted foot to ground p99 cm"] = 100 * pct(errs, 99)
    m["planted foot to ground max cm"] = 100 * pct(errs, 100)
    m["foot penetration p99 cm"] = 100 * float(np.nanpercentile(np.maximum(pen, 0), 99)) if len(pen) else float("nan")
    cv = np.diff(cam, axis=0) / dt
    rel = np.diff(cv, axis=0) - dv
    still = np.abs(np.diff(d["cyaw"], append=d["cyaw"][-1])) < 1e-4
    smooth = still[:-2] & still[1:-1] & still[2:]
    cv[:-1][~smooth] = cv[1:][~smooth] = np.nan
    m["camera step dv max m/s"] = pct(np.linalg.norm(np.diff(cv, axis=0), axis=1), 100)
    m["camera against animal dv p99 m/s"] = pct(np.linalg.norm(rel, axis=1), 99)
    m["camera pitch step max deg"] = np.degrees(pct(np.diff(d["cpitch"]), 100))
    m["animal share of frame height %"] = 100 * float(np.nanmedian(d["fill"]))
    return m


def response(d, down, up):
    t = d["t"]
    dt = np.median(np.diff(t))
    p = np.stack([d["x"], d["z"]], 1)
    s = np.concatenate([[0], np.hypot(*np.diff(p, axis=0).T) / dt])
    s = np.convolve(np.pad(s, 1, "edge"), np.ones(3) / 3, "valid")
    i, j = np.searchsorted(t, down), np.searchsorted(t, up)
    top = np.percentile(s[i:j], 80)
    first = np.argmax(np.hypot(*(p[i:] - p[i]).T) > 0.002)
    full = np.argmax(s[i:] > 0.9 * top)
    stop = np.argmax(s[j:] < 0.05 * top)
    return 1000 * (t[i + first] - down), 1000 * (t[i + full] - down), 1000 * (t[j + stop] - up)


def weight(d, down, up):
    t, pitch = d["t"], np.degrees(d["bpitch"])
    at = lambda a, b: pitch[(t >= a) & (t <= b)]
    rest = np.median(at(down - 0.4, down))
    return float(at(down, down + 0.5).max() - rest), float(at(up, up + 0.6).min() - rest)


def turn_time(d, at):
    t = d["t"]
    i = np.searchsorted(t, at)
    y = np.unwrap(d["yaw"])
    k = np.argmax(np.abs(y[i:] - y[i]) > np.radians(165))
    dt = np.median(np.diff(t))
    p = np.stack([d["x"], d["z"]], 1)
    v = np.diff(p, axis=0) / dt
    back = np.argmax((v[i:] @ v[max(i - 3, 0)]) < -0.8 * np.dot(v[i - 3], v[i - 3]))
    return 1000 * (t[i + k] - at), 1000 * (t[i + back] - at)


def hops(d):
    up = d["mode"] == 2
    edge = np.flatnonzero(up[1:] & ~up[:-1]) + 1
    rise = []
    for i in edge:
        n = i + int(np.argmin(up[i:])) if not up[i:].all() else len(up)
        rise.append(float(d["y"][i:n].max() - d["y"][i - 1]))
    return rise


LIMITS = {
    "frozen frames while moving %": 0.5,
    "body step dv horizontal max m/s": 0.6,
    "body step dv vertical max m/s": 0.35,
    "peak acceleration g": 2.0,
    "root rise max cm/frame": 3.0,
    "turn rate max deg/s": 360.5,
    "turn rate step max deg/s": 60.0,
    "turn rate above 3 m/s deg/s": 240.0,
    "body pitch step max deg": 2.0,
    "body pitch error on slopes mean deg": 2.0,
    "flat pitch idle mean deg": 1.0,
    "flat pitch walk mean deg": 1.0,
    "flat pitch gallop mean deg": 3.0,
    "head pitch sd in walk deg": 2.0,
    "nose below chest in walk cm": 0.5,
    "tail elevation in walk high deg": 15.0,
    "tail elevation in gallop high deg": 25.0,
    "period CV %": 3.0,
    "stance CV %": 5.0,
    "duty error": 0.03,
    "limb in torso frames %": 0.5,
    "chin under water frames %": 2.0,
    "swim speed max m/s": 1.3,
    "climb speed max m/s": 0.85,
    "lean lag ms": 60.0,
    "lean peak deg": 25.0,
    "planted foot slip max cm/frame": 0.3,
    "planted foot to ground p99 cm": 1.0,
    "planted foot to ground max cm": 2.0,
    "foot penetration p99 cm": 1.5,
    "camera step dv max m/s": 1.0,
    "camera against animal dv p99 m/s": 0.6,
    "camera pitch step max deg": 1.5,
    "camera inside scenery frames": 0.0,
}
FLOORS = {"belly clearance min cm": 2.0, "climb limbs held min": 2.0, "slope pitch gain": 0.8}

GAIT = {
    "idle": [("pitch", -1, 1), ("belly_hip", 0.4, 9)],
    "walk": [("pitch", -1, 1), ("duty", 0.58, 1), ("aloft", 0, 0), ("lf_after", 0.2, 0.3), ("rh_after", 0.45, 0.55), ("rf_after", 0.7, 0.8), ("belly_hip", 0.4, 9), ("head_sd", 0, 2), ("nose", -0.1, 9)],
    "trot": [("pitch", -1, 1)],
    "run": [("pitch", -3, 3), ("duty", 0.26, 0.34), ("stance_ms", 37, 999), ("aloft", 0, 25), ("push_ext", 0.93, 2), ("flex", 35, 90), ("belly_hip", 0.4, 9)],
    "sneak": [("duty", 0.795, 1)],
    "up": [("pitch", 12.1, 16.6)],
    "down": [("pitch", -16.6, -12.1)],
    "cross": [],
}
MOVING = [("period_cv", 0, 3), ("stance_cv", 0, 5), ("inside", 0, 0.3), ("foot_mm", 0, 10)]


def gaits(exe, out):
    path = out / "gait.csv"
    r = subprocess.run([exe, "--gaitlab", str(path)], capture_output=True, text=True, timeout=600)
    print(r.stdout.strip())
    cost = float(re.search(r"([\d.]+) ms a frame", r.stdout).group(1))
    rows = list(csv.DictReader(open(path)))
    at75 = {(r["id"], r["bcs"], r["run"]): r for r in rows if float(r["fps"]) == 75}
    bad = {}
    for r in rows:
        checks = GAIT[r["run"]] + ([] if r["run"] == "idle" else MOVING)
        key = (r["id"], r["bcs"], r["run"])
        fails = [f"{k} {float(r[k]):.2f}" for k, lo, hi in checks if not lo - 5e-3 <= float(r[k]) <= hi + 5e-3]
        if r["id"] in ("raccoon", "red_fox") and r["bcs"] != "9":
            own = {"walk": ("stride_l", 0.8, 1.0), "run": ("stance_ms", 64.9, 999), "sneak": ("stride_l", 0.6, 9)}.get(r["run"])
            if own and float(r["fps"]) >= 60 and not own[1] <= float(r[own[0]]) <= own[2]:
                fails.append(f"{own[0]} {float(r[own[0]]):.2f}")
        if r["run"] != "idle":
            if abs(float(r["duty"]) - float(r["duty_asked"])) > 0.03:
                fails.append(f"duty {float(r['duty']):.2f} asked {float(r['duty_asked']):.2f}")
            if abs(float(r["stance_ms"]) / float(at75[key]["stance_ms"]) - 1) > 0.03:
                fails.append(f"stance at {r['fps']} fps {float(r['stance_ms']):.0f} ms")
        for f in fails:
            bad.setdefault(key, []).append(f)
    for key, fails in bad.items():
        print("gait", *key, "|", ", ".join(dict.fromkeys(fails)))
    print(f"gait lab: {len(rows)} runs, {len(bad)} of {len(at75)} species/condition/gait combinations outside a limit")
    return cost <= 2.0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default="target/release/hidden_neighborhood.exe")
    ap.add_argument("--out", default="review/after")
    ap.add_argument("--reuse", action="store_true")
    ap.add_argument("--animal")
    ap.add_argument("--no-lab", action="store_true")
    ap.add_argument("scenes", nargs="*", default=list(SCENES))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    exe = str(Path(a.exe).resolve())
    bad = 0 if a.no_lab or gaits(exe, out) else 1
    table = {}
    for name in a.scenes:
        path, log = out / f"{name}.csv", out / f"{name}.log"
        if not a.reuse:
            who = ["--animal", a.animal] if a.animal and "--sandbox" in SCENES[name] else []
            args = [exe, *SCENES[name], *who, "--fps", str(FPS), "--capture-size", "640,360", "--trace", str(path)]
            r = subprocess.run(args, capture_output=True, text=True, timeout=400, encoding="utf-8", errors="replace")
            log.write_text(r.stdout + r.stderr, encoding="utf-8")
        data = load(path)
        me = data["0"]
        m = metrics(me)
        seen = re.search(r"within 10 cm of a wall, (\d+) inside", log.read_text(encoding="utf-8"))
        if seen:
            m["camera inside scenery frames"] = float(seen.group(1))
        if name in KEYED:
            walk, run, turn = KEYED[name]
            m["walk: key to first move, 90% speed, release to stop ms"] = response(me, *walk)
            m["run: key to first move, 90% speed, release to stop ms"] = response(me, *run)
            m["run: pitch on launch, on braking deg"] = weight(me, *run)
            m["180 turn at a run: heading, velocity ms"] = turn_time(me, turn)
        if name == "jump":
            h = hops(me)
            m["jump: tap and hold rise cm"] = tuple(100 * x for x in h[:2])
        others = [metrics(d) for w, d in data.items() if w != "0" and len(d["t"]) > 100 and np.hypot(np.ptp(d["x"]), np.ptp(d["z"])) > 1.0]
        for key in ("body step dv horizontal max m/s", "turn rate max deg/s", "planted foot slip max cm/frame", "planted foot to ground p99 cm", "frozen frames while moving %") if others else ():
            m["others " + key] = float(np.nanmax([o[key] for o in others]))
        table[name] = m
    keys = sorted({k for m in table.values() for k in m}, key=lambda k: next(i for m in table.values() if k in m for i, q in enumerate(m) if q == k))
    print("metric".ljust(58), *(n.rjust(12) for n in table), "limit".rjust(9))
    for k in keys:
        cells = []
        most, least = LIMITS.get(k.removeprefix("others ")), FLOORS.get(k)
        for m in table.values():
            v = m.get(k)
            s = "" if v is None or not isinstance(v, tuple) and np.isnan(v) else "/".join(f"{x:.0f}" for x in v) if isinstance(v, tuple) else f"{v:.2f}"
            if v is not None and (most is not None and v > most or least is not None and v < least):
                bad += 1
                s += "*"
            cells.append(s.rjust(12))
        limit = f"{most:.2f}" if most is not None else f">{least:.2f}" if least is not None else ""
        print(k.ljust(58), *cells, limit.rjust(9))
    print("PASS" if not bad else f"{bad} outside a limit")
    return 1 if bad else 0


sys.exit(main())
