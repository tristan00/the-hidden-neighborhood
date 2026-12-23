import json
import math
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
EXE = ROOT / "target" / "release" / "hidden_kingdom.exe"
LOOK_SCALE = 0.15
WILD_SKIP = {"dog", "cat", "person", "feral_pigeon", "house_sparrow", "american_crow", "mourning_dove"}


def norm_deg(a):
    return (a + 180.0) % 360.0 - 180.0


def bearing(src, dst):
    return math.degrees(math.atan2(dst[0] - src[0], dst[1] - src[1])) % 360.0


def dist(a, b):
    return math.hypot(a[0] - b[0], a[1] - b[1])


def away(frm, p, m):
    d = dist(frm, p) or 1.0
    return [p[0] + (p[0] - frm[0]) * m / d, p[1] + (p[1] - frm[1]) * m / d]


def seg_dist(p, a, b):
    vx, vy = b[0] - a[0], b[1] - a[1]
    t = max(0.0, min(1.0, ((p[0] - a[0]) * vx + (p[1] - a[1]) * vy) / ((vx * vx + vy * vy) or 1.0)))
    return math.hypot(p[0] - a[0] - vx * t, p[1] - a[1] - vy * t)


def is_dog(a):
    return a.get("role") == "dog" or "dog" in a.get("kind", "")


def is_cat(a):
    return a.get("role") == "cat" or "cat" in a.get("kind", "")


def is_wild(a):
    return not a.get("role") and a.get("kind") not in WILD_SKIP and not is_dog(a) and not is_cat(a)


