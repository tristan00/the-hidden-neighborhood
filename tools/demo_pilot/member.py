import math
import time

from .session import bearing, dist, is_cat, is_wild
from .settler import BIRDS, SLOT_KEY
from .world import seg_near

MATERIAL_KINDS = ("Bedding", "Brace")


def toward(a, b, m):
    d = dist(a, b)
    if d < 1e-6:
        return list(a[:2])
    return [a[0] + (b[0] - a[0]) * m / d, a[1] + (b[1] - a[1]) * m / d]


class Member:
    def quest(self, st=None):
        st = st or self.s.state() or {}
        return st.get("quest")

    def wait_quest(self, secs=3.0):
        t_end = time.time() + secs
        while time.time() < t_end:
            q = self.quest()
            if q:
                return q
            time.sleep(0.2)
        return None

    def wait_work(self, max_s=14.0):
        time.sleep(0.4)
        t_end = time.time() + max_s
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            if not st.get("work"):
                return st
            self.s.idle(300, saw="work")
        return self.s.state()

    def holding(self, st=None, kind=None):
        st = st or self.s.state() or {}
        if not st.get("cargo"):
            return False
        return st.get("cargo_kind") == kind if kind else st.get("cargo_kind") in MATERIAL_KINDS

    def named(self, st, names=(), kinds=(), within=60.0):
        out = [a for a in st.get("near_animals", []) if not a.get("indoor") and a["dist"] < within and (a["name"] in names or a["kind"] in kinds)]
        out.sort(key=lambda a: (a["name"] not in names, a["dist"]))
        return out[0] if out else None

    def aim(self, aid, pitch=None, ms=300):
        st = self.s.state()
        x = self.s.animal(aid, st)
        if x:
            self.s.view(bearing(st["pos"], x["p"]), pitch, ms=ms)
        return x

    def focus_pick(self, words, aid=None, aim=None, ms=None, tries=3, saw="pick"):
        words = tuple(w.lower() for w in ((words,) if isinstance(words, str) else words))
        ms = ms or self.route.get("menu_ms", 1800)
        for attempt in range(tries):
            self.guard()
            self.s.crouch(False)
            if aid is not None:
                self.aim(aid, self.route.get("menu_pitch", -10.0), ms=300)
            elif aim is not None:
                self.a.turn_to(aim, ms=350)
            self.s.cmd([{"op": "hold", "keys": "RMB", "ms": int(ms)}], saw=f"{saw}_menu", wait=False)
            t0 = time.time()
            labels = []
            while time.time() - t0 < ms / 1000.0 - 0.4:
                labels = [f["label"] for f in (self.s.state() or {}).get("focus_actions", [])]
                if any(lb.lower().startswith(words) for lb in labels):
                    break
                time.sleep(0.12)
            time.sleep(max(0.0, ms / 1000.0 - (time.time() - t0)) + 0.08)
            idx = next((i for i, lb in enumerate(labels) if lb.lower().startswith(words)), None)
            self.s.mark("focus_menu", labels=labels, want=list(words), idx=idx, attempt=attempt)
            if idx is None:
                continue
            if aid is not None:
                self.aim(aid, None, ms=150)
            self.s.cmd([{"op": "hold", "keys": f"RMB+{idx + 1}+E", "ms": 700}], saw=saw)
            return labels[idx]
        return None

    def close_to(self, aid, near, gait="sneak", max_s=12.0):
        st = self.s.state()
        x = self.s.animal(aid, st)
        if not x:
            return None
        if x["dist"] <= near + 0.4:
            return "arrived"
        return self.a.go(lambda q: self.short_of(q, aid, near), stop=0.35, gait=gait, max_s=max_s, watch=self.hazard_watch)

    def greet(self, aid, near=None):
        r = self.route
        near = near or r.get("greet_m", 2.6)
        t_end = time.time() + r.get("greet_budget_s", 30.0)
        res = self.close_to(aid, near, gait=r.get("greet_gait", "walk"), max_s=r.get("greet_walk_s", 14.0))
        while res != "arrived" and time.time() < t_end and self.s.alive():
            if isinstance(res, tuple):
                if res[0] == "dog":
                    self.stand_ground(res[1])
                else:
                    self.give_way(res[1])
            x = self.s.animal(aid)
            if not x or x["dist"] > r.get("greet_give_up_m", 30.0) or x.get("indoor"):
                break
            if x["dist"] <= near + 0.6:
                break
            res = self.close_to(aid, near, gait=r.get("greet_gait", "walk"), max_s=8.0)
        x = self.s.animal(aid)
        if not x or x["dist"] > 4.3:
            self.s.mark("greet_miss", who=x and x["name"], d=x and round(x["dist"], 1), r=res)
            return False
        self.guard()
        self.s.crouch(False)
        self.s.zoom(r.get("greet_arm", 0.75))
        self.aim(aid, r.get("greet_pitch", -10.0), ms=450)
        self.s.key("G", hold=120, after=r.get("greet_after_ms", 1600), saw="greet")
        y = self.s.animal(aid) or x
        st = self.s.state()
        self.s.mark("greeted", who=x["name"], kind=x["kind"], d=round(y["dist"], 1), react=y.get("react"), k=y.get("kingdom"), rank=y.get("rank"), offered=y.get("offered_quest"), kingdoms=st.get("discovered_kingdoms"))
        return True

    def guard(self, dogs_only=False):
        st = self.s.state() or {}
        if not st.get("pos"):
            return False
        hz = self.hazard_watch(st)
        if not hz or (dogs_only and hz[0] != "dog"):
            return False
        if hz[0] == "dog":
            self.stand_ground(hz[1])
        else:
            self.give_way(hz[1])
        return True

    def watch(self, aid, secs, pitch=None, arm=None):
        if arm:
            self.s.zoom(arm)
        t_end = time.time() + secs
        while time.time() < t_end and self.s.alive():
            x = self.aim(aid, pitch, ms=300)
            if not x:
                break
            pitch = None
            self.s.idle(300, saw="watch")

    def gift_spot(self, key, giver_p, giver_id=None):
        r = self.route
        me = self.s.state()["pos"]
        self.gift_spots = getattr(self, "gift_spots", {})
        self.gift_spots[key] = (toward(giver_p, me, r.get("gift_hand_m", 0.72)), giver_id)
        self.s.mark("gift_spot", key=key, at=[round(v, 2) for v in self.gift_spots[key][0]], giver=[round(v, 2) for v in giver_p], giver_id=giver_id)

    def helper(self, st):
        r = self.route
        k = r.get("kingdom_idx")
        names = r.get("help_names", ())
        kinds = r.get("help_kinds", ())
        self.help_miss = getattr(self, "help_miss", {})
        out = [a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < (r.get("help_kind_m", r.get("help_m", 40.0)) if a["kind"] in kinds else r.get("help_m", 40.0))
               and (a["name"] in names or a["kind"] in kinds or a.get("offered_quest") or (k is not None and a.get("kingdom") == k and a["kind"] not in BIRDS))]
        out.sort(key=lambda a: (self.help_miss.get(a["id"], 0), a["name"] not in names, a["kind"] not in kinds, not a.get("offered_quest"), a["dist"]))
        return out[0] if out else None

    def help(self):
        self.beat("help")
        r = self.route
        t_end = time.time() + r.get("help_search_s", 90.0)
        took = None
        tried = 0
        while not took and time.time() < t_end and self.s.alive() and tried < r.get("help_tries", 3):
            st = self.s.state()
            x = self.helper(st)
            if not x:
                self.travel(r.get("help_spot") or r.get("seat_stand") or r["mouth"], stop=1.0, gait="walk", max_s=20)
                self.s.look(40.0, ms=1300)
                continue
            tried += 1
            self.s.mark("help_pick", who=x["name"], kind=x["kind"], d=round(x["dist"], 1), offered=x.get("offered_quest"))
            if r.get("help_stand") and tried == 1:
                for wp in r.get("help_path", []):
                    self.travel(wp[:2], stop=0.8, gait=self.gait_of(wp, "walk"), max_s=15)
                self.travel(r["help_stand"], stop=0.5, gait="walk", max_s=25)
                x = self.helper(self.s.state()) or x
            elif x["dist"] > r.get("help_walk_m", 8.0):
                self.travel(r.get("help_spot") or toward(x["p"], st["pos"], r.get("help_walk_m", 8.0) - 2.0), stop=1.0, gait="walk", max_s=25)
                x = self.helper(self.s.state()) or x
            if r.get("greet_wait_giver"):
                self.wait_giver(x["id"], frame=True, secs=r.get("greet_wait_s", 8.0))
            if r.get("help_offer_s") and not x.get("offered_quest"):
                t_offer = time.time() + r["help_offer_s"]
                self.s.mark("offer_wait", who=x["name"])
                while time.time() < t_offer and self.s.alive():
                    y = self.s.animal(x["id"])
                    if y and y.get("offered_quest"):
                        x = y
                        break
                    self.aim(x["id"], r.get("giver_pitch", -10.0), ms=300)
                    self.s.idle(700, saw="offer_wait")
                self.s.mark("offer_seen" if x.get("offered_quest") else "offer_none", who=x["name"])
            if not self.greet(x["id"]):
                self.help_miss[x["id"]] = self.help_miss.get(x["id"], 0) + 1
                continue
            got = self.focus_pick(tuple(r.get("help_take", ("dig out",))), aid=x["id"], saw="accept")
            q = self.wait_quest()
            self.s.mark("quest", took=got, quest=q)
            if q and q["kind"] == "RepairDen":
                took = (x, q)
            else:
                self.help_miss[x["id"]] = self.help_miss.get(x["id"], 0) + 1
        if not took:
            self.s.mark("help_none")
            return
        self.repair(*took)

    def repair(self, a, q):
        r = self.route
        tp = q.get("target_point")
        self.s.idle(r.get("quest_hold_ms", 1000), saw="quest_taken")
        self.watch(a["id"], r.get("quest_watch_s", 2.0), pitch=r.get("greet_pitch", -10.0))
        den = self.scout.den_near(tp, r.get("repair_den_m", 2.5))
        face = r.get("repair_face") or (list(den["p"]) if den else tp)
        stand = r.get("repair_stand") or (self.scout.stand_by(face, self.s.state()["pos"], r.get("repair_stand_m", 1.05), facing=den.get("facing")) if den else toward(tp, self.s.state()["pos"], 0.9))
        self.travel(stand, stop=0.3, gait="walk", max_s=30)
        self.s.crouch(False)
        self.s.zoom(r.get("repair_arm", 0.85))
        self.a.turn_to(face, ms=500)
        self.s.view(bearing(self.s.state()["pos"], face) + r.get("repair_off", 25.0), r.get("repair_pitch", -20.0), ms=600)
        st = self.s.mark("at_spill", prompts=[p["label"] for p in self.s.state().get("gaze_prompts", [])])
        self.s.idle(r.get("spill_look_ms", 1500), saw="look_spill")
        self.wait_giver(a["id"])
        for k in range(r.get("repair_presses", 8)):
            if self.guard(dogs_only=True):
                self.travel(stand, stop=0.3, gait="walk", max_s=15)
                self.a.turn_to(face, ms=500)
            st = self.s.state()
            if not self.quest(st):
                break
            if self.press_for(("dig out",), st, after=300, saw="dig"):
                self.s.mark("dig")
                self.wait_work(10.0)
                continue
            self.a.turn_to(face, ms=300)
            self.s.view(bearing(st["pos"], face) + (0.0, 1.0, -1.0)[k % 3] * r.get("repair_off", 25.0), r.get("repair_pitch", -20.0) - 8.0 * (k % 2), ms=300)
            if dist(st["pos"], face) > r.get("repair_near_m", 0.9):
                self.s.hold("W", 200, saw="nudge")
            time.sleep(0.3)
        st = self.s.state()
        x = self.s.animal(a["id"], st)
        done = not self.quest(st)
        self.s.mark("repaired" if done else "repair_failed", quest=self.quest(st), metrics=self.s.metrics().get("quests_completed"), giver=x and [round(v, 2) for v in x["p"]])
        if done and x:
            self.gift_spot("help", x["p"], a["id"])
        self.s.idle(r.get("repaired_hold_ms", 800), saw="repaired")
        if x:
            self.watch(a["id"], r.get("thanks_s", 3.0), pitch=r.get("thanks_pitch", -16.0))
        if r.get("regreet") and not (self.s.state() or {}).get("discovered_kingdoms"):
            y = self.s.animal(a["id"])
            if y and y["dist"] < 3.2 and not y.get("indoor"):
                self.aim(a["id"], -10.0, ms=300)
                self.s.key("G", hold=120, after=r.get("greet_after_ms", 1600), saw="regreet")
                self.s.mark("regreeted", kingdoms=(self.s.state() or {}).get("discovered_kingdoms"))

    def wait_giver(self, aid, frame=False, secs=None):
        r = self.route
        box = r.get("giver_box")
        if not box and not r.get("giver_wait"):
            return
        t_end = time.time() + (secs if secs is not None else r.get("giver_wait_s", 15.0))
        waited = False
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            x = self.s.animal(aid, st)
            if not x:
                break
            where = box[0] <= x["p"][0] <= box[2] and box[1] <= x["p"][1] <= box[3] if box else self.world.clear(st["pos"], x["p"])
            if where and x["dist"] < r.get("giver_near_m", 3.2):
                break
            if not waited:
                self.s.mark("giver_wait", p=[round(v, 2) for v in x["p"]], d=round(x["dist"], 1))
                waited = True
            if frame:
                self.aim(aid, r.get("giver_pitch", -12.0), ms=300)
            self.s.idle(400, saw="giver_wait")
        if waited:
            x = self.s.animal(aid)
            self.s.mark("giver_ready", p=x and [round(v, 2) for v in x["p"]], d=x and round(x["dist"], 1))

    def stands_for(self, at, me):
        cands = [toward(at, me, self.route.get("pick_stand_m", 0.55))]
        for k in range(8):
            b = math.radians(k * 45.0)
            cands.append([at[0] + math.sin(b) * 0.75, at[1] + math.cos(b) * 0.75])
        cands = [q for q in cands if not self.world.inside(q) and self.world.clear(q, at)]
        avoid = getattr(self, "pick_avoid", None) or []
        return sorted(cands, key=lambda q: dist(q, me) + (0.0 if self.world.clear(me, q) else 25.0) + sum(8.0 for o in avoid if dist(q, o) < dist(q, at) + 0.35))

    def surface(self):
        st = self.s.state()
        if st.get("in_burrow") and self.den:
            self.s.mark("surface", pos=[round(v, 2) for v in st["pos"]])
            self.leave_den()

    def skirt(self, goal, gait="walk"):
        st = self.s.state()
        m = getattr(self, "den_mouth", None)
        if not m or not self.den or dist(goal, self.den["p"]) < 3.0:
            return
        a, b = st["pos"], goal
        if self.seg_gap(m, a, b) > self.route.get("skirt_m", 1.6) or dist(a, m) < 1.0:
            return
        dx, dy = b[0] - a[0], b[1] - a[1]
        n = dx * dx + dy * dy
        t = 0.0 if n == 0 else max(0.0, min(1.0, ((m[0] - a[0]) * dx + (m[1] - a[1]) * dy) / n))
        c = [a[0] + dx * t, a[1] + dy * t]
        v = [c[0] - m[0], c[1] - m[1]]
        if math.hypot(*v) < 0.2:
            v = [-dy, dx]
        k = math.hypot(*v) or 1.0
        via = [m[0] + v[0] / k * self.route.get("skirt_r", 2.6), m[1] + v[1] / k * self.route.get("skirt_r", 2.6)]
        self.s.mark("skirt_mouth", via=[round(x, 2) for x in via])
        self.travel(via, stop=0.8, gait=gait, max_s=15)

    def pick_up(self, words, near_p, secs=None):
        r = self.route
        self.pick_stands = None
        t_end = time.time() + (secs or r.get("pick_s", 35.0))
        any_at = time.time() + r.get("pick_prefer_s", 10.0)
        presses = 0
        side = 1
        while time.time() < t_end and self.s.alive():
            self.guard(dogs_only=True)
            st = self.s.state()
            if self.holding(st):
                return True
            pr = self.offered(words, st) or (self.offered(("pick up",), st) if time.time() > any_at else None)
            at = (pr or {}).get("at") or near_p
            if at is None:
                self.s.look(35.0 * side, ms=900)
                side = -side
                continue
            at = list(at[:2])
            if dist(st["pos"], at) > r.get("pick_m", 0.8):
                if st.get("in_burrow"):
                    self.surface()
                    continue
                stands = getattr(self, "pick_stands", None) or self.stands_for(at, st["pos"])
                q = stands.pop(0)
                self.pick_stands = stands
                self.skirt(q)
                hz = self.travel(q, stop=0.2, gait="walk", max_s=r.get("pick_walk_s", 25.0))
                self.s.mark("pick_walk", r=hz, to=[round(v, 2) for v in q], d=round(dist(self.s.state()["pos"], at), 2), left=len(stands))
                if not stands and dist(self.s.state()["pos"], at) > 1.6:
                    near_p = None
                continue
            if dist(st["pos"], at) > r.get("pick_turn_m", 0.0):
                self.a.turn_to(at, ms=r.get("pick_turn_ms", 300))
            self.s.view(None, r.get("pick_pitch", -20.0), ms=200)
            pr = self.offered(words) or (self.offered(("pick up",)) if time.time() > any_at else None)
            if pr:
                self.s.key(SLOT_KEY.get(pr.get("slot"), "Q"), hold=120, after=r.get("pick_ms", 900), saw="pick_up")
                presses += 1
                self.s.mark("pick_press", what=pr["label"], n=presses, d=round(dist(self.s.state()["pos"], at), 2))
                if presses % 3 == 0:
                    self.s.hold("S", 220, saw="shuffle")
                continue
            self.s.look(25.0 * side, ms=500)
            side = -side
        return self.holding()

    def gift(self):
        k = self.visit("gift")
        self.beat("gift" if k == 0 else f"gift_{k + 1}")
        r = self.route
        g = r["gifts"][min(k, len(r["gifts"]) - 1)]
        near, giver = getattr(self, "gift_spots", {}).get(g["from"], (None, None))
        for wp in g.get("path", []):
            self.travel(wp[:2], stop=1.0, gait=self.gait_of(wp, "walk"), max_s=25)
        self.surface()
        if near and dist(self.s.state()["pos"], near) > 2.5:
            self.skirt(near)
            self.travel(toward(near, self.s.state()["pos"], 1.4), stop=0.5, gait="walk", max_s=30)
        self.s.zoom(r.get("pick_arm", 0.75))
        words = tuple(g.get("words", ["pick up"]))
        ok = self.pick_up(words, near)
        x = self.s.animal(giver) if giver is not None else None
        if not ok and x and dist(x["p"], near or x["p"]) < r.get("giver_moved_m", 6.0):
            self.s.mark("gift_at_giver", who=x["name"], p=[round(v, 2) for v in x["p"]])
            ok = self.pick_up(words, toward(x["p"], self.s.state()["pos"], r.get("gift_hand_m", 0.72)))
        st = self.s.state()
        self.s.mark("gift_got" if ok else "gift_failed", want=g, cargo=st.get("cargo"), kind=st.get("cargo_kind"), material=st.get("cargo_material"), prompts=[p["label"] for p in st.get("gaze_prompts", [])])
        if ok:
            self.s.zoom(r.get("show_arm", 0.6))
            self.s.view(None, r.get("show_pitch", -14.0), ms=500)
            self.s.idle(r.get("show_ms", 1600), saw="show_bundle")
        self.s.zoom(1.0)

    def go_home(self):
        r = self.route
        st = self.s.state()
        for leg in r.get("home_legs", []):
            box = leg["from"]
            if box[0] <= st["pos"][0] <= box[2] and box[1] <= st["pos"][1] <= box[3]:
                for wp in leg["path"]:
                    self.travel(wp[:2], stop=1.0, gait=self.gait_of(wp, "walk"), max_s=25)
                return
        mouth = r.get("mouth") or self.den_mouth
        if mouth and not st.get("in_burrow") and dist(st["pos"], mouth) > r.get("home_near_m", 3.0):
            self.travel(mouth, stop=0.8, gait="walk", max_s=r.get("home_s", 70.0))

    def build(self):
        st = self.s.state()
        if self.holding(st, "Brace"):
            self.bolt()
        else:
            self.line()

    def line(self, beat=True):
        if beat:
            k = self.visit("line")
            self.beat("line" if k == 0 else f"line_{k + 1}")
        r = self.route
        self.home_den()
        st = self.s.state()
        if not self.holding(st, "Bedding"):
            self.s.mark("line_skip", cargo=st.get("cargo"), kind=st.get("cargo_kind"))
            return
        lined0 = (st.get("home_den_build") or {}).get("lined", 0)
        self.go_home()
        self.s.zoom(r.get("inside_arm", 0.9))
        if not self.enter_den():
            return
        pitch = r.get("line_pitch", -25.0)
        self.s.view(None, pitch, ms=500)
        for k in range(r.get("line_looks", 20)):
            st = self.s.state()
            if (st.get("home_den_build") or {}).get("lined", 0) > lined0:
                break
            use = self.prompt(("line the chamber",), st)
            if use:
                self.s.key(SLOT_KEY.get(use.get("slot"), "E"), hold=120, after=300, saw="line")
                self.s.mark("line_press", what=use["label"])
                self.wait_work(10.0)
                continue
            if k % 8 == 7:
                pitch = r.get("line_pitch", -25.0) + (-14.0, 12.0)[(k // 8) % 2]
                self.s.view(None, pitch, ms=300)
            self.s.look(r.get("line_sweep_deg", 45.0), ms=450)
            self.s.mark("line_aim", k=k, pitch=pitch)
        st = self.s.state()
        self.s.mark("lined" if (st.get("home_den_build") or {}).get("lined", 0) > lined0 else "line_failed", build=st.get("home_den_build"), tier=st.get("home_den_fortify"), cargo=st.get("cargo"), kind=st.get("cargo_kind"), prompts=[p["label"] for p in st.get("gaze_prompts", [])] + [p["label"] for p in st.get("prompts", [])])
        self.s.idle(r.get("lined_hold_ms", 1500), saw="lined")
        for d in r.get("line_pans", []):
            self.s.look(d, ms=int(min(2600, max(900, abs(d) * 16))))
            self.s.idle(r.get("line_pan_hold_ms", 500), saw="lined_chamber")
        self.leave_den()
        self.s.zoom(1.0)

    def court(self):
        self.beat("court")
        r = self.route
        for wp in r.get("court_path", []):
            self.travel(wp[:2], stop=1.2, gait=self.gait_of(wp, "walk"), max_s=30)
        st = self.s.state()
        if st.get("discovered_kingdoms"):
            self.s.mark("court_known", kingdoms=st.get("discovered_kingdoms"))
            return
        x = self.named(st, r.get("court_names", ()), (), r.get("officer_m", 30.0)) or self.ruler(st)
        if not x:
            self.s.mark("no_officer")
            return
        self.greet(x["id"], near=r.get("ruler_m", 2.8))
        self.s.idle(r.get("court_hold_ms", 1500), saw="court")
        self.s.mark("courted", kingdoms=(self.s.state() or {}).get("discovered_kingdoms"))
        self.s.zoom(1.0)

    def compost(self):
        self.beat("compost")
        r = self.route
        c = r.get("compost") or {}
        if not c.get("p"):
            self.s.mark("no_compost")
            return
        self.travel(c["stand"], stop=0.35, gait="walk", max_s=30)
        self.s.crouch(False)
        self.s.zoom(c.get("arm", 0.8))
        self.s.sniff_view(c.get("sniff_ms", 1600), yaw=bearing(self.s.state()["pos"], c["p"]), pitch=c.get("pitch", -18.0), saw="sniff_compost")
        got = None
        for stand in [c["stand"]] + c.get("sides", []):
            if stand is not c["stand"]:
                self.a.go(stand, stop=0.3, gait="walk", max_s=8)
                self.a.turn_to(c["p"], ms=400)
                self.s.hold("V", c.get("side_sniff_ms", 1200), saw="nose_compost")
            for _ in range(c.get("tries", 3)):
                st = self.s.state()
                p = self.offered(tuple(c.get("words", ("take a portion",))), st)
                self.s.mark("compost_try", prompts=[q["label"] for q in st.get("gaze_prompts", [])] + [q["label"] for q in st.get("prompts", [])], d=round(dist(st["pos"], c["p"]), 2))
                if p:
                    self.s.key(SLOT_KEY.get(p.get("slot"), "E"), hold=120, after=c.get("dig_ms", 1500), saw="dig_compost")
                    if self.holding(None, "Food"):
                        got = p["label"]
                        break
                    continue
                self.a.turn_to(c["p"], ms=400)
                if dist(st["pos"], c["p"]) > c.get("reach_m", 1.3):
                    self.s.hold("W", 200, saw="nudge")
                self.s.idle(300, saw="compost_look")
            if got:
                break
        self.s.mark("compost_got" if got else "compost_blocked", what=got, cargo=(self.s.state() or {}).get("cargo"))
        if got and c.get("show_ms"):
            self.s.zoom(c.get("show_arm", 0.65))
            self.s.view(None, c.get("show_pitch", -12.0), ms=500)
            self.s.idle(c["show_ms"], saw="compost_mouthful")
        self.s.zoom(1.0)

    def dig(self):
        k = self.visit("dig")
        self.beat("dig" if k == 0 else f"dig_{k + 1}")
        r = self.route
        if not r.get("forage"):
            self.s.mark("no_forage")
            return
        spot = r["forage"][min(k, len(r["forage"]) - 1)]
        st = self.s.state()
        if self.holding(st, "Food") and not spot.get("more"):
            self.s.mark("forage_have")
            return
        for wp in spot.get("path", []):
            res = self.travel(wp[:2], stop=1.3, gait=self.gait_of(wp, "auto_fast"), max_s=45, pause_every=spot.get("pause_m", 20.0), scan="sniff")
            self.s.mark("forage_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
        for alt in self.live_food([spot] + spot.get("alts", [])):
            for wp in alt.get("path", []) if alt is not spot else []:
                self.travel(wp[:2], stop=1.3, gait=self.gait_of(wp, "auto_fast"), max_s=45, pause_every=alt.get("pause_m", 20.0), scan="sniff")
            if self.take_food(alt):
                break
            self.s.mark("forage_alt", food=alt["food"])
        st = self.s.state()
        self.s.mark("forage_got" if st.get("cargo") else "forage_failed", kind=st.get("cargo_kind"), prompts=[p["label"] for p in st.get("gaze_prompts", [])])
        self.s.zoom(spot.get("show_arm", 0.65))
        self.s.view(None, spot.get("show_pitch", -12.0), ms=500)
        self.s.idle(spot.get("hold_ms", 1200), saw="mouthful")
        self.s.zoom(1.0)

    def live_food(self, spots):
        st = self.s.state()
        foods = st.get("near_food", [])
        out = [c for c in spots if dist(st["pos"], c["food"]) > 40.0 or any(dist(f["p"], c["food"]) < 0.7 for f in foods)]
        self.s.mark("food_live", n=len(out), of=len(spots), first=out[0]["food"] if out else None)
        return out

    def take_food(self, spot):
        food = spot["food"]
        self.travel(spot.get("stand", food), stop=spot.get("stop", 0.5), gait="walk", max_s=45)
        self.s.crouch(False)
        self.s.zoom(spot.get("arm", 0.75))
        self.s.sniff_view(spot.get("sniff_ms", 1500), yaw=bearing(self.s.state()["pos"], food), pitch=spot.get("pitch", -18.0), saw="sniff_food")
        st = self.s.state()
        want = (st.get("cargo") or 0) + spot.get("portions", 1) if self.holding(st, "Food") or not st.get("cargo") else 1
        took = 0
        for _ in range(4 + 2 * spot.get("portions", 1)):
            st = self.s.state()
            if self.holding(st, "Food") and (st.get("cargo") or 0) >= want:
                return True
            p = self.prompt("take a portion", st)
            if p:
                self.s.key(SLOT_KEY.get(p.get("slot"), "E"), hold=120, after=spot.get("dig_ms", 1400), saw="dig_food")
                took += 1
                self.s.mark("portion", cargo=(self.s.state() or {}).get("cargo"), want=want)
                continue
            if took and self.holding(st, "Food"):
                return True
            self.a.turn_to(food, ms=300)
            if dist(st["pos"], food) > 1.2:
                self.s.hold("W", 160, saw="nudge")
            time.sleep(0.2)
        return self.holding(None, "Food")

    def haul(self):
        k = self.visit("haul")
        self.beat("haul" if k == 0 else f"haul_{k + 1}")
        r = self.route
        if not r.get("forage"):
            self.s.mark("no_forage")
            self.stash_food()
            return
        spot = r["forage"][min(k, len(r["forage"]) - 1)]
        for wp in spot.get("back", []):
            res = self.travel(wp[:2], stop=1.3, gait=self.gait_of(wp, "auto_fast"), max_s=45, pause_every=spot.get("pause_m", 20.0), scan="sniff")
            self.s.mark("haul_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
        self.stash_food()

    def stash_food(self):
        r = self.route
        seat = r["seat"]
        stand = r.get("seat_stand", seat)
        for _ in range(4):
            self.travel(stand, stop=0.5, gait="walk", max_s=45)
            if dist(self.s.state()["pos"], stand) < 1.2:
                break
        self.s.crouch(False)
        self.s.zoom(r.get("seat_arm", 0.85))
        self.a.turn_to(seat, ms=500)
        self.s.view(bearing(self.s.state()["pos"], seat) + r.get("seat_off", 0.0), r.get("seat_pitch", -14.0), ms=600)
        self.s.idle(r.get("seat_look_ms", 900), saw="stash_look")
        st0 = self.s.state()
        m0 = self.s.metrics()
        stashed = 0
        side = 1
        for k in range(10):
            st = self.s.state()
            if not st.get("cargo"):
                break
            use = next((q for q in st.get("gaze_prompts", []) if q.get("slot") == "use"), None)
            if use and "Stash" in use.get("cmd", ""):
                n0 = st.get("cargo") or 0
                h0 = self.s.metrics().get("hunger")
                self.s.key("E", hold=120, after=r.get("stash_ms", 1600), saw="stash_seat")
                h1 = self.s.metrics().get("hunger")
                self.s.mark("stash_press", what=use["label"], cmd=use.get("cmd"), cargo=n0, hunger0=h0, hunger=h1)
                if ((self.s.state() or {}).get("cargo") or 0) < n0:
                    stashed += 1
                continue
            self.s.mark("stash_aim", use=use and use["label"], cmd=use and use.get("cmd"))
            self.s.view(bearing(st["pos"], seat) + side * 6.0 * (k // 2), r.get("seat_pitch", -14.0) - 4.0 * (k % 2), ms=300)
            side = -side
            if dist(st["pos"], seat) > 3.0:
                self.travel(stand, stop=0.5, gait="walk", max_s=20)
                self.a.turn_to(seat, ms=300)
            elif dist(st["pos"], seat) > 2.2:
                self.a.turn_to(seat, ms=300)
                self.s.hold("W", 180, saw="nudge")
            time.sleep(0.2)
        m = self.s.metrics()
        st = self.s.state()
        self.s.mark("seat_stashed" if stashed else "seat_failed", n=stashed, cred0=m0.get("cred_by_kingdom"), cred=m.get("cred_by_kingdom"), hunger0=m0.get("hunger"), hunger=m.get("hunger"), cargo=st.get("cargo"), prompts=[p["label"] for p in st.get("gaze_prompts", [])], had=st0.get("cargo"))
        self.s.idle(r.get("seat_after_ms", 1200), saw="stashed")
        self.s.zoom(1.0)

    def find(self):
        self.beat("find")
        r = self.route
        self.surface()
        seat = r["seat"]
        for wp in r.get("find_path", []):
            self.travel(wp[:2], stop=0.8, gait=self.gait_of(wp, "walk"), max_s=20)
        self.travel(r.get("find_stand") or r.get("seat_stand", seat), stop=0.4, gait="walk", max_s=30)
        self.s.crouch(False)
        self.s.zoom(r.get("seat_arm", 0.85))
        self.a.turn_to(seat, ms=500)
        self.s.sniff_view(r.get("find_sniff_ms", 1600), yaw=bearing(self.s.state()["pos"], seat) + r.get("seat_off", 0.0), pitch=r.get("seat_pitch", -14.0), saw="sniff_stash")
        ms = r.get("find_menu_ms", 2400)
        self.s.cmd([{"op": "hold", "keys": "RMB", "ms": int(ms)}], saw="stash_menu", wait=False)
        t0 = time.time()
        seen = []
        while time.time() - t0 < ms / 1000.0 - 0.2:
            labels = [f["label"] for f in (self.s.state() or {}).get("focus_actions", [])]
            if labels:
                seen = labels
            time.sleep(0.15)
        time.sleep(max(0.0, ms / 1000.0 - (time.time() - t0)) + 0.1)
        self.s.mark("stash_found" if any("stash" in lb.lower() for lb in seen) else "stash_unseen", labels=seen)
        self.s.idle(r.get("find_after_ms", 600), saw="stash_seen")
        self.s.zoom(1.0)

    def ruler(self, st=None, within=None):
        st = st or self.s.state() or {}
        k = self.route.get("kingdom_idx")
        within = within or self.route.get("officer_m", 30.0)
        rs = [a for a in st.get("near_animals", []) if a.get("kingdom") == k and a.get("rank") in ("Ruler", "Warden") and not a.get("indoor") and a["dist"] < within]
        rs.sort(key=lambda a: (a["name"] not in self.route.get("court_names", ()), a["dist"]))
        return rs[0] if rs else None

    def join(self):
        self.beat("join")
        r = self.route
        for wp in r.get("join_path", []):
            self.travel(wp[:2], stop=1.2, gait=self.gait_of(wp, "walk"), max_s=30)
        got = None
        x = None
        for n in range(r.get("join_tries", 5)):
            x = self.ruler()
            if not x:
                self.travel(r.get("seat_stand", r["seat"]), stop=0.6, gait="walk", max_s=30)
                got = self.focus_pick(("join",), aim=r["seat"], saw="join")
            else:
                if x["dist"] > 3.4 or n:
                    self.greet(x["id"], near=r.get("ruler_m", 2.8))
                got = self.focus_pick(("join",), aid=x["id"], saw="join")
            if got:
                break
            st = self.s.state()
            self.s.mark("join_wait", n=n, kingdoms=st.get("discovered_kingdoms"), cred=st.get("cred_by_kingdom"))
            self.s.idle(int(r.get("join_wait_s", 8.0) * 1000), saw="join_wait")
        st = self.s.state()
        t_end = time.time() + 4.0
        while st.get("kingdom") is None and time.time() < t_end:
            time.sleep(0.2)
            st = self.s.state()
        y = self.s.animal(x["id"], st) if x else None
        if st.get("kingdom") is not None:
            self.gift_spot("join", y["p"] if y and y["dist"] < 25.0 else r["seat"], x["id"] if x else None)
        self.s.mark("joined" if st.get("kingdom") is not None else "join_failed", got=got, kingdom=st.get("kingdom"), rank=st.get("rank"))
        if y:
            self.watch(x["id"], r.get("join_hold_s", 2.5), pitch=r.get("greet_pitch", -10.0))
        else:
            self.s.idle(int(r.get("join_hold_s", 2.5) * 1000), saw="joined")
        st = self.s.state()
        kin = sorted([a for a in st.get("near_animals", []) if a.get("kingdom") == r.get("kingdom_idx") and not a.get("indoor") and a["dist"] < r.get("kin_m", 10.0) and (not x or a["id"] != x["id"])], key=lambda a: a["dist"])
        if kin and r.get("kin_look_s"):
            self.s.mark("kin", who=[(a["name"], a["kind"], round(a["dist"], 1), a.get("react")) for a in kin[:4]])
            self.watch(kin[0]["id"], r["kin_look_s"])
        if r.get("join_take_cat") and st.get("kingdom") is not None and not self.quest(st):
            self.cat_quest()

    def find_cat(self, st, within):
        cats = [a for a in st.get("near_animals", []) if is_cat(a) and not a.get("indoor") and a["dist"] < within and self.in_zone(a["p"])]
        cats.sort(key=lambda a: a["dist"])
        return cats[0] if cats else None

    def in_zone(self, p):
        z = self.route.get("cat_zone")
        if z:
            return z[0] <= p[0] <= z[2] and z[1] <= p[1] <= z[3]
        m, seat = self.route.get("cat_zone_m"), self.route.get("seat")
        return not (m and seat) or dist(p, seat) <= m

    def cat_lines(self, p):
        m = self.route.get("cat_fence_m", 9.0)
        return [b["line"] for b in self.world.barriers if any(seg_near(p, a, c)[0] <= m for a, c in zip(b["line"], b["line"][1:]))]

    def cat_out(self):
        t_end = time.time() + self.route.get("cat_out_wait_s", 0.0)
        waited = False
        while self.s.alive():
            st = self.s.state()
            cats = [a for a in st.get("near_animals", []) if is_cat(a) and not a.get("indoor")]
            if cats or time.time() >= t_end:
                if waited:
                    self.s.mark("cat_out", cats=[(a["name"], round(a["dist"], 1)) for a in cats])
                return bool(cats)
            if not waited:
                self.s.mark("cat_wait_out")
                waited = True
            self.s.sniff_view(1400, yaw=None, pitch=-6.0, saw="sniff_air")
            self.s.idle(800, saw="cat_wait_out")
        return False

    def cat_quest(self):
        r = self.route
        self.cat_out()
        for _ in range(r.get("cat_quest_tries", 2)):
            st = self.s.state()
            x = self.ruler(st)
            if not x:
                self.s.mark("cat_no_officer")
                return None
            if x["dist"] > 3.6:
                self.greet(x["id"], near=r.get("ruler_m", 2.8))
            got = self.focus_pick(tuple(r.get("cat_take", ("clear threat", "drive off"))), aid=x["id"], saw="cat_quest")
            q = self.wait_quest()
            self.s.mark("cat_quest", got=got, quest=q)
            if q and q.get("target_agent") is not None:
                return q
            if not got:
                self.s.key("G", hold=120, after=1400, saw="greet")
        return None

    def busy(self, st, p):
        r = self.route
        ppl = [q for q in st.get("near_people", []) if dist(q["p"], p) < r.get("cat_people_m", 8.0) or q["dist"] < r.get("cat_people_m", 8.0)]
        dogs = [a for a in st.get("near_animals", []) if a.get("role") == "dog" and not a.get("indoor") and dist(a["p"], p) < r.get("cat_dog_m", 12.0)]
        return ppl, dogs

    def wait_clear(self, cid):
        r = self.route
        t_end = time.time() + r.get("cat_wait_s", 30.0)
        waited = False
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            c = self.s.animal(cid, st)
            if not c:
                return
            ppl, dogs = self.busy(st, c["p"])
            if not ppl and not dogs:
                break
            if not waited:
                self.s.mark("cat_wait", people=[(q["name"], round(q["dist"], 1)) for q in ppl], dogs=[(a["name"], round(a["dist"], 1)) for a in dogs])
                waited = True
                self.s.crouch(True)
            watch = (ppl[0] if ppl else dogs[0])["p"]
            self.a.turn_to(watch, ms=500)
            self.s.idle(500, saw="cat_wait")
        if waited:
            self.s.mark("cat_clear")

    def cat(self):
        self.beat("cat")
        r = self.route
        self.home_den()
        self.surface()
        q = self.quest()
        if not q or q.get("target_agent") is None:
            q = self.cat_quest()
        cid = q.get("target_agent") if q else None
        me = self.s.state()["pos"]
        if r.get("cat_return_path") and me[1] > r.get("cat_north_y", 99.0):
            for wp in r["cat_return_path"]:
                self.travel(wp[:2], stop=0.8, gait=self.gait_of(wp, "walk"), max_s=20)
        c = self.s.animal(cid) if cid is not None else self.find_cat(self.s.state(), r.get("cat_m", 45.0))
        if not c:
            self.s.mark("no_cat", quest=q)
            return
        cid = c["id"]
        self.s.mark("cat_spot", who=c["name"], d=round(c["dist"], 1), p=[round(v, 1) for v in c["p"]], react=c.get("react"))
        up = self.world.tree_at(c["p"], 0.7)
        tree = r.get("cat_tree") or (list(up[:2]) if up else None)
        for wp in r.get("cat_path", []):
            self.travel(wp[:2], stop=1.0, gait=self.gait_of(wp, "sneak"), max_s=30, pause_every=r.get("cat_pause_m", 5.0), scan=True)
        self.wait_clear(cid)
        c = self.s.animal(cid) or c
        for _ in range(r.get("cat_far_tries", 0)):
            st = self.s.state()
            x = self.s.animal(cid, st)
            if not x or x["dist"] <= r.get("cat_prowl_m", 8.0) + r.get("cat_far_m", 6.0):
                break
            self.travel(self.short_of(st, cid, r.get("cat_prowl_m", 8.0) + 1.0), stop=1.0, gait="walk", max_s=30)
        c = self.s.animal(cid) or c
        if r.get("cat_prowl_m") and c["dist"] > r["cat_prowl_m"] + 1.5:
            self.a.go(lambda st: self.short_of(st, cid, r["cat_prowl_m"]), stop=0.6, gait="walk", max_s=r.get("cat_stalk_s", 25.0), watch=self.hazard_watch)
            self.s.crouch(True)
            self.s.mark("cat_prowl", d=round((self.s.animal(cid) or c)["dist"], 1))
            self.watch(cid, r.get("cat_prowl_s", 3.0), pitch=r.get("cat_prowl_pitch", -4.0), arm=r.get("cat_prowl_arm", 1.0))
        c = self.s.animal(cid) or c
        stand = self.cat_stand(c)
        if stand and r.get("cat_track"):
            self.s.mark("cat_stand", at=[round(v, 2) for v in stand], d_cat=round(dist(stand, c["p"]), 2))
            self.a.go(lambda st: self.cat_goal(st, cid), stop=0.4, gait=r.get("cat_gait", "auto_brisk"), max_s=r.get("cat_stalk_s", 25.0), watch=self.hazard_watch)
        elif stand:
            self.s.mark("cat_stand", at=[round(v, 2) for v in stand], d_cat=round(dist(stand, c["p"]), 2))
            self.a.go(stand, stop=0.35, gait="sneak", max_s=r.get("cat_stalk_s", 25.0), watch=self.hazard_watch)
        elif tree and dist(c["p"], tree) < 0.7:
            self.travel(r.get("cat_tree_stand") or self.scout.stand_by(tree, self.s.state()["pos"], r.get("cat_tree_stand_m", 2.4)), stop=0.35, gait="sneak", max_s=30)
        elif c["dist"] > r.get("cat_push_m", 3.2) + 0.5:
            self.a.go(lambda st: self.short_of(st, cid, r.get("cat_push_m", 3.2)), stop=0.4, gait="sneak", max_s=r.get("cat_stalk_s", 25.0), watch=self.hazard_watch)
        self.s.crouch(False)
        c = self.s.animal(cid) or c
        treed = self.world.tree_at(c["p"], r.get("treed_m", 0.0))
        self.s.zoom(r.get("cat_tree_arm", 1.0) if treed else r.get("cat_arm", 0.8))
        self.a.turn_to(c["p"], ms=400)
        self.s.mark("cat_faced", d=round(c["dist"], 1), treed=bool(treed), p=[round(v, 1) for v in c["p"]], react=c.get("react"))
        self.watch(cid, r.get("cat_watch_s", 1.5), pitch=r.get("cat_tree_pitch", 6.0) if treed else r.get("cat_pitch", 0.0))
        presses = 0
        last = 0.0
        fled_at = None
        waited_down = False
        t_end = time.time() + r.get("cat_face_s", 25.0)
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            x = self.s.animal(cid, st)
            q_open = bool(self.quest(st))
            if not x:
                break
            if not q_open or (x.get("react") and x["react"][0] in ("flee", "hide")) or (presses and x.get("speed", 0) > 2.5):
                fled_at = fled_at or time.time()
                if time.time() - fled_at > r.get("cat_follow_s", 4.0) or x["dist"] > r.get("cat_chase_m", 14.0):
                    break
                self.aim(cid, r.get("cat_after_pitch", -6.0), ms=250)
                self.s.idle(200, saw="cat_flees")
                continue
            if x["dist"] > r.get("cat_bluff_max_m", 99.0) or (not (tree and dist(x["p"], tree) < 0.7) and x["dist"] > r.get("cat_push_m", 3.2) + 0.6):
                q3 = self.cat_stand(x)
                if r.get("cat_track") and x["dist"] > 4.0:
                    self.a.go(lambda st: self.cat_goal(st, cid), stop=0.4, gait=r.get("cat_gait", "auto_brisk"), max_s=6.0, watch=self.hazard_watch)
                elif q3:
                    self.a.go(q3, stop=0.3, gait="walk", max_s=3.0)
                else:
                    self.a.go(lambda q2: self.short_of(q2, cid, r.get("cat_push_m", 3.2)), stop=0.4, gait="walk", max_s=3.0)
                self.a.turn_to((self.s.animal(cid) or x)["p"], ms=300)
                continue
            treed = self.world.tree_at(x["p"], r.get("treed_m", 0.0))
            self.aim(cid, r.get("cat_tree_pitch", 6.0) if treed else r.get("cat_pitch", 0.0), ms=200)
            if treed and presses and presses % 2 == 0 and presses < r.get("cat_presses", 4) and not waited_down and time.time() - last > r.get("cat_press_gap_s", 2.8):
                waited_down = True
                self.cat_down(cid, treed)
                continue
            if presses < r.get("cat_presses", 4) and time.time() - last > r.get("cat_press_gap_s", 2.8):
                self.s.key("R", hold=100, after=300, saw="puff_up")
                presses += 1
                last = time.time()
                self.s.mark("threaten", n=presses, d=round(x["dist"], 1), react=x.get("react"), speed=x.get("speed"))
                continue
            self.s.idle(200, saw="hold_ground")
        st = self.s.state()
        x = self.s.animal(cid, st)
        self.s.mark("cat_pushed" if not self.quest(st) else "cat_open", presses=presses, quest=self.quest(st), cat=x and [round(v, 1) for v in x["p"]], metrics=self.s.metrics().get("quests_completed"))
        g = self.s.animal((q or {}).get("giver_id", -1), st)
        if not self.quest(st):
            self.gift_spot("cat", g["p"] if g and g["dist"] < 25.0 else r["seat"], (q or {}).get("giver_id"))
        self.s.idle(r.get("cat_after_ms", 1500), saw="paid")
        self.s.zoom(1.0)

    def cat_down(self, cid, tree):
        r = self.route
        st = self.s.state()
        self.s.mark("cat_treed", tree=[round(v, 1) for v in tree[:2]])
        self.a.back_off(tree[:2], metres=r.get("cat_down_back_m", 2.5), gait="walk", max_s=3.0)
        self.s.crouch(True)
        t_end = time.time() + r.get("cat_down_s", 20.0)
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            x = self.s.animal(cid, st)
            if not x or not self.quest(st):
                break
            if dist(x["p"], tree[:2]) > r.get("cat_down_m", 1.4):
                break
            self.aim(cid, r.get("cat_tree_pitch", 6.0), ms=300)
            self.s.idle(400, saw="cat_wait_down")
        x = self.s.animal(cid)
        self.s.crouch(False)
        self.s.mark("cat_down", p=x and [round(v, 1) for v in x["p"]], d=x and round(x["dist"], 1))

    def cat_goal(self, st, cid):
        x = self.s.animal(cid, st)
        if not x:
            return None
        if x["dist"] <= self.route.get("cat_bluff_max_m", 2.9) - 0.2:
            return st["pos"]
        return self.cat_stand(x) or self.short_of(st, cid, self.route.get("cat_push_m", 2.4))

    def cat_stand(self, c):
        r = self.route
        best = None
        for line in r.get("cat_fences") or self.cat_lines(c["p"]):
            for a, b in zip(line, line[1:]):
                dx, dy = b[0] - a[0], b[1] - a[1]
                n = dx * dx + dy * dy
                t = 0.0 if n == 0 else max(0.0, min(1.0, ((c["p"][0] - a[0]) * dx + (c["p"][1] - a[1]) * dy) / n))
                q = [a[0] + dx * t, a[1] + dy * t]
                d = dist(q, c["p"])
                if best is None or d < best[0]:
                    best = (d, q)
        if not best or best[0] > r.get("cat_fence_m", 9.0) or best[0] < 0.3:
            return None
        q = best[1]
        m = r.get("cat_push_m", 2.4)
        u = [(c["p"][0] - q[0]) / best[0], (c["p"][1] - q[1]) / best[0]]
        for turn in (0.0, 25.0, -25.0, 50.0, -50.0):
            a = math.radians(turn)
            v = [u[0] * math.cos(a) - u[1] * math.sin(a), u[0] * math.sin(a) + u[1] * math.cos(a)]
            stand = [c["p"][0] + v[0] * m, c["p"][1] + v[1] * m]
            if not self.world.inside(stand) and not self.world.blocked(stand, 0.3) and self.world.clear(c["p"], stand):
                return stand
        return None

    def bolt(self, beat=True):
        if beat:
            self.beat("bolt")
        r = self.route
        self.home_den()
        st = self.s.state()
        if not self.holding(st, "Brace"):
            self.s.mark("bolt_skip", cargo=st.get("cargo"), kind=st.get("cargo_kind"))
            return
        self.go_home()
        self.s.zoom(r.get("inside_arm", 0.9))
        if not self.enter_den():
            return
        face = r["bolt_face"]
        self.a.turn_to(face, ms=700)
        self.s.view(None, r.get("bolt_pitch", -20.0), ms=400)
        holes0 = len((st.get("home_den_build") or {}).get("holes") or [])
        for k in range(8):
            st = self.s.state()
            if len((st.get("home_den_build") or {}).get("holes") or []) > holes0:
                break
            use = next((q for q in st.get("gaze_prompts", []) if q.get("slot") == "use"), None)
            if use and "tunnel" in use["label"].lower():
                self.s.key("E", hold=120, after=300, saw="tunnel")
                self.s.mark("tunnel_press", what=use["label"])
                self.wait_work(18.0)
                continue
            if not use and self.press_for(("dig a tunnel",), st, after=300, saw="tunnel"):
                self.s.mark("tunnel_press")
                self.wait_work(18.0)
                continue
            self.a.turn_to(face, ms=300)
            self.s.view(None, r.get("bolt_pitch", -20.0) + (8.0 if k % 2 else -8.0), ms=300)
            self.s.mark("no_tunnel_prompt", prompts=[p["label"] for p in st.get("gaze_prompts", [])] + [p["label"] for p in st.get("prompts", [])])
        st = self.s.state()
        holes = (st.get("home_den_build") or {}).get("holes") or []
        self.s.mark("tunnelled" if len(holes) > holes0 else "tunnel_failed", build=st.get("home_den_build"))
        if len(holes) <= holes0:
            self.leave_den()
            return
        self.bolt_hole = holes[-1]
        self.s.idle(r.get("tunnel_look_ms", 1200), saw="tunnel_look")
        if r.get("bolt_exit") == "main":
            self.leave_den()
            self.s.zoom(1.0)
        else:
            self.out_bolt()

    def out_bolt(self):
        r = self.route
        h = self.bolt_hole
        self.s.zoom(r.get("tunnel_arm", 0.8))
        t_end = time.time() + r.get("tunnel_walk_s", 25.0)
        while time.time() < t_end and self.s.alive():
            self.a.turn_to(h, ms=150, frac=0.7)
            self.s.hold("W", 350, saw="through")
            st = self.s.state()
            if not st.get("in_burrow") and dist(st["pos"], h) < 1.2:
                break
        st = self.s.state()
        self.s.mark("out_bolt", hole=h, in_burrow=st.get("in_burrow"), d=round(dist(st["pos"], h), 2))
        if r.get("end_face"):
            self.both_ends(h)
            return
        self.s.hold("W", r.get("clear_hole_ms", 900), saw="clear_hole")
        st = self.s.state()
        self.s.zoom(r.get("look_back_arm", 0.9))
        self.s.view(bearing(st["pos"], h), r.get("look_back_pitch", -16.0), ms=900)
        self.s.idle(r.get("look_back_ms", 2000), saw="look_back")
        self.s.zoom(1.0)

    def through(self):
        self.beat("through")
        r = self.route
        if not getattr(self, "bolt_hole", None):
            st = self.s.state()
            holes = (st.get("home_den_build") or {}).get("holes") or []
            if not holes:
                self.s.mark("no_bolt_hole")
                return
            self.bolt_hole = holes[-1]
        self.home_den()
        if dist(self.s.state()["pos"], self.den["p"]) > 6.0:
            for wp in r.get("round_path", []):
                self.travel(wp[:2], stop=1.0, gait=self.gait_of(wp, "walk"), max_s=30, pause_every=r.get("round_pause_m", 0.0), scan="sniff")
            self.go_home()
        self.s.zoom(r.get("mouth_arm", 0.9))
        fx, fy = self.den_face
        p = self.den["p"]
        self.s.view(bearing([p[0] + fx * 2.5, p[1] + fy * 2.5], p), r.get("mouth_pitch", -12.0), ms=600)
        self.s.idle(r.get("mouth_hold_ms", 800), saw="main_mouth")
        if not self.enter_den():
            return
        self.s.mark("in_main")
        self.s.idle(r.get("chamber_ms", 900), saw="chamber")
        self.out_bolt()
        st = self.s.state()
        self.s.mark("act_end", in_burrow=st.get("in_burrow"), build=st.get("home_den_build"), metrics=self.s.metrics(), hp=st.get("health"))
        self.s.idle(r.get("end_ms", 2500), saw="end")

    def wake(self):
        r = self.route
        self.home_den()
        st = self.s.state()
        if r.get("open_yaw") is not None:
            self.s.zoom(r.get("open_arm", 1.0))
            self.s.view(r["open_yaw"], r.get("open_pitch"), ms=300)
        self.beat("wake")
        self.s.mark("start", in_burrow=st.get("in_burrow"), home=st.get("home_den"), stash=st.get("home_den_stash"), build=st.get("home_den_build"), metrics=self.s.metrics())
        self.s.idle(int(r.get("arrival_s", 2.5) * 1000), saw="title")
        if st.get("in_burrow") and self.den:
            self.leave_den()
        for wp in r.get("wake_path", []):
            self.travel(wp[:2], stop=0.8, gait=self.gait_of(wp, "walk"), max_s=15)
        if r.get("wake_look"):
            self.s.sniff_view(r.get("wake_sniff_ms", 1600), yaw=bearing(self.s.state()["pos"], r["wake_look"]), pitch=r.get("wake_pitch", -6.0), saw="nose_up")
        self.s.zoom(1.0)

    def drops_of(self, items, st=None, within=14.0, near=None, mine=None):
        st = st or self.s.state() or {}
        me = st.get("id")
        out = []
        for d in st.get("drops", []):
            if not any(w in d.get("item", "") for w in items):
                continue
            if mine is not None and (d.get("by") == me) != mine:
                continue
            ref = near or st["pos"]
            if dist(d["p"], ref) > within:
                continue
            out.append(d)
        out.sort(key=lambda d: dist(d["p"], near or st["pos"]))
        return out

    def others_near(self, d, st, m=2.5):
        return [o["p"] for o in st.get("drops", []) if o is not d and o.get("item") != "" and dist(o["p"], d["p"]) < m and dist(o["p"], d["p"]) > 0.05]

    def wait_drop(self, items, secs, within=14.0):
        t_end = time.time() + secs
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            ds = self.drops_of(items, st, within, mine=False)
            if ds:
                return ds[0]
            g = (st.get("gifts") or [None])[0]
            if g and g.get("p"):
                self.s.view(bearing(st["pos"], g["p"]), self.route.get("gift_wait_pitch", self.route.get("gift_pitch", -14.0)), ms=300)
            self.s.idle(300, saw="gift_wait")
        return None

    def take(self):
        k = self.visit("take")
        self.beat("take" if k == 0 else f"take_{k + 1}")
        r = self.route
        g = r["takes"][min(k, len(r["takes"]) - 1)]
        st = self.s.state()
        if self.holding(st, g.get("kind")):
            self.s.mark("take_have", kind=st.get("cargo_kind"), material=st.get("cargo_material"))
        else:
            if st.get("cargo") and g.get("kind"):
                self.s.hold("Q", r.get("set_down_ms", 700), saw="set_down")
                self.s.mark("set_down", had=st.get("cargo_kind"), cargo=(self.s.state() or {}).get("cargo"))
            if r.get("gift_wait_arm"):
                self.s.zoom(r["gift_wait_arm"])
            d = self.wait_drop(g["items"], g.get("wait_s", 12.0), g.get("within", 14.0))
            st = self.s.state()
            self.s.mark("gift_seen" if d else "gift_missing", drop=d, gifts=st.get("gifts"))
            if d:
                self.s.zoom(r.get("pick_arm", 0.75))
                if dist(st["pos"], d["p"]) > 0.6:
                    self.s.view(bearing(st["pos"], d["p"]), r.get("gift_pitch", -22.0), ms=r.get("gift_turn_ms", 700))
                else:
                    self.s.view(None, r.get("gift_pitch", -22.0), ms=500)
                self.s.idle(r.get("gift_look_ms", 1200), saw="see_gift")
            self.pick_avoid = self.others_near(d, st) if d else []
            ok = self.pick_up(tuple(g["words"]), d["p"] if d else None, secs=g.get("pick_s", 25.0))
            self.pick_avoid = []
            st = self.s.state()
            self.s.mark("gift_got" if ok else "gift_failed", cargo=st.get("cargo"), kind=st.get("cargo_kind"), material=st.get("cargo_material"))
            if ok:
                self.s.zoom(r.get("show_arm", 0.6))
                self.s.view(None, r.get("show_pitch", -14.0), ms=500)
                self.s.idle(r.get("show_ms", 1600), saw="show_bundle")
        if g.get("sniff"):
            self.s.zoom(g.get("sniff_arm", 0.8))
            self.s.sniff_view(g.get("sniff_ms", 1600), yaw=bearing(self.s.state()["pos"], g["sniff"]), pitch=g.get("sniff_pitch", -16.0), saw="sniff_stash")
            st = self.s.state()
            self.s.mark("stash_found", prompts=[p["label"] for p in st.get("gaze_prompts", [])] + [p["label"] for p in st.get("prompts", [])])
            self.s.idle(g.get("sniff_hold_ms", 600), saw="stash_look")
        self.s.zoom(1.0)
        if g.get("quest") and not self.quest():
            self.cat_quest()

    def stow(self):
        k = self.visit("stow")
        self.beat("stow" if k == 0 else f"stow_{k + 1}")
        r = self.route
        self.home_den()
        st = self.s.state()
        if not self.holding(st):
            self.s.mark("stow_skip", cargo=st.get("cargo"), kind=st.get("cargo_kind"))
            return
        spots = r["pile"]
        spot = spots[min(k, len(spots) - 1)]
        if st.get("in_burrow"):
            self.leave_den()
        self.go_home()
        self.skirt(spot)
        self.travel(spot, stop=0.3, gait="walk", max_s=30)
        self.s.crouch(False)
        look = r.get("pile_look") or self.den["p"]
        self.a.turn_to(look, ms=r.get("pile_turn_ms", 900))
        for _ in range(3):
            if not self.s.state().get("cargo"):
                break
            self.s.hold("Q", r.get("set_down_ms", 700), saw="set_down")
            self.s.idle(500, saw="set_down")
        st = self.s.state()
        mine = self.drops_of(r.get("pile_items", ("leaf_litter", "hay", "brushwood")), st, 4.0, near=spot)
        self.s.mark("stowed" if not st.get("cargo") else "stow_failed", cargo=st.get("cargo"), pile=[(d["item"], [round(v, 2) for v in d["p"]]) for d in mine])
        self.s.hold("S", r.get("pile_back_ms", 700), saw="step_back")
        self.s.zoom(r.get("pile_arm", 0.8))
        st = self.s.state()
        mine = self.drops_of(r.get("pile_items", ("leaf_litter", "hay", "brushwood")), st, 4.0, near=spot)
        if mine:
            c = [sum(d["p"][0] for d in mine) / len(mine), sum(d["p"][1] for d in mine) / len(mine)]
            self.s.view(bearing(st["pos"], c), r.get("pile_pitch", -24.0), ms=600)
        self.s.idle(r.get("pile_hold_ms", 1800), saw="pile")
        self.s.zoom(1.0)

    def furnish(self):
        k = self.visit("furnish")
        r = self.route
        f = r["furnish"][min(k, len(r["furnish"]) - 1)]
        self.beat(f["beat"])
        self.home_den()
        st = self.s.state()
        if st.get("in_burrow"):
            self.leave_den()
            st = self.s.state()
        if not self.holding(st, f["kind"]):
            ds = self.drops_of(f["items"], st, 12.0, near=r["pile"][0])
            self.s.mark("pile_pick", drop=ds[0] if ds else None)
            self.s.zoom(r.get("pick_arm", 0.75))
            self.pick_avoid = self.others_near(ds[0], st) if ds else []
            ok = self.pick_up(tuple(f["words"]), ds[0]["p"] if ds else r["pile"][0], secs=f.get("pick_s", 25.0))
            self.pick_avoid = []
            st = self.s.state()
            self.s.mark("pile_got" if ok else "pile_failed", cargo=st.get("cargo"), kind=st.get("cargo_kind"), material=st.get("cargo_material"))
            if ok:
                self.s.idle(r.get("pile_got_ms", 700), saw="bundle_up")
        if f["do"] == "line":
            self.line(beat=False)
        else:
            self.bolt(beat=False)

    def both_ends(self, h):
        r = self.route
        st = self.s.state()
        main = self.den["p"]
        away = bearing(main, h)
        stand = [h[0] + math.sin(math.radians(away)) * r.get("end_back_m", 2.4), h[1] + math.cos(math.radians(away)) * r.get("end_back_m", 2.4)]
        stand = r.get("end_stand") or stand
        self.s.zoom(r.get("end_walk_arm", 0.9))
        self.travel(stand, stop=0.4, gait="walk", max_s=12)
        self.s.mark("end_stand", d_hole=round(dist(self.s.state()["pos"], h), 2))
        face = r.get("end_face") if isinstance(r.get("end_face"), list) else main
        self.a.turn_to(face, ms=r.get("end_turn_ms", 2200))
        if r.get("end_step_ms"):
            self.s.hold("W", r["end_step_ms"], saw="face_home")
        self.s.zoom(r.get("end_arm", 1.4))
        self.s.view(None, r.get("end_pitch", -22.0), ms=1200)
        self.s.idle(r.get("end_hold_ms", 3500), saw="both_openings")
        st = self.s.state()
        self.s.mark("act_end", in_burrow=st.get("in_burrow"), build=st.get("home_den_build"), metrics=self.s.metrics(), hp=st.get("health"))
