import math

from .session import bearing, dist


def people_at(st, within=45.0):
    ppl = sorted([p for p in st.get("near_people", []) if p["dist"] <= within], key=lambda p: ((p.get("speed") or 0.0) < 0.3, p["dist"]))
    return ppl[0]["p"] if ppl else None


def skunk_watch(show, st):
    r = show.route
    w = show.world
    pos = st["pos"]
    road = w.road_point(pos, r.get("watch_road_m", 90.0))
    ppl = people_at(st)
    watch = ppl or (road[1] if road else None)
    spots = show.scout.vantages(pos, r.get("watch_lo_m", 4.0), r.get("watch_hi_m", 8.5), watch=watch, avoid=[getattr(show, "home", None)])
    if not spots:
        return {}
    wide = w.open_bearing(spots[0], r.get("watch_reach_m", 18.0))
    return {"watch_spot": spots[0], "watch_dir": bearing(spots[0], ppl) if ppl else wide if wide is not None else bearing(spots[0], watch) if watch else None}


def skunk_act1(show, st):
    r = show.route
    pos = st["pos"]
    road = show.world.road_point(pos, r.get("watch_road_m", 90.0))
    watch = people_at(st) or (road[1] if road else None)
    site = {"watch_resolve": skunk_watch}
    looks = show.scout.vantages(pos, r.get("lookout_lo_m", 3.5), r.get("lookout_hi_m", 6.5), watch=watch)
    if looks:
        site["open_yaw"] = bearing(pos, looks[0])
        site["first_steps"] = [(pos[0] + looks[0][0]) * 0.5, (pos[1] + looks[0][1]) * 0.5]
        site["lookouts"] = [{**r.get("lookout", {}), "p": looks[0]}]
    return site


def home(show, st):
    r = show.route
    if st.get("home_den") is not None and st.get("home_den_p"):
        return {"idx": st["home_den"], "p": st["home_den_p"], "facing": st.get("home_den_facing") or [0.0, 1.0]}
    dens = show.scout.burrows(st["pos"], st.get("vacant_dens", []), getattr(show.s, "species", "") or "", tuple(r.get("den_kinds", ("earth", "sett"))))
    return dens[0] if dens else None


def den_site(show, st):
    den = home(show, st)
    if not den:
        return None, None, None, {}
    fx, fy = den.get("facing") or [0.0, 1.0]
    n = math.hypot(fx, fy) or 1.0
    f = [fx / n, fy / n]
    mouth = [den["p"][0] + f[0] * show.route.get("mouth_m", 1.95), den["p"][1] + f[1] * show.route.get("mouth_m", 1.95)]
    return den, f, mouth, {"den_idx": den["idx"], "mouth": mouth, "gap_look_p": list(den["p"])}


def court(show, den, mouth):
    r = show.route
    k = show.scout.kingdom_at(den["p"])
    if k is None:
        return {}
    seat = show.scout.seat(k)
    return {"kingdom_idx": k, "seat": seat["p"], "seat_stand": show.scout.stand_by(seat["p"], mouth, r.get("seat_stand_m", 2.15), facing=seat["facing"])}