class Session:
    def __init__(self, work, map_json, species="striped_skunk", when=None, budget=200, record=True, size="1280x720", exe=EXE, extra=(), attach=False):
        self.species = species
        self.work = Path(work)
        self.ipc = self.work / "ipc"
        self.frames = self.ipc / "frames"
        self.audio = self.work / "audio.wav"
        self.me = None
        self.beat = "boot"
        self.marks = []
        self.t_launch = time.time()
        self.log_f = None
        self.proc = None
        if attach:
            self.trace_f = (self.work / "trace.jsonl").open("a", encoding="utf-8")
            self.me = (self.state() or {}).get("id")
            self.beat = "poke"
            return
        self.ipc.mkdir(parents=True, exist_ok=True)
        for p in list(self.ipc.glob("*.json")) + list(self.ipc.glob("*.tmp")):
            p.unlink()
        if self.frames.exists():
            for p in self.frames.glob("*"):
                p.unlink()
            if not record:
                self.frames.rmdir()
        for p in (self.work / "playtest_log.jsonl", self.audio):
            if p.exists():
                p.unlink()
        if record:
            self.frames.mkdir(parents=True, exist_ok=True)
        self.trace_f = (self.work / "trace.jsonl").open("w", encoding="utf-8")
        args = [str(exe), str(map_json), "--play", "--windowed", "--as", species, "--size", size,
                "--ipc", str(self.ipc), "--budget", str(budget), "--record-audio", str(self.audio), *extra]
        if when:
            args[4:4] = ["--when", when]
        self.args = args
        self.log_f = (self.work / "game.log").open("w", encoding="utf-8")
        self.proc = subprocess.Popen(args, stdout=self.log_f, stderr=subprocess.STDOUT)

    def wait_ready(self, timeout=240.0):
        t0 = time.time()
        while time.time() - t0 < timeout:
            if self.proc.poll() is not None:
                raise RuntimeError(f"game exited early ({self.proc.returncode})")
            if (self.ipc / "ready.json").exists() and self.state():
                st = self.state()
                self.me = st.get("id")
                return st
            time.sleep(0.25)
        raise RuntimeError("game never became ready")

    def alive(self):
        if self.proc is None:
            try:
                return time.time() - (self.ipc / "state.json").stat().st_mtime < 5.0
            except OSError:
                return False
        return self.proc.poll() is None

    def state(self):
        for _ in range(40):
            try:
                return json.loads((self.ipc / "state.json").read_text(encoding="utf-8"))
            except Exception:
                time.sleep(0.03)
        return None

    def metrics(self):
        for _ in range(20):
            try:
                return json.loads((self.ipc / "metrics.json").read_text(encoding="utf-8"))
            except FileNotFoundError:
                return {}
            except Exception:
                time.sleep(0.03)
        return {}

    def frame_clock(self):
        ts = self.frames / "timestamps.txt"
        try:
            with ts.open("rb") as f:
                f.seek(0, 2)
                size = f.tell()
                f.seek(max(0, size - 200))
                last = f.read().decode("utf-8", "replace").strip().splitlines()[-1].split()
            return float(last[1])
        except Exception:
            return None

    def note(self, **rec):
        rec["beat"] = self.beat
        rec["clock"] = self.frame_clock()
        self.trace_f.write(json.dumps(rec) + "\n")

    def mark(self, label, **extra):
        st = self.state() or {}
        rec = {"label": label, "beat": self.beat, "wall": round(time.time() - self.t_launch, 2), "clock": self.frame_clock(),
               "t": st.get("t"), "pos": st.get("pos"), "yaw": st.get("yaw_deg"), "health": st.get("health"),
               "crouched": st.get("crouched"), "in_burrow": st.get("in_burrow"), "boom": st.get("boom"),
               "people": [(p["name"], round(p["dist"], 1), p.get("react")) for p in sorted(st.get("near_people", []), key=lambda p: p["dist"])[:5]],
               "animals": [(a["id"], a["name"], a["kind"], round(a["dist"], 1), a.get("react"), a.get("sprayed")) for a in sorted(st.get("near_animals", []), key=lambda a: a["dist"])[:6]]}
        rec.update(extra)
        self.marks.append(rec)
        self.trace_f.write(json.dumps(rec) + "\n")
        self.trace_f.flush()
        print(f"[{rec['clock'] or 0:7.2f}] {self.beat}:{label} pos={st.get('pos')} hp={st.get('health')} {json.dumps(extra)[:240]}", flush=True)
        return st

    def cmd(self, items, saw="x", wait=True, early=0.0):
        tmp = self.ipc / "cmd.tmp"
        tmp.write_text(json.dumps({"saw": f"{self.beat}:{saw}", "items": items}), encoding="utf-8")
        tmp.replace(self.ipc / "cmd.json")
        t0 = time.time()
        while (self.ipc / "cmd.json").exists() and time.time() - t0 < 10 and self.alive():
            time.sleep(0.01)
        if wait:
            dur = sum(max(i.get("ms", 0), i.get("hold", 0)) for i in items)
            time.sleep(max(0.0, dur / 1000.0 + 0.04 - early))

    def look(self, dyaw, dpitch=0.0, ms=300, wait=True):
        self.cmd([{"op": "look", "dx": dyaw / LOOK_SCALE, "dy": dpitch / LOOK_SCALE, "ms": ms}], saw="look", wait=wait)

    def view(self, yaw=None, pitch=None, ms=600, wait=True):
        st = self.state()
        dy = norm_deg(yaw - st["yaw_deg"]) if yaw is not None else 0.0
        dp = (st.get("pitch_deg") or 0.0) - pitch if pitch is not None else 0.0
        if abs(dy) > 0.5 or abs(dp) > 0.5:
            self.look(dy, dp, ms=ms, wait=wait)
        return dy

    def sniff_view(self, ms, yaw=None, pitch=None, saw="sniff"):
        st = self.state()
        dy = norm_deg(yaw - st["yaw_deg"]) if yaw is not None else 0.0
        dp = (st.get("pitch_deg") or 0.0) - pitch if pitch is not None else 0.0
        self.cmd([{"op": "hold", "keys": "V", "ms": int(ms), "look_dx": dy / LOOK_SCALE, "look_dy": dp / LOOK_SCALE}], saw=saw)

    def gaze_labels(self, st=None):
        st = st or self.state() or {}
        return [p["label"] for p in st.get("gaze_prompts", [])]

    def hold(self, keys, ms, dyaw=0.0, saw="hold"):
        item = {"op": "hold", "keys": keys, "ms": int(ms)}
        if dyaw:
            item["look_dx"] = dyaw / LOOK_SCALE
        self.cmd([item], saw=saw)

    def key(self, k, hold=120, after=0, saw=None):
        items = [{"op": "key", "key": k, "hold": hold}]
        if after:
            items.append({"op": "sleep", "ms": int(after)})
        self.cmd(items, saw=saw or f"key_{k}")

    def zoom(self, arm):
        self.cmd([{"op": "zoom", "arm": float(arm)}], saw=f"zoom_{arm}", wait=False)

    def watching_me(self, st, within=12.0, does=("look", "recoil", "shoo", "warn")):
        return [p for p in st.get("near_people", []) if p["dist"] <= within and p.get("react") and p["react"][1] == self.me and p["react"][0] in does]

    def idle(self, ms, saw="idle"):
        self.cmd([{"op": "sleep", "ms": int(ms)}], saw=saw)

    def yaw_to(self, p, st=None):
        st = st or self.state()
        return norm_deg(bearing(st["pos"], p) - st["yaw_deg"])

    def face(self, p, ms=None, tol=3.0):
        d = self.yaw_to(p)
        if abs(d) > tol:
            self.look(d, ms=ms or int(min(900, max(220, abs(d) * 6))))
        return d

    def set_nav(self, p):
        path = self.ipc / "nav_goal.json"
        if p is None:
            try:
                path.unlink()
            except FileNotFoundError:
                pass
            return
        tmp = self.ipc / "nav_goal.tmp"
        tmp.write_text(json.dumps([float(p[0]), float(p[1])]), encoding="utf-8")
        tmp.replace(path)

    def waypoint(self, goal):
        self.set_nav(goal)
        time.sleep(0.12)
        st = self.state()
        return st, (st.get("nav_waypoint") or goal)

    def crouch(self, want):
        st = self.state()
        if st and bool(st.get("crouched")) != bool(want):
            self.key("C", hold=90, saw=f"crouch_{int(bool(want))}")
            time.sleep(0.1)

    def animal(self, aid, st=None):
        st = st or self.state() or {}
        return next((a for a in st.get("near_animals", []) if a["id"] == aid), None)

    def person(self, pid, st=None):
        st = st or self.state() or {}
        return next((p for p in st.get("near_people", []) if p["id"] == pid), None)

    def quit(self):
        self.set_nav(None)
        if self.proc is None:
            self.trace_f.close()
            return
        try:
            if self.alive():
                self.cmd([{"op": "quit"}], saw="quit", wait=False)
                self.proc.wait(timeout=30)
        except Exception:
            self.proc.kill()
        finally:
            self.log_f.close()
            self.trace_f.close()
