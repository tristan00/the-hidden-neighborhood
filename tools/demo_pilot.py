import argparse
import json
import shutil
import sys
import time
from pathlib import Path

from demo_pilot import media
from demo_pilot.session import ROOT, Session, dist, is_dog, is_wild
from demo_pilot.showcase import ROUTES, Showcase
from demo_pilot.sites import resolve
from demo_pilot.world import World

PATHS = {
    "skunk_campbell": {"map": ROOT / "out" / "campbell_weston" / "map.json", "species": "striped_skunk", "when": "2026-06-15 20:45:00-07:00"},
    "badger_farnham": {"map": ROOT / "out" / "farnham_park" / "map.json", "species": "eurasian_badger", "when": "2026-09-20 19:15:00+01:00"},
    "raccoon_toronto": {"map": ROOT / "out" / "toronto_annex" / "map.json", "species": "raccoon", "when": "2026-09-12 20:15:00-04:00"},
}
SAVE_EXT = "simlog"


def recon(a):
    work = Path(a.work) / "recon"
    extra = ("--load", load_save(a.load_save, a.map)) if a.load_save else ()
    s = Session(work, a.map, species=a.species, when=a.when, budget=a.budget, record=False, extra=extra)
    try:
        st = s.wait_ready(timeout=900.0 if a.load_save else 240.0)
        time.sleep(2.0)
        snaps = []
        for i in range(a.snaps):
            st = s.state()
            snaps.append(st)
            me = st["pos"]
            wild = sorted([x for x in st.get("near_animals", []) if is_wild(x)], key=lambda x: x["dist"])
            dogs = sorted([x for x in st.get("near_animals", []) if is_dog(x)], key=lambda x: x["dist"])
            print(f"snap {i} t={st['t']:.1f} pos={me}", flush=True)
            for x in wild[:10]:
                print(f"  wild {x['id']} {x['name']} {x['kind']} d={x['dist']:.1f} p={[round(v, 1) for v in x['p']]} react={x.get('react')} k={x.get('kingdom')} rank={x.get('rank')} q={x.get('offered_quest')}")
            for x in dogs[:6]:
                print(f"  dog {x['id']} {x['name']} d={x['dist']:.1f} p={[round(v, 1) for v in x['p']]} spd={x.get('speed', 0):.2f} react={x.get('react')}")
            for p in sorted(st.get("near_people", []), key=lambda p: p["dist"])[:6]:
                print(f"  person {p['id']} {p['name']} d={p['dist']:.1f} p={[round(v, 1) for v in p['p']]} spd={p.get('speed', 0):.2f} react={p.get('react')}")
            for d in sorted(st.get("vacant_dens", []), key=lambda d: d["dist"])[:5]:
                print(f"  den {d['idx']} {d['kind']} d={d['dist']:.1f} p={[round(v, 1) for v in d['p']]} facing={d.get('facing')}")
            for f in sorted(st.get("near_food", []), key=lambda f: f["dist"])[:a.foods]:
                print(f"  food {f['kind']} d={f['dist']:.1f} p={[round(v, 1) for v in f['p']]}")
            print(f"  hunger={s.metrics().get('hunger')} crouched={st.get('crouched')} yaw={st.get('yaw_deg'):.0f} prompts={[p['label'] for p in st.get('prompts', [])]}", flush=True)
            s.look(360.0 / a.snaps, ms=int(a.gap * 1000))
        (work / "recon.json").write_text(json.dumps(snaps), encoding="utf-8")
    finally:
        s.quit()


def track(a):
    work = Path(a.work) / "track"
    extra = ("--load", load_save(a.load_save, a.map)) if a.load_save else ()
    s = Session(work, a.map, species=a.species, when=a.when, budget=a.budget, record=False, extra=extra)
    rows = []
    try:
        s.wait_ready(timeout=900.0 if a.load_save else 240.0)
        t0 = time.time()
        while time.time() - t0 < a.length and s.alive():
            st = s.state()
            rows.append({"t": st["t"], "pos": st["pos"],
                         "animals": [[x["id"], x["name"], x["kind"], round(x["p"][0], 1), round(x["p"][1], 1), x.get("react"), round(x.get("speed", 0), 2), x.get("kingdom"), x.get("rank")] for x in st.get("near_animals", []) if x["dist"] < 70],
                         "people": [[x["id"], x["name"], round(x["p"][0], 1), round(x["p"][1], 1), x.get("react"), round(x.get("speed", 0), 2)] for x in st.get("near_people", [])]})
            time.sleep(a.gap)
        (work / "track.json").write_text(json.dumps(rows), encoding="utf-8")
    finally:
        s.quit()