def fetch_site(show, st, mouth, avoid=()):
    r = show.route
    sc = show.scout
    pos = st["pos"]
    live = st.get("near_food")
    see = r.get("food_see_m", 43.0)

    def usable(c):
        if any(dist(c["p"], q) < 0.8 for q in avoid):
            return False
        return live is None or dist(c["p"], pos) > see or any(dist(f["p"], c["p"]) < 0.8 for f in live)
    foods = [c for c in sc.foods(mouth, kinds=tuple(r.get("fetch_kinds", ("fruit_tree",))), within=r.get("fetch_m", 110.0)) if usable(c)]
    if not foods and r.get("fetch_alt_kinds"):
        foods = [c for c in sc.foods(mouth, kinds=tuple(r["fetch_alt_kinds"]), within=r.get("fetch_alt_m", 60.0), rank=True) if usable(c) and dist(c["p"], mouth) >= r.get("fetch_min_m", 8.0)]
    pv = dict(r.get("per_visit", {}))
    if not foods:
        return {"fruit": None, "fruit_stand": None, "per_visit": pv}
    fruit = list(foods[0]["p"])
    pv["up_path"] = [[sc.stand_by(fruit, mouth, min(r.get("fruit_near_m", 7.0), dist(fruit, mouth) * 0.5))]]
    pv["down_path"] = [[sc.stand_by(mouth, fruit, min(r.get("den_check_m", 7.0), dist(fruit, mouth) * 0.5))]]
    pv["check_at"] = [[0]] if r.get("den_check", True) else [[]]
    gaits = pv.get("exit_gait") or ["walk"]
    pv["exit_path"] = [[sc.stand_by(mouth, fruit, m) + [gaits[min(k, len(gaits) - 1)]]] if m else [] for k, m in enumerate(pv.get("exit_m", []))]
    return {"fruit": fruit, "fruit_stand": sc.stand_by(fruit, mouth, r.get("fruit_stand_m", 1.5)), "fruit_id": foods[0]["id"], "per_visit": pv}


def badger_act1(show, st):
    r = show.route
    sc = show.scout
    pos = st["pos"]
    den, f, mouth, site = den_site(show, st)
    if not den:
        return site
    site["open_yaw"] = bearing(pos, mouth) - sum(r.get("open_pans", [])) + r.get("open_off", 0.0)
    gap = r.get("gap_m", 4.6)
    if dist(pos, mouth) > gap + 1.5:
        site["approach_path"] = [sc.stand_by(mouth, pos, gap) + [r.get("approach_gait", "walk")]]
        site["gap_look_at"] = [0]
    site.update(fetch_site(show, st, mouth))
    pv = site["per_visit"]
    if r.get("night_watch_hi_m"):
        spots = sc.vantages(mouth, r.get("night_watch_lo_m", 8.0), r["night_watch_hi_m"], avoid=[mouth])
        if spots:
            pv["watch_spot"] = [spots[0]]
    site["per_visit"] = pv
    seat = court(show, den, mouth).get("seat")
    site["settle_spot"] = sc.stand_by(mouth, [mouth[0] + f[0] * 3.0, mouth[1] + f[1] * 3.0], r.get("settle_from_m", 1.7))
    site["settle_look"] = seat or list(den["p"])
    return site


def badger_act2(show, st):
    r = show.route
    sc = show.scout
    den, f, mouth, site = den_site(show, st)
    if not den:
        return site
    site.update(court(show, den, mouth))
    if site.get("seat"):
        site["wake_look"] = site["seat"]
    heap = sc.foods(mouth, kinds=tuple(r.get("compost", {}).get("kinds", ("compost",))), within=r.get("compost", {}).get("within", 60.0))
    if heap:
        site["compost"] = {**r.get("compost", {}), "p": list(heap[0]["p"]), "stand": sc.stand_by(heap[0]["p"], mouth, r.get("compost", {}).get("stand_m", 1.15))}
    forage = []
    for spot in r.get("forage", []):
        fs = sc.foods(mouth, kinds=tuple(spot.get("kinds", ("fruit_tree",))), within=spot.get("within", 110.0))
        made = [{**spot, "food": list(x["p"]), "stand": sc.stand_by(x["p"], mouth, spot.get("stand_m", 1.5)), "path": [sc.stand_by(x["p"], mouth, spot.get("near_m", 7.0))]} for x in fs[:3]]
        if made:
            forage.append({**made[0], "alts": made[1:]})
    site["forage"] = forage
    site["pile"] = sc.pile_spots(mouth, den["p"]) or [mouth]
    site["bolt_face"] = sc.bolt_face(den["p"], f, mouth)
    return site


