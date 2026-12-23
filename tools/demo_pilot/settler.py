import math
import time

from .session import LOOK_SCALE, bearing, dist, is_cat, is_dog, is_wild, norm_deg
from .sites import fetch_site, garden_end, gardens as garden_site

BIRDS = ("feral_pigeon", "house_sparrow", "carrion_crow", "american_crow", "mourning_dove")
SHOO = ("shoo", "recoil", "warn")
SLOT_KEY = {"use": "E", "carry": "Q", "knock": "F"}


class Settler:
    def visit(self, key):
        self.visits = getattr(self, "visits", {})
        self.visits[key] = self.visits.get(key, 0) + 1
        return self.visits[key] - 1

    def pick(self, key, k, default):
        pv = self.route.get("per_visit", {}).get(key)
        if pv:
            return pv[min(k, len(pv) - 1)]
        return self.route.get(key, default)

    def prompt(self, word, st=None, gaze=True):
        st = st or self.s.state() or {}
        words = (word,) if isinstance(word, str) else word
        for p in st.get("gaze_prompts" if gaze else "prompts", []):
            if any(p["label"].lower().startswith(w.lower()) for w in words):
                return p
        return None

    def offered(self, word, st=None):
        st = st or self.s.state() or {}
        return self.prompt(word, st) or self.prompt(word, st, gaze=False)

    def press_for(self, word, st=None, after=1200, saw=None):
        p = self.offered(word, st)
        if not p:
            return False
        self.s.key(SLOT_KEY.get(p.get("slot"), "E"), hold=120, after=after, saw=saw or (word if isinstance(word, str) else word[0]).split()[0])
        return True

    def hazard_watch(self, st):
        me = self.s.me
        for a in st.get("near_animals", []):
            if is_dog(a) and not a.get("indoor") and a["dist"] < self.route.get("dog_stand_m", 12.0) and a.get("react") and a["react"][1] == me and a["react"][0] in ("chase", "strike", "stalk", "warn", "bark") and (a["react"][0] != "bark" or a["dist"] < self.route.get("dog_bark_m", 99.0)):
                return ("dog", a["id"])
            self.dogs_seen = getattr(self, "dogs_seen", set())
            if is_dog(a) and not a.get("indoor") and a["dist"] < self.route.get("dog_wary_m", 0.0) and a["id"] not in self.dogs_seen:
                self.dogs_seen.add(a["id"])
                return ("dog", a["id"])
            if is_cat(a) and not a.get("indoor") and a["dist"] < self.route.get("cat_stand_m", 0.0) and a.get("react") and a["react"][1] == me and a["react"][0] in ("chase", "strike", "stalk", "warn"):
                self.cats_last = getattr(self, "cats_last", {})
                last = self.cats_last.get(a["id"])
                if last is None or (a["react"][0] in ("chase", "strike") and time.time() - last > 10.0):
                    self.cats_last[a["id"]] = time.time()
                    return ("dog", a["id"])
        self.given = getattr(self, "given", {})
        near = self.route.get("give_way_m", 6.0)
        for p in sorted(st.get("near_people", []), key=lambda q: q["dist"]):
            mine = p.get("react") and p["react"][1] == me and p["react"][0] in SHOO
            last = self.given.get(p["id"])
            fresh = last is None or p["dist"] < last - 2.0
            if p["dist"] < near and (mine or p.get("speed", 0) > 0.3 or p["dist"] < self.route.get("too_close_m", 3.5)) and fresh:
                return ("person", p["id"])
            if p["dist"] < self.route.get("still_m", 0.0) and last is None:
                return ("person", p["id"])
        return None

    def gait_of(self, wp, default):
        return wp[2] if len(wp) > 2 else default

    def wildlife_watch(self, st):
        cfg = self.route.get("wildlife_stop")
        if not cfg:
            return None
        seen = getattr(self, "wild_paused", set())
        limit = cfg.get("max", 2)
        if len(seen) >= limit:
            return None
        cands = [a for a in self.community(st, cfg.get("within", 16.0))
                 if a["kind"] not in BIRDS and a["id"] not in seen and a.get("speed", 0) <= cfg.get("max_speed", 2.0) and self.world.clear(st["pos"], a["p"])]
        if cands:
            return ("wild", cands[0]["id"])
        return None

    def pause_for_wild(self, aid):
        self.wild_paused = getattr(self, "wild_paused", set())
        self.wild_paused.add(aid)
        cfg = self.route.get("wildlife_stop", {})
        st = self.s.state()
        x = self.s.animal(aid, st)
        if not x:
            return
        stop_m = cfg.get("stop_m", 3.2)
        if x["dist"] > stop_m + 0.6 and self.world.clear(st["pos"], x["p"]):
            self.a.go(lambda q: self.short_of(q, aid, stop_m), stop=0.5, gait="sneak", max_s=cfg.get("approach_s", 10.0), watch=self.hazard_watch)
        st = self.s.state()
        x = self.s.animal(aid, st)
        if not x:
            return
        self.s.crouch(True)
        self.s.zoom(cfg.get("arm", 0.9))
        self.a.turn_to(x["p"], ms=500)
        self.s.mark("calm_wild", who=x["name"], kind=x["kind"], d=round(x["dist"], 1), p=[round(v, 1) for v in x["p"]], spd=round(x.get("speed", 0), 2), clear=self.world.clear(st["pos"], x["p"]), react=x.get("react"))
        self.frame_on(aid, cfg.get("watch_s", 4.5), pitch=cfg.get("pitch", -10.0))
        self.s.zoom(1.0)

    def travel(self, goal, stop=1.0, gait="walk", max_s=40.0, pause_every=0.0, scan=False, tries=4, wild=False):
        r = None
        goal = list(goal[:2])
        here = (self.s.state() or {}).get("pos")
        if here:
            max_s = max(max_s, dist(here, goal) / self.route.get("travel_mps", 0.75))
        t_end = time.time() + max_s
        for _ in range(tries):
            if (self.s.state() or {}).get("in_burrow") and hasattr(self, "surface"):
                self.surface()
            def w(st):
                return self.hazard_watch(st) or (self.wildlife_watch(st) if wild else None)
            r = self.a.go(goal, stop=stop, gait=gait, max_s=max(4.0, t_end - time.time()), watch=w, pause_every=pause_every, scan=scan)
            if isinstance(r, tuple) and r[0] == "wild":
                self.pause_for_wild(r[1])
                continue
            if isinstance(r, tuple) and r[0] == "dog":
                self.stand_ground(r[1])
                continue
            if isinstance(r, tuple) and r[0] == "person":
                seen = r[1] in self.given
                self.give_way(r[1], goal)
                if seen:
                    self.outwait(r[1])
                continue
            break
        return r

    def outwait(self, pid):
        q = self.s.person(pid)
        if not q:
            return
        anchor = q["p"]
        self.s.mark("outwait", who=q["name"], d=round(q["dist"], 1), react=q.get("react"))
        self.s.crouch(True)
        t_end = time.time() + self.route.get("outwait_s", 30.0)
        while time.time() < t_end and self.s.alive():
            hz = self.hazard_watch(self.s.state() or {}) if self.route.get("dog_shy") else None
            if hz and hz[0] == "dog":
                self.stand_ground(hz[1])
                break
            q = self.s.person(pid)
            if not q or dist(q["p"], anchor) > 4.0 or q["dist"] > self.route.get("outwait_m", 16.0):
                break
            self.a.turn_to(q["p"], ms=400)
            self.s.idle(500, saw="outwait")
        q = self.s.person(pid)
        self.given[pid] = q["dist"] if q else 99.0
        self.s.mark("outwaited", who=q and q["name"], d=q and round(q["dist"], 1), moved=q and round(dist(q["p"], anchor), 1))

    def refuge_from(self, me, threat, vel=None):
        spots = self.route.get("refuges") or self.scout.hides(me)
        ahead = [threat] if not vel else [[threat[0] + vel[0] * t, threat[1] + vel[1] * t] for t in (0.0, 1.0, 2.0, 3.0, 4.0, 5.0)]
        best = None
        for q in spots:
            clear = min(dist(q, a) for a in ahead)
            gain = clear - min(dist(me, a) for a in ahead)
            if gain < 3.0 or dist(me, q) < 2.0 or (vel and clear < self.route.get("refuge_clear_m", 4.0)):
                continue
            score = dist(me, q)
            if best is None or score < best[0]:
                best = (score, q)
        return best[1] if best else None

    def seg_gap(self, p, a, b):
        dx, dy = b[0] - a[0], b[1] - a[1]
        n = dx * dx + dy * dy
        t = 0.0 if n == 0 else max(0.0, min(1.0, ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / n))
        return dist(p, [a[0] + dx * t, a[1] + dy * t])

    def heading_of(self, seen, pid, p):
        now = time.time()
        h = seen.setdefault(pid, [])
        h.append((now, p))
        old = [x for x in h if now - x[0] >= 0.6]
        if not old:
            return None
        t0, p0 = old[-1]
        return [(p[0] - p0[0]) / (now - t0), (p[1] - p0[1]) / (now - t0)]

    def give_way(self, pid, goal=None):
        st = self.s.state()
        p = self.s.person(pid, st)
        if not p:
            return
        self.given[pid] = p["dist"]
        self.s.mark("give_way", who=p["name"], d=round(p["dist"], 1), speed=p.get("speed"), react=p.get("react"), at=[round(v, 1) for v in p["p"]])
        track = {}
        self.heading_of(track, pid, p["p"])
        self.s.crouch(True)
        self.a.turn_to(p["p"], ms=500)
        t0 = time.time()
        t_end = t0 + self.route.get("give_way_s", 16.0)
        retreats = 0
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            dog = next((a for a in st.get("near_animals", []) if is_dog(a) and not a.get("indoor") and a["dist"] < self.route.get("dog_stand_m", 12.0) and a.get("react") and a["react"][1] == self.s.me and a["react"][0] in ("chase", "strike", "stalk", "bark") and (a["react"][0] != "bark" or a["dist"] < self.route.get("dog_bark_m", 99.0))), None)
            if dog:
                self.stand_ground(dog["id"])
                continue
            q = self.s.person(pid, st)
            clear_m = self.route.get("give_way_clear_m", 9.0)
            if not q or q["dist"] > clear_m:
                group = sorted([o for o in st.get("near_people", []) if o["id"] != pid and o["dist"] < clear_m], key=lambda o: o["dist"])
                if group:
                    pid = group[0]["id"]
                    q = group[0]
                    self.given[pid] = q["dist"]
                    self.s.mark("give_way_group", who=q["name"], d=round(q["dist"], 1), speed=q.get("speed"))
            if not q:
                break
            vel = self.heading_of(track, pid, q["p"])
            if q["dist"] > clear_m:
                coming = vel is not None and q.get("speed", 0) > 0.3 and vel[0] * (st["pos"][0] - q["p"][0]) + vel[1] * (st["pos"][1] - q["p"][1]) > 0
                blocking = goal is not None and q.get("speed", 0) <= 0.3 and self.seg_gap(q["p"], st["pos"], goal) < self.route.get("block_m", 0.0)
                if (not coming and not blocking) or q["dist"] > self.route.get("give_way_far_m", 15.0):
                    break
                self.a.turn_to(q["p"], ms=300)
                self.s.idle(300, saw="give_way")
                continue
            mine = q.get("react") and q["react"][1] == self.s.me and q["react"][0] in SHOO
            if vel is not None and not mine and q["dist"] >= self.route.get("pass_m", 99.0) and time.time() - t0 > self.route.get("give_way_min_s", 3.0):
                coming = q.get("speed", 0) > 0.3 and vel[0] * (st["pos"][0] - q["p"][0]) + vel[1] * (st["pos"][1] - q["p"][1]) > 0
                blocking = goal is not None and self.seg_gap(q["p"], st["pos"], goal) < self.route.get("block_m", 0.0)
                crossing = q.get("speed", 0) > 0.3 and min(dist(st["pos"], [q["p"][0] + vel[0] * t, q["p"][1] + vel[1] * t]) for t in (0.0, 1.0, 2.0, 3.0, 4.0)) < self.route.get("pass_m", 99.0)
                if not coming and not blocking and not crossing and all(o["dist"] >= self.route.get("pass_m", 99.0) for o in st.get("near_people", [])):
                    self.s.mark("pass_on", who=q["name"], d=round(q["dist"], 1), speed=q.get("speed"))
                    break
            if vel is None and not mine and q["dist"] > 2.5:
                self.s.idle(200, saw="give_way")
                continue
            onpath = vel is not None and q.get("speed", 0) > 0.3 and min(dist(st["pos"], [q["p"][0] + vel[0] * t, q["p"][1] + vel[1] * t]) for t in (0.0, 1.0, 2.0, 3.0, 4.0)) < self.route.get("path_clear_m", 3.5)
            if (mine or q["dist"] < self.route.get("retreat_m", 4.5) or (onpath and q["dist"] < self.route.get("retreat_path_m", 99.0))) and retreats < 4:
                retreats += 1
                spot = self.refuge_from(st["pos"], q["p"], vel if q.get("speed", 0) > 0.3 else None)
                self.s.mark("retreat", who=q["name"], d=round(q["dist"], 1), react=q.get("react"), to=spot, vel=vel and [round(v, 2) for v in vel])
                if spot:
                    self.a.go(spot, stop=1.0, gait="trot", max_s=5.0)
                else:
                    self.a.back_off(q["p"], metres=5.0, gait="trot", max_s=3.0)
                self.s.crouch(True)
                continue
            self.a.turn_to(q["p"], ms=300)
            self.s.idle(300, saw="give_way")
        q = self.s.person(pid)
        self.given[pid] = q["dist"] if q else 99.0
        self.s.mark("gave_way", d=round(q["dist"], 1) if q else None, hp=round((self.s.state() or {}).get("health") or 0.0, 3))

    def stand_ground(self, did):
        st = self.s.state()
        d = self.s.animal(did, st)
        if not d:
            return
        if self.route.get("dog_shy") and not is_cat(d):
            return self.shy_dog(did)
        charging = d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("chase", "strike", "stalk", "warn", "bark")
        self.s.mark("dog_charge" if charging else "dog_freeze", who=d["name"], kind=d.get("kind"), d=round(d["dist"], 1), react=d.get("react"))
        self.s.crouch(not charging)
        presses = 0
        last = 0.0
        cat = is_cat(d)
        t_end = time.time() + self.route.get("cat_stand_s" if cat else "stand_s", 14.0)
        if not charging and not cat:
            t_end = min(t_end, time.time() + self.route.get("freeze_s", 14.0))
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            d = self.s.animal(did, st)
            if not d:
                break
            hostile = d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("chase", "strike", "stalk", "warn", "bark")
            if not hostile and d["dist"] > 10.0:
                break
            self.a.turn_to(d["p"], ms=200)
            if d["dist"] < 4.5 and st.get("defence_ready") and presses < 3 and time.time() - last > 1.5:
                self.s.key("R", hold=80, saw="stand")
                presses += 1
                last = time.time()
                self.s.mark("stand", d=round(d["dist"], 1), react=d.get("react"))
            time.sleep(0.08)
        t_end = time.time() + (0.0 if not charging and presses == 0 and not cat and self.route.get("freeze_s") else self.route.get("cat_wait_s" if cat else "dog_wait_s", 0.0))
        self.s.crouch(True)
        while time.time() < t_end and self.s.alive():
            d = self.s.animal(did)
            if not d or d["dist"] > self.route.get("dog_clear_m", 16.0):
                break
            hostile = d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("chase", "strike")
            if hostile and d["dist"] < 4.5 and (self.s.state() or {}).get("defence_ready"):
                self.s.key("R", hold=80, saw="stand")
                presses += 1
            self.a.turn_to(d["p"], ms=300)
            self.s.idle(300, saw="dog_watch")
        d = self.s.animal(did)
        self.s.mark("dog_over", d=round(d["dist"], 1) if d else None, react=d and d.get("react"), presses=presses)

    def shy_dog(self, did):
        r = self.route
        d = self.s.animal(did)
        self.s.mark("dog_shy", who=d["name"], d=round(d["dist"], 1), react=d.get("react"))
        t_end = time.time() + r.get("dog_shy_s", 14.0)
        moves = 0
        presses = 0
        last = 0.0
        sheltered = False
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            d = self.s.animal(did, st)
            if not d or d["dist"] > r.get("dog_clear_m", 10.0):
                break
            biting = d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("strike", "chase")
            if biting and d["dist"] < r.get("dog_corner_m", 4.5):
                self.s.crouch(False)
                self.a.turn_to(d["p"], ms=200)
                if st.get("defence_ready") and presses < 3 and time.time() - last > 1.5:
                    self.s.key("R", hold=80, saw="cornered")
                    presses += 1
                    last = time.time()
                    self.s.mark("cornered", d=round(d["dist"], 1), react=d.get("react"))
                else:
                    time.sleep(0.1)
                continue
            if st.get("in_burrow"):
                if not sheltered:
                    self.s.mark("dog_den", d=round(d["dist"], 1))
                    sheltered = True
                self.s.idle(500, saw="dog_den")
                continue
            if d["dist"] < r.get("dog_shy_m", 7.0) and moves < r.get("dog_shy_moves", 3):
                moves += 1
                spot = self.refuge_from(st["pos"], d["p"])
                self.s.mark("dog_back_off", d=round(d["dist"], 1), to=spot)
                self.s.crouch(False)
                if spot:
                    self.a.go(spot, stop=1.0, gait="trot", max_s=r.get("dog_shy_go_s", 5.0))
                else:
                    self.a.back_off(d["p"], metres=5.0, gait="trot", max_s=3.0)
                continue
            self.s.crouch(True)
            self.a.turn_to(d["p"], ms=300)
            self.s.idle(400, saw="dog_watch")
        d = self.s.animal(did)
        self.s.crouch(False)
        self.s.mark("dog_over", d=round(d["dist"], 1) if d else None, react=d and d.get("react"), presses=presses, moves=moves)

    def dusk(self):
        r = self.route
        if r.get("open_yaw") is not None:
            self.s.zoom(r.get("open_arm", 1.0))
            self.s.view(r["open_yaw"], r.get("open_pitch"), ms=300)
        self.beat("dusk")
        self.s.idle(int(r.get("arrival_s", 2.5) * 1000), saw="title")
        for d in r.get("open_pans", []):
            self.s.look(d, ms=int(r.get("open_pan_ms") or min(3600, max(1200, abs(d) * 28))))
            self.s.idle(r.get("open_hold_ms", 700), saw="take_in")
        if r.get("open_sniff_ms", 2200) > 0:
            self.s.hold("V", r.get("open_sniff_ms", 2200), saw="nose_up")
        st = self.s.state()
        self.s.mark("dusk", hunger=self.s.metrics().get("hunger"), scent=st.get("scent_active"), home=st.get("home_den"), cargo=st.get("cargo"))
        self.s.zoom(1.0)

    def fetch(self):
        k = self.visit("fetch")
        self.beat("fetch" if k == 0 else f"fetch_{k + 1}")
        r = self.route
        if self.s.state().get("cargo"):
            self.s.mark("already_carrying")
            return
        spot = r.get("spots", {}).get(self.pick("fetch_spot", k, ""), {})
        gait = self.pick("fetch_gait", k, "auto_fast")
        path = spot.get("path", self.pick("up_path", k, []))
        st = self.s.state()
        start = min(range(len(path)), key=lambda i: dist(st["pos"], path[i][:2])) if path else 0
        for wp in path[start:]:
            res = self.travel(wp, stop=1.4, gait=self.gait_of(wp, gait), max_s=45, pause_every=self.pick("fetch_pause_m", k, 16.0), scan="sniff", wild=bool(r.get("wildlife_stop")))
            self.s.mark("up_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
        stand = spot.get("stand", r.get("fruit_stand"))
        fruit = spot.get("fruit", r.get("fruit"))
        if not fruit:
            self.s.mark("no_food_in_range")
            return
        look_m = self.pick("fruit_look_m", k, 0.0)
        self.travel(fruit if look_m else stand, stop=look_m or 0.35, gait="walk", max_s=20)
        self.s.crouch(False)
        self.s.zoom(self.pick("fruit_arm", k, 0.75))
        fsniff = self.pick("fruit_sniff_ms", k, 1400)
        fyaw = bearing(self.s.state()["pos"], fruit)
        fpitch = self.pick("fruit_pitch", k, -14.0)
        if fsniff > 0:
            self.s.sniff_view(fsniff, yaw=fyaw, pitch=fpitch, saw="sniff_fruit")
        else:
            self.s.view(fyaw, fpitch, ms=500)
        if look_m:
            self.s.idle(self.pick("fruit_look_ms", k, 1200), saw="windfalls")
            self.travel(stand, stop=0.35, gait="sneak", max_s=10)
            self.s.zoom(r.get("fruit_arm", 0.75))
            self.s.view(bearing(self.s.state()["pos"], fruit), r.get("fruit_pitch", -14.0), ms=500)
        got = False
        for n in range(5):
            st = self.s.state()
            if st.get("cargo"):
                got = True
                break
            if self.press_for("take a portion", st, after=900, saw="carry"):
                continue
            self.a.turn_to(fruit, ms=300)
            if dist(st["pos"], fruit) > 1.3:
                self.s.hold("W", 160, saw="nudge")
            time.sleep(0.2)
        st = self.s.state()
        got = got or bool(st.get("cargo"))
        self.s.mark("carried" if got else "carry_failed", cargo=st.get("cargo"), kind=st.get("cargo_kind"), prompts=[p["label"] for p in st.get("gaze_prompts", [])])
        if r.get("fruit_id") is not None:
            self.mem.note("food", r["fruit_id"], got)
        if not got and r.get("mouth"):
            self.fetch_failed = getattr(self, "fetch_failed", []) + [list(fruit)]
            self.route = r = {**r, **fetch_site(self, st, r["mouth"], avoid=self.fetch_failed)}
            self.s.mark("fetch_next", food=r.get("fruit") and [round(v, 1) for v in r["fruit"]])
        self.s.idle(r.get("fruit_hold_ms", 900), saw="mouthful")
        orbit = self.pick("mouth_orbit", k, 0.0)
        if got and orbit:
            yaw0 = self.s.state()["yaw_deg"]
            self.s.zoom(self.pick("mouth_arm", k, 0.6))
            self.s.view(yaw0 + orbit, self.pick("mouth_pitch", k, -10.0), ms=self.pick("mouth_orbit_ms", k, 2200))
            self.s.idle(self.pick("mouth_hold_ms", k, 1800), saw="apple_in_jaws")
            self.s.view(yaw0, None, ms=1600)
        self.s.zoom(1.0)

    def den_busy(self):
        r = self.route
        st = self.s.state()
        near = sorted([p for p in st.get("near_people", []) if dist(p["p"], r["mouth"]) < r.get("den_clear_m", 6.0)], key=lambda p: dist(p["p"], r["mouth"]))
        return near[0] if near else None

    def lane(self):
        k = self.visit("lane")
        self.beat("lane" if k == 0 else f"lane_{k + 1}")
        r = self.route
        self.alt = False
        self.blocked = False
        gait = self.pick("lane_gait", k, "auto_brisk")
        path = self.pick("down_path", k, [])
        st = self.s.state()
        start = min(range(len(path)), key=lambda i: dist(st["pos"], path[i][:2])) if path else 0
        for i, wp in enumerate(path):
            if i < start:
                continue
            res = self.travel(wp, stop=1.2, gait=self.gait_of(wp, gait), max_s=45, pause_every=self.pick("lane_pause_m", k, 10.0), scan="sniff")
            self.s.mark("down_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
            if i in self.pick("check_at", k, []) and not self.den_ready():
                return
        if not self.den_ready():
            return
        mouth = r["mouth"]
        self.travel(mouth, stop=0.4, gait=r.get("mouth_gait", "sneak"), max_s=20)
        self.s.mark("at_mouth", d=round(dist(self.s.state()["pos"], mouth), 2), cargo=self.s.state().get("cargo"))

    def den_ready(self):
        r = self.route
        p = self.den_busy()
        if not p:
            return True
        self.s.mark("den_busy", who=p["name"], d=round(p["dist"], 1), mouth_d=round(dist(p["p"], r["mouth"]), 1), react=p.get("react"))
        self.s.crouch(True)
        self.a.turn_to(p["p"], ms=900)
        t_end = time.time() + r.get("den_wait_s", 25.0)
        sniffed = False
        while p and time.time() < t_end and self.s.alive():
            if not sniffed:
                sniffed = True
                self.s.hold("V", r.get("busy_sniff_ms", 1600), saw="listen_den")
            q = self.s.person(p["id"])
            if q:
                self.a.turn_to(q["p"], ms=400)
            self.s.idle(400, saw="wait_den")
            p = self.den_busy()
        if not p:
            self.s.mark("den_clear")
            return True
        st = self.s.state()
        stand = r.get("alt_stand")
        far = stand and all(dist(q["p"], stand) >= r.get("alt_safe_m", 5.0) for q in st.get("near_people", []))
        if r.get("alt_path") and far:
            self.go_alt(p, "auto_brisk")
            return False
        self.blocked = True
        self.s.mark("den_blocked", who=p["name"], mouth_d=round(dist(p["p"], r["mouth"]), 1), react=p.get("react"),
                    people=[(q["name"], round(dist(q["p"], r["mouth"]), 1), q.get("react")) for q in st.get("near_people", []) if dist(q["p"], r["mouth"]) < 12.0])
        return False

    def go_alt(self, p, gait):
        r = self.route
        self.alt = True
        self.s.mark("go_alt", who=p["name"], mouth_d=round(dist(p["p"], r["mouth"]), 1), react=p.get("react"))
        for wp in r["alt_path"]:
            res = self.travel(wp, stop=1.0, gait=self.gait_of(wp, gait), max_s=40, pause_every=r.get("alt_pause_m", 0.0), scan="sniff")
            self.s.mark("alt_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
        st = self.s.state()
        stand = r["alt_stand"]
        if any(dist(q["p"], stand) < r.get("alt_safe_m", 5.0) for q in st.get("near_people", [])):
            self.alt = False
            self.blocked = True
            self.s.mark("alt_blocked", people=[(q["name"], round(dist(q["p"], stand), 1), q.get("react")) for q in st.get("near_people", []) if dist(q["p"], stand) < 8.0])
            return
        self.s.crouch(True)
        self.travel(stand, stop=0.35, gait="sneak", max_s=20)
        q = self.den_busy()
        self.s.mark("at_alt", d=round(dist(self.s.state()["pos"], stand), 2), cargo=self.s.state().get("cargo"),
                    person=q and q["name"], person_d=q and round(q["dist"], 1), react=q and q.get("react"))
        if q:
            self.a.turn_to(q["p"], ms=900)
            self.s.idle(r.get("alt_watch_ms", 1500), saw="watch_person")

    def approach(self):
        self.beat("approach")
        r = self.route
        self.blocked = False
        self.alt = False
        for i, wp in enumerate(r.get("approach_path", [])):
            self.travel(wp, stop=0.8, gait=self.gait_of(wp, "walk"), max_s=20, pause_every=r.get("approach_pause_m", 0.0), scan="sniff")
            self.s.mark("approach_wp", wp=wp, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
            if i in r.get("gap_look_at", []):
                self.gap_look()
        if not self.den_ready():
            return
        mouth = r["mouth"]
        self.travel(mouth, stop=0.4, gait=r.get("mouth_gait", "walk"), max_s=r.get("approach_max_s", 20.0))
        self.s.mark("at_mouth", d=round(dist(self.s.state()["pos"], mouth), 2), cargo=self.s.state().get("cargo"))

    def gap_look(self):
        r = self.route
        at = r.get("gap_look_p", r["mouth"])
        self.s.crouch(False)
        self.s.zoom(r.get("gap_arm", 1.0))
        gsniff = r.get("gap_sniff_ms", 1800)
        if gsniff > 0:
            self.s.sniff_view(gsniff, yaw=bearing(self.s.state()["pos"], at), pitch=r.get("gap_pitch", -6.0), saw="sniff_gap")
        else:
            self.s.view(bearing(self.s.state()["pos"], at), r.get("gap_pitch", -6.0), ms=650)
        self.s.idle(r.get("gap_hold_ms", 1200), saw="gap_look")
        st = self.s.state()
        self.s.mark("gap_look", scent=st.get("scent_active"), animals=[(a["name"], a["kind"], round(a["dist"], 1)) for a in self.community(st, 20.0)[:3]])
        self.s.zoom(1.0)

    def home_den(self):
        st = self.s.state()
        if st.get("home_den") is not None and st.get("home_den_p"):
            self.set_den({"idx": st["home_den"], "p": st["home_den_p"], "facing": st.get("home_den_facing") or [0.0, 1.0]})
            return True
        want = self.route.get("den_idx")
        for d in st.get("vacant_dens", []):
            if d["idx"] == want or (want is None and d["kind"] in self.route.get("den_kinds", ["earth", "sett"])):
                self.set_den(d)
                return False
        return False

    def claim(self):
        self.beat("claim")
        r = self.route
        if self.home_den():
            return
        if getattr(self, "blocked", False):
            self.s.mark("claim_blocked")
            return
        if not self.den:
            self.s.mark("no_den")
            return
        self.s.zoom(r.get("claim_arm", 0.8))
        csniff = r.get("claim_sniff_ms", 1800)
        if csniff > 0:
            self.s.sniff_view(csniff, yaw=bearing(self.s.state()["pos"], self.den["p"]), pitch=r.get("claim_pitch", -12.0), saw="sniff_den")
        else:
            self.s.view(bearing(self.s.state()["pos"], self.den["p"]), r.get("claim_pitch", -12.0), ms=600)
        chold = r.get("claim_hold_ms", 1200)
        if chold > 0:
            self.s.hold("V", chold, saw="sniff_hold")
        ok = False
        for _ in range(6):
            st = self.s.state()
            if st.get("home_den") is not None:
                ok = True
                break
            if self.press_for("claim", st, after=1300, saw="claim"):
                continue
            self.a.turn_to(self.den["p"], ms=300)
            self.s.hold("W", 150, saw="nudge")
        st = self.s.state()
        self.s.mark("claimed" if st.get("home_den") is not None else "claim_failed", home=st.get("home_den"), prompts=[p["label"] for p in st.get("prompts", [])])
        self.s.idle(r.get("claim_after_ms", 1200), saw="claimed")
        self.home_den()
        self.s.zoom(1.0)

    def stash(self):
        k = self.visit("stash")
        self.beat("inside" if k == 0 else f"inside_{k + 1}")
        r = self.route
        if getattr(self, "blocked", False):
            self.s.mark("stash_blocked", cargo=self.s.state().get("cargo"))
            return
        if not self.home_den():
            self.s.mark("no_home")
            return
        if getattr(self, "alt", False) and not self.den_ready():
            self.s.mark("stash_blocked", cargo=self.s.state().get("cargo"))
            return
        st0 = self.s.state()
        before = st0.get("home_den_stash", 0)
        carrying = bool(st0.get("cargo"))
        self.s.zoom(self.pick("inside_arm", k, 1.0))
        if not self.enter_den():
            self.s.mark("den_shut")
            return
        self.s.idle(self.pick("inside_hold_ms", k, 900), saw="inside")
        for d in self.pick("inside_pans", k, []):
            self.s.look(d, ms=int(min(3000, max(900, abs(d) * 18))))
            self.s.idle(500, saw="bare_earth")
        stashed = False
        for _ in range(6):
            st = self.s.state()
            if not st.get("cargo"):
                break
            if self.press_for("stock food", st, after=self.pick("stash_after_ms", k, 1200), saw="stash"):
                continue
            mouth = r.get("mouth")
            if mouth and st.get("in_burrow") and dist(st["pos"], mouth) > 0.3:
                self.a.turn_to([2 * st["pos"][0] - mouth[0], 2 * st["pos"][1] - mouth[1]], ms=300)
                self.s.hold("W", r.get("deeper_ms", 260), saw="deeper")
                continue
            self.a.turn_to(self.den["p"], ms=300)
            time.sleep(0.2)
        st = self.s.state()
        stashed = st.get("home_den_stash", 0) > before
        self.s.mark("stashed" if stashed else ("stash_failed" if carrying else "inside_bare"), stash=st.get("home_den_stash"), cargo=st.get("cargo"), in_burrow=st.get("in_burrow"), prompts=[p["label"] for p in st.get("prompts", [])])
        if stashed:
            for d in self.pick("stash_pans", k, []):
                self.s.look(d, ms=int(min(3000, max(900, abs(d) * 18))))
                self.s.idle(self.pick("stash_hold_ms", k, 900), saw="apples")
        self.settle_inside(self.pick("turn_ms", k, 1400), self.pick("turn_step_ms", k, 0), self.pick("spin_ms", k, 1500))
        self.s.idle(self.pick("rest_ms", k, 900), saw="rest")
        q = self.den_busy()
        if q:
            self.s.mark("busy_outside", who=q["name"], d=round(q["dist"], 1), react=q.get("react"))
            t_end = time.time() + r.get("inside_wait_s", 12.0)
            while q and time.time() < t_end and self.s.alive():
                self.s.idle(500, saw="wait_inside")
                q = self.den_busy()
            self.s.mark("leave_with" if q else "outside_clear", who=q and q["name"], d=q and round(q["dist"], 1), react=q and q.get("react"))
        self.leave_den()
        self.s.zoom(1.0)
        q = self.den_busy()
        path = self.pick("exit_path", k, [])
        for i, wp in enumerate(path):
            if i < len(path) - 1 and dist(self.s.state()["pos"], path[-1][:2]) < dist(wp[:2], path[-1][:2]):
                continue
            res = self.travel(wp, stop=0.9, gait="trot" if q else self.gait_of(wp, "walk"), max_s=12, tries=1)
            self.s.mark("exit_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1), busy=q and q["name"])
        apron_ms = self.pick("apron_look_ms", k, 0)
        if apron_ms > 0 and self.den:
            self.s.zoom(self.pick("apron_arm", k, 0.95))
            self.s.view(bearing(self.s.state()["pos"], self.den["p"]), self.pick("apron_pitch", k, -10.0), ms=700)
            self.s.idle(apron_ms, saw="apron_check")
            self.s.mark("apron_check", stash=self.s.state().get("home_den_stash"), d=round(dist(self.s.state()["pos"], self.den["p"]), 2))
            self.s.zoom(1.0)

    def community(self, st, within):
        wild = [a for a in st.get("near_animals", []) if is_wild(a) and not a.get("indoor") and a["dist"] < within]
        kinds = self.route.get("nightlife_kinds") or []
        wild = [a for a in wild if a["kind"] not in self.route.get("nightlife_skip", [])]
        wild.sort(key=lambda a: (a["kind"] in BIRDS, kinds.index(a["kind"]) if a["kind"] in kinds else len(kinds), not self.world.view(st["pos"], a["p"], leaves=True), a["dist"]))
        return wild

    def safe_spot(self, st, spots, clear_m):
        for q in spots:
            if all(dist(p["p"], q) >= clear_m for p in st.get("near_people", [])):
                return q
        return None

    def short_of(self, st, aid, near_m):
        x = self.s.animal(aid, st)
        if not x:
            return None
        me = st["pos"]
        d = dist(me, x["p"])
        if d <= near_m + 0.6:
            return me
        f = (d - near_m) / d
        return [me[0] + (x["p"][0] - me[0]) * f, me[1] + (x["p"][1] - me[1]) * f]

    def frame_on(self, aid, secs, off=0.0, pitch=None, keep=None):
        if pitch is not None:
            self.s.view(None, pitch, ms=500)
        t_end = time.time() + secs
        reacted = None
        held = 0.0
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            x = self.s.animal(aid, st)
            if not x:
                break
            hz = self.hazard_watch(st)
            if hz and hz[0] == "dog":
                self.dog_alarm = hz[1]
                break
            mine = x.get("react") and x["react"][1] == self.s.me
            if mine and reacted is None:
                reacted = x["react"][0]
                held = time.time()
                self.s.mark("neighbour_react", who=x["name"], kind=x["kind"], react=x["react"], d=round(x["dist"], 1))
            goal = self.short_of(st, aid, keep[0]) if keep else None
            if keep and x["dist"] > keep[1] and not mine and time.time() - held > 2.5 and x.get("speed", 0) < self.route.get("follow_max_v", 1.2) and not self.crosses_den(st["pos"], goal):
                r = self.a.go(lambda q: self.short_of(q, aid, keep[0]), stop=0.4, gait="sneak", max_s=self.route.get("follow_s", 6.0), watch=self.hazard_watch)
                y = self.s.animal(aid)
                self.s.mark("follow", who=x["name"], r=r, d=y and round(y["dist"], 1), speed=y and y.get("speed"))
                if pitch is not None:
                    self.s.view(None, pitch, ms=400)
                continue
            d = norm_deg(bearing(st["pos"], x["p"]) + off - self.a.heading(st))
            if abs(d) > 3.0:
                self.s.look(d, ms=int(min(700, max(240, abs(d) * 8))))
            else:
                self.s.idle(250, saw="watch_neighbour")
        return reacted

    def crosses_den(self, a, b, pad=None):
        if not self.den or b is None:
            return False
        c = self.den["p"]
        pad = pad or self.route.get("den_keep_m", 2.4)
        dx, dy = b[0] - a[0], b[1] - a[1]
        ll = dx * dx + dy * dy
        t = 0.0 if ll < 1e-9 else max(0.0, min(1.0, ((c[0] - a[0]) * dx + (c[1] - a[1]) * dy) / ll))
        return math.hypot(a[0] + dx * t - c[0], a[1] + dy * t - c[1]) < pad

    def pov(self, aid, kind):
        r = self.route
        cfg = r.get("pov_kinds", {}).get(kind)
        if not cfg:
            return None
        st = self.s.state()
        x = self.s.animal(aid, st)
        if not x:
            return None
        near = cfg.get("near", 0.0)
        goal = self.short_of(st, aid, near) if near else None
        if near and x["dist"] > near + 0.6 and x.get("speed", 0) < r.get("follow_max_v", 1.2) and not self.crosses_den(st["pos"], goal):
            res = self.a.go(lambda q: self.short_of(q, aid, near), stop=0.35, gait="sneak", max_s=cfg.get("creep_s", 6.0), watch=self.hazard_watch)
            y = self.s.animal(aid)
            self.s.mark("creep", who=x["name"], r=res, d=y and round(y["dist"], 1))
        self.a.turn_to((self.s.animal(aid) or x)["p"], ms=500)
        self.s.key("F", hold=100, after=400, saw="pov_on")
        if cfg.get("zoom"):
            self.s.zoom(cfg["zoom"])
        y = self.s.animal(aid)
        self.s.mark("pov", who=x["name"], d=y and round(y["dist"], 1), react=y and y.get("react"), speed=y and y.get("speed"))
        react = self.frame_on(aid, cfg.get("secs", 8.0), pitch=cfg.get("pitch", -15.0), keep=cfg.get("keep"))
        self.s.zoom(cfg.get("after_arm", 1.0))
        self.s.key("F", hold=100, after=400, saw="pov_off")
        y = self.s.animal(aid)
        self.s.mark("pov_end", who=x["name"], d=y and round(y["dist"], 1), react=react)
        self.dog_check()
        return react

    def lens_on(self, aid, ms, max_m=6.3):
        st = self.s.state()
        x = self.s.animal(aid, st)
        if not ms or not x or x["dist"] > max_m:
            return False
        self.a.turn_to(x["p"], ms=350)
        st = self.s.state()
        if not any(x["name"] in p["label"] for p in st.get("gaze_prompts", [])):
            self.s.mark("lens_skip", who=x["name"], d=round(x["dist"], 1), gaze=[p["label"] for p in st.get("gaze_prompts", [])])
            return False
        self.s.mark("lens", who=x["name"], d=round(x["dist"], 1), react=x.get("react"), focus=[f["label"] for f in (self.s.state() or {}).get("focus_actions", [])])
        self.s.cmd([{"op": "hold", "keys": "RMB", "ms": int(ms)}], saw="lens")
        return True

    def meet(self, a, cfg, tries=2):
        aid = a["id"]
        me = self.s.me
        seen = {}

        def walk_watch(st):
            x = self.s.animal(aid, st)
            if x and x.get("react") and x["react"][1] == me and "react" not in seen:
                seen["react"] = x["react"][0]
                self.s.mark("neighbour_react", who=x["name"], kind=x["kind"], react=x["react"], d=round(x["dist"], 1))
                if cfg.get("halt_on_react"):
                    return "noticed"
            return self.hazard_watch(st)
        self.s.zoom(cfg.get("arm", 0.8))
        self.s.view(None, cfg.get("pitch", -10.0), ms=400)
        self.s.crouch(False)
        res = None
        if a["dist"] > cfg.get("stop", 4.0) + 0.8:
            res = self.a.go(lambda q: self.short_of(q, aid, cfg.get("stop", 4.0)), stop=0.4, gait=cfg.get("gait", "walk"), max_s=cfg.get("walk_s", 10.0), watch=walk_watch)
        if isinstance(res, tuple):
            if res[0] == "dog":
                self.stand_ground(res[1])
            else:
                self.give_way(res[1])
            x = self.s.animal(aid)
            if tries > 1 and x and not x.get("indoor") and x["dist"] < cfg.get("resume_m", 12.0):
                self.s.mark("meet_resume", who=x["name"], d=round(x["dist"], 1), react=x.get("react"))
                self.a.turn_to(x["p"], ms=700)
                return self.meet(x, cfg, tries - 1) or seen.get("react")
            return seen.get("react")
        x = self.s.animal(aid)
        self.s.mark("meet", who=a["name"], kind=a["kind"], r=res, d=x and round(x["dist"], 1), react=x and x.get("react"))
        if not x:
            return seen.get("react")
        close = cfg.get("close", 0.0)
        if close and x["dist"] > close + 0.5 and x.get("speed", 0) < self.route.get("follow_max_v", 1.2):
            self.s.zoom(cfg.get("close_arm", cfg.get("arm", 0.8)))
            r2 = self.a.go(lambda q: self.short_of(q, aid, close), stop=0.35, gait="sneak", max_s=cfg.get("creep_s", 5.0), watch=walk_watch)
            y = self.s.animal(aid)
            self.s.mark("creep", who=a["name"], r=r2, d=y and round(y["dist"], 1), react=y and y.get("react"))
            if isinstance(r2, tuple):
                if r2[0] == "dog":
                    self.stand_ground(r2[1])
                else:
                    self.give_way(r2[1])
                return seen.get("react")
            x = y or x
        self.s.zoom(cfg.get("close_arm", cfg.get("arm", 0.8)))
        self.a.turn_to(x["p"], ms=400)
        t_end = time.time() + cfg.get("wait_s", 0.0)
        while "react" not in seen and time.time() < t_end and self.s.alive():
            st = self.s.state()
            walk_watch(st)
            y = self.s.animal(aid, st)
            if not y:
                break
            self.a.turn_to(y["p"], ms=250)
            self.s.idle(150, saw="meet_wait")
        self.lens_on(aid, cfg.get("lens_ms", 3600), cfg.get("lens_m", 6.3))
        react = self.frame_on(aid, cfg.get("watch_s", 2.5), off=cfg.get("off", 0.0), pitch=cfg.get("close_pitch", cfg.get("pitch", -10.0))) or seen.get("react")
        if self.dog_check():
            return react
        y = self.s.animal(aid)
        self.s.mark("met", who=a["name"], kind=a["kind"], d=y and round(y["dist"], 1), react=react, now=y and y.get("react"), speed=y and y.get("speed"))
        return react

    def dog_check(self):
        did = getattr(self, "dog_alarm", None)
        if did is None:
            return False
        self.dog_alarm = None
        self.stand_ground(did)
        return True

    def nightlife(self):
        k = self.visit("nightlife")
        self.beat("nightlife" if k == 0 else f"nightlife_{k + 1}")
        r = self.route
        st = self.s.state()
        first = r.get("alt_watch_spot") if getattr(self, "alt", False) and r.get("alt_watch_spot") else self.pick("watch_spot", k, None)
        spot = self.safe_spot(st, [q for q in [first] + r.get("night_spots", []) if q], r.get("night_clear_m", 8.0))
        self.s.mark("night_spot", spot=spot, people=[(p["name"], round(p["dist"], 1), p.get("react")) for p in st.get("near_people", []) if p["dist"] < 15])
        if spot:
            self.travel(spot, stop=0.6, gait=self.pick("night_gait", k, "sneak"), max_s=20)
        self.s.crouch(True)
        if not self.pick("trail_after", k, False):
            self.trails(k)
        arm = self.pick("watch_arm", k, 0.9)
        pitch = self.pick("watch_pitch", k, -5.0)
        self.s.zoom(arm)
        self.s.view(None, pitch, ms=900)
        seen = []
        t_end = time.time() + self.pick("nightlife_s", k, 24.0)
        n = self.pick("nightlife_n", k, 3)
        kinds_done = set()
        misses = 0
        while time.time() < t_end and len(seen) < n and self.s.alive():
            st = self.s.state()
            cands = [a for a in self.community(st, self.pick("nightlife_m", k, 30.0)) if a["id"] not in seen and (a["kind"] not in kinds_done or not r.get("one_per_kind"))]
            if r.get("nightlife_in_view"):
                cands = [a for a in cands if self.world.view(st["pos"], a["p"], leaves=True)]
            if self.den and r.get("night_den_m"):
                cands = [a for a in cands if dist(a["p"], self.den["p"]) < r["night_den_m"]]
            if not cands:
                misses += 1
                if misses > self.pick("nightlife_misses", k, 99):
                    break
                self.s.look(30.0, ms=1400)
                self.s.idle(600, saw="look_round")
                continue
            a = cands[0]
            seen.append(a["id"])
            kinds_done.add(a["kind"])
            self.s.mark("neighbour", who=a["name"], kind=a["kind"], d=round(a["dist"], 1), k=a.get("kingdom"), rank=a.get("rank"), speed=a.get("speed"), react=a.get("react"),
                        view=self.world.view(st["pos"], a["p"], leaves=True))
            self.a.turn_to(a["p"], ms=self.pick("spot_turn_ms", k, 1100))
            meet = r.get("meet_kinds", {}).get(a["kind"])
            if meet:
                self.meet(a, meet)
                continue
            near_m = r.get("approach_kind_m", {}).get(a["kind"], r.get("approach_m", 0.0))
            if near_m and a["dist"] > near_m + 1.5 and self.safe_spot(st, [a["p"]], r.get("night_clear_m", 8.0)) and not self.world.inside(a["p"]) and not self.crosses_den(st["pos"], self.short_of(st, a["id"], near_m)):
                goal_fn = (lambda q, aid=a["id"]: self.world.open_spot(self.s.animal(aid, q)["p"], q["pos"], near_m) or self.short_of(q, aid, near_m) if self.s.animal(aid, q) else None) if r.get("nightlife_seek") else (lambda q, aid=a["id"]: self.short_of(q, aid, near_m))
                res = self.a.go(goal_fn, stop=0.5, gait="walk" if a["dist"] > 10.0 and r.get("nightlife_seek") else "sneak", max_s=r.get("approach_s", 10.0), watch=self.hazard_watch,
                                pause_every=r.get("approach_pause_m", 0.0), scan=bool(r.get("approach_pause_m")))
                x = self.s.animal(a["id"])
                self.s.mark("approached", who=a["name"], r=res, d=x and round(x["dist"], 1))
                if x and r.get("nightlife_seek") and x["dist"] > near_m + 1.2:
                    self.a.go(lambda q, aid=a["id"]: self.short_of(q, aid, near_m), stop=0.45, gait="sneak", max_s=8.0, watch=self.hazard_watch)
            self.s.zoom(arm)
            x = self.s.animal(a["id"])
            self.s.mark("watching", who=a["name"], d=x and round(x["dist"], 1), p=x and [round(v, 1) for v in x["p"]], react=x and x.get("react"), speed=x and x.get("speed"))
            keep = r.get("keep_kind_m", {}).get(a["kind"], r.get("keep_m"))
            react = self.frame_on(a["id"], r.get("watch_kind_s", {}).get(a["kind"], r.get("watch_each_s", 4.0)), off=r.get("watch_off_deg", 0.0), pitch=pitch, keep=keep)
            if self.dog_check():
                break
            react = self.pov(a["id"], a["kind"]) or react
            self.s.zoom(arm)
            x = self.s.animal(a["id"])
            self.s.mark("watched", who=a["name"], d=x and round(x["dist"], 1), p=x and [round(v, 1) for v in x["p"]], react=react, speed=x and x.get("speed"))
        if self.pick("trail_after", k, False):
            self.trails(k)
        if self.den and self.pick("night_end_den", k, True):
            self.a.turn_to(self.den["p"], ms=1400)
            self.s.idle(self.pick("night_end_ms", k, 2000), saw="end_hold")
        self.s.zoom(1.0)
        st = self.s.state()
        self.s.mark("night_end", seen=len(seen), stash=st.get("home_den_stash"), home=st.get("home_den"), hp=round(st.get("health") or 0.0, 3))

    def trails(self, k):
        yaw = self.pick("trail_yaw", k, None)
        if yaw is None:
            return
        self.s.zoom(self.pick("trail_arm", k, 1.2))
        self.s.sniff_view(self.pick("trail_pan_ms", k, 2400), yaw=None if yaw == "here" else yaw, pitch=self.pick("trail_pitch", k, -20.0), saw="trails")
        self.s.hold("V", self.pick("trail_hold_ms", k, 2400), saw="trails_hold")
        st = self.s.state()
        self.s.mark("trails", scent=st.get("scent_active"), yaw=round(st["yaw_deg"], 1))

    def settle(self):
        self.beat("settle")
        r = self.route
        self.home_den()
        spot = r.get("settle_spot") or r["mouth"]
        self.travel(spot, stop=0.5, gait="sneak", max_s=25)
        self.s.crouch(True)
        st = self.s.state()
        look = r.get("settle_look")
        if look:
            self.s.zoom(r.get("settle_arm", 1.0))
            ssniff = r.get("settle_sniff_ms", 2000)
            if ssniff > 0:
                self.s.sniff_view(ssniff, yaw=bearing(st["pos"], look), pitch=r.get("settle_pitch", -8.0), saw="settle_look")
            else:
                self.s.view(bearing(st["pos"], look), r.get("settle_pitch", -8.0), ms=1200)
        st = self.s.state()
        near = [a for a in self.community(st, r.get("settle_m", 12.0)) if self.world.view(st["pos"], a["p"], leaves=True)]
        if near:
            self.s.mark("settle_neighbour", who=near[0]["name"], kind=near[0]["kind"], d=round(near[0]["dist"], 1), speed=near[0].get("speed"), react=near[0].get("react"))
            self.a.turn_to(near[0]["p"], ms=900)
            if not self.pov(near[0]["id"], near[0]["kind"]):
                self.lens_on(near[0]["id"], r.get("settle_lens_ms", 3000))
                self.frame_on(near[0]["id"], r.get("settle_watch_s", 6.0), pitch=r.get("settle_pitch", -8.0))
            self.s.zoom(r.get("settle_arm", 1.0))
        else:
            self.s.idle(r.get("settle_hold_ms", 2500), saw="settle_hold")
        if r.get("settle_in") and self.den:
            self.s.zoom(self.pick("inside_arm", 0, 1.0))
            if self.enter_den():
                self.settle_inside(r.get("settle_turn_ms", 1600), r.get("settle_step_ms", 0))
                self.s.idle(r.get("settle_in_ms", 3000), saw="settled")
        st = self.s.state()
        self.s.mark("settled", in_burrow=st.get("in_burrow"), stash=st.get("home_den_stash"), home=st.get("home_den"), hp=round(st.get("health") or 0.0, 3))

    def fence_proof(self):
        cfg = self.route.get("fence_proof")
        if not cfg:
            return
        for wp in cfg.get("path", []):
            res = self.travel(wp[:2], stop=1.1, gait=self.gait_of(wp, "walk"), max_s=24.0, tries=2)
            self.s.mark("fence_wp", wp=wp, r=res, d=round(dist(self.s.state()["pos"], wp[:2]), 1))
        st = self.s.state()
        target_p = cfg.get("target")
        cands = [a for a in self.community(st, cfg.get("within", 42.0)) if a["kind"] not in BIRDS and not self.world.clear(st["pos"], a["p"])]
        if cfg.get("prefer"):
            cands.sort(key=lambda a: (a["kind"] not in cfg["prefer"], a["dist"]))
        else:
            cands.sort(key=lambda a: a["dist"])
        look = cands[0]["p"] if cands else target_p
        self.s.crouch(True)
        self.s.zoom(cfg.get("arm", 1.15))
        if look:
            self.s.view(bearing(st["pos"], look), cfg.get("pitch", -6.0), ms=750)
        self.s.mark("p5_occluded", pos=[round(v, 1) for v in st["pos"]], who=cands[0]["name"] if cands else None,
                    kind=cands[0]["kind"] if cands else None, d=round(cands[0]["dist"], 1) if cands else None,
                    target=[round(v, 1) for v in look] if look else None, clear=False if cands else None,
                    count=len(cands), fence=cfg.get("fence"))
        self.s.idle(cfg.get("hold_ms", 3200), saw="p5_occluded")
        self.s.zoom(1.0)
        for wp in cfg.get("return_path", []):
            self.travel(wp[:2], stop=1.2, gait=self.gait_of(wp, "walk"), max_s=24.0, tries=2)

    def cat_encounter(self):
        r = self.route
        cat_m = r.get("garden_cat_m", 0.0)
        if cat_m <= 0.0:
            return
        c = None
        for wp in [None] + list(r.get("garden_cat_search", [])):
            if wp is not None:
                self.travel(wp[:2], stop=1.1, gait=self.gait_of(wp, "walk"), max_s=20.0, tries=2)
            st = self.s.state()
            cats = sorted([a for a in st.get("near_animals", []) if is_cat(a) and not a.get("indoor") and a["dist"] <= cat_m],
                          key=lambda x: (not self.world.clear(st["pos"], x["p"]), x["dist"]))
            if cats:
                c = cats[0]
                break
        if not c:
            self.s.mark("garden_cat_none", within=cat_m)
            return
        cid = c["id"]
        st = self.s.state()
        self.s.mark("garden_cat_spot", who=c["name"], d=round(c["dist"], 1), p=[round(v, 1) for v in c["p"]], spd=round(c.get("speed", 0), 2), clear=self.world.clear(st["pos"], c["p"]), react=c.get("react"))
        stop_m = r.get("garden_cat_stop_m", 3.2)
        occluded_shown = False
        for _ in range(5):
            st = self.s.state()
            x = self.s.animal(cid, st)
            if not x:
                break
            clear = self.world.clear(st["pos"], x["p"])
            seen = self.world.view(st["pos"], x["p"], leaves=True)
            if not occluded_shown and x["dist"] <= 14.0 and (not clear or not seen):
                occluded_shown = True
                self.s.crouch(True)
                self.s.zoom(r.get("garden_cat_arm", 1.12))
                self.a.turn_to(x["p"], ms=450)
                self.s.mark("cat_occluded", who=x["name"], d=round(x["dist"], 1), clear=clear, seen=seen, react=x.get("react"))
                self.s.idle(2400, saw="cat_occluded")
            if x["dist"] <= stop_m + 0.8 and clear:
                break
            target = self.world.open_spot(x["p"], st["pos"], stop_m) or self.short_of(st, cid, stop_m)
            res = self.a.go(target, stop=0.6, gait="walk", max_s=r.get("garden_cat_go_s", 18.0), watch=self.hazard_watch)
            if isinstance(res, tuple) and res[0] == "person":
                self.give_way(res[1], target)
                continue
            if isinstance(res, tuple) and res[0] == "dog":
                if res[1] == cid:
                    break
                self.stand_ground(res[1])
                continue
        st = self.s.state()
        c = self.s.animal(cid, st)
        if not c:
            self.s.mark("garden_cat_lost", cid=cid)
            return
        self.s.crouch(False)
        self.s.zoom(r.get("garden_cat_arm", 1.12))
        self.a.turn_to(c["p"], ms=450)
        self.s.mark("garden_cat_face", who=c["name"], d=round(c["dist"], 1), p=[round(v, 1) for v in c["p"]], spd=round(c.get("speed", 0), 2), clear=self.world.clear(st["pos"], c["p"]), react=c.get("react"), hp=round(st.get("health") or 0.0, 3), cargo=bool(st.get("cargo")))
        t0 = time.time()
        t_end = t0 + r.get("garden_cat_watch_s", 12.0)
        stood = False
        closed = False
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            x = self.s.animal(cid, st)
            if not x:
                break
            clear = self.world.clear(st["pos"], x["p"])
            hostile = x.get("react") and x["react"][1] == self.s.me and x["react"][0] in ("warn", "stalk", "chase", "strike")
            if hostile and clear and not stood:
                stood = True
                self.stand_ground(cid)
                break
            if not closed and time.time() - t0 > 2.8 and x["dist"] > r.get("garden_cat_close_m", 2.8) + 0.3:
                closed = True
                self.a.go(lambda q: self.short_of(q, cid, r.get("garden_cat_close_m", 2.8)), stop=0.35, gait="walk", max_s=6.0, watch=self.hazard_watch)
                continue
            self.a.turn_to(x["p"], ms=260)
            if x["dist"] < 4.8 and st.get("defence_ready") and not stood and time.time() - t0 > 4.2:
                self.s.key("R", hold=80, saw="bluff_cat")
                stood = True
                self.s.mark("garden_cat_bluff", who=x["name"], d=round(x["dist"], 1), react=x.get("react"), hp=round(st.get("health") or 0.0, 3), cargo=bool(st.get("cargo")))
                self.s.idle(2400, saw="after_bluff")
                continue
            self.s.idle(350, saw="watch_cat")
        x = self.s.animal(cid)
        self.s.mark("garden_cat_end", who=x and x["name"], d=x and round(x["dist"], 1), react=x and x.get("react"), hp=round((self.s.state() or {}).get("health") or 0.0, 3), cargo=bool((self.s.state() or {}).get("cargo")))
        self.s.zoom(1.0)

    def gardens(self):
        self.beat("gardens")
        self.home_den()
        if "garden_stops" not in self.route:
            self.route = {**self.route, **garden_site(self, self.s.state())}
        r = self.route
        self.s.mark("garden_site", stops=[(g["tag"], [round(v, 1) for v in g["p"]]) for g in r.get("garden_stops", [])], proof=(r.get("fence_proof") or {}).get("target"))
        self.s.zoom(1.0)
        for stop in r.get("garden_stops", []):
            p = stop["p"]
            res = self.travel(p, stop=stop.get("stop", 1.1), gait=stop.get("gait", "walk"), max_s=stop.get("max_s", 35.0), pause_every=stop.get("pause_m", 0.0), scan="sniff" if stop.get("scan") else False, wild=bool(r.get("wildlife_stop")))
            st = self.s.state()
            self.s.mark(stop.get("tag", "garden_wp"), at=[round(v, 1) for v in st["pos"]], r=res, d=round(dist(st["pos"], p), 1))
            if stop.get("arm"):
                self.s.zoom(stop["arm"])
            if stop.get("look"):
                self.s.view(bearing(st["pos"], stop["look"]), stop.get("pitch", -8.0), ms=stop.get("turn_ms", 650))
            elif stop.get("pitch") is not None:
                self.s.view(None, stop["pitch"], ms=500)
            if stop.get("sniff_ms", 0) > 0:
                self.s.hold("V", stop["sniff_ms"], saw=stop.get("tag", "garden_sniff"))
            if stop.get("hold_ms", 0) > 0:
                self.s.idle(stop["hold_ms"], saw=stop.get("tag", "garden_hold"))
            if stop.get("arm"):
                self.s.zoom(1.0)
        self.fence_proof()
        for stop in r.get("garden_post_fence_stops", []):
            res = self.travel(stop["p"], stop=stop.get("stop", 1.1), gait=stop.get("gait", "walk"), max_s=stop.get("max_s", 28.0))
            st = self.s.state()
            self.s.mark(stop.get("tag", "garden_post_wp"), at=[round(v, 1) for v in st["pos"]], r=res, d=round(dist(st["pos"], stop["p"]), 1))
            if stop.get("look"):
                self.s.view(bearing(st["pos"], stop["look"]), stop.get("pitch", -8.0), ms=650)
            if stop.get("hold_ms", 0) > 0:
                self.s.idle(stop["hold_ms"], saw=stop.get("tag", "garden_hold"))
        wild_n = r.get("garden_wild_n", 0)
        if wild_n > 0:
            skip = set(r.get("garden_wild_skip", []))
            stop_m = r.get("garden_wild_stop_m", 3.2)
            seen_kinds = set()
            seen_ids = set()
            for _ in range(wild_n * 3):
                if len(seen_kinds) >= wild_n:
                    break
                st = self.s.state()
                cands = [a for a in self.community(st, r.get("garden_wild_m", 38.0)) if a["kind"] not in BIRDS and a["kind"] not in skip and a["id"] not in seen_ids and (a["kind"] not in seen_kinds or not r.get("garden_one_per_kind", True))]
                cands.sort(key=lambda a: (a.get("speed", 0) > 1.8, not self.world.clear(st["pos"], a["p"]), a["dist"]))
                if not cands:
                    break
                a = cands[0]
                seen_ids.add(a["id"])
                for _ in range(3):
                    st = self.s.state()
                    x = self.s.animal(a["id"], st)
                    if not x or x["dist"] <= stop_m + 0.8 and self.world.clear(st["pos"], x["p"]):
                        break
                    target = self.world.open_spot(x["p"], st["pos"], stop_m) or self.short_of(st, a["id"], stop_m)
                    res = self.a.go(target, stop=0.6, gait="walk", max_s=r.get("garden_wild_go_s", 16.0), watch=self.hazard_watch)
                    if isinstance(res, tuple) and res[0] == "person":
                        self.give_way(res[1], target)
                        continue
                    break
                st = self.s.state()
                x = self.s.animal(a["id"], st)
                if not x:
                    continue
                if not self.world.clear(st["pos"], x["p"]):
                    alt = self.world.open_spot(x["p"], st["pos"], stop_m)
                    if alt:
                        self.a.go(alt, stop=0.6, gait="walk", max_s=10.0, watch=self.hazard_watch)
                        st = self.s.state()
                        x = self.s.animal(a["id"], st) or x
                seen_kinds.add(x["kind"])
                self.s.crouch(True)
                self.s.zoom(r.get("garden_wild_arm", 1.0))
                self.a.turn_to(x["p"], ms=550)
                self.s.mark("garden_wild", who=x["name"], kind=x["kind"], d=round(x["dist"], 1), p=[round(v, 1) for v in x["p"]], spd=round(x.get("speed", 0), 2), clear=self.world.clear(st["pos"], x["p"]), react=x.get("react"))
                self.frame_on(x["id"], r.get("garden_wild_s", 4.5), pitch=r.get("garden_wild_pitch", -10.0))
            self.s.zoom(1.0)
        self.cat_encounter()
        if "garden_end_spot" not in r:
            self.route = r = {**r, **garden_end(self, self.s.state())}
        if r.get("garden_end_spot"):
            self.travel(r["garden_end_spot"], stop=1.0, gait="walk", max_s=r.get("garden_end_max_s", 22.0))
        st = self.s.state()
        self.s.crouch(True)
        self.s.zoom(r.get("garden_end_arm", 1.15))
        if r.get("garden_end_look"):
            self.s.view(bearing(st["pos"], r["garden_end_look"]), r.get("garden_end_pitch", -6.0), ms=1200)
        self.s.idle(r.get("garden_end_hold_ms", 2600), saw="garden_close")
        st = self.s.state()
        self.s.mark("garden_close", pos=[round(v, 1) for v in st["pos"]], stash=st.get("home_den_stash"), home=st.get("home_den"), hp=round(st.get("health") or 0.0, 3))
        self.s.zoom(1.0)