def live(a):
    work = Path(a.work) / "live"
    work.mkdir(parents=True, exist_ok=True)
    stop = work / "stop"
    if a.script == "stop":
        stop.write_text("stop", encoding="utf-8")
        return
    if stop.exists():
        stop.unlink()
    extra = ("--load", load_save(a.load_save, a.map)) if a.load_save else ()
    s = Session(work, a.map, species=a.species, when=a.when, budget=a.budget, record=False, extra=extra)
    try:
        s.wait_ready(timeout=900.0 if a.load_save else 240.0)
        s.idle(200, saw="live_start")
        print("ready", flush=True)
        while s.alive() and not stop.exists():
            time.sleep(0.5)
    finally:
        s.quit()


def poke(a):
    s = Session(Path(a.work) / "live", a.map, attach=True)
    show = Showcase(s, World(a.map))
    show.route = ROUTES[route_for(a)]
    show.route = {**show.route, **resolve(route_for(a), show, s.state())}
    show.t0 = time.time()
    env = {"s": s, "show": show, "a": show.a, "world": show.world, "json": json, "time": time, "Path": Path}
    try:
        exec(compile(Path(a.script).read_text(encoding="utf-8"), a.script, "exec"), env)
    finally:
        s.quit()


def saves_dir(map_json):
    return Path(map_json).parent / "saves"


def load_save(src, map_json):
    src = Path(src)
    logs = sorted(src.glob(f"*.{SAVE_EXT}"))
    if not logs:
        raise SystemExit(f"no .{SAVE_EXT} save in {src}")
    dst = saves_dir(map_json)
    dst.mkdir(parents=True, exist_ok=True)
    for f in src.iterdir():
        if f.is_file():
            shutil.copy2(f, dst / f.name)
    return logs[0].stem


def save_end(s, dst, map_json):
    src = saves_dir(map_json)
    before = {f.name: f.stat().st_mtime for f in src.glob("*")} if src.is_dir() else {}
    s.key("F5", hold=120, after=1500, saw="save_end")
    t_end = time.time() + 20.0
    fresh = []
    while time.time() < t_end:
        fresh = [f for f in src.glob(f"*.{SAVE_EXT}") if before.get(f.name) != f.stat().st_mtime]
        if fresh:
            break
        time.sleep(0.25)
    if not fresh:
        raise RuntimeError(f"the game did not write a save into {src}")
    time.sleep(0.5)
    dst = Path(dst)
    if dst.exists():
        shutil.rmtree(dst)
    dst.mkdir(parents=True)
    for f in fresh:
        for part in src.glob(f"{f.stem}.*"):
            shutil.copy2(part, dst / part.name)
    return dst


class Dry:
    def __init__(self, species, st):
        self.species = species
        self.st = st
        self.me = None
        self.beat = "plan"

    def state(self):
        return self.st

    def metrics(self):
        return {}

    def mark(self, label, **kw):
        print(f"{label}: {json.dumps(kw)}", flush=True)
        return self.st


def plan(a):
    world = World(a.map)
    name = route_for(a)
    st = {"pos": None, "near_people": [], "near_animals": []}
    show = Showcase(Dry(a.species, st), world)
    pos = [float(v) for v in a.at.split(",")] if a.at else show.mem.fact(f"start:{name}")
    if not pos:
        print(f"no start position known for {name} on {world.name}: pass --at x,y or play the act once", flush=True)
        return 1
    st["pos"] = pos
    st["vacant_dens"] = [{"idx": i, "p": d["p"], "dist": dist(pos, d["p"]), "kind": d["kind"], "facing": d.get("facing")} for i, d in enumerate(world.dens) if dist(pos, d["p"]) <= 90.0]
    st["near_food"] = [{"p": t["p"], "dist": dist(pos, t["p"]), "kind": t["kind"]} for t in world.things if (t.get("stock") or 0) > 0 and dist(pos, t["p"]) <= 45.0 and not world.inside(t["p"])]
    print(f"plan {name} on {world.name} ({world.map_id}) from {pos}", flush=True)
    show.route = ROUTES[name]
    show.route = {**show.route, **resolve(name, show, st)}
    for hook in show.route.get("plan", []):
        getattr(show, hook)()
    tries = show.mem.data["tries"]
    print(f"memory: {len(tries)} tried, {sum(1 for v in tries.values() if v['fail'] > v['ok'])} failing", flush=True)
    return 0


def route_for(a):
    if a.route:
        return a.route
    for named in (f"{a.path}_act{a.act}", f"{a.species}_act{a.act}"):
        if a.act and named in ROUTES:
            return named
    return "night"