def night(show, st):
    r = show.route
    pos = st["pos"]
    site = {}
    hides = show.scout.hides(pos, r.get("cover_lo_m", 5.0), r.get("cover_hi_m", 16.0))
    if hides:
        site["cover"] = hides[0]
    dog = show.pick_dog(st) if r.get("ambush") else None
    if dog:
        spots = [q for q in show.scout.hides(dog["p"], r.get("ambush_lo_m", 6.0), r.get("ambush_hi_m", 11.0)) if show.world.view(q, dog["p"], leaves=True)]
        if spots:
            site["dog_hide"] = min(spots, key=lambda q: dist(q, pos))
    return site


def gardens(show, st):
    r = show.route
    w = show.world
    sc = show.scout
    pos = st["pos"]
    own = show.s.species
    skip = set(r.get("garden_wild_skip", ()))
    homes = [d for d in w.dens if d.get("species") != own and d.get("species") not in skip and r.get("garden_near_m", 12.0) < dist(d["p"], pos) <= r.get("garden_m", 90.0) and not w.inside(d["p"])]
    stops = []
    at = pos
    left = list(homes)
    seen = set()
    while left and len(stops) < r.get("garden_homes", 3):
        d = min(left, key=lambda d: dist(d["p"], at) + (25.0 if d["kind"] in seen else 0.0) + (30.0 if w.road_within(d["p"], 3.0) else 0.0))
        left = [x for x in left if dist(x["p"], d["p"]) > r.get("garden_gap_m", 14.0)]
        seen.add(d["kind"])
        q = sc.stand_by(d["p"], at, r.get("garden_stand_m", 3.5))
        stops.append({"p": q, "gait": "walk", "look": list(d["p"]), "pitch": -4.0 if w.tree_at(d["p"], 1.5) else -8.0, "hold_ms": r.get("garden_hold_ms", 600), "tag": f"home_{d['kind']}"})
        at = q
    site = {"garden_stops": stops}
    proof = dict(r.get("fence_proof") or {})
    if proof:
        for d in sorted(homes, key=lambda d: dist(d["p"], at)):
            spots = [q for q in sc.ring(d["p"], (r.get("fence_stand_lo_m", 6.0), r.get("fence_stand_hi_m", 10.0)), start=bearing(d["p"], at))
                     if w.free(q) and not w.inside(q) and not w.road_within(q, 2.0) and not w.clear(q, d["p"])]
            q = min(spots, key=lambda q: (not w.clear(at, q), dist(at, q)), default=None)
            if q:
                proof["path"] = [list(q) + ["walk"]]
                proof["target"] = list(d["p"])
                break
        site["fence_proof"] = proof
    return site


def garden_end(show, st):
    r = show.route
    pos = st["pos"]
    spots = show.scout.vantages(pos, r.get("garden_end_lo_m", 10.0), r.get("garden_end_hi_m", 22.0))
    spot = spots[0] if spots else pos
    yaw = show.world.open_bearing(spot, r.get("garden_end_reach_m", 30.0))
    m = r.get("garden_end_reach_m", 30.0)
    look = [spot[0] + math.sin(math.radians(yaw)) * m, spot[1] + math.cos(math.radians(yaw)) * m] if yaw is not None else None
    return {"garden_end_spot": spot if spots else None, "garden_end_look": look}


SITES = {"night": night, "striped_skunk_act1": skunk_act1, "eurasian_badger_act1": badger_act1, "eurasian_badger_act2": badger_act2}


def resolve(name, show, st):
    fn = SITES.get(name)
    if st.get("t") is not None:
        show.mem.fact(f"start:{name}", [round(v, 2) for v in st["pos"]])
    site = fn(show, st) if fn else {}
    if site:
        show.s.mark("site", **{k: ([round(x, 1) for x in v] if isinstance(v, list) and v and isinstance(v[0], float) else v) for k, v in site.items() if not isinstance(v, dict) and not callable(v) and k not in ("lookouts", "forage", "approach_path")},
                    food=[[round(x, 1) for x in f["food"]] for f in site.get("forage", [])] or None, heap=site.get("compost", {}).get("p"))
    return site
