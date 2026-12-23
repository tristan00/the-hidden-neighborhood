import time

from .session import dist, is_dog, is_wild


class Errands:
    def rc_neighbours(self, st, skip, first=(), last=()):
        r = self.route
        now = time.time()
        ranks = r.get("errand_ranks", ("Ruler", "Warden"))
        kinds = r.get("errand_kinds")
        out = [x for x in st.get("near_animals", []) if (x["kind"] in kinds if kinds else is_wild(x)) and x.get("kingdom") == self.rc_k() and (not ranks or x.get("rank") in ranks) and not x.get("indoor") and x["dist"] < r.get("errand_m", 28.0) and now >= skip.get(x["id"], 0.0) and not self.world.inside(x["p"])]
        fled = getattr(self, "rc_fled", {})
        dogs = [d for d in st.get("near_animals", []) if is_dog(d) and not d.get("indoor") and d["id"] not in fled]

        def cost(x):
            guarded = any(dist(d["p"], x["p"]) < r.get("errand_dog_m", 14.0) for d in dogs)
            aloft = (x.get("speed") or 0.0) < 0.05 and (self.world.tree_at(x["p"], r.get("aloft_tree_m", 0.8)) or self.world.inside(x["p"]))
            return x["dist"] + (r.get("errand_moving_m", 15.0) if (x.get("speed") or 0.0) > 0.5 else 0.0) + (r.get("errand_dog_cost_m", 40.0) if guarded else 0.0) + (r.get("errand_aloft_cost_m", 60.0) if aloft else 0.0)
        out.sort(key=lambda x: (x["name"] in last, x["name"] not in first, cost(x)))
        return out

    def rc_greetable(self, name, st=None):
        st = st or self.s.state() or {}
        return any(p.get("slot") == "greet" and name in p["label"] for p in st.get("gaze_prompts", []) + st.get("prompts", []))

    def rc_approach(self, aid, name, max_s=45.0):
        r = self.route
        t_end = time.time() + max_s
        grace = r.get("approach_grace_s", 20.0)
        while self.s.alive():
            st = self.s.state()
            x = self.s.animal(aid, st)
            if not x or x.get("indoor"):
                return None
            if time.time() >= t_end:
                if not grace or x["dist"] > r.get("creep_m", 7.0):
                    return None
                t_end = time.time() + grace
                grace = 0.0
            if self.rc_greetable(name, st) and x["dist"] <= 3.2:
                return x
            if x["dist"] > r.get("creep_m", 7.0):
                self.rc_trek(x["p"], stop=r.get("creep_m", 7.0) - 1.0, gait="walk", max_s=min(9.0, max(3.0, t_end - time.time())), tag="to_neighbour", quiet=True)
                continue

            def in_reach(q):
                hz = self.rc_threat(q)
                if hz:
                    return hz
                y = self.s.animal(aid, q)
                if y and y["dist"] <= 3.0 and self.rc_greetable(name, q):
                    return ("greet", aid)
                return None
            res = self.a.go(lambda q: (self.s.animal(aid, q) or {}).get("p"), stop=1.7, gait="sneak", max_s=min(8.0, max(2.0, t_end - time.time())), watch=in_reach)
            if isinstance(res, tuple) and res[0] != "greet":
                self.rc_react(res)
                continue
            x = self.s.animal(aid)
            if x and x["dist"] <= 3.4:
                self.s.crouch(False)
                self.a.turn_to(x["p"], ms=260)
                self.s.view(pitch=r.get("greet_pitch", -12.0), ms=180)
                if self.rc_greetable(name):
                    return self.s.animal(aid)
            if res in ("stuck", "lost"):
                return None
        return None

    def rc_ask(self, words, wait_s, tag, first=(), last=()):
        r = self.route
        t_end = time.time() + wait_s
        skip = {}
        tries = {}
        spots = [self.rc_seat()["p"]]
        waiting = False
        while time.time() < t_end and self.s.alive():
            st = self.s.state()
            hz = self.rc_threat(st)
            if hz:
                self.rc_react(hz)
                continue
            c = self.rc_neighbours(st, skip, first, last)
            if not c:
                if spots:
                    sp = spots.pop(0)
                    self.s.mark("seeking_neighbour", at=sp[:2])
                    self.rc_trek(sp[:2], stop=2.5, gait="walk", max_s=min(70.0, max(5.0, t_end - time.time())), tag="seek", until=lambda q: bool(self.rc_neighbours(q, skip, first, last)))
                    continue
                if not waiting:
                    self.s.crouch(True)
                    self.s.mark("waiting_for_neighbour", want=list(words))
                    waiting = True
                self.s.look(30.0, ms=700)
                self.s.idle(500, saw="wait_neighbour")
                continue
            waiting = False
            x = c[0]
            aid = x["id"]
            name = x["name"]
            self.s.mark("neighbour", who=name, kind=x["kind"], rank=x.get("rank"), d=round(x["dist"], 1), at=[round(v, 1) for v in x["p"]], offered=x.get("offered_quest"))
            x = self.rc_approach(aid, name, max_s=min(r.get("approach_s", 30.0) + x["dist"] * r.get("approach_s_per_m", 2.5), max(5.0, t_end - time.time())))
            if not x:
                y = self.s.animal(aid)
                beside = bool(y and y["dist"] <= r.get("beside_m", 3.4))
                tries[aid] = tries.get(aid, 0) + 1
                skip[aid] = time.time() + (r.get("out_of_reach_s", 180.0) if beside else 8.0 if tries[aid] < 3 else 60.0)
                self.s.mark("not_reached", who=name, d=y and round(y["dist"], 1), out_of_reach=beside)
                continue
            self.s.crouch(False)
            self.s.idle(r.get("meet_ms", 700), saw="meet")
            if not x.get("offered_quest"):
                self.s.key("G", hold=150, after=1500, saw="greet")
                y = self.s.animal(aid)
                st = self.s.state()
                self.s.mark("greeted", who=name, kind=x["kind"], d0=round(x["dist"], 1), d=y and round(y["dist"], 1), offered=y and y.get("offered_quest"), there=y is not None, kingdoms=st.get("discovered_kingdoms"))
                if not y or not y.get("offered_quest"):
                    tries[aid] = tries.get(aid, 0) + 1
                    skip[aid] = time.time() + (6.0 if not y or tries[aid] < 3 else 60.0)
                    continue
                self.s.idle(r.get("offer_read_ms", 2600), saw="offer_shown")
            got, labels = self.rc_pick(words, aid=aid, tag=tag)
            if got:
                q = self.wait_quest(3.0)
                self.s.mark("errand_taken", text=got, giver=name, kind=q and q.get("kind"), target=q and q.get("target_agent"), at=q and q.get("target_point"), quest=q and q.get("description"))
                self.s.idle(900, saw="taken")
                if q:
                    self.rc_giver = (aid, name)
                    return q
            skip[aid] = time.time() + (60.0 if labels else 5.0)
        self.s.crouch(False)
        return None

    def rc_dig(self, q):
        r = self.route
        mouth = q["target_point"]
        self.rc_trek(mouth, stop=0.7, gait="walk", max_s=r.get("dig_trek_s", 90.0), tag="to_burrow")
        self.s.crouch(False)
        self.a.turn_to(mouth, ms=400)
        self.s.view(pitch=-25.0, ms=300)
        for k in range(14):
            st = self.s.state()
            if not st.get("quest"):
                break
            got = self.rc_press(("dig out",), after=2600, saw="dig")
            if got:
                self.s.mark("dig", text=got)
                continue
            self.a.turn_to(mouth, ms=300)
            self.s.view(pitch=-25.0 - 5.0 * (k % 3), ms=200)
            if dist(st["pos"], mouth) > 0.9:
                self.s.hold("W", 200, saw="nudge")
        st = self.s.state()
        m = self.s.metrics()
        self.s.mark("dug_out" if not st.get("quest") else "dig_failed", quests=m.get("quests_completed"), kingdoms=st.get("discovered_kingdoms"), cred=m.get("cred_by_kingdom"))
        self.s.idle(1200, saw="dug")

    def rc_deliver(self, q):
        self.beat("delivery")
        r = self.route
        tp = q.get("target_point")
        st = self.s.state()
        self.s.mark("parcel", cargo=st.get("cargo"), kind=st.get("cargo_kind"), to=q.get("target_agent"), at=tp, quest=q.get("description"), d=tp and round(dist(st["pos"], tp), 1))
        self.s.idle(r.get("parcel_show_ms", 1500), saw="carrying_parcel")
        if not tp:
            return False
        self.rc_trek(tp, stop=r.get("deliver_stop_m", 3.0), gait="walk", max_s=r.get("deliver_s", 240.0), tag="deliver")
        self.s.crouch(False)
        for k in range(16):
            st = self.s.state()
            if not st.get("quest"):
                break
            self.a.turn_to(tp, ms=300)
            self.s.view(pitch=-12.0 - 4.0 * (k % 2), ms=200)
            got = self.rc_press(("deliver",), after=1700, saw="deliver")
            if got:
                self.s.mark("deliver_press", text=got)
                continue
            if dist(st["pos"], tp) > 1.5:
                self.s.hold("W", 300, saw="nudge")
        st = self.s.state()
        m = self.s.metrics()
        ok = not st.get("quest")
        self.s.mark("delivered" if ok else "delivery_failed", cargo=st.get("cargo"), quests=m.get("quests_completed"), kingdoms=st.get("discovered_kingdoms"), cred=st.get("cred_by_kingdom"))
        self.s.idle(r.get("delivered_ms", 4500), saw="delivered")
        return ok

    def rc_errand(self, again=False):
        self.beat("neighbour")
        r = self.route
        q = self.rc_ask(tuple(r.get("favour_words", ("deliver", "dig out"))), r.get("errand_again_s" if again else "errand_wait_s", 150.0), "accept")
        if not q:
            self.s.mark("no_errand", again=again)
            return
        self.rc_favour = True
        if q.get("kind") == "RepairDen":
            self.beat("dig_out")
            self.rc_dig(q)
            self.beat("neighbour")
            q = self.rc_ask(("deliver",), r.get("parcel_wait_s", 120.0), "accept_parcel", first=(self.rc_giver[1],))
            if not q:
                self.s.mark("no_parcel_offered")
                return
        if q.get("kind") == "DeliverItem":
            self.rc_deliver(q)
