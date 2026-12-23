import math
import time

from .session import away, bearing, dist, is_cat, is_dog, seg_dist


class Caution:
    def rc_lift(self, st=None):
        st = st or self.s.state()
        return st["z"] - st["ground_z"]

    def rc_who(self, kind, tid, st=None):
        return self.s.person(tid, st) if kind == "person" else self.s.animal(tid, st)

    def rc_threat(self, st):
        r = self.route
        me = self.s.me
        now = time.time()
        self.rc_seen = getattr(self, "rc_seen", {})
        hp = st.get("health") or 0.0
        if hp < getattr(self, "rc_hp", hp) - 0.03:
            self.s.mark("hurt", was=round(self.rc_hp, 3), now=round(hp, 3), boom=st.get("boom"))
        self.rc_hp = hp
        if self.rc_lift(st) > r.get("safe_lift", 2.0):
            return None
        for x in sorted(st.get("near_animals", []), key=lambda x: x["dist"]):
            if x.get("indoor") or now < self.rc_seen.get(x["id"], 0.0):
                continue
            mine = bool(x.get("react")) and x["react"][1] == me and x["react"][0] in ("chase", "strike", "warn", "stalk")
            if is_dog(x) and mine and x["react"][0] in ("chase", "strike", "stalk") and x["dist"] < r.get("flee_m", 24.0) and now >= getattr(self, "rc_fled", {}).get(x["id"], 0.0):
                return ("flee", x["id"])
            if (is_cat(x) or is_dog(x)) and mine and x["react"][0] in ("chase", "strike") and x["dist"] < r.get("stand_m", 5.0):
                return ("stand", x["id"])
            calm = (x.get("speed") or 0.0) < 0.3 and not (x.get("react") and x["react"][1] == me)
            if is_cat(x) and x["dist"] < (r.get("cat_still_m", r.get("still_keep_m", 3.0)) if calm else r.get("cat_keep_m", 8.0)):
                return ("cat", x["id"])
            tame = x["id"] in getattr(self, "rc_fled", {})
            if is_dog(x) and (x["dist"] < (r.get("still_keep_m", 3.0) if calm and tame else r.get("dog_still_m", r.get("still_keep_m", 3.0)) if calm else r.get("dog_keep_m", 7.0)) or (mine and x["dist"] < 16.0)):
                return ("dog", x["id"])
        for p in sorted(st.get("near_people", []), key=lambda p: p["dist"]):
            busy = (p.get("speed") or 0.0) > 0.3 or (p.get("react") and p["react"][1] == me)
            if p["dist"] < (r.get("person_keep_m", 5.0) if busy else r.get("still_keep_m", 3.0)) and now >= self.rc_seen.get(-p["id"], 0.0):
                return ("person", p["id"])
        return None

    def rc_give_ground(self, kind, tid, goal=None):
        r = self.route
        st = self.s.state()
        x = self.rc_who(kind, tid, st)
        key = -tid if kind == "person" else tid
        self.rc_seen[key] = time.time() + r.get("again_s", 5.0)
        if not x:
            return
        keep = r.get(f"{kind}_keep_m", 6.0)
        if kind != "person" and (x.get("speed") or 0.0) < 0.3 and not (x.get("react") and x["react"][1] == self.s.me):
            keep = r.get("cat_still_m", r.get("still_keep_m", 3.0)) if kind == "cat" else r.get("still_keep_m", 3.0) if tid in getattr(self, "rc_fled", {}) else r.get("dog_still_m", r.get("still_keep_m", 3.0))
        self.s.mark("give_ground", what=kind, who=x.get("name"), d=round(x["dist"], 1), speed=x.get("speed"), react=x.get("react"), at=[round(v, 1) for v in x["p"]])
        if goal and (x.get("speed") or 0.0) < 0.3 and (dist(goal, x["p"]) < keep or (kind == "dog" and seg_dist(x["p"], st["pos"], goal) < keep)):
            t0 = time.time()
            while kind == "dog" and time.time() - t0 < r.get("dog_wait_s", 40.0) and self.s.alive():
                y = self.rc_who(kind, tid)
                if not y or (dist(goal, y["p"]) >= keep and seg_dist(y["p"], self.s.state()["pos"], goal) >= keep):
                    return
                if y.get("react") and y["react"][1] == self.s.me and y["react"][0] in ("chase", "strike", "stalk"):
                    return
                if y["dist"] < keep:
                    self.s.crouch(False)
                    self.a.go(away(y["p"], self.s.state()["pos"], keep + 2.0 - y["dist"]), stop=0.8, gait="walk", max_s=4.0)
                self.s.crouch(True)
                self.a.turn_to(y["p"], ms=300)
                self.s.idle(400, saw="dog_in_the_way")
            self.s.crouch(False)
            self.rc_seen[key] = time.time() + r.get("brave_s", 60.0)
            self.s.mark("no_way_round", what=kind, who=x.get("name"), goal_d=round(dist(goal, x["p"]), 1))
            return
        hot = bool(x.get("react")) and x["react"][1] == self.s.me and x["react"][0] in ("chase", "strike", "warn", "stalk")
        self.s.crouch(False)
        if kind in ("cat", "dog"):
            near = r.get(f"{kind}_run_m", 5.5)
            if not goal or seg_dist(x["p"], st["pos"], goal) < keep:
                self.a.go(away(x["p"], st["pos"], max(3.0, keep + 3.0 - x["dist"])), stop=0.8, gait="trot" if hot or x["dist"] < near else "walk", max_s=4.0)
            t0 = time.time()
            while time.time() - t0 < r.get(f"{kind}_pass_s", 16.0) and self.s.alive():
                st = self.s.state()
                y = self.rc_who(kind, tid, st)
                if not y or (y.get("speed") or 0.0) < 0.3 or y["dist"] > keep + 6.0:
                    break
                if y.get("react") and y["react"][1] == self.s.me and y["react"][0] in ("chase", "strike") and y["dist"] < r.get("stand_m", 5.0):
                    self.stand_ground(tid)
                    break
                if y["dist"] < keep:
                    self.s.crouch(False)
                    self.a.go(away(y["p"], st["pos"], 4.0), stop=0.8, gait="trot" if y["dist"] < near else "walk", max_s=3.0)
                else:
                    self.s.crouch(True)
                    self.a.turn_to(y["p"], ms=300)
                    self.s.idle(300, saw=f"{kind}_passing")
            self.s.crouch(False)
            st = self.s.state()
            x = self.rc_who(kind, tid, st)
            if x and goal and (x.get("speed") or 0.0) < 0.3 and seg_dist(x["p"], st["pos"], goal) < keep and x["dist"] < keep + 8.0:
                self.rc_skirt(kind, x, st, goal, keep + 2.0, "trot" if x["dist"] < near else "walk")
            self.rc_seen[key] = time.time() + 3.0
            return
        self.a.go(away(x["p"], st["pos"], r.get("back_m", 4.0)), stop=0.8, gait="trot" if hot else "walk", max_s=4.0)
        self.s.crouch(True)
        self.a.turn_to(x["p"], ms=350)
        t0 = time.time()
        still = 0
        while time.time() - t0 < r.get("yield_s", 14.0) and self.s.alive():
            st = self.s.state()
            x = self.rc_who(kind, tid, st)
            if not x or x["dist"] > keep + 2.5:
                break
            if x["dist"] < keep - 2.0:
                self.s.crouch(False)
                self.a.go(away(x["p"], st["pos"], 4.0), stop=0.8, gait="trot", max_s=3.0)
                self.s.crouch(True)
                continue
            still = still + 1 if (x.get("speed") or 0.0) < 0.2 else 0
            if still >= 8:
                break
            self.a.turn_to(x["p"], ms=300)
            self.s.idle(300, saw="yield")
        self.s.crouch(False)
        st = self.s.state()
        x = self.rc_who(kind, tid, st)
        if x and goal and x["dist"] <= keep + 2.5:
            self.rc_seen[key] = time.time() + 8.0
            self.rc_skirt(kind, x, st, goal, keep + 1.5, "walk")
            self.rc_seen[key] = time.time() + 4.0

    def rc_skirt(self, kind, x, st, goal, radius, gait):
        gx, gy = goal[0] - st["pos"][0], goal[1] - st["pos"][1]
        n = math.hypot(gx, gy) or 1.0
        px, py = -gy / n, gx / n
        side = 1.0 if (st["pos"][0] - x["p"][0]) * px + (st["pos"][1] - x["p"][1]) * py >= 0.0 else -1.0
        w = [x["p"][0] + side * px * radius, x["p"][1] + side * py * radius]
        self.s.mark("skirt", what=kind, who=x.get("name"), via=[round(v, 1) for v in w])
        self.a.go(w, stop=1.5, gait=gait, max_s=9.0)

    def rc_refuge(self, st, dog):
        r = self.route
        pos = st["pos"]
        best = None
        for tx, ty, base in self.world.trunks:
            d = dist(pos, (tx, ty))
            if d <= r.get("refuge_tree_m", 9.0):
                score = d + (5.0 if dist(dog["p"], (tx, ty)) < d else 0.0)
                if best is None or score < best[0]:
                    best = (score, "tree", [tx, ty], base)
        f = self.world.fence_near(pos, r.get("refuge_fence_m", 7.0))
        if f:
            score = f[0] + 0.5 + (5.0 if dist(dog["p"], f[1]) < f[0] else 0.0)
            if best is None or score < best[0]:
                best = (score, "fence", f[1], f[2])
        return best

    def rc_flee(self, did):
        r = self.route
        st = self.s.state()
        dog = self.s.animal(did, st)
        self.rc_fled = getattr(self, "rc_fled", {})
        self.rc_fled[did] = time.time() + 3.0
        if not dog:
            return
        ref = self.rc_refuge(st, dog)
        self.s.set_nav(None)
        self.s.mark("dog_charge", who=dog["name"], d=round(dog["dist"], 1), react=dog.get("react"), speed=dog.get("speed"), refuge=ref and [ref[1], [round(v, 1) for v in ref[2]], round(ref[0], 1)], hp=st.get("health"))
        if not ref or ref[0] > min(r.get("refuge_reach_m", 2.5), dog["dist"] * r.get("refuge_lead", 0.3)):
            hp0 = st.get("health")
            self.stand_ground(did)
            self.rc_fled[did] = time.time() + r.get("fled_again_s", 20.0)
            self.s.mark("stood_ground", who=dog["name"], hp0=hp0, hp=self.s.state().get("health"))
            return
        self.s.crouch(False)
        hp0 = st.get("health")
        if ref[1] == "tree":
            T = ref[2]
            if dist(st["pos"], T) > 1.1:
                self.a.go(T, stop=0.9, gait="trot", max_s=4.0)
            self.s.view(bearing(self.s.state()["pos"], T), 8.0, ms=160)
            self.rc_grab(T, "flee", first_ms=220, step_ms=160, tries=8)
            want = ref[3] + r.get("refuge_perch_m", 0.7)
            t_end = time.time() + 12.0
            low = 0
            while time.time() < t_end and self.s.alive():
                self.s.hold("W", 400, saw="flee_up")
                lift = self.rc_lift()
                if lift >= want:
                    break
                low = low + 1 if lift < 0.4 else 0
                if low >= 3:
                    self.s.view(bearing(self.s.state()["pos"], T), 8.0, ms=160)
                    self.rc_grab(T, "flee", first_ms=220, step_ms=160, tries=8)
                    low = 0
            self.s.mark("treed", lift=round(self.rc_lift(), 2), hp0=hp0, hp=self.s.state().get("health"))
        else:
            q, n = ref[2], ref[3]
            near = [q[0] - n[0] * 0.9, q[1] - n[1] * 0.9]
            far = [q[0] + n[0] * 1.4, q[1] + n[1] * 1.4]
            if dist(st["pos"], near) > 0.8:
                self.a.go(near, stop=0.6, gait="trot", max_s=4.0)
            ok = self.rc_fence(near, far, tag="flee_fence", perch_ms=0, walk_to=False)
            self.s.mark("over_fence", ok=ok, hp0=hp0, hp=self.s.state().get("health"))
        t_end = time.time() + r.get("refuge_wait_s", 30.0)
        calm = 0
        self.s.crouch(True)
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            y = self.s.animal(did, st)
            if not y:
                break
            hot = y.get("react") and y["react"][1] == self.s.me and y["react"][0] in ("chase", "strike", "stalk", "warn", "bark")
            calm = 0 if hot or (y["dist"] < r.get("refuge_clear_m", 9.0) and (y.get("speed") or 0.0) > 0.4) else calm + 1
            if calm >= r.get("refuge_calm_n", 8) or y["dist"] > 22.0:
                break
            lift = self.rc_lift(st)
            self.s.view(bearing(st["pos"], y["p"]), -math.degrees(math.atan2(lift, max(1.2, y["dist"]))) - 4.0, ms=320)
            self.s.idle(350, saw="dog_below")
        y = self.s.animal(did)
        self.s.mark("dog_gave_up", who=dog["name"], d=y and round(y["dist"], 1), react=y and y.get("react"), lift=round(self.rc_lift(), 2), hp=self.s.state().get("health"))
        self.s.crouch(False)
        if ref[1] == "tree" and self.rc_lift() > 0.5:
            self.rc_down(ref[2], tag="refuge_down")
        self.rc_fled[did] = time.time() + r.get("fled_again_s", 20.0)

    def rc_wait_dog(self, point, within, max_s, tag="dog_ahead"):
        fled = getattr(self, "rc_fled", {})
        t_end = time.time() + max_s
        seen = None
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            dogs = sorted([x for x in st.get("near_animals", []) if is_dog(x) and not x.get("indoor") and x["id"] not in fled and dist(x["p"], point) < within], key=lambda x: x["dist"])
            if not dogs:
                break
            d = dogs[0]
            if d.get("react") and d["react"][1] == self.s.me and d["react"][0] in ("chase", "strike", "stalk"):
                self.rc_flee(d["id"])
                break
            if seen is None:
                seen = d["name"]
                self.s.mark(tag, who=d["name"], d=round(d["dist"], 1), at=[round(v, 1) for v in d["p"]], react=d.get("react"))
                self.s.crouch(True)
            self.s.view(bearing(st["pos"], d["p"]), -6.0, ms=350)
            self.s.idle(400, saw=tag)
        if seen is not None:
            self.s.crouch(False)
            st = self.s.state()
            left = [x for x in st.get("near_animals", []) if is_dog(x) and not x.get("indoor") and dist(x["p"], point) < within]
            self.s.mark(f"{tag}_clear" if not left else f"{tag}_stays", who=seen, waited=round(max_s - (t_end - time.time()), 1))
        return seen

    def rc_react(self, hz, goal=None):
        if hz[0] == "flee":
            self.rc_flee(hz[1])
            return
        if hz[0] == "stand":
            self.stand_ground(hz[1])
            self.rc_seen[hz[1]] = time.time() + 2.0
            self.s.crouch(False)
        else:
            self.rc_give_ground(hz[0], hz[1], goal)