def record(a):
    work = Path(a.work) / a.take
    out = Path(a.out or (Path(a.work) / f"{a.take}.mp4"))
    extra = ("--load", load_save(a.load_save, a.map)) if a.load_save else ()
    s = Session(work, a.map, species=a.species, when=a.when, budget=a.budget, record=not a.dry, extra=extra)
    beats = []
    saved = None
    try:
        s.wait_ready(timeout=900.0 if a.load_save else 240.0)
        time.sleep(a.settle)
        if a.lead_in:
            s.idle(a.lead_in * 1000, saw="lead_in")
        show = Showcase(s, World(a.map), deadline_s=a.length or None)
        span = [int(v) for v in a.span.split("-")] if a.span else None
        beats = show.run(only=a.beats.split(",") if a.beats else None, route=route_for(a), span=span)
        if a.save_end and s.alive():
            try:
                saved = save_end(s, a.save_end, a.map)
            except RuntimeError as e:
                print(f"end save failed: {e}", flush=True)
    finally:
        s.quit()
    if a.dry:
        (work / "beats.json").write_text(json.dumps({"act": a.act, "route": route_for(a), "load_save": a.load_save, "end_save": str(saved) if saved else None, "beats": beats, "marks": s.marks}, indent=1), encoding="utf-8")
        return
    entries = media.frame_entries(s.frames)
    t0 = entries[0][1]
    start = beats[0]["start"] if beats and beats[0]["start"] else t0
    end = beats[-1]["end"] if beats and beats[-1].get("end") else None
    stats = media.encode(s.frames, s.audio, out, start_clock=start, end_clock=end)
    for b in beats:
        b["v_start"] = round((b["start"] or start) - start, 2)
        b["v_end"] = round((b["end"] or end or entries[-1][1]) - start, 2)
    for m in s.marks:
        m["v"] = round(m["clock"] - start, 2) if m.get("clock") is not None else None
    (work / "beats.json").write_text(json.dumps({"act": a.act, "route": route_for(a), "load_save": a.load_save, "end_save": str(saved) if saved else None, "stats": stats, "beats": beats, "marks": s.marks}, indent=1), encoding="utf-8")
    print(json.dumps(stats), flush=True)
    for b in beats:
        print(f"  {b['v_start']:7.2f}-{b['v_end']:7.2f} {b['name']}", flush=True)
    rv = media.review(out, Path(a.work) / f"review_{a.take}")
    print(json.dumps(rv["loudness"]), flush=True)


def encode(a):
    work = Path(a.work) / a.take
    data = json.loads((work / "beats.json").read_text(encoding="utf-8"))
    beats = data["beats"]
    start = beats[0]["start"]
    end = beats[-1].get("end")
    stats = media.encode(work / "ipc" / "frames", work / "audio.wav", a.out, start_clock=start, end_clock=end)
    data["stats"] = stats
    (work / "beats.json").write_text(json.dumps(data, indent=1), encoding="utf-8")
    print(json.dumps(stats), flush=True)
    rv = media.review(a.out, Path(a.work) / f"review_{a.take}")
    print(json.dumps(rv["loudness"]), flush=True)


def review(a):
    rv = media.review(a.out, Path(a.work) / "review")
    print(json.dumps(rv["loudness"]), rv["sheets"], flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["recon", "track", "record", "encode", "review", "live", "poke", "plan"])
    ap.add_argument("--at", default="")
    ap.add_argument("--work", default=str(ROOT / "out" / "demo_pilot"))
    ap.add_argument("--out")
    ap.add_argument("--take", default="take")
    ap.add_argument("--map", default="")
    ap.add_argument("--species", default="")
    ap.add_argument("--when", default="")
    ap.add_argument("--budget", type=float, default=1200)
    ap.add_argument("--act", type=int, default=0)
    ap.add_argument("--load-save", default="")
    ap.add_argument("--save-end", default="")
    ap.add_argument("--snaps", type=int, default=4)
    ap.add_argument("--foods", type=int, default=12)
    ap.add_argument("--gap", type=float, default=3.0)
    ap.add_argument("--settle", type=float, default=1.0)
    ap.add_argument("--beats", default="")
    ap.add_argument("--span", default="")
    ap.add_argument("--route", default="")
    ap.add_argument("--script", default="")
    ap.add_argument("--path", default="skunk_campbell")
    ap.add_argument("--lead-in", type=float, default=0.0)
    ap.add_argument("--length", type=float, default=0.0)
    ap.add_argument("--dry", action="store_true")
    a = ap.parse_args()
    preset = PATHS.get(a.path, PATHS["skunk_campbell"])
    a.map = a.map or str(preset["map"])
    a.species = a.species or preset["species"]
    a.when = a.when or preset["when"]
    return {"recon": recon, "track": track, "record": record, "encode": encode, "review": review, "live": live, "poke": poke, "plan": plan}[a.mode](a)


if __name__ == "__main__":
    sys.exit(main())
