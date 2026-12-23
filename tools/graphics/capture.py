import csv
import hashlib
import itertools
import json
import math
import os
import shutil
import subprocess
import sys

from PIL import Image, ImageStat

SITES = ("campbell_weston", "farnham_park")
TIERS = ("low", "medium", "high", "ultra")
SIZE = (1280, 720)
BENCH_FRAMES = 200
LIVE_SIZE = "1920x1080"
LIVE_SECONDS = 36
WARMUP = 8
SECONDS = 120
ROUTE = "badger_farnham_act1"
WORLD = {
    "campbell_weston": (
        "2026-06-15",
        "-07:00",
        "20:45",
        {"street": [-8, -50, 180, -1, 0.7], "yard": [-30, 8, 265, -1, 0.7]},
    ),
    "farnham_park": (
        "2026-06-20",
        "+01:00",
        "21:30",
        {
            "house": [70, 3, 150, 3, 1.2],
            "street": [84, -31, 58, 0, 0.7],
            "hedge": [74, 0, 60, -4, 0.5],
            "lawn": [72, 8, 330, -6, 0.45],
        },
    ),
}


def write(path, data):
    tmp = path.with_suffix(path.suffix + ".tmp")
    tmp.write_text(json.dumps(data, indent=2, allow_nan=False), encoding="utf-8")
    tmp.replace(path)


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def inputs(maps):
    return {
        str(file.relative_to(maps)): hashlib.sha256(file.read_bytes()).hexdigest()
        for site in SITES
        for file in (maps / site / "map.json", maps / site / "game.json")
    }


def batches():
    for site, (date, zone, dusk, cameras) in WORLD.items():
        for tier in TIERS:
            poses = {}
            for name, camera in cameras.items():
                for light, hour in (("noon", "13:00"), ("dusk", dusk), ("night", "23:00")):
                    if tier != "high" and (name != "street" or light == "noon"):
                        continue
                    key = f"{site}_{tier}_{name}_{light}"
                    poses[key] = {"when": f"{date} {hour}:00{zone}", "cam": camera, "fov": 60}
            if tier == "high":
                for condition in ("rain", "fog"):
                    poses[f"{site}_high_{condition}"] = {
                        "when": f"{date} {dusk}:00{zone}",
                        "cam": cameras["street"],
                        "fov": 60,
                        "weather": condition,
                    }
            yield site, tier, poses, []
    figures, poses = [], {}
    for kind, distance, height, pose, speed in [
        ("eurasian_badger", 1.5, 0.2, "sit", 0),
        ("raccoon", 1.45, 0.2, "sleep", 0),
        ("red_fox", 1.8, 0.2, "", 0),
        ("striped_skunk", 1.4, 0.18, "", 0),
        ("carrion_crow", 1, 0.15, "", 0),
        ("cat", 1.25, 0.2, "sit", 0),
        ("dog", 2, 0.34, "", 0),
        ("person", 3.4, 1, "", 1.3),
        ("eurasian_badger", 1.65, 0.22, "", 0.9),
    ]:
        for frame in range(4 if speed else 1):
            y = -26 - 6 * len(figures)
            x = -9.4 + (-6.1 - y) / 204 * 5.6
            human = kind == "person"
            figures.append(
                {
                    "kind": kind,
                    "position": [x, y, 0],
                    "yaw": 60,
                    "age_years": 28 if human else 3,
                    "height_m": 1.72 if human else 0,
                    "speed": speed,
                    "gait": "walk" if speed else "still",
                    "mode": "ground",
                    "pose": pose,
                    "seed": 3,
                    "time": 0.2 + frame * 0.14,
                }
            )
            key = f"{kind}_{pose or ('walk' if speed else 'idle')}_{frame}"
            poses[key] = {
                "when": "2026-06-15 13:00:00-07:00",
                "fov": 38,
                "cam": [x + distance, y, 270, -3 if human else -8, height if human else height + distance * 0.14],
            }
    yield SITES[0], "high", poses, figures


def timings(trail):
    stamps = [float(row["t"]) for row in csv.DictReader(trail)]
    if not stamps or stamps[0] > 1 or stamps[-1] < LIVE_SECONDS - 0.1 or not all(map(math.isfinite, stamps)):
        raise ValueError("Incomplete live gameplay trail")
    gaps = [b - a for a, b in itertools.pairwise(stamps) if b > WARMUP]
    if not gaps or min(gaps) < 0 or sum(gaps) < LIVE_SECONDS - WARMUP - 0.2:
        raise ValueError("Invalid live frame timestamps")
    return {
        "frames": len(gaps),
        "mean_fps": len(gaps) / sum(gaps),
        "p95_ms": 1000 * sorted(gaps)[math.ceil(0.95 * len(gaps)) - 1],
    }


def check_image(path):
    with Image.open(path) as im:
        if im.size != SIZE or ImageStat.Stat(im.convert("L")).stddev[0] < 0.5:
            raise ValueError(f"Invalid or blank render {path}")


