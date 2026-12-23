import math
import sys
import time
import traceback

from .animal import Animal
from .member import Member
from .memory import Memory
from .raccoon import Raccoon
from .routes import ROUTES
from .scout import Scout
from .sites import resolve
from .settler import Settler
from .session import LOOK_SCALE, bearing, dist, is_dog, is_wild, norm_deg

FORAGE = ("garden_bed", "shrub_forage", "compost")
HUMAN_SPOTS = ("home_bin", "bbq", "coop", "bird_feeder", "trash_can")


class Showcase(Member, Settler, Raccoon):
    def __init__(self, s, world, deadline_s=None):
        self.s = s
        self.world = world
        self.mem = Memory(world)
        self.scout = Scout(world, self.mem)
        self.a = Animal(s)
        self.deadline_s = deadline_s
        self.t0 = None
        self.den = None
        self.den_mouth = None
        self.fought = False
        self.seen = False
        self.met = []
        self.beats = []
        self.neighbour_id = None
        self.dog_plan = (8.0, 5.0)
        self.dog_range = 60.0
        self.dog_gait = "auto"
        self.held = set()

    def clock(self):
        return time.time() - self.t0

    def left(self):
        if not self.deadline_s:
            return 1.0e9
        return self.deadline_s - self.clock()

    def beat(self, name):
        if self.beats:
            self.beats[-1]["end"] = self.s.frame_clock()
        self.s.beat = name
        self.beats.append({"name": name, "start": self.s.frame_clock(), "end": None})
        self.s.mark("begin")

    def watch_dogs(self, st):
        ch = self.a.chasers(st, within=15.0)
        dogs = [c for c in ch if is_dog(c)]
        return ("dog", dogs[0]["id"]) if dogs and not self.fought else None

    def handle(self, r):
        if isinstance(r, tuple) and r[0] == "dog":
            self.fight(r[1])
            return True
        if isinstance(r, tuple) and r[0] == "seen":
            self.react_to_person(r[1])
            return True
        return False

    def go(self, goal, people=False, **kw):
        extra = kw.pop("watch", None)
        if self.den and self.s.state().get("in_burrow"):
            self.leave_den()

        def w(st):
            return self.watch_dogs(st) or (self.watch_people(st) if people else None) or (extra(st) if extra else None)
        r = self.a.go(goal, watch=w, **kw)
        self.handle(r)
        return r

    def run(self, only=None, route="dusk", span=None):
        self.route = ROUTES[route]
        self.a.turn_rate = tuple(self.route.get("turn_rate", self.a.turn_rate))
        self.a.go_turn = tuple(self.route.get("go_turn", self.a.go_turn))
        self.a.unstick_ms = self.route.get("unstick_ms", self.a.unstick_ms)
        self.t0 = time.time()
        st = self.s.state()
        self.home = st["pos"]
        self.route = {**self.route, **resolve(route, self, st)}
        table = {"arrival": lambda: self.arrival(st), "forage": self.forage, "den": self.den_beat,
                 "neighbours": self.neighbours, "neighbour": self.neighbour, "sighting": self.sighting,
                 "dog": self.dog_ambush if self.route.get("dog_hide") else self.dog_beat, "home": self.homecoming,
                 "return": self.return_home, "cover": self.take_cover, "arrive": self.arrive, "survey": self.survey,
                 "read_air": self.read_air, "wait_quiet": self.wait_quiet, "trail": self.trail, "eat": self.eat, "choose": self.choose,
                 "dusk": self.dusk, "fetch": self.fetch, "lane": self.lane, "claim": self.claim, "stash": self.stash, "nightlife": self.nightlife, "approach": self.approach, "settle": self.settle, "gardens": self.gardens,
                 "wake": self.wake, "help": self.help, "court": self.court, "dig": self.dig, "haul": self.haul, "join": self.join, "cat": self.cat,
                 "gift": self.gift, "line": self.line, "build": self.build, "compost": self.compost, "bolt": self.bolt, "through": self.through,
                 "take": self.take, "stow": self.stow, "furnish": self.furnish, "find": self.find,
                 "rc_dusk": self.rc_dusk, "rc_roof": self.rc_roof, "rc_hop": self.rc_hop, "rc_hollow": self.rc_hollow, "rc_errand": self.rc_errand, "rc_raid": self.rc_raid, "rc_join": self.rc_join}
        for i, name in enumerate(self.route["beats"]):
            if not self.s.alive():
                print(f"game exited before beat {name}", flush=True)
                break
            if only and name not in only:
                continue
            if span and not span[0] <= i <= span[1]:
                continue
            if name == "dog" and self.fought:
                continue
            if name == "neighbour" and (self.met or self.left() < 40):
                continue
            if name == "sighting" and (self.seen or self.left() < 45):
                continue
            if name == "return" and self.left() < self.route.get("return_min_s", 40.0):
                self.blocked_home = bool(self.route.get("cover"))
                continue
            if name == "home" and self.route.get("cover") and (self.left() < 30 or getattr(self, "blocked_home", False)) and dist(self.s.state()["pos"], self.den_mouth or self.home) > 12.0:
                self.closing()
                continue
            if name == "home" and self.left() < 20 and not self.route.get("home_peek"):
                self.retreat()
                continue
            try:
                table[name]()
            except KeyError as e:
                key = e.args[0] if e.args else None
                if not self.s.alive():
                    break
                if not isinstance(key, str) or key in self.route:
                    raise
                self.s.mark("beat_skipped", beat=name, missing=key)
            except (TypeError, AttributeError, IndexError, ValueError):
                if not self.s.alive():
                    break
                traceback.print_exc(file=sys.stdout)
                self.s.mark("beat_error", beat=name)
                self.s.set_nav(None)
        if self.beats:
            self.beats[-1]["end"] = self.s.frame_clock()
        return self.beats

    def pick_neighbour(self, st, max_d=36.0):
        kinds = self.route.get("neighbour_kinds") or []
        wild = [a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < max_d]
        wild.sort(key=lambda a: (a["kind"] not in kinds, a.get("speed", 0) < 0.3, not self.world.clear(st["pos"], a["p"]), a["dist"]))
        return wild[0] if wild else None

    def track(self, aid, secs, ms=320, saw="watch"):
        t_end = time.time() + secs
        while time.time() < t_end and self.s.alive():
            x = self.s.animal(aid)
            if not x:
                break
            self.a.turn_to(x["p"], ms=ms)
            self.s.idle(120, saw=saw)

    def nearest_den(self, st):
        kinds = self.route.get("den_kinds", ("earth", "sett", "burrow", "under"))
        dens = sorted([d for d in st.get("vacant_dens", []) if d["kind"] in kinds], key=lambda d: d["dist"])
        return dens[0] if dens else None

    def set_den(self, den):
        self.den = den
        fx, fy = den.get("facing") or [0.0, 1.0]
        n = math.hypot(fx, fy) or 1.0
        fx, fy = fx / n, fy / n
        self.den_mouth = [den["p"][0] + fx * 2.2, den["p"][1] + fy * 2.2]
        self.den_face = (fx, fy)

    def arrival(self, st):
        self.beat("arrival")
        self.s.idle(int(self.route.get("arrival_s", 2.0) * 1000), saw="title")
        n = self.pick_neighbour(self.s.state(), max_d=30.0)
        den = self.nearest_den(self.s.state())
        if den:
            self.set_den(den)
        if den and not self.route.get("den_glance"):
            self.a.turn_to(den["p"], ms=1100)
            self.s.idle(1400, saw="den_glance")
            self.s.mark("den_glance", den=den["idx"], d=round(den["dist"], 1))
        if n:
            self.neighbour_id = n["id"]
            self.s.mark("arrival_neighbour", who=n["name"], kind=n["kind"], d=round(n["dist"], 1), speed=n.get("speed"))
            self.a.turn_to(n["p"], ms=1000)
            self.track(n["id"], self.route.get("arrival_track_s", 0.6))

    def neighbour(self):
        self.beat("neighbour")
        nid = None
        nb = None
        kinds = self.route.get("neighbour_kinds")
        if kinds:
            st = self.s.state()
            cands = [a for a in st.get("near_animals", []) if a["kind"] in kinds and not a.get("indoor") and a["dist"] < 45]
            cands.sort(key=lambda a: (kinds.index(a["kind"]), a["dist"]))
            nb = cands[0] if cands else None
        if self.neighbour_id is not None and (not nb or self.route.get("greet_arm")):
            nb = self.s.animal(self.neighbour_id) or nb
        if nb:
            nid = self.neighbour_id = nb["id"]
        else:
            nb = self.pick_neighbour(self.s.state(), max_d=30.0)
            if not nb:
                return
            nid = self.neighbour_id = nb["id"]
        self.s.crouch(True)
        self.s.mark("neighbour_pick", who=nb["name"], kind=nb["kind"], d=round(nb["dist"], 1), k=nb.get("kingdom"))
        if self.route.get("greet_arm") and nb["dist"] > self.route.get("greet_walk_to", 9.0) + 2.0:
            r = self.go(lambda st: (self.s.animal(nid, st) or {}).get("p"), people=True, stop=self.route.get("greet_walk_to", 7.0), gait="auto_fast", max_s=35, pause_every=9.0)
            if isinstance(r, tuple) or not self.s.animal(nid):
                return
        if self.route.get("greet_arm"):
            self.s.zoom(self.route["greet_arm"])
        r = self.go(lambda st: (self.s.animal(nid, st) or {}).get("p"), people=True, stop=self.route.get("greet_stop", 3.4), gait="sneak", max_s=16, pause_every=6.0, scan=True)
        if isinstance(r, tuple):
            return
        nb = self.s.animal(nid)
        if not nb:
            return
        self.a.turn_to(nb["p"], ms=500)
        if self.route.get("first_person", "dog_hide" not in self.route):
            self.s.key("F", hold=100, after=1500, saw="first_person")
            self.s.key("F", hold=100, after=300, saw="third_person")
        labels = []
        for _ in range(4):
            nb = self.s.animal(nid) or nb
            self.a.turn_to(nb["p"], ms=250)
            self.s.idle(250, saw="eye_contact")
            st = self.s.state()
            labels = [f["label"] for f in st.get("focus_actions", [])] + [p["label"] if isinstance(p, dict) else str(p) for p in st.get("prompts", [])]
            if any("reet" in x for x in labels):
                break
        self.s.mark("greet_prompt", labels=labels)
        self.s.key("G", hold=120, after=600, saw="greet")
        if "dog_hide" in self.route:
            self.track(nid, 2.6, ms=260, saw="greet_watch")
            self.s.zoom(1.0)
            if self.den and self.route.get("den_glance") == "after_greet":
                self.a.turn_to(self.den["p"], ms=900)
                self.s.hold("V", 2000, saw="den_scent")
                self.s.mark("den_glance", den=self.den["idx"], d=round(dist(self.s.state()["pos"], self.den["p"]), 1))
        else:
            nb = self.s.animal(nid) or nb
            self.a.turn_to(nb["p"], ms=300)
            self.s.cmd([{"op": "hold", "keys": "RMB", "ms": 2200}], saw="focus")
        st = self.s.state()
        self.met.append(nid)
        self.s.mark("greeted", who=nb["name"], kind=nb["kind"], d=round(nb["dist"], 1), react=nb.get("react"), r=r, focus=[f["label"] for f in st.get("focus_actions", [])])
        r = self.watch_people(self.s.state(), within=10.0)
        if r:
            self.handle(r)

    def forage(self):
        self.beat("forage")
        st = self.s.state()
        foods = sorted([f for f in st.get("near_food", []) if f["kind"] in ("shrub_forage", "garden_bed", "compost") and f["dist"] < 9.0], key=lambda f: f["dist"])
        if not foods:
            return
        f = foods[0]
        self.a.turn_to(f["p"], ms=700)
        self.go(f["p"], stop=1.0, gait="walk", max_s=8)
        self.a.turn_to(f["p"], ms=300)
        self.s.key("E", hold=120, after=1500, saw="eat")
        self.s.mark("ate", prompts=[p["label"] for p in (self.s.state() or {}).get("prompts", [])])
        self.s.key("E", hold=120, after=1300, saw="eat2")

    def den_beat(self):
        self.beat("den")
        st = self.s.state()
        den = self.den or self.nearest_den(st)
        if not den:
            return
        self.set_den(den)
        self.s.crouch(True)
        self.a.turn_to(den["p"], ms=900)
        self.s.hold("V", 2400, saw="scent")
        self.s.mark("scent", den=den["idx"], den_d=round(dist(self.s.state()["pos"], den["p"]), 1))
        self.to_mouth(gait="auto_fast" if dist(self.s.state()["pos"], den["p"]) > 10.0 else "auto")
        self.a.turn_to(den["p"], ms=500)
        self.s.idle(600, saw="den_look")
        st = self.s.state()
        self.s.mark("den_mouth", prompts=[p["label"] for p in st.get("prompts", [])])
        if self.enter_den():
            self.settle_inside(1500)
            self.leave_den()
        self.s.key("M", hold=100, after=2000, saw="map_open")
        self.mapped = True
        self.s.mark("map")
        self.s.key("M", hold=100, after=300, saw="map_close")

    def to_mouth(self, gait="auto"):
        pos = self.s.state()["pos"]
        if gait == "auto_fast" and dist(pos, self.den["p"]) > 10.0:
            self.go(self.den["p"], people=True, stop=7.0, gait=gait, max_s=20, pause_every=8.0)
            pos = self.s.state()["pos"]
            gait = "auto"
        fx, fy = self.den_face
        rel = (pos[0] - self.den["p"][0], pos[1] - self.den["p"][1])
        if rel[0] * fx + rel[1] * fy < 1.0:
            sx, sy = -fy, fx
            sgn = 1.0 if rel[0] * sx + rel[1] * sy >= 0 else -1.0
            side = [self.den["p"][0] + sx * sgn * 3.5 + fx * 1.5, self.den["p"][1] + sy * sgn * 3.5 + fy * 1.5]
            self.go(side, people=True, stop=1.0, gait=gait, max_s=20, pause_every=5.0, scan=True)
        for _ in range(4):
            if dist(self.s.state()["pos"], self.den_mouth) <= 1.0:
                break
            self.go(self.den_mouth, people=True, stop=0.5, gait=gait, max_s=24, pause_every=5.0, scan=True)

    def settle_inside(self, ms, step_ms=0, spin_ms=1500):
        fx, fy = self.den_face
        out = [self.den["p"][0] + fx * 4.0, self.den["p"][1] + fy * 4.0]
        self.a.turn_to(out, ms=spin_ms)
        if step_ms:
            self.s.hold("W", step_ms, saw="turn_round")
        self.s.idle(ms, saw="inside")
        self.s.mark("inside", in_burrow=(self.s.state() or {}).get("in_burrow"))

    def enter_den(self, retry=True):
        fx, fy = self.den_face
        p = self.den["p"]
        line = [p[0] + fx * 1.1, p[1] + fy * 1.1]
        chamber = [p[0] - fx * 1.4, p[1] - fy * 1.4]
        self.s.crouch(False)
        self.a.go(line, stop=0.25, gait="walk", max_s=6)
        self.a.turn_to(chamber, ms=500)

        def inside(st):
            return "inside" if st.get("in_burrow") else None
        self.a.go(chamber, stop=0.2, gait="walk", max_s=6, watch=inside)
        st = self.s.state()
        for _ in range(8):
            st = self.s.state()
            if st.get("in_burrow"):
                break
            self.s.hold("W", 300, saw="drop_in")
        ok = bool(st.get("in_burrow"))
        self.s.hold("W", 500, saw="deeper")
        self.s.mark("in_den" if ok else "den_blocked", z=st.get("z"), ground=st.get("ground_z"))
        if not ok and retry:
            self.a.go([p[0] + fx * 2.4, p[1] + fy * 2.4], stop=0.4, gait="walk", max_s=5)
            return self.enter_den(retry=False)
        return ok

    def leave_den(self, tries=14):
        fx, fy = self.den_face
        out = [self.den_mouth[0] + fx * 1.5, self.den_mouth[1] + fy * 1.5]
        for k in range(tries):
            st = self.s.state()
            dm = dist(st["pos"], self.den["p"])
            self.a.turn_to(self.den["p"] if dm > 0.6 and st.get("in_burrow") and dist(st["pos"], self.den_mouth) > 2.6 else out, ms=220)
            self.s.hold("W", 450, saw=f"exit_{k}")
            st = self.s.state()
            if not st.get("in_burrow") and dist(st["pos"], self.den["p"]) > 1.6:
                break
        self.s.mark("out_den", z=self.s.state().get("z"))

    def neighbours(self):
        self.beat("neighbours")
        st = self.s.state()
        wild = [a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < 26 and self.world.clear(st["pos"], a["p"])]
        wild = wild or [a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < 26]
        if not wild:
            return
        wild.sort(key=lambda a: (a.get("kingdom") is None, a.get("speed", 0) > 0.3, a["dist"]))
        self.neighbour_id = wild[0]["id"]
        self.neighbour()

    def cover_spot(self, st, away_from, max_d=14.0):
        best = None
        for f in st.get("near_food", []):
            if f["kind"] != "shrub_forage" or f["dist"] > max_d:
                continue
            gain = dist(f["p"], away_from) - dist(st["pos"], away_from)
            if gain < 1.0:
                continue
            score = f["dist"] - gain * 0.6
            if best is None or score < best[0]:
                best = (score, f["p"])
        return best[1] if best else None

    def sighting(self):
        self.beat("sighting")
        st = self.s.state()
        people = [p for p in st.get("near_people", []) if p["dist"] < 30]
        if not people:
            return
        people.sort(key=lambda p: (p.get("speed", 0) > 0.3, p["dist"]))
        foods = []
        for f in st.get("near_food", []):
            if f["dist"] > 30:
                continue
            pd = min(dist(f["p"], p["p"]) for p in people)
            if 2.5 <= pd <= 7.0:
                foods.append((f["dist"] + pd, f))
        foods.sort(key=lambda x: x[0])
        if foods:
            goal = foods[0][1]["p"]
            self.s.mark("sighting_food", kind=foods[0][1]["kind"], d=round(foods[0][1]["dist"], 1))
        else:
            goal = people[0]["p"]
            self.s.mark("sighting_person", who=people[0]["name"], d=round(people[0]["dist"], 1))

        def close(st):
            near = sorted(st.get("near_people", []), key=lambda p: p["dist"])
            if near and near[0]["dist"] < 9.0 and st.get("crouched"):
                self.s.crouch(False)
            ws = [w for w in self.a.watchers(st, within=9.0) if w["react"][0] in ("shoo", "recoil", "warn")]
            if ws:
                return ("seen", ws[0]["id"])
            return ("seen", near[0]["id"]) if near and near[0]["dist"] < 4.5 else None
        self.s.crouch(True)
        r = self.go(goal, stop=1.2, gait="walk", max_s=min(26, max(8, self.left() - 80)), watch=close, pause_every=5.0)
        if self.seen:
            return
        if r == "arrived":
            self.a.turn_to(goal, ms=300)
            self.s.key("E", hold=120, after=900, saw="scavenge")
        for _ in range(14):
            r = close(self.s.state())
            if r:
                self.handle(r)
                return
            self.s.idle(350, saw="wait_notice")
        st = self.s.state()
        near = sorted(st.get("near_people", []), key=lambda p: p["dist"])
        if near and near[0]["dist"] < 10:
            self.react_to_person(near[0]["id"])

    def react_to_person(self, pid):
        self.seen = True
        prev = self.s.beat
        self.beat("seen")
        p = self.s.person(pid)
        if not p:
            return
        self.s.mark("seen_by", who=p["name"], d=round(p["dist"], 1), react=p.get("react"))
        self.s.crouch(False)
        self.a.turn_to(p["p"], ms=380)
        t_end = time.time() + 4.5
        lunged = False
        while time.time() < t_end and self.s.alive():
            q = self.s.person(pid)
            if not q:
                break
            self.a.turn_to(q["p"], ms=200)
            if q.get("react") and q["react"][0] in ("shoo", "recoil") and not lunged:
                lunged = True
                t_end = min(t_end, time.time() + 2.2)
                self.s.mark("person_shoo", d=round(q["dist"], 1), react=q.get("react"))
            if q["dist"] < 3.0:
                break
            self.s.idle(150, saw="stare_back")
        p = self.s.person(pid) or p
        self.s.mark("person_react", who=p["name"], d=round(p["dist"], 1), react=p.get("react"))
        st = self.s.state()
        hide = self.cover_spot(st, p["p"], max_d=5.0 if "dog_hide" in self.route else 14.0)
        if hide:
            self.s.mark("hide_pick", spot=[round(v, 1) for v in hide])
            self.a.go(hide, stop=0.6, gait="trot", max_s=7)
        else:
            self.a.back_off(p["p"], metres=7.0, gait="trot", max_s=4.5)
        self.s.crouch(True)
        p = self.s.person(pid) or p
        self.a.turn_to(p["p"], ms=700)
        self.s.idle(1200, saw="hide_freeze")
        self.s.key("E", hold=120, after=1200, saw="forage_cover")
        self.s.look(-35.0, ms=900)
        self.s.look(35.0, ms=900)
        self.s.mark("hidden", watchers=[(w["name"], w.get("react")) for w in self.a.watchers(self.s.state())])
        self.beat(prev + "_after")

    def dog_beat(self):
        self.beat("dog")
        st = self.s.state()
        dogs = [d for d in self.a.dogs(st) if d["dist"] < self.dog_range and not d.get("sprayed")]
        if not dogs:
            return
        people = st.get("near_people", [])

        def handled(d):
            return any(dist(p["p"], d["p"]) < 6.0 for p in people)
        want = self.route.get("dog")
        ref = st["pos"]
        dogs.sort(key=lambda d: (bool(want) and d["name"] != want, not handled(d), dist(d["p"], ref)))
        did = dogs[0]["id"]
        self.s.mark("dog_pick", who=dogs[0]["name"], d=round(dogs[0]["dist"], 1), react=dogs[0].get("react"), handled=handled(dogs[0]))

        def standoff(m):
            def f(st):
                d = self.s.animal(did, st)
                if not d:
                    return None
                return self.world.open_spot(d["p"], st["pos"], m) or d["p"]
            return f
        def near_dog(st):
            d = self.s.animal(did, st)
            return ("dog", did) if d and d["dist"] < 8.5 and not self.fought else None
        d = self.s.animal(did)
        if not self.fought and d and d["dist"] > 22.0:
            self.go(standoff(16.0), stop=3.0, gait="auto_fast", max_s=min(30, max(6, self.left() - 50)), pause_every=8.0)
        if self.fought:
            return
        self.go(standoff(self.dog_plan[0]), stop=1.2, gait="sneak", max_s=min(22, max(6, self.left() - 40)), pause_every=4.0, scan=True, watch=near_dog)
        if self.fought:
            return
        self.s.crouch(True)
        t_end = time.time() + 10.0
        k = 0
        last_turn = 0.0
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            d = self.s.animal(did, st)
            if not d:
                return
            if d.get("react") and d["react"][1] == self.s.me or d["dist"] < 8.5:
                self.fight(did)
                return
            if not self.world.view(st["pos"], d["p"]):
                self.s.mark("dog_hidden", d=round(d["dist"], 1))
                self.go(standoff(min(8.0, max(6.0, d["dist"]))), stop=0.8, gait="sneak", max_s=4, watch=near_dog)
                if self.fought:
                    return
                continue
            if time.time() - last_turn > 0.6:
                self.a.turn_to(d["p"], ms=200)
                last_turn = time.time()
            if k % 10 == 0:
                self.s.mark("dog_wait", d=round(d["dist"], 1), react=d.get("react"), los=self.world.clear(st["pos"], d["p"]))
            k += 1
            time.sleep(0.05)
        d = self.s.animal(did)
        if not self.fought and d and d["dist"] > 6.0:
            self.go(lambda st: (self.s.animal(did, st) or {}).get("p"), stop=4.5, gait="walk", max_s=10)
        if not self.fought and (self.s.animal(did) or {"dist": 99})["dist"] < 8.0:
            self.fight(did)

    def fight(self, did):
        self.fought = True
        prev = self.s.beat
        self.beat("fight")
        d = self.s.animal(did)
        self.s.mark("charged", who=d and d["name"], d=d and round(d["dist"], 1), react=d and d.get("react"))
        if self.route.get("fight_arm"):
            self.s.zoom(self.route["fight_arm"])
        r = self.a.duel(did, max_s=18.0)
        if self.route.get("fight_arm"):
            self.s.zoom(1.0)
        self.s.mark("fight_over", r=r)
        st = self.s.state()
        handlers = sorted(st.get("near_people", []), key=lambda p: p["dist"])
        if handlers and handlers[0]["dist"] < 22:
            self.a.turn_to(handlers[0]["p"], ms=600)
            self.s.idle(1300, saw="handler")
            h = self.s.person(handlers[0]["id"]) or handlers[0]
            self.s.mark("handler", who=h["name"], d=round(h["dist"], 1), react=h.get("react"))
        self.beat(prev + "_after")

    def retreat(self):
        self.beat("retreat")
        st = self.s.state()
        h = self.a.nearest_hazard(st)[1]
        self.s.crouch(True)
        if h:
            self.a.back_off(h["p"], metres=5.0, gait="sneak", max_s=max(3.0, self.left() - 4))
            self.a.turn_to(h["p"], ms=700)
        self.s.idle(int(max(1500, min(3000, self.left() * 1000))), saw="hide")

    def homecoming(self):
        self.beat("home")
        if not self.den:
            self.s.idle(2000)
            return
        if dist(self.s.state()["pos"], self.den_mouth) > 14.0:
            self.go(self.den_mouth, stop=10.0, gait="auto_fast", max_s=max(8, min(30, self.left() - 14)), pause_every=7.0)
        self.to_mouth(gait=self.route.get("travel_gait", "auto"))
        if self.route.get("home_peek"):
            self.home_settle()
            return
        fx, fy = self.den_face
        yard = [self.den_mouth[0] + fx * 6.0, self.den_mouth[1] + fy * 6.0]
        self.s.crouch(True)
        self.a.turn_to(yard, ms=1200)
        self.s.idle(1400, saw="look_back")
        self.a.turn_to(self.den["p"], ms=1300)
        self.s.hold("V", 1800, saw="scent_home")
        self.s.mark("home_watch", d=round(dist(self.s.state()["pos"], self.den["p"]), 1))
        self.s.idle(2600, saw="settle_out")

    def pick_dog(self, st):
        dogs = [d for d in self.a.dogs(st) if d["dist"] < self.dog_range and not d.get("sprayed")]
        if not dogs:
            return None
        people = st.get("near_people", [])
        want = self.route.get("dog")
        ref = self.route.get("dog_hide") or st["pos"]

        def handled(d):
            return any(dist(p["p"], d["p"]) < 6.0 for p in people)
        dogs.sort(key=lambda d: (bool(want) and d["name"] != want, not handled(d), dist(d["p"], ref)))
        return dogs[0]

    def dog_watch(self, did, wp=None):
        def w(st):
            if self.fought:
                return None
            d = self.s.animal(did, st)
            if d and d["dist"] < 14.0 and d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("chase", "strike"):
                return ("dog", did)
            if d and d["dist"] < 3.5:
                return ("dog", did)
            ws = [p for p in self.s.watching_me(st, within=14.0) if p["id"] not in self.held
                  and (wp is None or p["dist"] < 6.0 or self.ahead(st, p, wp, within=10.0))]
            if ws:
                return ("hold", ws[0]["id"])
            return None
        return w

    def hold_still(self, pid, did=None, secs=5.0):
        self.held.add(pid)
        p = self.s.person(pid)
        if not p:
            return None
        self.s.mark("hold", who=p["name"], d=round(p["dist"], 1), react=p.get("react"))
        self.s.crouch(True)
        self.a.turn_to(p["p"], ms=450)
        w = self.dog_watch(did) if did is not None else None
        t_end = time.time() + secs
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            if w:
                r = w(st)
                if r and r[0] == "dog":
                    return r
            q = self.s.person(pid, st)
            if q and q["dist"] < 4.0:
                dg = self.s.animal(did, st) if did is not None else None
                if dg and dg["dist"] < 7.0:
                    return ("dog", did)
                self.s.mark("give_ground", who=q["name"], d=round(q["dist"], 1))
                self.a.back_off(q["p"], metres=3.0, gait="walk", max_s=3.0)
                self.a.turn_to(q["p"], ms=400)
            self.s.idle(160, saw="freeze")
        return None

    def dog_ambush(self):
        self.beat("dog")
        st = self.s.state()
        dg = self.pick_dog(st)
        if not dg:
            return
        did = dg["id"]
        self.s.mark("dog_pick", who=dg["name"], d=round(dg["dist"], 1), react=dg.get("react"))
        w = self.dog_watch(did)
        hide = self.route["dog_hide"]
        for k, wp in enumerate([hide]):
            for _ in range(4):
                if self.fought or self.left() < 45:
                    break
                sneak = k >= self.route.get("sneak_from", 0)
                r = self.a.go(wp, stop=0.9 if wp is not hide else 0.6, gait="sneak" if sneak else self.route.get("travel_gait", "auto"), max_s=22, watch=self.dog_watch(did, wp),
                              pause_every=self.route.get("scan_every", 5.0) if sneak else 0.0, scan=sneak)
                if isinstance(r, tuple) and r[0] == "hold":
                    r = self.hold_still(r[1], did, secs=self.route.get("hold_s", 5.0))
                if isinstance(r, tuple) and r[0] == "dog":
                    self.fight(did)
                    return
                if isinstance(r, tuple) and r[0] == "close":
                    self.fight(did)
                    return
                if r is None:
                    continue
                if r == "arrived" or not isinstance(r, tuple):
                    break
            if k == 0 and self.den and self.route.get("den_glance") == "on_way" and not self.fought:
                self.a.turn_to(self.den["p"], ms=800)
                self.s.hold("V", 1800, saw="den_scent")
                self.s.mark("den_glance", den=self.den["idx"], d=round(dist(self.s.state()["pos"], self.den["p"]), 1))
        self.s.crouch(True)
        t_end = time.time() + min(30.0, max(6.0, self.left() - 55))
        k = 0
        while time.time() < t_end and self.s.alive() and not self.fought:
            st = self.s.state()
            d = self.s.animal(did, st)
            if not d:
                return
            r = w(st)
            if r and r[0] == "dog" or d["dist"] < 6.0:
                self.fight(did)
                return
            if r and r[0] == "hold":
                r = self.hold_still(r[1], did, secs=3.0)
                if r:
                    self.fight(did)
                    return
            if k % 6 == 0:
                self.a.turn_to(d["p"], ms=300)
            if k % 15 == 0:
                self.s.mark("dog_wait", d=round(d["dist"], 1), react=d.get("react"))
            k += 1
            self.s.idle(180, saw="ambush")
        d = self.s.animal(did)
        if not self.fought and d and d["dist"] < 14.0:
            self.s.mark("dog_creep", d=round(d["dist"], 1))
            r = self.a.go(lambda st: (self.s.animal(did, st) or {}).get("p"), stop=5.0, gait="sneak", max_s=8, watch=w)
            self.fight(did)

    def ahead(self, st, q, wp, within=8.0):
        if q["dist"] > within:
            return False
        return abs(((bearing(st["pos"], q["p"]) - bearing(st["pos"], wp)) + 180.0) % 360.0 - 180.0) < 75.0

    def evade(self, pid, wp):
        p = self.s.person(pid)
        if not p:
            return
        self.s.mark("evade", who=p["name"], d=round(p["dist"], 1), react=p.get("react"))
        self.a.turn_to(p["p"], ms=350)
        self.s.idle(600, saw="stare")
        self.a.back_off(p["p"], metres=4.0, gait="trot", max_s=3.0)
        self.s.crouch(True)
        p = self.s.person(pid) or p
        self.a.turn_to(p["p"], ms=500)
        t_end = time.time() + 7.0
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            q = self.s.person(pid, st)
            if not q or not self.ahead(st, q, wp, within=8.5):
                break
            self.s.idle(200, saw="wait_out")
        self.s.mark("evaded", d=round((self.s.person(pid) or {"dist": 99})["dist"], 1))

    def return_home(self):
        self.beat("return")
        if not self.den:
            return
        via = []
        st = self.s.state()
        start = min(range(len(via)), key=lambda k: dist(st["pos"], via[k])) if via else 0
        evades = 0
        t_end = time.time() + self.route.get("cover_wait_s", 0.0)
        near = [q for q in st.get("near_people", []) if q["dist"] < 10.0]
        while near and time.time() < t_end and self.left() > self.route.get("return_min_s", 40.0) - 8 and self.s.alive():
            self.a.turn_to(near[0]["p"], ms=500)
            self.s.idle(500, saw="wait_clear")
            st = self.s.state()
            near = [q for q in st.get("near_people", []) if q["dist"] < 10.0]
        if near:
            self.s.mark("return_blocked", who=near[0]["name"], d=round(near[0]["dist"], 1), react=near[0].get("react"))
            self.blocked_home = True
            return
        for wp in via[start:]:
            def w(st, wp=wp):
                for q in st.get("near_people", []):
                    mine = q.get("react") and q["react"][1] == self.s.me
                    if (mine or q["dist"] < 5.0) and self.ahead(st, q, wp, within=7.5):
                        return ("evade", q["id"])
                return None
            for _ in range(3):
                if self.left() < 30:
                    return
                r = self.a.go(wp, stop=1.2, gait="sneak", max_s=18, watch=w, pause_every=self.route.get("scan_every", 6.0), scan=True)
                if isinstance(r, tuple) and r[0] == "evade":
                    evades += 1
                    if evades > 1:
                        self.s.mark("return_blocked")
                        self.blocked_home = True
                        return
                    self.evade(r[1], wp)
                    continue
                break

    def watch_people(self, st, within=8.0):
        if self.seen:
            return None
        within = self.route.get("people_within", within)
        does = ("shoo", "recoil", "warn", "look") if "dog_hide" in self.route else ("shoo", "recoil", "warn")
        ws = [w for w in self.a.watchers(st, within=within) if w["react"][0] in does and w["id"] not in self.held]
        return ("seen", ws[0]["id"]) if ws else None

    def home_settle(self):
        self.s.crouch(True)
        self.a.turn_to(self.den["p"], ms=700)
        self.s.hold("V", 2200, saw="scent_home")
        self.s.mark("scent_home", d=round(dist(self.s.state()["pos"], self.den["p"]), 1))
        if not getattr(self, "mapped", False):
            self.s.key("M", hold=100, after=1900, saw="map_open")
            self.s.mark("map")
            self.s.key("M", hold=100, after=400, saw="map_close")
        if not self.enter_den():
            self.s.idle(3000, saw="den_blocked")
            return
        self.settle_inside(1600)
        if self.left() < 12:
            self.s.idle(int(self.route.get("home_inside_s", 4.0) * 1000), saw="settle")
            self.s.mark("home_end", in_burrow=self.s.state().get("in_burrow"))
            return
        fx, fy = self.den_face
        self.leave_den()
        yard = [self.den_mouth[0] + fx * 6.0, self.den_mouth[1] + fy * 6.0]
        self.a.turn_to(yard, ms=900)
        self.s.idle(1500, saw="peek_out")
        self.s.mark("peek_out")
        if self.enter_den():
            self.settle_inside(int(self.route.get("home_inside_s", 4.0) * 1000))
        self.s.mark("home_end", in_burrow=self.s.state().get("in_burrow"))

    def take_cover(self):
        spot = self.route.get("cover")
        if not spot:
            return
        self.beat("cover")
        self.s.crouch(True)
        self.a.go(spot, stop=0.4, gait="sneak", max_s=8)
        if dist(self.s.state()["pos"], spot) > 0.6:
            self.a.turn_to(spot, ms=300)
            self.s.hold("W", 600, saw="into_cover")
        st = self.s.state()
        hz = [("dog", d) for d in self.a.dogs(st) if d["dist"] < 25] + [("person", p) for p in st.get("near_people", []) if p["dist"] < 20]
        hz.sort(key=lambda h: h[1]["dist"])
        if hz:
            self.a.turn_to(hz[0][1]["p"], ms=700)
        self.s.idle(2200, saw="watch_from_cover")
        self.s.mark("in_cover", hz=[(k, h.get("name"), round(h["dist"], 1), h.get("react")) for k, h in hz[:4]])

    def closing(self):
        self.beat("closing")
        self.s.crouch(True)
        if self.route.get("cover"):
            st = self.s.state()
            dogs = [d for d in self.a.dogs(st) if d["dist"] < 40]
            if dogs:
                self.s.mark("closing_watch", dog=dogs[0]["name"], d=round(dogs[0]["dist"], 1), sprayed=dogs[0].get("sprayed"))
            self.s.hold("V", 2200, saw="scent_close")
            self.s.idle(int(max(3000, min(6000, self.left() * 1000))), saw="settle")
            self.s.mark("closing_end")
            return
        st = self.s.state()
        hz = sorted([p for p in st.get("near_people", []) if p["dist"] < 25], key=lambda p: p["dist"])
        if hz:
            self.a.turn_to(hz[0]["p"], ms=900)
        self.s.idle(1800, saw="watch")
        self.s.hold("V", 2000, saw="scent_close")
        if self.den:
            self.a.turn_to(self.den["p"], ms=1200)
        self.s.idle(int(max(2500, min(5000, self.left() * 1000))), saw="settle")
        self.s.mark("closing_end")

    def arrive(self):
        r = self.route
        if r.get("open_yaw") is not None:
            self.s.zoom(r.get("open_arm", 1.0))
            self.s.view(r["open_yaw"], r.get("open_pitch"), ms=r.get("open_turn_ms", 300))
        self.beat("arrive")
        self.s.idle(int(r.get("arrival_s", 3.0) * 1000), saw="title")
        steps = r.get("first_steps")
        if steps and r.get("first_turn_ms"):
            self.a.turn_to(steps, ms=r["first_turn_ms"])
        if steps:
            res = self.go(steps, people=True, stop=0.5, gait=r.get("first_gait", "walk"), max_s=12)
            self.s.mark("first_steps", r=res, d=round(dist(self.s.state()["pos"], steps), 2))
            if r.get("first_pan"):
                self.s.look(r["first_pan"], ms=int(min(3600, max(1200, abs(r["first_pan"]) * 30))))
        self.s.crouch(True)
        self.s.idle(int(r.get("low_s", 1.4) * 1000), saw="low")
        self.s.mark("low", hunger=self.s.metrics().get("hunger"), crouched=self.s.state().get("crouched"))

    def seen_people(self, st, within=42.0):
        me = st["pos"]
        out = [p for p in st.get("near_people", []) if p["dist"] < within]
        out.sort(key=lambda p: (not self.world.view(me, p["p"], leaves=True), p["dist"]))
        return out

    def survey(self):
        self.beat("survey")
        r = self.route
        lookouts = r.get("lookouts")
        if lookouts is None and r.get("vantage"):
            lookouts = [{"p": r["vantage"], "pans": r.get("survey_pans") or [], "hold_ms": r.get("survey_hold_ms", 1300), "turn_ms": r.get("vantage_turn_ms", 900)}]
        for spot in lookouts or []:
            self.s.crouch(True)
            if spot.get("turn_ms"):
                self.a.turn_to(spot["p"], ms=int(spot["turn_ms"]))
            res = self.go(spot["p"], people=True, stop=spot.get("stop", 0.6), gait="sneak", max_s=25, pause_every=spot.get("pause_m", 0.0), scan=True)
            self.s.mark("lookout", r=res, d=round(dist(self.s.state()["pos"], spot["p"]), 2))
            for d in spot.get("pans", []):
                self.s.look(d, ms=int(min(4200, max(1200, abs(d) * spot.get("pan_ms_per_deg", 30)))))
                self.s.idle(spot.get("hold_ms", 1300), saw="take_in")
            side = 1
            while spot.get("until_t") and (self.s.state() or {}).get("t", 1e9) < spot["until_t"] and self.s.alive():
                self.s.look(side * spot.get("idle_pan", 28.0), ms=1400)
                self.s.idle(900, saw="take_in")
                side = -side
        if callable(r.get("watch_resolve")):
            self.route = r = {**r, **r["watch_resolve"](self, self.s.state())}
            self.s.mark("watch_site", spot=r.get("watch_spot"), dir=r.get("watch_dir"))
        radius = self.route.get("survey_radius", 26.0)
        arm = r.get("watch_arm", r.get("survey_arm"))
        watch = r.get("watch_spot")
        spotted = []
        if watch:
            self.s.crouch(True)
            for _ in range(3):
                res = self.go(watch, people=True, stop=0.5, gait="sneak", max_s=30, pause_every=r.get("watch_pause_m", 0.0), scan=True,
                              watch=self.spot_walker(r.get("spot_m", radius), spotted) if r.get("spot_walkers") else None)
                if isinstance(res, tuple) and res[0] == "walker":
                    spotted.append(res[1])
                    self.watch_person(res[1], arm, r.get("survey_hold_s", 6.0))
                    continue
                break
            self.s.mark("watch_spot", r=res, d=round(dist(self.s.state()["pos"], watch), 2), spotted=spotted)
        self.s.crouch(True)
        if arm:
            self.s.zoom(arm)
        if spotted:
            self.s.idle(r.get("settle_ms", 900), saw="settle")
            return
        if r.get("watch_dir") is not None or r.get("watch_pitch") is not None:
            self.s.view(r.get("watch_dir"), r.get("watch_pitch"), ms=r.get("watch_turn_ms", 1400))
        watched = self.watch_walkers(radius=radius, close=radius, max_s=self.route.get("survey_watch_s", 14.0),
                                     lull_s=self.route.get("survey_lull_s", 0.0), saw="watch_person", hold_s=self.route.get("survey_hold_s", 0.0))
        if not watched:
            self.glance_people(radius)

    def spot_walker(self, radius, skip):
        def w(st):
            for p in sorted(st.get("near_people", []), key=lambda q: q["dist"]):
                if p["id"] in skip or p["dist"] > radius or p.get("speed", 0) < 0.3:
                    continue
                if self.world.view(st["pos"], p["p"], leaves=True):
                    return ("walker", p["id"])
            return None
        return w

    def watch_person(self, pid, arm, secs):
        st = self.s.state()
        p = self.s.person(pid, st)
        if not p:
            return
        self.s.mark("spot_walker", who=p["name"], d=round(p["dist"], 1), speed=p.get("speed"), react=p.get("react"))
        self.s.crouch(True)
        if arm:
            self.s.zoom(arm)
        d = norm_deg(bearing(st["pos"], p["p"]) - self.a.heading(st))
        pitch = self.route.get("watch_pitch")
        self.s.look(d, (st.get("pitch_deg") or 0.0) - pitch if pitch is not None else 0.0, ms=int(min(1300, max(600, abs(d) * 10))))
        t_end = time.time() + secs
        lost = None
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            q = self.s.person(pid, st)
            if not q:
                break
            if self.world.view(st["pos"], q["p"], leaves=True):
                lost = None
                self.a.turn_to(q["p"], ms=320)
            else:
                lost = lost or time.time()
                if time.time() - lost > self.route.get("watch_lost_s", 1.5):
                    break
            self.s.idle(260, saw="watch_person")
        q = self.s.person(pid)
        self.s.mark("watched_person", d=round(q["dist"], 1) if q else None, speed=q and q.get("speed"))

    def glance_people(self, radius):
        st = self.s.state()
        ppl = [p for p in self.seen_people(st, within=radius) if self.world.view(st["pos"], p["p"], leaves=True)]
        if not ppl:
            self.s.mark("no_people_in_view")
            return
        pid = ppl[0]["id"]
        self.s.mark("glance_person", who=ppl[0]["name"], d=round(ppl[0]["dist"], 1), speed=ppl[0].get("speed"))
        self.a.turn_to(ppl[0]["p"], ms=1100)
        t_end = time.time() + self.route.get("survey_hold_s", 3.0)
        while time.time() < t_end and self.s.alive():
            q = self.s.person(pid)
            if not q:
                break
            self.a.turn_to(q["p"], ms=300)
            self.s.idle(250, saw="glance_person")

    def watch_walkers(self, radius=26.0, close=16.0, max_s=45.0, lull_s=0.0, saw="watch_walker", hold_s=0.0):
        hist = {}
        t0 = time.time()
        watched = []
        cur = None
        calm = None
        seen_t = 0.0
        last = None
        self.last_scan = None
        while time.time() - t0 < max_s and self.s.alive():
            st = self.s.state()
            now = time.time()
            if hold_s and last is not None and last[1]:
                seen_t += now - last[0]
            last = (now, False)
            if hold_s and seen_t >= hold_s:
                break
            busy = []
            for p in st.get("near_people", []):
                if p["dist"] > radius or p.get("speed", 0) < 0.3:
                    continue
                h = hist.setdefault(p["id"], [])
                h.append((now, p["dist"]))
                old = [x for x in h if now - x[0] >= 1.0]
                coming = bool(old) and p["dist"] < old[-1][1] - 0.2
                if hold_s and not self.world.view(st["pos"], p["p"], leaves=True):
                    continue
                if coming or p["dist"] < close or not old:
                    busy.append(p)
            if not busy:
                calm = calm or now
                if now - calm >= lull_s:
                    break
                if cur is not None:
                    cur = None
                    if not hold_s:
                        self.s.look(-25.0, ms=900)
                self.s.idle(400, saw="lull")
                continue
            calm = None
            busy.sort(key=lambda p: (not self.world.view(st["pos"], p["p"], leaves=True), p["dist"]))
            p = busy[0]
            seen = self.world.view(st["pos"], p["p"], leaves=True)
            last = (now, seen)
            if cur != p["id"]:
                cur = p["id"]
                watched.append(p["id"])
                self.s.mark("walker", who=p["name"], d=round(p["dist"], 1), speed=p.get("speed"), react=p.get("react"), seen=seen)
                if seen:
                    self.a.turn_to(p["p"], ms=900)
            elif seen:
                self.a.turn_to(p["p"], ms=300)
            if not seen and now - (self.last_scan or 0.0) > 4.0:
                self.last_scan = now
                self.scan_side = -getattr(self, "scan_side", 1)
                self.s.look(22.0 * self.scan_side, ms=1200)
            self.s.idle(300, saw=saw)
        self.s.mark("quiet", watched=watched, secs=round(time.time() - t0, 1))
        return watched

    def wait_quiet(self):
        self.beat("wait_quiet")
        self.s.crouch(True)
        self.watch_walkers(radius=self.route.get("quiet_radius", 30.0), max_s=self.route.get("quiet_max_s", 75.0), lull_s=self.route.get("quiet_lull_s", 12.0))
        if self.meal:
            self.sniff_toward(self.meal["p"], 1800, saw="scent_again")

    def trail_rank(self, st, f):
        skip = self.route.get("trail_skip", ("bird_feeder",))
        return sum(1 for g in st.get("near_food", []) if g["kind"] not in skip and g["dist"] < f["dist"] - 1e-3)

    def meal_score(self, st, f):
        kinds = self.route.get("meal_kinds", ["garden_bed", "shrub_forage"])
        lo, hi = self.route.get("meal_range", [8.0, 18.0])
        pd = min([dist(f["p"], q["p"]) for q in st.get("near_people", []) if q.get("speed", 0) < 0.3] or [99.0])
        busy = any(g["kind"] in HUMAN_SPOTS and dist(g["p"], f["p"]) < self.route.get("meal_busy_m", 4.0) for g in st.get("near_food", []))
        n = self.route.get("meal_trail_n")
        off_trail = bool(n) and self.trail_rank(st, f) >= n
        return (pd < self.route.get("meal_people_m", 14.0) or busy, False, off_trail, kinds.index(f["kind"]) if f["kind"] in kinds else 9,
                not (lo <= f["dist"] <= hi), not self.world.clear(st["pos"], f["p"]), f["dist"])

    def pick_meal(self, st, exclude=()):
        foods = [f for f in st.get("near_food", []) if f["kind"] in FORAGE and f["dist"] < self.route.get("meal_range", [0, 30.0])[1] + 2.0
                 and all(dist(f["p"], e) > 1.5 for e in exclude)]
        foods.sort(key=lambda f: self.meal_score(st, f))
        still = [q for q in st.get("near_people", []) if q.get("speed", 0) < 0.3]
        self.s.mark("meal_options", options=[(f["kind"], [round(v, 1) for v in f["p"]], self.meal_score(st, f),
                                              round(min([dist(f["p"], q["p"]) for q in still] or [99.0]), 1)) for f in foods[:5]])
        self.meal_alt = None
        if foods and self.route.get("meal_trail_n"):
            alts = [f for f in foods[1:] if not self.meal_score(st, f)[2] and dist(f["p"], foods[0]["p"]) > 4.0]
            self.meal_alt = alts[0] if alts else None
        return foods[0] if foods else None

    def sniff_toward(self, p, ms, saw):
        st = self.s.state()
        d = norm_deg(bearing(st["pos"], p) - self.a.heading(st))
        self.s.cmd([{"op": "hold", "keys": "V", "ms": int(ms), "look_dx": d / LOOK_SCALE}], saw=saw)
        return d

    def read_air(self):
        self.beat("read_air")
        st = self.s.state()
        self.meal = self.pick_meal(st)
        den = self.nearest_den(st)
        if den:
            self.set_den(den)
        wild = sorted([a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < 30], key=lambda a: a["dist"])
        self.s.mark("read_air_pick", meal=self.meal, den=den and den["idx"], wild=[(a["name"], a["kind"], round(a["dist"], 1)) for a in wild[:3]])
        r = self.route
        if r.get("scent_wide"):
            at = den["p"] if den else wild[0]["p"] if wild else None
            self.read_air_wide(st, bearing(st["pos"], at) if at else self.a.heading(st) + 60.0)
            return
        self.s.hold("V", 2600, saw="nose_up")
        stops = []
        if wild:
            stops.append(("animal", wild[0]["p"]))
        if den:
            stops.append(("den", den["p"]))
        alt = getattr(self, "meal_alt", None)
        if alt and self.meal:
            stops.append(("food_alt", alt["p"]))
        if self.meal:
            stops.append(("food", self.meal["p"]))
        for k, (what, p) in enumerate(stops):
            last = k == len(stops) - 1
            d = self.sniff_toward(p, 2400 if not last else 3200, saw=f"scent_{what}")
            self.s.hold("V", 1400 if not last else 2200, saw=f"scent_hold_{what}")
            st = self.s.state()
            near = sorted([q for q in st.get("near_people", [])], key=lambda q: dist(q["p"], p))
            self.s.mark("scented", what=what, turn=round(d, 1), scent=st.get("scent_active"), p=[round(v, 1) for v in p],
                        people_m=round(dist(near[0]["p"], p), 1) if near else None)

    def read_air_wide(self, st, yaw):
        r = self.route
        side = r.get("air_side", 0.0)
        if side:
            ref = self.meal["p"] if self.meal else st["pos"]
            sgn = self.orbit_side(ref, abs(side))
            if r.get("air_arm"):
                self.s.zoom(r["air_arm"])
            self.s.look(sgn * abs(side), r.get("air_dpitch", 0.0), ms=r.get("air_swing_ms", 1400))
        self.s.hold("V", r.get("air_ms", 2600), saw="nose_up")
        st = self.s.state()
        self.s.mark("nose_up", scent=st.get("scent_active"), crouched=st.get("crouched"))
        self.s.zoom(r.get("scent_arm", 1.4))
        self.s.sniff_view(r.get("scent_pan_ms", 1800), yaw=yaw, pitch=r.get("scent_pitch"), saw="scent_wide")
        self.s.hold("V", r.get("scent_hold_ms", 3000), saw="scent_hold")
        st = self.s.state()
        self.s.mark("scented", what="wide", yaw=round(st["yaw_deg"], 1), pitch=st.get("pitch_deg"), scent=st.get("scent_active"),
                    animals=[(a["name"], a["kind"], round(a["dist"], 1)) for a in sorted(st.get("near_animals", []), key=lambda a: a["dist"])[:4]])
        if self.meal:
            self.s.sniff_view(r.get("pick_ms", 1600), yaw=bearing(st["pos"], self.meal["p"]), pitch=r.get("trail_pitch"), saw="scent_food")
            self.s.hold("V", r.get("pick_hold_ms", 1200), saw="scent_hold_food")
            self.s.mark("scented", what="food", p=[round(v, 1) for v in self.meal["p"]])
        self.s.zoom(r.get("trail_arm", 1.0))

    def walkers(self, within=12.0):
        prev = {}

        def w(st):
            for p in st.get("near_people", []):
                if p["dist"] > within or p["id"] in self.passed:
                    prev.pop(p["id"], None)
                    continue
                d0 = prev.get(p["id"])
                prev[p["id"]] = p["dist"]
                if d0 is not None and p["dist"] < d0 - 0.05 and p.get("speed", 0) > 0.3:
                    return ("walker", p["id"])
            return None
        return w

    def let_pass(self, pid, max_s=25.0):
        self.passed.add(pid)
        st = self.s.state()
        p = self.s.person(pid, st)
        if not p:
            return
        seen = self.world.view(st["pos"], p["p"], leaves=True)
        self.s.mark("let_pass", who=p["name"], d=round(p["dist"], 1), react=p.get("react"), seen=seen)
        self.s.crouch(True)
        self.a.turn_to(p["p"], ms=700)
        t_end = time.time() + max_s
        last = p["dist"]
        receding = 0
        while time.time() < t_end and self.s.alive():
            q = self.s.person(pid)
            if not q or q["dist"] > 14.0:
                break
            if q.get("react") and q["react"][1] == self.s.me and q["react"][0] in ("shoo", "recoil", "warn"):
                self.react_to_person(pid)
                return
            receding = receding + 1 if q["dist"] > last + 0.02 else 0
            last = q["dist"]
            if receding >= 4 and q["dist"] > 9.0:
                break
            self.a.turn_to(q["p"], ms=300)
            self.s.idle(300, saw="let_pass")
        q = self.s.person(pid)
        self.s.mark("passed", d=round(q["dist"], 1) if q else None)

    def meal_stand(self):
        m = self.route.get("meal_stand_m")
        if self.meal and m:
            return self.scout.stand_by(self.meal["p"], self.s.state()["pos"], m)
        return None

    def trail(self):
        self.beat("trail")
        if not self.meal:
            return
        self.passed = getattr(self, "passed", set())
        stand = self.meal_stand()
        goal = stand or self.meal["p"]
        stop = 0.35 if stand else self.route.get("eat_reach", 1.1)
        self.s.crouch(True)
        r = None
        for _ in range(5):
            r = self.go(goal, people=True, stop=stop, gait=self.route.get("trail_gait", "sneak"), max_s=60, pause_every=self.route.get("trail_pause_m", 4.5), scan="sniff", watch=self.walkers())
            if isinstance(r, tuple) and r[0] == "walker":
                self.let_pass(r[1])
                continue
            if isinstance(r, tuple) and r[0] == "seen":
                continue
            break
        self.s.mark("trail_end", r=r, d=round(dist(self.s.state()["pos"], goal), 2))

    def bite(self, f):
        self.a.turn_to(f["p"], ms=350)
        st = self.s.state()
        labels = [p["label"] for p in st.get("prompts", [])]
        self.s.key("E", hold=120, after=1900, saw="eat")
        return labels

    def food_left(self, p):
        st = self.s.state()
        return any(dist(f["p"], p) < 0.6 for f in st.get("near_food", []))

    def wary(self, near=7.0, clear=9.5, max_s=14.0):
        self.froze = getattr(self, "froze", 0.0)
        if self.froze > 24.0:
            return False
        t0 = time.time()
        try:
            return self.freeze(near, clear, max_s)
        finally:
            self.froze += time.time() - t0

    def freeze(self, near, clear, max_s):
        st = self.s.state()
        close = [p for p in st.get("near_people", []) if p["dist"] < near]
        if not close:
            return False
        pid = min(close, key=lambda p: p["dist"])["id"]
        p = self.s.person(pid, st)
        seen = self.world.view(st["pos"], p["p"], leaves=True)
        self.s.mark("freeze", who=p["name"], d=round(p["dist"], 1), react=p.get("react"), seen=seen)
        self.s.crouch(True)
        if seen:
            self.a.turn_to(p["p"], ms=600)
        t_end = time.time() + max_s
        while time.time() < t_end and self.s.alive():
            q = self.s.person(pid)
            if not q or q["dist"] > clear:
                break
            if q.get("react") and q["react"][1] == self.s.me and q["react"][0] in ("shoo", "recoil", "warn"):
                self.react_to_person(pid)
                return True
            if seen:
                self.a.turn_to(q["p"], ms=300)
            self.s.idle(300, saw="freeze")
        q = self.s.person(pid)
        self.s.mark("unfreeze", d=round(q["dist"], 1) if q else None)
        if f := self.meal:
            self.a.turn_to(f["p"], ms=500)
        return True

    def eat_label(self, st=None):
        st = st or self.s.state() or {}
        labels = [p["label"] for p in st.get("gaze_prompts" if "gaze_prompts" in st else "prompts", [])]
        return labels[0] if labels else ""

    def orbit_side(self, food_p, off):
        st = self.s.state()
        me = st["pos"]
        best = None
        for sgn in (1, -1):
            yaw = math.radians(self.a.heading(st) + sgn * off)
            cam = [me[0] - math.sin(yaw) * 2.0, me[1] - math.cos(yaw) * 2.0]
            room = dist(cam, food_p) + (2.0 if self.world.clear(me, cam) and not self.world.blocked(cam, pad=0.2) else 0.0)
            if best is None or room > best[0]:
                best = (room, sgn)
        return best[1]

    def take_bite(self, f, k):
        st = self.s.state()
        label = self.eat_label(st)
        if not label.lower().startswith("eat"):
            self.s.mark("no_eat_prompt", top=label, prompts=[p["label"] for p in st.get("prompts", [])])
            return False
        self.s.key("E", hold=140, after=350, saw="eat")
        after = self.eat_label()
        ok = not after.lower().startswith("eat")
        self.s.mark("bite", n=k, top=label, after=after, ok=ok)
        return ok

    def close_in(self, f, tries=14):
        near = self.route.get("eat_close_m", 0.0)
        last = None
        for _ in range(tries):
            self.a.turn_to(f["p"], ms=220)
            st = self.s.state()
            d = dist(st["pos"], f["p"])
            stuck = last is not None and last - d < 0.03
            last = d
            if self.eat_label(st).lower().startswith("eat") and (d <= near or stuck or not near):
                return True
            self.s.hold("W", 170 if d > near + 0.3 else 110, saw="close_in")
            time.sleep(0.15)
        return self.eat_label().lower().startswith("eat")

    def eat(self):
        self.beat("eat")
        if not self.meal:
            return
        h0 = self.s.metrics().get("hunger") or 0.0
        f = self.meal
        reach = self.route.get("eat_reach", 1.1)
        stand = self.meal_stand()
        if stand and dist(self.s.state()["pos"], stand) > 0.6:
            self.go(stand, people=True, stop=0.35, gait="sneak", max_s=20)
        elif not stand and dist(self.s.state()["pos"], f["p"]) > reach + 0.4:
            self.go(f["p"], people=True, stop=reach, gait="sneak", max_s=20)
        self.s.crouch(False)
        if not self.close_in(f):
            self.s.mark("meal_unreached", d=round(dist(self.s.state()["pos"], f["p"]), 2), top=self.eat_label())
            return
        self.eat_spot = self.s.state()["pos"]
        self.s.mark("at_meal", d=round(dist(self.eat_spot, f["p"]), 2))
        if self.route.get("eat_side"):
            self.eat_side(f, h0)
            return
        self.s.zoom(self.route.get("eat_arm", 0.75))
        wide = self.route.get("eat_orbit", 0.0)
        press = self.route.get("eat_press", 20.0)
        tilt = self.route.get("eat_tilt", 0.0)
        side = self.orbit_side(f["p"], wide) if wide else 1
        at = 0.0
        tilted = 0.0
        bites = 0
        n = self.route.get("bites", 2)
        for k in range(n):
            self.wary()
            p = (side if k % 2 == 0 else -side) * press if wide else 0.0
            if abs(p - at) > 1.0 or tilted:
                self.s.look(p - at, -tilted, ms=900)
                at, tilted = p, 0.0
            if not self.take_bite(f, k):
                self.s.look(-at, 0.0, ms=600)
                at = 0.0
                if not self.close_in(f, tries=4) or not self.take_bite(f, k):
                    break
            bites += 1
            if wide:
                to = (-1.0 if at > 0 else 1.0) * wide if at else side * wide
                self.s.look(to - at, tilt, ms=self.route.get("eat_sweep_ms", 3600))
                at, tilted = to, tilt
                self.s.idle(self.route.get("chew_hold_ms", 600), saw="chew")
            else:
                self.s.idle(3900, saw="chew")
            if k + 1 < n:
                self.s.idle(self.route.get("bite_gap_ms", 500), saw="head_up")
        self.s.mark("ate", hunger0=round(h0, 4), bites=bites)
        self.s.idle(900, saw="sated")
        if at or tilted:
            self.s.look(-at, -tilted, ms=1200)
        self.show_dug(f)
        self.s.zoom(1.0)
        self.s.mark("ate_end", hunger0=round(h0, 4), hunger=round(self.s.metrics().get("hunger") or 0.0, 4), bites=bites)

    def eat_side(self, f, h0):
        r = self.route
        side = r["eat_side"]
        press = r.get("eat_press_off", 40.0)
        pitch = r.get("eat_pitch", -10.0)
        st = self.s.state()
        base = bearing(st["pos"], f["p"])
        sgn = r.get("eat_sign") or self.orbit_side(f["p"], side)
        self.s.zoom(r.get("eat_arm", 0.62))
        self.s.view(base + sgn * press, pitch, ms=r.get("eat_setup_ms", 1200))
        bites = 0
        n = r.get("bites", 3)
        for k in range(n):
            self.wary()
            ok = False
            for _ in range(int(r.get("eat_wait_s", 3.0) / 0.2)):
                if self.eat_label().lower().startswith("eat"):
                    break
                time.sleep(0.2)
            if self.take_bite(f, k):
                ok = True
            else:
                for off in (press * 0.5, 0.0):
                    self.s.view(base + sgn * off, pitch, ms=500)
                    if self.take_bite(f, k):
                        ok = True
                        break
            if not ok:
                break
            bites += 1
            self.s.view(base + sgn * side, pitch + r.get("eat_side_dpitch", 0.0), ms=r.get("eat_swing_ms", 1100))
            self.s.idle(r.get("eat_hold_ms", 1700), saw="chew")
            if k + 1 < n:
                self.s.view(base + sgn * press, pitch, ms=r.get("eat_back_ms", 900))
        self.s.mark("ate", hunger0=round(h0, 4), bites=bites, hunger=round(self.s.metrics().get("hunger") or 0.0, 4))
        self.s.idle(r.get("sated_ms", 600), saw="sated")
        if r.get("after_arm"):
            self.s.zoom(r["after_arm"])
        self.s.view(base + sgn * r.get("after_off", 30.0), r.get("after_pitch", pitch), ms=r.get("after_ms", 1300))
        self.show_dug(f)
        self.s.mark("ate_end", hunger0=round(h0, 4), hunger=round(self.s.metrics().get("hunger") or 0.0, 4), bites=bites)

    def show_dug(self, f):
        self.s.crouch(True)
        self.s.hold("S", self.route.get("dug_step_ms", 1300), saw="step_back")
        self.s.idle(self.route.get("dug_look_ms", 2400), saw="dug_patch")
        st = self.s.state()
        self.s.mark("dug_look", d=round(dist(st["pos"], f["p"]), 2), eat_spot=[round(v, 2) for v in self.eat_spot])

    def slip_goal(self, st, toward, metres=3.5):
        me = st["pos"]
        base = bearing(me, toward)
        pd0 = min([dist(me, q["p"]) for q in st.get("near_people", [])] or [99.0])
        for k in range(0, 7):
            for sgn in ((1,) if k == 0 else (1, -1)):
                b = math.radians(base + sgn * k * 15.0)
                g = [me[0] + math.sin(b) * metres, me[1] + math.cos(b) * metres]
                pd = min([dist(g, q["p"]) for q in st.get("near_people", [])] or [99.0])
                if pd >= min(pd0, self.route.get("slip_people_m", pd0)) and self.world.clear(me, g) and not self.world.blocked(g) and not self.world.inside(g):
                    return g
        return None

    def choose(self):
        self.beat("choose")
        self.s.crouch(True)
        st = self.s.state()
        ppl = [p for p in self.seen_people(st, within=self.route.get("choose_people_m", self.route.get("survey_radius", 26.0))) if self.world.view(st["pos"], p["p"], leaves=True)]
        if ppl:
            pid = ppl[0]["id"]
            self.a.turn_to(ppl[0]["p"], ms=1100)
            t_end = time.time() + 2.6
            while time.time() < t_end and self.s.alive():
                q = self.s.person(pid)
                if not q:
                    break
                self.a.turn_to(q["p"], ms=300)
                self.s.idle(250, saw="check_people")
            self.s.mark("checked_people", who=ppl[0]["name"], d=round(ppl[0]["dist"], 1), react=ppl[0].get("react"))
        target = self.den["p"] if self.den else None
        if target is None:
            self.s.hold("V", 2500, saw="scent_last")
            return
        self.sniff_toward(target, self.route.get("shelter_pan_ms", 2400), saw="scent_shelter")
        self.s.hold("V", self.route.get("shelter_hold_ms", 1400), saw="scent_shelter_hold")
        m = self.route.get("slip_m", 3.5)
        g = self.slip_goal(self.s.state(), target, metres=m) or self.slip_goal(self.s.state(), target, metres=m * 0.6)
        if g:
            self.go(g, people=True, stop=0.7, gait="sneak", max_s=8 + m)
        self.s.idle(self.route.get("end_hold_ms", 1600), saw="end_hold")
        self.s.mark("act_end", hunger=self.s.metrics().get("hunger"), goal=g)
