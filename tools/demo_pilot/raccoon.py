import math
import time

from .caution import Caution
from .errands import Errands
from .interact import Interact
from .session import bearing, dist, is_dog, is_wild, seg_dist
from .traverse import Traverse


class Raccoon(Caution, Traverse, Interact, Errands):
    def rc_k(self):
        if getattr(self, "rc_kingdom", None) is None:
            st = self.s.state()
            k = st.get("kingdom")
            self.rc_kingdom = k if k is not None else self.scout.kingdom_at(st["pos"])
            self.rc_seat_at = self.scout.seat(self.rc_kingdom)
            self.s.mark("kingdom", idx=self.rc_kingdom, name=self.rc_seat_at["name"], seat=[round(v, 1) for v in self.rc_seat_at["p"]], seat_d=round(dist(st["pos"], self.rc_seat_at["p"]), 1))
        return self.rc_kingdom

    def rc_seat(self):
        self.rc_k()
        return self.rc_seat_at

    def rc_cred(self, st=None):
        st = st or self.s.state() or {}
        k = self.rc_k()
        return next((c["cred"] for c in st.get("cred_by_kingdom", []) if c["kingdom"] == k), None)

    def rc_onward(self):
        plan = self.rc_plan()
        st = self.s.state()
        return plan["den"]["trunk"] if plan["den"] and st.get("home_den") is None else self.rc_seat()["p"]

    def rc_plan(self):
        if getattr(self, "rc_act", None):
            return self.rc_act
        r = self.route
        st = self.s.state()
        pos = st["pos"]
        seat = self.rc_seat()["p"]
        best = None
        dens = []
        if st.get("home_den") is None:
            vacant = {v["idx"] for v in st.get("vacant_dens", [])}
            dens = self.scout.tree_dens(pos, toward=seat, within=r.get("den_m", 120.0), vacant=vacant)
        for den in dens[:r.get("den_options", 4)]:
            perches = self.scout.perches(pos, toward=den["trunk"], within=r.get("perch_m", 45.0))
            frm = self.scout.descent(perches[0], toward=den["trunk"])["land"] if perches else pos
            hops = self.scout.fence_hops(frm, den["trunk"], within=r.get("hop_m", 35.0))
            cost = den["cost"] + (perches[0]["cost"] if perches else 60.0) + (hops[0]["cost"] if hops else 60.0)
            if best is None or cost < best[0]:
                best = (cost, den, perches)
        self.rc_act = {"den": best[1] if best else None, "perches": best[2] if best else self.scout.perches(pos, toward=seat, within=r.get("perch_m", 45.0))}
        p0 = self.rc_act["perches"][0] if self.rc_act["perches"] else None
        self.s.mark("plan", den=best and [best[1]["id"], best[1]["kind"], [round(v, 1) for v in best[1]["trunk"]]], den_options=[d["id"] for d in dens[:4]],
                    perch=p0 and [p0["id"], [round(v, 1) for v in p0["pipe"]]], perch_options=len(self.rc_act["perches"]))
        return self.rc_act

    def rc_watch_pass(self, lines, max_s, near_m=12.0, clear_m=18.0, min_s=6.0, tag="lane", rest=None):
        r = self.route
        half = r.get("lane_half_m", 4.0)
        segs = [(a, b) for line in lines or [] for a, b in zip(line, line[1:])]
        on_lane = lambda q: bool(segs) and min(seg_dist(q, a, b) for a, b in segs) <= half
        t0 = time.time()
        seen = {}
        closest = None
        last = None
        while time.time() - t0 < max_s and self.s.alive():
            st = self.s.state()
            lift = self.rc_lift(st)
            on = [("person", p) for p in st.get("near_people", []) if on_lane(p["p"]) or p["dist"] <= near_m]
            on += [("dog", x) for x in st.get("near_animals", []) if is_dog(x) and not x.get("indoor") and (x["dist"] <= clear_m or on_lane(x["p"]))]
            on = sorted([o for o in on if o[1]["dist"] <= r.get("lane_see_m", 40.0)], key=lambda o: o[1]["dist"])
            for kind, x in on:
                key = (kind, x["id"])
                if key not in seen:
                    self.s.mark(f"{tag}_sees", what=kind, who=x.get("name"), d=round(x["dist"], 1), at=[round(v, 1) for v in x["p"]], react=x.get("react"), lift=round(lift, 2))
                seen[key] = min(seen.get(key, 99.0), x["dist"])
            if on:
                kind, x = on[0]
                if x["dist"] <= near_m:
                    closest = (kind, x["id"])
                last = time.time()
                self.s.view(bearing(st["pos"], x["p"]), 4.0 - math.degrees(math.atan2(lift + 0.3, max(1.5, x["dist"]))), ms=300)
                self.s.idle(200, saw=f"{tag}_watch")
                moving = [o for o in on if (o[1].get("speed") or 0.0) > 0.3 and o[1]["dist"] <= clear_m]
                if closest and not moving and time.time() - t0 > min_s:
                    break
                continue
            if closest and time.time() - t0 > min_s:
                break
            if not closest and last is None and time.time() - t0 > r.get(f"{tag}_empty_s", max_s):
                break
            if rest and (last is None or time.time() - last > 2.0):
                self.s.view(rest[0], rest[1], ms=700)
            self.s.idle(350, saw=f"{tag}_wait")
        self.s.mark(f"{tag}_watched", seen={f"{k[0]}:{k[1]}": round(v, 1) for k, v in seen.items()}, closest=closest, secs=round(time.time() - t0, 1), lift=round(self.rc_lift(), 2))
        return seen, closest

    def rc_dusk(self):
        self.beat("dusk")
        r = self.route
        st = self.s.state()
        pos = st["pos"]
        plan = self.rc_plan()
        perch = plan["perches"][0] if plan["perches"] else None
        self.s.zoom(r.get("arm", 1.0))
        self.s.view(bearing(pos, self.rc_onward()), r.get("open_pitch", -6.0), ms=700)
        self.s.idle(r.get("title_ms", 1800), saw="title")
        self.s.crouch(True)
        for q in ([perch["lane_at"], perch["pipe"]] if perch else []):
            if q:
                self.s.view(bearing(pos, q), r.get("dusk_pitch", -3.0), ms=r.get("dusk_look_ms", 1100))
                self.s.idle(r.get("dusk_hold_ms", 800), saw="look")
        st = self.s.state()
        self.s.mark("dusk_scene", people=[(p["id"], round(p["dist"], 1), [round(v, 1) for v in p["p"]]) for p in st.get("near_people", []) if p["dist"] < 30.0], dogs=[(x["name"], round(x["dist"])) for x in st.get("near_animals", []) if is_dog(x) and x["dist"] < 40.0])
        self.s.crouch(False)
        if perch and r.get("nook_m", 3.5):
            nook = self.scout.stand_by(perch["stand"], pos, r.get("nook_m", 3.5))
            self.rc_trek(nook, stop=0.6, gait="walk", max_s=r.get("nook_s", 40.0), tag="to_nook")
            self.s.crouch(True)
            rest = (bearing(nook, perch["lane_at"]), r.get("dusk_rest_pitch", -6.0)) if perch["lane_at"] else None
            self.rc_watch_pass(perch["lanes"], r.get("dusk_pass_s", 24.0), near_m=r.get("dusk_near_m", 12.0), clear_m=r.get("dusk_clear_m", 13.0), min_s=r.get("dusk_min_s", 4.0), tag="yard", rest=rest)
            self.s.crouch(False)

    def rc_roof(self):
        self.beat("high_ground")
        r = self.route
        plan = self.rc_plan()
        perch = None
        for cand in plan["perches"][:r.get("perch_tries", 3)]:
            if dist(self.s.state()["pos"], cand["stand"]) > 2.5:
                self.rc_trek(cand["stand"], stop=0.8, gait="walk", max_s=r.get("perch_trek_s", 60.0), tag="to_pipe")
            lift = self.rc_climb(cand["stand"], cand["pipe"], cand["top"], tag="pipe")
            ok = lift >= cand["top"]
            self.mem.note("perch", cand["id"], ok, lift=round(lift, 2))
            if ok:
                perch = cand
                break
            self.s.mark("perch_failed", id=cand["id"], lift=round(lift, 2))
        if not perch:
            self.s.mark("roof_failed", options=len(plan["perches"]))
            return
        self.s.hold("W", 500, saw="onto_roof")
        ok = self.rc_step(perch["roof"], stop=0.4)
        st = self.s.mark("roof_wp", wp=[round(v, 1) for v in perch["roof"]], ok=ok, lift=round(self.rc_lift(), 2))
        self.beat("above_lane")
        self.s.crouch(True)
        base = bearing(st["pos"], perch["lane_at"]) if perch["lane_at"] else self.a.heading(st)
        for dyaw, pitch in r.get("roof_looks", ((0.0, -10.0), (-65.0, -12.0))):
            self.s.view(base + dyaw, pitch, ms=r.get("roof_turn_ms", 1300))
            self.s.idle(r.get("roof_look_ms", 1200), saw="roof_look")
        self.rc_watch_pass(perch["lanes"], r.get("lane_wait_s", 70.0), near_m=r.get("lane_below_m", 14.0), clear_m=r.get("lane_clear_m", 18.0), min_s=r.get("lane_min_s", 8.0), tag="lane", rest=(base, r.get("lane_pitch", -14.0)))
        self.s.crouch(False)
        self.rc_roof_down(perch)

    def rc_roof_down(self, perch):
        r = self.route
        ds = self.scout.descent(perch, toward=self.rc_onward())
        hp0 = self.s.state()["health"]
        self.rc_step(ds["inn"], stop=0.35)
        edge = ds["out"]
        self.a.turn_to(edge, ms=400)
        self.s.view(pitch=r.get("down_pitch", -30.0), ms=300)
        top = self.rc_lift()
        self.s.mark("over_edge", lift=round(top, 2), edge=[round(v, 1) for v in edge])
        t_end = time.time() + r.get("down_s", 16.0)
        while time.time() < t_end and self.s.alive() and self.rc_lift() > top - 0.15:
            self.a.turn_to(edge, ms=200)
            self.s.hold("W", r.get("down_step_ms", 300), saw="edge")
        self.s.look(r.get("down_turn", 180.0), ms=500, wait=False)
        while time.time() < t_end and self.s.alive() and self.rc_lift() > 0.1:
            time.sleep(0.1)
        self.s.idle(r.get("down_land_ms", 700), saw="landed")
        st = self.s.state()
        self.s.mark("roof_down", lift=round(self.rc_lift(st), 2), hp0=hp0, hp=st["health"])

    def rc_hop(self):
        self.beat("fence")
        r = self.route
        hops = self.scout.fence_hops(self.s.state()["pos"], self.rc_onward(), within=r.get("hop_m", 35.0))
        ok = False
        seen = set()
        for hop in hops:
            fence = hop["id"].split("@")[0]
            if fence in seen:
                continue
            if len(seen) >= r.get("hop_tries", 2):
                break
            seen.add(fence)
            self.s.mark("fence_pick", id=hop["id"], near=[round(v, 1) for v in hop["near"]], h=hop["height"])
            ok = self.rc_fence(hop["near"], hop["far"], looks=r.get("fence_looks", ()), perch_ms=r.get("fence_perch_ms"))
            self.mem.note("hop", hop["id"], ok)
            if ok:
                break
        self.s.mark("fence_done", ok=ok, options=len(hops))

    def rc_claim(self, den):
        r = self.route
        trunk = den["trunk"]
        stand = self.scout.stand_by(trunk, self.s.state()["pos"], r.get("trunk_stand_m", 1.2))
        self.rc_trek(stand, stop=0.8, gait="walk", max_s=r.get("den_trek_s", 140.0), tag="to_den")
        st = self.s.state()
        if dist(st["pos"], trunk) > r.get("trunk_reach_m", 3.5):
            self.mem.note("den", den["id"], False, why="unreached")
            self.s.mark("den_unreached", id=den["id"], d=round(dist(st["pos"], trunk), 1))
            return False
        if den["id"] not in {v["idx"] for v in st.get("vacant_dens", [])}:
            self.mem.note("den", den["id"], False, why="taken")
            self.s.mark("den_taken", id=den["id"])
            return False
        self.beat("claim_den")
        self.a.turn_to(trunk, ms=500)
        self.s.view(pitch=r.get("hollow_look_pitch", 18.0), ms=500)
        self.s.idle(1200, saw="look_up")
        need = max(2.5, den["z"] - st["ground_z"])
        claim_at = max(1.5, need - r.get("claim_below_m", 3.0))
        claim = lambda q: self.rc_lift(q) >= claim_at and self.rc_prompt(("claim",), q) is not None
        self.rc_climb(stand, trunk, max(2.0, need - 0.6), tag="trunk", done=claim, max_s=r.get("trunk_s", 30.0))
        self.s.view(pitch=r.get("claim_pitch", 8.0), ms=300)
        got = None
        for _ in range(6):
            got = self.rc_press(("claim",), after=1600, saw="claim")
            if got or self.s.state().get("home_den") is not None:
                break
            self.s.hold("W", 250, saw="trunk_nudge")
        st = self.s.state()
        ok = st.get("home_den") is not None
        self.s.mark("den_claimed" if ok else "claim_failed", id=den["id"], kind=den["kind"], text=got, home=st.get("home_den"), lift=round(self.rc_lift(st), 2), need=round(need, 1), prompts=[p["label"] for p in st.get("prompts", []) + st.get("gaze_prompts", [])])
        self.mem.note("den", den["id"], ok)
        if not ok and self.rc_lift(st) > 0.5:
            self.rc_down(trunk, tag="trunk_down")
        return ok

    def rc_hollow(self):
        self.beat("to_den")
        r = self.route
        st = self.s.state()
        if st.get("home_den") is not None:
            self.s.mark("den_already", home=st.get("home_den"))
            return
        plan = self.rc_plan()
        seat = self.rc_seat()["p"]
        den = None
        for k in range(r.get("den_tries", 3)):
            st = self.s.state()
            vacant = {v["idx"] for v in st.get("vacant_dens", [])}
            dens = self.scout.tree_dens(st["pos"], toward=seat, within=r.get("den_m", 120.0), vacant=vacant)
            planned = plan["den"] and next((d for d in dens if d["id"] == plan["den"]["id"]), None)
            pick = planned if k == 0 and planned else (dens[0] if dens else None)
            if not pick:
                break
            if self.rc_claim(pick):
                den = pick
                break
            self.beat("to_den")
        if not den:
            self.s.mark("no_den")
            return
        trunk = den["trunk"]
        self.s.idle(r.get("claimed_ms", 1800), saw="claimed")
        low = r.get("overlook_lift")
        if low:
            self.s.view(bearing(self.s.state()["pos"], trunk), -8.0, ms=500)
            t_end = time.time() + 20.0
            while time.time() < t_end and self.rc_lift() > low and self.s.alive():
                self.s.hold("S", 300, saw="to_branch")
        self.rc_overlook(seat)
        t_end = time.time() + r.get("tree_wait_s", 30.0)
        waited = None
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            dogs = [x for x in self.a.dogs(st) if dist(x["p"], trunk) < r.get("tree_dog_m", 9.0)]
            if not dogs:
                break
            if waited is None:
                waited = dogs[0]["name"]
                self.s.mark("dog_below", who=waited, d=round(dogs[0]["dist"], 1), react=dogs[0].get("react"), lift=round(self.rc_lift(st), 2))
            self.s.view(bearing(st["pos"], dogs[0]["p"]), -math.degrees(math.atan2(self.rc_lift(st), max(1.0, dogs[0]["dist"]))), ms=400)
            self.s.idle(500, saw="dog_below")
        self.rc_down(trunk, tag="trunk_down")

    def rc_overlook(self, toward):
        self.beat("overlook")
        r = self.route
        lift = self.rc_lift()
        seen = []
        self.s.crouch(True)
        base = bearing(self.s.state()["pos"], toward)
        for dyaw, pitch in r.get("overlook_pans", ((-55.0, -16.0), (25.0, -14.0), (120.0, -14.0))):
            self.s.view(base + dyaw, pitch, ms=900)
            self.s.idle(r.get("overlook_pan_ms", 1100), saw="pan")
        t_end = time.time() + r.get("overlook_s", 22.0)
        while time.time() < t_end and self.s.alive() and len(seen) < r.get("overlook_n", 3):
            st = self.s.state()
            wild = sorted([x for x in st.get("near_animals", []) if is_wild(x) and not x.get("indoor") and x["dist"] < r.get("overlook_m", 45.0) and x["dist"] > 3.0 and x["id"] not in seen and self.world.open_view(st["pos"], x["p"])], key=lambda x: ((x.get("speed") or 0.0) < 0.2, x["dist"]))
            if not wild:
                self.s.idle(600, saw="overlook")
                continue
            x = wild[0]
            seen.append(x["id"])
            self.s.mark("watching", who=x["name"], kind=x["kind"], d=round(x["dist"], 1), speed=x.get("speed"), lift=round(lift, 2))
            t1 = time.time() + r.get("overlook_each_s", 4.0)
            while time.time() < t1 and self.s.alive():
                y = self.s.animal(x["id"])
                if not y:
                    break
                self.s.view(bearing(self.s.state()["pos"], y["p"]), -math.degrees(math.atan2(lift, max(2.0, y["dist"]))), ms=320)
                self.s.idle(250, saw="watch_wild")
        self.s.crouch(False)
        self.s.mark("overlooked", n=len(seen), lift=round(self.rc_lift(), 2))

    def rc_take(self, food):
        r = self.route
        res = self.rc_trek(food, stop=r.get("raid_stop", 1.2), gait="walk", max_s=r.get("raid_trek_s", 90.0), tag="to_scraps")
        st = self.s.state()
        if dist(st["pos"], food) > 2.5:
            self.s.mark("food_unreached", food=food, r=str(res), d=round(dist(st["pos"], food), 1))
            return False
        self.s.sniff_view(1400, yaw=bearing(st["pos"], food), pitch=r.get("raid_pitch", -20.0), saw="sniff_food")
        knocks = 0
        for k in range(10):
            st = self.s.state()
            if st.get("cargo") and st.get("cargo_kind") == "Food":
                return True
            if r.get("raid_knock") and knocks < r.get("raid_knocks", 2):
                got = self.rc_press(("unhook", "knock the"), after=1900, saw="knock_bin")
                if got:
                    knocks += 1
                    self.s.mark("knocked", text=got)
                    continue
            got = self.rc_press(("take a portion",), after=1500, saw="take_food")
            if got:
                self.s.mark("took", text=got, cargo=(self.s.state() or {}).get("cargo"))
                continue
            self.a.turn_to(food, ms=300)
            self.s.view(pitch=r.get("raid_pitch", -20.0) - 6.0 * (k % 2), ms=200)
            if dist(st["pos"], food) > 1.0:
                self.s.hold("W", 180, saw="nudge")
        st = self.s.state()
        if not (st.get("cargo") and st.get("cargo_kind") == "Food"):
            self.s.mark("no_portion", food=food, prompts=[p["label"] for p in st.get("prompts", []) + st.get("gaze_prompts", [])])
        return bool(st.get("cargo")) and st.get("cargo_kind") == "Food"

    def rc_live_food(self, st, kinds, tried, toward=None):
        pos = st["pos"]
        rank = 15.0 if self.route.get("raid_rank") else 0.0
        crowd = [h["p"] for h in st.get("near_people", [])] + [a["p"] for a in st.get("near_animals", []) if is_dog(a) and not a.get("indoor")]
        out = []
        for f in st.get("near_food", []):
            if f["kind"] not in kinds or any(dist(f["p"], p) < 0.8 for p in tried):
                continue
            fid = self.scout.thing_at(f["p"], kinds)
            cost = dist(pos, f["p"]) + (0.6 * (dist(pos, f["p"]) + dist(f["p"], toward) - dist(pos, toward)) if toward else 0.0) + rank * kinds.index(f["kind"])
            cost += (20.0 if self.world.road_within(f["p"], 2.0) else 0.0) + (self.mem.weight("food", fid) if fid is not None else 0.0)
            cost += self.route.get("raid_crowd_cost_m", 18.0) * sum(1 for q in crowd if seg_dist(q, pos, f["p"]) < self.route.get("raid_crowd_m", 6.0))
            if cost < 1.0e5:
                out.append({"id": fid, "p": list(f["p"]), "kind": f["kind"], "cost": cost})
        return sorted(out, key=lambda c: c["cost"])

    def rc_raid(self):
        self.beat("raid")
        r = self.route
        st = self.s.state()
        if st.get("cargo") and st.get("cargo_kind") == "Food":
            self.rc_hauling = st["cargo"]
            return self.rc_stash()
        if st.get("cargo"):
            self.s.mark("still_carrying", cargo=st.get("cargo"), kind=st.get("cargo_kind"))
        seat = self.rc_seat()["p"]
        kinds = tuple(r.get("raid_kinds", ("home_bin", "pet_bowl")))
        see = r.get("food_see_m", 44.0)
        tried = []
        takes = 0
        t_end = time.time() + r.get("raid_s", 260.0)
        while time.time() < t_end and self.s.alive() and takes < r.get("raid_tries", 4):
            st = self.s.state()
            pos = st["pos"]
            live = self.rc_live_food(st, kinds, tried, seat)
            if live:
                food = live[0]
                tried.append(food["p"])
                takes += 1
                self.s.mark("food_pick", id=food["id"], kind=food["kind"], at=food["p"], d=round(dist(pos, food["p"]), 1), live=len(live))
                ok = self.rc_take(food["p"])
                if food["id"] is not None:
                    self.mem.note("food", food["id"], ok)
                if ok:
                    self.s.mark("scraps", food=food["p"], kind=food["kind"], cargo=self.s.state().get("cargo"))
                    self.s.idle(900, saw="scraps")
                    self.rc_hauling = self.s.state().get("cargo") or 0
                    return self.rc_stash()
                continue
            for c in self.scout.foods(pos, kinds=kinds, within=see - 2.0):
                self.mem.note("food", c["id"], False, why="empty")
            far = self.scout.foods(pos, toward=seat, kinds=kinds, within=r.get("raid_m", 90.0), rank=bool(r.get("raid_rank")))
            if not far:
                break
            self.s.mark("food_scout", id=far[0]["id"], kind=far[0]["kind"], at=far[0]["p"], d=round(dist(pos, far[0]["p"]), 1), options=len(far))
            self.rc_trek(far[0]["p"], stop=see - 8.0, gait="walk", max_s=min(r.get("raid_near_s", 150.0), max(5.0, t_end - time.time())), tag="to_yards",
                         until=lambda q: bool(self.rc_live_food(q, kinds, tried, seat)))
        self.s.mark("no_scraps", tried=tried, prompts=[p["label"] for p in self.s.state().get("prompts", [])])
        return False

    def rc_kin(self, st, within):
        k = self.rc_k()
        return sorted([x for x in st.get("near_animals", []) if x.get("kingdom") == k and not x.get("indoor") and x["dist"] <= within and is_wild(x)], key=lambda x: x["dist"])

    def rc_stash(self):
        self.beat("stash")
        r = self.route
        seat = self.rc_seat()["p"]
        self.rc_trek(self.rc_seat_stand(), stop=0.7, gait="walk", max_s=r.get("seat_trek_s", 150.0), tag="haul")
        self.s.crouch(False)
        self.a.turn_to(seat, ms=500)
        t_end = time.time() + r.get("witness_s", 40.0)
        kin = []
        while time.time() < t_end and self.s.alive():
            kin = self.rc_kin(self.s.state(), r.get("witness_m", 10.0))
            if kin:
                break
            self.s.idle(600, saw="wait_witness")
        self.s.mark("witnesses", who=[(x["name"], x["kind"], x.get("rank"), round(x["dist"], 1)) for x in kin])
        m0 = self.s.metrics()
        st0 = self.s.state()
        had = st0.get("cargo") or getattr(self, "rc_hauling", 0)
        presses = 0
        text = None
        for k in range(12):
            st = self.s.state()
            hz = self.rc_threat(st)
            if hz and hz[0] == "stand":
                self.rc_react(hz)
                self.a.turn_to(seat, ms=400)
                st = self.s.state()
            if not st.get("cargo"):
                if had and not presses and self.rc_press(("pick up dropped food",), after=1200, saw="pick_up"):
                    self.s.mark("picked_up_again", cargo=self.s.state().get("cargo"))
                    continue
                break
            self.s.view(bearing(st["pos"], seat) + (6.0 if k % 2 else -6.0) * (k // 2), r.get("seat_pitch", -14.0) - 4.0 * (k % 2), ms=280)
            got = self.rc_press(("stash food",), after=600, saw="stash")
            if got:
                presses += 1
                text = got
                self.s.mark("stash_press", text=got)
                continue
            if dist(st["pos"], seat) > r.get("seat_reach_m", 3.0):
                self.rc_step(seat, stop=r.get("seat_reach_m", 3.0) - 0.4, steps=2, step_ms=350)
        st = self.s.state()
        m = self.s.metrics()
        ok = bool(had and presses and not st.get("cargo"))
        self.s.mark("seat_stashed" if ok else "stash_failed", had=had, presses=presses, text=text, cargo=st.get("cargo"), cred0=st0.get("cred_by_kingdom"), cred=st.get("cred_by_kingdom"), kingdoms=st.get("discovered_kingdoms"), prompts=[p["label"] for p in st.get("gaze_prompts", []) + st.get("prompts", [])])
        t_end = time.time() + r.get("thanks_s", 7.0)
        who = None
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            greeters = [x for x in self.rc_kin(st, 12.0) if x.get("react") and x["react"][0] == "greet" and x["react"][1] == self.s.me]
            if greeters:
                if who is None:
                    who = greeters[0]["name"]
                    self.s.mark("thanked", who=who, kind=greeters[0]["kind"], d=round(greeters[0]["dist"], 1))
                self.a.turn_to(greeters[0]["p"], ms=350)
                self.s.view(pitch=-14.0, ms=200)
            self.s.idle(350, saw="stashed")
        return ok

    def rc_seat_stand(self):
        seat = self.rc_seat()
        return self.scout.stand_by(seat["p"], self.s.state()["pos"], self.route.get("seat_stand_m", 2.4), facing=seat["facing"])

    def rc_befriend(self):
        self.beat("neighbour")
        r = self.route
        t_end = time.time() + min(r.get("befriend_s", 120.0), max(10.0, self.left() - r.get("join_min_s", 150.0)))
        skip = {}
        greets = 0
        first = ()
        while time.time() < t_end and self.s.alive() and greets < r.get("befriend_greets", 4):
            st = self.s.state()
            if greets and self.rc_cred(st) is not None:
                break
            hz = self.rc_threat(st)
            if hz:
                self.rc_react(hz)
                continue
            c = self.rc_neighbours(st, skip, first=first)
            if not c:
                self.s.look(30.0, ms=700)
                self.s.idle(500, saw="wait_leader")
                continue
            x = c[0]
            self.s.mark("leader", who=x["name"], kind=x["kind"], rank=x.get("rank"), d=round(x["dist"], 1))
            y = self.rc_approach(x["id"], x["name"], max_s=min(r.get("approach_s", 30.0) + x["dist"] * r.get("approach_s_per_m", 2.5), max(5.0, t_end - time.time())))
            if not y:
                skip[x["id"]] = time.time() + 20.0
                continue
            self.s.crouch(False)
            self.s.key("G", hold=150, after=1500, saw="greet")
            greets += 1
            st = self.s.state()
            self.s.mark("greeted", who=x["name"], rank=x.get("rank"), n=greets, known=self.rc_cred(st) is not None, cred=st.get("cred_by_kingdom"))
            first = (x["name"],)
            again = min(t_end, time.time() + r.get("greet_again_s", 42.0))
            while time.time() < again and self.s.alive() and self.rc_cred() is None:
                hz = self.rc_threat(self.s.state())
                if hz:
                    self.rc_react(hz)
                    continue
                y = self.s.animal(x["id"])
                if y and y["dist"] < 12.0:
                    self.a.turn_to(y["p"], ms=300)
                self.s.idle(900, saw="greet_wait")
        self.s.crouch(False)
        return self.rc_cred() is not None

    def rc_try_join(self):
        r = self.route
        seat = self.rc_seat()["p"]
        k = self.rc_k()
        got = None
        labels = []
        for attempt in range(r.get("join_tries", 3)):
            st = self.s.state()
            if st.get("kingdom") is not None:
                break
            if dist(st["pos"], seat) > r.get("join_m", 5.5):
                self.rc_trek(self.rc_seat_stand(), stop=0.8, gait="walk", max_s=r.get("seat_trek_s", 150.0), tag="to_seat")
            self.s.crouch(False)
            self.a.turn_to(seat, ms=400)
            self.s.view(pitch=r.get("seat_pitch", -14.0) - 4.0 * (attempt % 2), ms=250)
            got, labels = self.rc_pick(("join",), aim=seat, tag="join")
            if got:
                break
            officers = sorted([x for x in self.s.state().get("near_animals", []) if x.get("kingdom") == k and x.get("rank") in ("Ruler", "Warden") and not x.get("indoor") and x["dist"] < 6.0], key=lambda x: x["dist"])
            if officers:
                got, labels = self.rc_pick(("join",), aid=officers[0]["id"], tag="join")
                if got:
                    break
            if labels:
                break
        t_end = time.time() + 4.0
        st = self.s.state()
        while got and st.get("kingdom") is None and time.time() < t_end:
            time.sleep(0.2)
            st = self.s.state()
        return got, labels

    def rc_join(self):
        self.beat("join")
        r = self.route
        got = None
        labels = []
        rounds = r.get("join_rounds", 3)
        for rnd in range(rounds):
            st = self.s.state()
            if st.get("kingdom") is not None:
                break
            if self.rc_cred(st) is None and self.left() > r.get("join_min_s", 150.0):
                self.rc_befriend()
                self.beat("join")
                st = self.s.state()
            if st.get("cargo") and st.get("cargo_kind") == "Food":
                self.rc_stash()
                self.beat("join")
            got, labels = self.rc_try_join()
            st = self.s.state()
            if st.get("kingdom") is not None:
                break
            cred = self.rc_cred(st)
            self.s.mark("not_accepted", round=rnd, known=cred is not None, cred=cred, favour=bool(getattr(self, "rc_favour", False)), labels=labels, left=round(self.left()))
            if rnd + 1 >= rounds or self.left() < r.get("join_min_s", 150.0):
                break
            if cred is None or not getattr(self, "rc_favour", False):
                self.rc_befriend()
            if (self.rc_cred() or 0) < r.get("join_cred", 6):
                self.rc_raid()
            self.beat("join")
        st = self.s.state()
        m = self.s.metrics()
        self.s.mark("joined" if st.get("kingdom") is not None else "join_failed", got=got, labels=labels, kingdom=st.get("kingdom"), rank=st.get("rank"), cred=st.get("cred_by_kingdom"), kingdoms=st.get("discovered_kingdoms"))
        t_end = time.time() + r.get("join_hold_s", 3.5)
        shown = set()
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            kin = self.rc_kin(st, 8.0)
            for g in st.get("gifts", []):
                if g.get("by") not in shown:
                    shown.add(g.get("by"))
                    self.s.mark("welcome_gift", by=g.get("name"), material=g.get("material"))
            if kin:
                self.a.turn_to(kin[0]["p"], ms=350)
                self.s.view(pitch=-14.0, ms=200)
            self.s.idle(350, saw="member")
