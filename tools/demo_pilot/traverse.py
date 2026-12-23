import math
import time

from .session import bearing, dist


class Traverse:
    def rc_travel(self, goal, stop=1.0, gait="walk", max_s=45.0):
        goal = list(goal[:2])
        t_end = time.time() + max_s
        res = "timeout"
        while time.time() < t_end and self.s.alive():
            res = self.a.go(goal, stop=stop, gait=gait, max_s=max(3.0, t_end - time.time()), watch=self.rc_threat)
            if not isinstance(res, tuple):
                break
            self.rc_react(res, goal)
        self.s.crouch(False)
        return res

    def rc_fence(self, near, far, tag="fence", perch_ms=None, looks=(), walk_to=True):
        r = self.route
        if walk_to:
            self.rc_travel(near, stop=0.45, gait="walk", max_s=30.0)
        self.s.crouch(False)
        st = self.s.state()
        ln = dist(near, far) or 1.0
        n = [(far[0] - near[0]) / ln, (far[1] - near[1]) / ln]
        hit = self.world.fence_hit(st["pos"], far) or self.world.fence_hit(near, far)
        mid = hit[1] if hit else [(near[0] + far[0]) * 0.5, (near[1] + far[1]) * 0.5]
        side = lambda q: (q["pos"][0] - mid[0]) * n[0] + (q["pos"][1] - mid[1]) * n[1] - 0.25
        yaw = bearing(st["pos"], far)
        self.s.view(yaw, r.get("fence_pitch", -4.0), ms=420)
        self.s.idle(r.get("fence_eye_ms", 500), saw=f"{tag}_eye")
        last = None
        for _ in range(12):
            self.s.hold("W", 250, saw=f"{tag}_press")
            p = self.s.state()["pos"]
            if last is not None and dist(p, last) < 0.03:
                break
            last = p
        best = 0.0
        top = r.get("fence_top_m", 1.3)
        for attempt in range(4):
            self.s.hold("W+SPACE", 300, saw=f"{tag}_grab")
            for _ in range(10):
                self.s.hold("W", 220, saw=f"{tag}_up")
                st = self.s.state()
                best = max(best, self.rc_lift(st))
                if self.rc_lift(st) >= top or side(st) > 0.0:
                    break
            if best >= 0.4:
                break
            self.s.view(yaw, r.get("fence_pitch", -4.0), ms=200)
            self.s.hold("W", 400, saw=f"{tag}_press")
        st = self.s.mark(f"{tag}_top", lift=round(self.rc_lift(), 2), best=round(best, 2))
        if best >= 0.4 and self.rc_lift(st) >= 0.4:
            self.s.crouch(True)
            for dyaw, pitch, ms in looks:
                self.s.view(yaw + dyaw, pitch, ms=ms)
                self.s.idle(r.get("fence_look_ms", 900), saw=f"{tag}_look")
            self.s.idle(perch_ms if perch_ms is not None else r.get("fence_perch_ms", 1200), saw=f"{tag}_perch")
            self.s.view(yaw, r.get("fence_pitch", -4.0), ms=500)
            self.s.crouch(False)
        for _ in range(12):
            st = self.s.state()
            if side(st) > 0.0 and self.rc_lift(st) < 0.2:
                break
            self.s.hold("W", 350, saw=f"{tag}_over")
        st = self.s.state()
        ok = side(st) > 0.0 and self.rc_lift(st) < 0.3
        self.s.mark(f"{tag}_crossed" if ok else f"{tag}_not_crossed", lift=round(self.rc_lift(st), 2), best=round(best, 2))
        return ok

    def rc_kerb(self, st, road, tag):
        r = self.route
        self.s.set_nav(None)
        self.s.crouch(True)
        yaw = self.a.heading(st)
        self.s.mark(f"{tag}_kerb", road=road)
        self.s.view(yaw - r.get("kerb_look_deg", 70.0), -4.0, ms=700)
        self.s.idle(r.get("kerb_look_ms", 900), saw="look_left")
        self.s.view(yaw + r.get("kerb_look_deg", 70.0), -4.0, ms=1000)
        self.s.idle(r.get("kerb_look_ms", 900), saw="look_right")
        self.s.view(yaw, -6.0, ms=600)
        self.s.crouch(False)

    def rc_trek(self, goal, stop=1.2, gait="walk", max_s=120.0, tag="trek", until=None, quiet=False):
        goal = list(goal[:2])
        t_end = time.time() + max_s
        res = "timeout"
        fences = 0
        kerbs = {}
        crossing = [0.0]

        def barred(q):
            hz = self.rc_threat(q)
            if hz:
                return hz
            if until and until(q):
                return ("until", None)
            if self.rc_lift(q) > 0.3:
                return None
            pos = q["pos"]
            wp = q.get("nav_waypoint")
            if wp:
                hit = self.world.fence_hit(pos, wp)
                if hit and dist(pos, hit[1]) < self.route.get("fence_see_m", 2.2):
                    return ("fence", hit)
                d = dist(pos, wp) or 1.0
                ahead = [pos[0] + (wp[0] - pos[0]) * min(1.0, 2.6 / d), pos[1] + (wp[1] - pos[1]) * min(1.0, 2.6 / d)]
                on, nxt = self.world.road_at(pos), self.world.road_at(ahead)
                if nxt and not on and time.time() > crossing[0] and time.time() > kerbs.get(nxt, 0.0):
                    return ("kerb", nxt)
                if on and time.time() > crossing[0]:
                    return ("road", on)
                if not on and crossing[0] and time.time() < crossing[0] and time.time() > crossing[1]:
                    return ("across", None)
            return None
        crossing.append(0.0)
        while time.time() < t_end and self.s.alive():
            now_gait = self.route.get("road_gait", "trot") if time.time() < crossing[0] else gait
            res = self.a.go(goal, stop=stop, gait=now_gait, max_s=max(3.0, t_end - time.time()), watch=barred)
            if not isinstance(res, tuple):
                if res == "stuck" and fences < 12 and time.time() < t_end:
                    st, wp = self.s.waypoint(goal)
                    self.s.set_nav(None)
                    d = dist(st["pos"], wp) or 1.0
                    far = [st["pos"][0] + (wp[0] - st["pos"][0]) * 2.4 / d, st["pos"][1] + (wp[1] - st["pos"][1]) * 2.4 / d]
                    self.s.mark(f"{tag}_blocked", wp=[round(v, 1) for v in wp])
                    fences += 1
                    self.rc_fence(st["pos"], far, tag=f"{tag}_climb", walk_to=False)
                    continue
                break
            if res[0] == "until":
                res = "until"
                break
            if res[0] == "kerb":
                kerbs[res[1]] = time.time() + 25.0
                self.rc_kerb(self.s.state(), res[1], tag)
                crossing[0] = time.time() + self.route.get("road_cross_s", 9.0)
                crossing[1] = time.time() + 1.5
                continue
            if res[0] == "road":
                crossing[0] = time.time() + self.route.get("road_cross_s", 9.0)
                crossing[1] = time.time() + 1.0
                continue
            if res[0] == "across":
                crossing[0] = 0.0
                continue
            if res[0] == "fence":
                _, at, seg, h = res[1]
                st = self.s.state()
                c, d2 = seg
                vx, vy = d2[0] - c[0], d2[1] - c[1]
                ln = math.hypot(vx, vy) or 1.0
                nx, ny = -vy / ln, vx / ln
                if (st["pos"][0] - at[0]) * nx + (st["pos"][1] - at[1]) * ny > 0.0:
                    nx, ny = -nx, -ny
                near = [at[0] - nx * 1.1, at[1] - ny * 1.1]
                far = [at[0] + nx * 1.3, at[1] + ny * 1.3]
                fences += 1
                self.s.mark(f"{tag}_fence", at=[round(v, 1) for v in at], h=h)
                self.rc_fence(near, far, tag=f"{tag}_fence")
                continue
            self.rc_react(res, goal)
        self.s.crouch(False)
        if not quiet:
            st = self.s.state()
            self.s.mark(f"{tag}_end", r=str(res), d=round(dist(st["pos"], goal), 1), fences=fences)
        return res

    def rc_step(self, p, stop=0.35, steps=10, step_ms=600, keys="W"):
        for _ in range(steps):
            st = self.s.state()
            d = dist(st["pos"], p)
            if d <= stop:
                return True
            self.a.turn_to(p, ms=240)
            self.s.hold(keys, int(min(step_ms, max(150, d / 1.3 * 1000))), saw="step")
        return dist(self.s.state()["pos"], p) <= stop + 0.3

    def rc_grab(self, face, tag, first_ms=320, step_ms=200, tries=12):
        d0 = dist(self.s.state()["pos"], face)
        for k in range(tries):
            self.s.hold("W", first_ms if k == 0 else step_ms, saw=f"{tag}_press")
            d1 = dist(self.s.state()["pos"], face)
            if d0 - d1 < 0.03:
                break
            d0 = d1
        self.s.hold("W+SPACE", 350, saw=f"{tag}_grab")

    def rc_climb(self, stand, face, top, tag="climb", done=None, max_s=16.0):
        best = 0.0
        for attempt in range(4):
            self.rc_travel(stand, stop=0.3, gait="walk", max_s=20.0)
            self.s.crouch(False)
            self.a.turn_to(face, ms=320)
            self.s.view(bearing(self.s.state()["pos"], face), self.route.get("climb_pitch", 4.0), ms=250)
            self.rc_grab(face, tag)
            t_end = time.time() + max_s
            low = 0
            while time.time() < t_end and self.s.alive():
                self.s.hold("W", 450, saw=f"{tag}_up")
                st = self.s.state()
                lift = self.rc_lift(st)
                best = max(best, lift)
                if (done and done(st)) or lift >= top:
                    self.s.mark(f"{tag}_up", lift=round(lift, 2), attempt=attempt)
                    return lift
                low = low + 1 if lift < 0.4 else 0
                if low >= 4:
                    break
            self.s.mark(f"{tag}_miss", lift=round(self.rc_lift(), 2), best=round(best, 2), attempt=attempt)
            if self.rc_lift() > 1.0:
                self.rc_down(face, tag=f"{tag}_retry")
            self.s.hold("S", 600, saw=f"{tag}_back")
        return best

    def rc_down(self, face, tag="down", max_s=20.0):
        self.s.view(bearing(self.s.state()["pos"], face), -8.0, ms=700)
        z0 = self.s.state()["z"]
        t_end = time.time() + max_s
        self.s.hold("S", 450, saw=f"{tag}_start")
        still = 0
        nudges = 0
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            if self.rc_lift(st) < 0.1:
                break
            still = still + 1 if abs(st["z"] - z0) < 0.05 else 0
            z0 = st["z"]
            if still >= 3:
                nudges += 1
                self.s.view(bearing(st["pos"], face), -8.0, ms=250)
                if nudges >= 3 and self.rc_lift(st) < 1.0 and not st.get("cargo"):
                    self.s.hold("Q", 450, saw=f"{tag}_let_go")
                else:
                    self.s.hold("S", 450, saw=f"{tag}_again")
                still = 0
            else:
                self.s.idle(300, saw=tag)
        self.s.hold("S", 350, saw=f"{tag}_step_off")
        st = self.s.mark(f"{tag}_done", lift=round(self.rc_lift(), 2))
        return self.rc_lift(st) < 0.3
