import math
import time

from .session import bearing, dist, is_cat, is_dog, norm_deg

GAIT_SPEED = {"sneak": 1.1, "walk": 1.8, "trot": 3.4}
HOSTILE = {"chase", "strike", "stalk", "warn", "bark"}
NOTICE = {"look", "recoil", "shoo", "warn"}


class Animal:
    def __init__(self, s):
        self.s = s
        self.turn_rate = (7.0, 1100)
        self.go_turn = (4.5, 700)
        self.unstick_ms = 300

    def heading(self, st):
        boom = st.get("boom") or [0, 0, 0, 0]
        return (st["yaw_deg"] + (boom[1] if len(boom) > 1 else 0.0)) % 360.0

    def dogs(self, st, outdoor=True):
        return sorted([a for a in st.get("near_animals", []) if is_dog(a) and not (outdoor and a.get("indoor"))], key=lambda a: a["dist"])

    def chasers(self, st, within=14.0):
        me = self.s.me
        return [a for a in st.get("near_animals", []) if a["dist"] <= within and a.get("react") and a["react"][1] == me and a["react"][0] in HOSTILE and not a.get("sprayed")]

    def watchers(self, st, within=14.0):
        me = self.s.me
        return [p for p in st.get("near_people", []) if p["dist"] <= within and p.get("react") and p["react"][1] == me and p["react"][0] in NOTICE]

    def hazards(self, st):
        out = [("person", p) for p in st.get("near_people", [])]
        out += [("dog", a) for a in st.get("near_animals", []) if (is_dog(a) or is_cat(a)) and not a.get("indoor") and not a.get("sprayed")]
        return out

    def nearest_hazard(self, st, p=None, kinds=("person", "dog")):
        p = p or st["pos"]
        best = (999.0, None)
        for k, h in self.hazards(st):
            if k in kinds:
                d = dist(p, h["p"])
                if d < best[0]:
                    best = (d, h)
        return best

    def turn_to(self, p, ms=None, frac=1.0):
        st = self.s.state()
        d = norm_deg(bearing(st["pos"], p) - self.heading(st)) * frac
        if abs(d) > 2.0:
            self.s.look(d, ms=ms or int(min(self.turn_rate[1], max(260, abs(d) * self.turn_rate[0]))))
        return d

    def gait_for(self, st, gait):
        if gait not in ("auto", "auto_fast", "auto_brisk"):
            return gait
        d, _ = self.nearest_hazard(st)
        if gait == "auto_brisk":
            return "sneak" if d < 6.0 else "walk"
        if gait == "auto_fast":
            return "sneak" if d < 6.0 else ("walk" if d < 14.0 else "trot")
        return "sneak" if d < 9.0 else "walk"

    def go(self, goal, stop=1.2, gait="sneak", max_s=40.0, watch=None, pause_every=0.0, scan=False):
        goal_fn = goal if callable(goal) else (lambda st: goal)
        t0 = time.time()
        nav_goal = None
        hist = []
        last_pos = None
        since_pause = 0.0
        side = 1
        unsticks = 0
        result = "timeout"
        while time.time() - t0 < max_s and self.s.alive():
            st = self.s.state()
            if watch:
                r = watch(st)
                if r:
                    result = r
                    break
            g = goal_fn(st)
            if g is None:
                result = "lost"
                break
            if nav_goal is None or dist(nav_goal, g) > 0.5:
                self.s.set_nav(g)
                nav_goal = g
                time.sleep(0.12)
                st = self.s.state()
            pos = st["pos"]
            d = dist(pos, g)
            if d <= stop:
                result = "arrived"
                break
            now = time.time()
            if last_pos is not None:
                since_pause += dist(pos, last_pos)
            last_pos = pos
            hist.append((now, d))
            old = [h for h in hist if now - h[0] >= 1.8]
            if old and old[-1][1] - d < 0.35:
                unsticks += 1
                if unsticks >= 6:
                    result = "stuck"
                    break
                ang = side * min(135.0, 75.0 + 20.0 * unsticks)
                side = -side
                self.s.crouch(False)
                if unsticks % 2 == 1:
                    self.s.cmd([{"op": "hold", "keys": "S", "ms": 650}, {"op": "look", "dx": ang / 0.15, "dy": 0.0, "ms": self.unstick_ms}, {"op": "hold", "keys": "W", "ms": 800}], saw="unstick")
                else:
                    self.s.cmd([{"op": "look", "dx": ang / 0.15, "dy": 0.0, "ms": self.unstick_ms}, {"op": "hold", "keys": "W", "ms": 850}], saw="unstick")
                hist.clear()
                continue
            g_now = self.gait_for(st, gait)
            self.s.note(label="go", pos=[round(v, 2) for v in pos], goal=[round(v, 2) for v in g], wp=st.get("nav_waypoint"), gait=g_now)
            self.s.crouch(g_now == "sneak")
            if pause_every and since_pause >= pause_every and d > stop + 2.0:
                since_pause = 0.0
                if scan == "sniff":
                    self.s.cmd([{"op": "hold", "keys": "V", "ms": 1300, "look_dx": 14.0 * side / 0.15}], saw="sniff")
                    side = -side
                elif scan:
                    self.s.cmd([{"op": "look", "dx": 18.0 * side / 0.15, "dy": 0.0, "ms": 450},
                                {"op": "sleep", "ms": 300},
                                {"op": "look", "dx": -18.0 * side / 0.15, "dy": 0.0, "ms": 420}], saw="scan")
                    side = -side
                else:
                    self.s.idle(550, saw="listen")
                hist.clear()
                continue
            wp = st.get("nav_waypoint") or g
            dy = norm_deg(bearing(pos, wp) - self.heading(st))
            if abs(dy) > 65.0:
                self.s.look(dy * 0.9, ms=int(min(self.go_turn[1], max(260, abs(dy) * self.go_turn[0]))))
                continue
            speed = GAIT_SPEED[g_now]
            cap = 300 if any(a["dist"] < 16.0 for a in self.dogs(st)) else 800
            ms = int(min(cap, max(220, (min(d - stop * 0.6, dist(pos, wp) + 0.8)) / speed * 1000)))
            keys = "W+SHIFT" if g_now == "trot" else "W"
            self.s.cmd([{"op": "hold", "keys": keys, "ms": ms, "look_dx": dy * 0.9 / 0.15}], saw=f"go_{g_now}", early=0.1)
        self.s.set_nav(None)
        return result

    def back_off(self, frm, metres=4.0, gait="walk", max_s=6.0):
        st = self.s.state()
        away = bearing(frm, st["pos"])
        g = [st["pos"][0] + math.sin(math.radians(away)) * metres, st["pos"][1] + math.cos(math.radians(away)) * metres]
        return self.go(g, stop=0.8, gait=gait, max_s=max_s)

    def duel(self, dog_id, max_s=18.0, close_m=2.6, wait_bite_s=1.8, hover_s=3.0):
        stomped = False
        presses = []
        sprayed_at = None
        bitten_at = None
        close_since = None
        hover_since = None
        bitten = 0
        hp = (self.s.state() or {}).get("health") or 1.0
        last_turn = 0.0
        prev = None
        v = 0.0
        t0 = time.time()
        self.s.crouch(False)
        while time.time() - t0 < max_s and self.s.alive():
            st = self.s.state()
            dg = self.s.animal(dog_id, st)
            if dg is None:
                return "gone" if sprayed_at is None else "sprayed"
            now = time.time()
            h = st.get("health") or hp
            if h < hp - 0.005:
                bitten += 1
                bitten_at = now
                self.s.mark("bitten", dog_d=round(dg["dist"], 1), hp=round(h, 3))
            hp = h
            if dg.get("sprayed"):
                if sprayed_at is None:
                    sprayed_at = now
                    self.s.mark("dog_sprayed", dog=dg["name"], dog_d=round(dg["dist"], 1), bitten=bitten, presses=len(presses))
                if now - last_turn > 0.3:
                    self.turn_to(dg["p"], ms=240)
                    last_turn = time.time()
                if now - sprayed_at > 3.8:
                    return "sprayed"
                time.sleep(0.08)
                continue
            d = dg["dist"]
            ready = st.get("defence_ready")
            if prev is not None and now - prev[0] > 0.05:
                v = 0.6 * v + 0.4 * (prev[1] - d) / (now - prev[0])
            prev = (now, d)
            close_since = (close_since or now) if d <= close_m else None
            hover_since = (hover_since or now) if 3.2 <= d <= 7.5 and v < 0.4 else None
            last_press = presses[-1] if presses else 0.0
            if ready and now - last_press > 1.6 and len(presses) < 3:
                why = None
                if bitten_at and now - bitten_at > 1.3 and d <= 5.0:
                    why = "after_bite"
                elif close_since and now - close_since > wait_bite_s and not bitten:
                    why = "close"
                elif hover_since and now - hover_since > hover_s and not stomped:
                    why = "stomp"
                if why:
                    self.s.key("R", hold=60, saw=why)
                    presses.append(time.time())
                    stomped = stomped or why == "stomp"
                    self.s.mark("defend_key", why=why, dog_d=round(d, 1), v=round(v, 2), bitten=bitten, react=dg.get("react"))
                    continue
            if now - last_turn > 0.3:
                self.turn_to(dg["p"], ms=160)
                last_turn = time.time()
            time.sleep(0.03)
        return "timeout"