def bench(data, count):
    if (
        len(data["views"]) != count
        or data["frames"] != count * BENCH_FRAMES
        or any(v["frames"] != BENCH_FRAMES for v in data["views"])
    ):
        raise ValueError("Incomplete offline benchmark")
    for row in [data, *data["views"]]:
        for key in ("p95_ms", "mean_fps"):
            if not math.isfinite(row[key]) or row[key] <= 0:
                raise ValueError(f"Invalid benchmark {key}")
    return {key: data[key] for key in ("frames", "mean_fps", "p95_ms", "draws", "triangles")}


class VerificationError(RuntimeError):
    pass


def capture(root, maps, folder, ffmpeg, progress):
    folder.mkdir(parents=True)
    shots = folder / "shots"
    shots.mkdir()
    exe = root / "target" / "release" / ("hidden_kingdom.exe" if os.name == "nt" else "hidden_kingdom")
    env = dict(os.environ, MAPMAKER_ROOT=str(root), CARGO_TARGET_DIR=str(root / "target"))

    def run(label, *cmd, timeout=1800):
        progress(label)
        log = folder / (label + ".log")
        with log.open("wb") as f:
            result = subprocess.run(
                cmd, cwd=root, env=env, stdout=f, stderr=subprocess.STDOUT, timeout=timeout, check=False
            )
        if result.returncode:
            raise (VerificationError if label in ("build", "tests", "models") else RuntimeError)(
                f"{label} failed, see {log}"
            )

    run("build", "cargo", "build", "--release", "--locked", "-p", "render", "--bin", "hidden_kingdom", timeout=5400)
    run("tests", "cargo", "test", "--release", "--locked", "-p", "render", "-p", "sim", "-p", "game", timeout=5400)
    run("models", sys.executable, "tools/eval_models.py", "--out", folder / "models.json")
    models = read(folder / "models.json")["summary"]
    if not models["total_glbs"]:
        raise ValueError("No models evaluated")
    if models["failed_glbs"]:
        raise VerificationError(f"Invalid GLBs in {folder / 'models.json'}")
    metrics = {}
    for site, tier, poses, figures in batches():
        name = "figures" if figures else f"{site}_{tier}"
        path = folder / (name + ".json")
        write(path, [dict(p, out=str(shots / (key + ".png"))) for key, p in poses.items()])
        args = [exe, maps / site / "map.json", "--size", "1280x720", "--poses", path, "--quality", tier]
        report = folder / (name + "_bench.json")
        if figures:
            write(folder / "actors.json", figures)
            args.extend(["--figures", folder / "actors.json"])
        else:
            args.extend(["--bench", str(BENCH_FRAMES), "--bench-out", report])
        run(name, *args)
        for key in poses:
            check_image(shots / (key + ".png"))
        if not figures:
            metrics[name] = bench(read(report), len(poses))
    trail = folder / "trail.csv"
    run(
        "live_ultra",
        exe,
        maps / "farnham_park" / "map.json",
        "--play",
        "--headless",
        "--quality",
        "ultra",
        "--size",
        LIVE_SIZE,
        "--as",
        "eurasian_badger",
        "--when",
        "2026-09-12 19:10:00+01:00",
        "--press",
        "6:KeyW:30",
        "--trail",
        trail,
        "--quit-at",
        str(LIVE_SECONDS),
    )
    with trail.open(encoding="utf-8") as f:
        metrics["live_ultra"] = timings(f)
    run("record", sys.executable, "tools/graphics/record.py", maps / "farnham_park" / "map.json", folder, ffmpeg)
    recording = read(folder / "recording.json")
    if not math.isfinite(recording["span_s"]) or recording["span_s"] < SECONDS:
        raise ValueError("Pilot stopped before the two minute minimum")
    video = folder / "demo.mp4"
    run(
        "motion",
        ffmpeg,
        "-v",
        "error",
        "-i",
        video,
        "-vf",
        "fps=1,scale=384:-2,tile=4x4",
        "-q:v",
        "3",
        shots / "motion_%02d.jpg",
    )
    if len(list(shots.glob("motion_*.jpg"))) < math.ceil(SECONDS / 16):
        raise ValueError("Incomplete motion evidence")
    for start in (15, 55, 95):
        run(
            f"stride_{start}",
            ffmpeg,
            "-v",
            "error",
            "-ss",
            str(start),
            "-i",
            video,
            "-frames:v",
            "1",
            "-vf",
            "fps=12,scale=384:-2,tile=4x3",
            "-q:v",
            "2",
            shots / f"stride_{start}.jpg",
        )
        if not (shots / f"stride_{start}.jpg").is_file():
            raise ValueError(f"No motion strip at {start}s")
    write(folder / "metrics.json", metrics)
    return metrics


def blind_pack(folder, sources):
    folder.mkdir()
    for label, src in sources.items():
        dest = folder / label
        shutil.copytree(src / "shots", dest, copy_function=shutil.copyfile)
        shutil.copyfile(src / "demo.mp4", dest / "demo.mp4")
        shutil.copyfile(src / "metrics.json", dest / "metrics.json")
