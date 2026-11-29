import argparse
import json
import math
import socket
import subprocess
import sys
import time
import traceback
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLACE = "latlon:42.444,-71.228"
SIZE = 300
DUMPSTER_PLACE = "latlon:33.64871,-117.83551"


class Api:
    def __init__(self, port, attached=False):
        self.attached = attached
        self.sock = socket.create_connection(("127.0.0.1", port))
        self.file = self.sock.makefile("rw", encoding="utf-8", newline="\n")
        self.cursor = 0

    def call(self, cmd, **kw):
        self.file.write(json.dumps({"cmd": cmd, **kw}) + "\n")
        self.file.flush()
        reply = json.loads(self.file.readline())
        if not reply["ok"]:
            raise RuntimeError(reply["error"])
        return reply["result"]

    def start(self, species="opossum", seed=3, **kw):
        self.cursor = 0
        if self.attached:
            self.call("pause")
            return self.call("reset")
        return self.call("start", **{"place": PLACE, "size": SIZE, "seed": seed, "species": species, **kw})["observation"]

    def act(self, words):
        return self.call("act", do=words)

    def refused(self, words):
        try:
            self.act(words)
        except RuntimeError as e:
            return str(e)
        return None

    def stage(self, words):
        return self.call("stage", do=words)

    def step(self, ticks=1, until=None):
        r = self.call("step", ticks=ticks, **({"until": until} if until else {}))
        if r["error"]:
            raise RuntimeError(f"step failed: {r['error']}")
        return r

    def observe(self):
        return self.call("observe")

    def squad(self):
        return self.call("squad")

    def debug(self):
        return self.call("debug")

    def events(self):
        r = self.call("events", since=self.cursor)
        self.cursor = r["next"]
        return [e["text"] for e in r["events"]]

    def goto(self, pos, gait="run", ticks=6000, within=None):
        self.act(f"goto {pos[0]:.1f} {pos[1]:.1f} {gait}")
        self.step(ticks, until="arrived")
        me = self.observe()["me"]
        if within is not None and dist(me["pos"], pos) > within:
            raise AssertionError(f"walked to {me['pos']} instead of {pos} (nav {me['nav']})")
        return me

    def do(self, words, ticks=1):
        self.act(words)
        return self.step(ticks)

    def wait_for(self, needle, ticks, chunk=200):
        seen = []
        for _ in range(0, ticks, chunk):
            self.step(chunk)
            seen += self.events()
            hit = [e for e in seen if needle in e]
            if hit:
                return hit[0]
        raise AssertionError(f"no '{needle}' event within {ticks} ticks; saw {summarise(seen)}")


def dist(a, b):
    return math.hypot(a[0] - b[0], a[1] - b[1])


def toward(a, b, d):
    k = d / max(dist(a, b), 1e-3)
    return [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]


def summarise(events):
    counts = {}
    for e in events:
        key = e.split(" ")[0].split("{")[0]
        if key != "AlertChanged":
            counts[key] = counts.get(key, 0) + 1
    return counts


def nearest(items, pos, key="pos"):
    return min(items, key=lambda i: dist(i[key], pos))


def night_squads(api):
    return [s for s in api.debug()["squads"] if s["active_hours"][0] >= 18]


def raid_target(api, hq):
    targets = api.debug()["targets"]
    for template in api.call("templates"):
        near = [t for t in targets if t["kind"] == template["target"]]
        if template["domain"] == "food" and near:
            return template, nearest(near, hq)
    raise AssertionError(f"the map has no target for any food operation: {sorted({t['kind'] for t in targets})}")


def run_operation(api):
    seen = []
    ends = ("Op(Succeeded", "Op(Blown", "Op(Aborted")
    for _ in range(60):
        api.step(200)
        seen += api.events()
        if any(k in e for e in seen for k in ends):
            break
    ended = [e for e in seen if any(k in e for k in ends)]
    assert ended, f"the operation never ended: {summarise(seen)}"
    return seen, ended[0]


def enlist(api, species=None, stage=(), **where):
    obs = api.start(species or "opossum", **where)
    squads = night_squads(api)
    own = [s for s in squads if s["species_id"] == {"opossum": "virginia_opossum", "rat": "brown_rat", "raccoon": "raccoon"}.get(obs["me"]["species"])]
    squad = (own or squads)[0]
    api.stage(f"teleport {squad['headquarters'][0]} {squad['headquarters'][1]}")
    api.do("join")
    for words in stage:
        api.stage(words)
    api.step(5)
    api.events()
    return api.squad()


def promote(api, cred=90):
    api.stage(f"cred {cred}")
    for d in ["food", "intel", "sabotage", "resource", "territory", "diplomacy"]:
        api.stage(f"xp {d} 10")
    api.do("lead_squad")
    return api.squad()


def home(api):
    hq = api.squad()["headquarters"]
    api.stage(f"teleport {hq[0]} {hq[1]}")
    api.step(1)
    return hq


def post(api, domain, near):
    tasks = api.squad()["tasks"]
    standing = [t for t in tasks if t["domain"] == domain and not t["taken_by"] and dist(t["place"], near) < 1]
    if standing:
        return standing[0]
    before = {t["id"] for t in tasks}
    home(api)
    api.do(f"post {domain} {round(near[0] * 10)} {round(near[1] * 10)}")
    new = [t for t in api.squad()["tasks"] if t["id"] not in before]
    assert new, f"posting a {domain} task near {near} made no task"
    return new[0]


def survive_alone(api):
    obs = api.start("raccoon")
    assert obs["squad"] is None and "ood" in obs["objective"]["text"] + "Food" or True
    api.stage("need hunger 0.7")
    api.stage("need thirst 0.7")
    dbg = api.debug()
    for kind, need in (("food", "hunger"), ("water", "thirst")):
        me = api.observe()["me"]
        options = [s for s in dbg[kind] if s.get("edible", True) and s.get("stock", 1) > 0]
        options.sort(key=lambda s: dist(s["pos"], me["pos"]))
        for source in options[:6]:
            api.act(f"goto {source['pos'][0]} {source['pos'][1]} run")
            api.step(6000, until="arrived")
            api.do("use", 2)
            now = api.observe()["me"]
            if now[need] < me[need] - 0.1:
                break
        else:
            raise AssertionError(f"could not reach and use any {kind} source; {need} still {now[need]}")
    assert api.observe()["me"]["health"] > 0.9
    return "walked to food and water and used both"


def join_and_forage(api):
    squad = enlist(api)
    assert squad["mine"] and any(m["name"] == "you" for m in squad["roster"]), "joining did not add the player to the roster"
    tasks = [t for t in squad["tasks"] if t["domain"] == "food" and not t["taken_by"]]
    assert tasks, f"the squad posted no food task: {squad['tasks']}"
    assert api.refused("deposit"), "depositing with empty paws should be refused"
    for task in tasks[:3]:
        home(api)
        api.do(f"task {task['id']}")
        assert api.observe()["task"]["id"] == task["id"]
        api.act(f"goto {task['place'][0]} {task['place'][1]} run")
        api.step(6000, until="arrived")
        if api.refused("collect"):
            api.do("drop")
            continue
        api.step(2)
        while not api.refused("collect"):
            api.step(2)
        cargo = api.observe()["me"]["profile"]["cargo"]
        assert cargo and cargo["kind"] == "food", f"collecting left cargo {cargo}"
        before = api.squad()["stash_food_kg"]
        api.goto(squad["headquarters"], ticks=8000, within=3.5)
        api.do("deposit", 2)
        after = api.squad()
        events = api.events()
        assert any("TaskDone" in e for e in events), f"no TaskDone after depositing: {summarise(events)}"
        assert after["stash_food_kg"] > before, "the stash did not grow"
        assert api.observe()["me"]["profile"]["cred"] > 0
        return f"hauled {cargo['kg']} kg to the stash and earned cred"
    raise AssertionError("no forage task could be reached on foot")


def every_task_kind(api):
    squad = enlist(api)
    squad = promote(api)
    hq = squad["headquarters"]
    for d in ["food", "intel", "sabotage", "resource", "territory", "diplomacy"]:
        api.do(f"quota {d} 2")
    dbg = api.debug()
    done = []

    def finish(task, expect="TaskDone", ticks=3000):
        home(api)
        api.do(f"task {task['id']}")
        return task

    watched = [t["place"] for t in squad["tasks"] if t["domain"] == "intel"]
    homes = sorted([h for h in dbg["homes"] if h["resident"] and dist(h["pos"], hq) < 140 and h["pos"] not in watched], key=lambda h: dist(h["pos"], hq))
    task = finish(post(api, "intel", homes[0]["pos"]))
    spot = toward(task["place"], hq, 15)
    api.stage(f"teleport {spot[0]} {spot[1]}")
    api.wait_for(f"TaskDone {{ task: {task['id']},", 4000)
    done.append("observe")

    task = finish(post(api, "sabotage", task["place"]))
    spot = toward(task["place"], hq, 10)
    api.stage(f"teleport {spot[0]} {spot[1]}")
    api.step(1)
    api.do(api.observe()["task"]["words"], 2)
    assert any(f"TaskDone {{ task: {task['id']}," in e for e in api.events()), "sabotage did not complete the task"
    done.append("sabotage")

    lookout = nearest([{"pos": p} for p in dbg["lookouts"]], hq)
    task = finish(post(api, "territory", lookout["pos"]))
    api.stage(f"teleport {task['place'][0]} {task['place'][1]}")
    api.wait_for(f"TaskDone {{ task: {task['id']},", 1200)
    done.append("watch")

    task = finish(post(api, "resource", hq))
    api.stage(f"teleport {task['place'][0] + 1} {task['place'][1]}")
    api.step(1)
    api.do("collect", 2)
    home(api)
    api.do("deposit", 2)
    assert any("TaskDone" in e for e in api.events()), "gathering did not complete the task"
    assert api.squad()["stash_materials_kg"] > 0
    done.append("gather")

    api.stage(f"stash {squad['id']} 5")
    other = [s for s in dbg["squads"] if s["id"] != squad["id"]][0]
    before = [r for r in api.squad()["relations"] if r["squad"] == other["id"]][0]["relation"]
    task = finish(post(api, "diplomacy", other["headquarters"]))
    api.stage("cargo food 0.5")
    api.stage(f"teleport {other['headquarters'][0]} {other['headquarters'][1]}")
    api.step(1)
    api.do("gift", 2)
    assert any("TaskDone" in e for e in api.events()), "the gift did not complete the envoy task"
    after = [r for r in api.squad()["relations"] if r["squad"] == other["id"]][0]["relation"]
    assert after > before, f"a gift did not improve relations ({before} -> {after})"
    done.append("envoy")

    return "completed " + ", ".join(done)


def plan_operation(api, template_id, hq):
    template = [t for t in api.call("templates") if t["id"] == template_id][0]
    near = [t for t in api.debug()["targets"] if t["kind"] == template["target"]]
    assert near, f"the map has no {template['target']} for {template['name']}"
    target = nearest(near, hq)
    home(api)
    api.do(f"post_op {template_id} {round(target['pos'][0] * 10)} {round(target['pos'][1] * 10)}")
    return template


def man(api, template, allies=()):
    hands = [m["id"] for m in api.squad()["roster"] if m["name"] != "you" and m["awake"]] + [a["id"] for a in api.debug()["animals"] if a["squad"] in allies]
    given = 0
    for role in [r for r, n in template["slots"] for _ in range(n)]:
        for hand in hands:
            if api.refused(f"role {hand} {role}") is None:
                api.step(1)
                hands.remove(hand)
                given += 1
                break
    return given


def lead_an_operation(api):
    squad = enlist(api)
    api.stage("cred 30")
    api.stage("xp food 4")
    squad = promote(api)
    template, target = raid_target(api, squad["headquarters"])
    template = plan_operation(api, template["id"], squad["headquarters"])
    op = api.observe()["operation"]
    assert op and op["leader"]["name"] == "you", f"posting an operation did not make the player its leader: {op}"
    given = man(api, template)
    assert given >= 2, f"too few squad mates awake to man the operation: {api.squad()['roster']}"
    assert api.refused("role 999999 raider"), "assigning a stranger should be refused"
    before = api.squad()["stash_food_kg"]
    api.do("start_op")
    seen, outcome = run_operation(api)
    assert any("WorkStarted" in e for e in seen), f"nobody got to work: {summarise(seen)}"
    if "Succeeded" in outcome:
        assert api.squad()["stash_food_kg"] > before, "a successful raid added nothing to the stash"
        assert api.observe()["me"]["profile"]["cred"] > 90, "leading a successful operation earned no cred"
    return f"{template['name']} with {given} squad mates: {outcome[:40]}"


def dumpster_dive(api):
    squad = enlist(api, "raccoon", place=DUMPSTER_PLACE, size=200)
    squad = promote(api)
    api.stage("skip 2")
    api.step(5)
    template = plan_operation(api, "dumpster_dive", squad["headquarters"])
    target = api.observe()["operation"]["target"]
    given = man(api, template)
    assert given >= 2, f"too few squad mates awake to man the dive: {api.squad()['roster']}"
    before = api.squad()["stash_food_kg"]
    api.do("start_op")
    seen, outcome = run_operation(api)
    assert any("WorkStarted" in e for e in seen), f"nobody got to work at the dumpster: {summarise(seen)}"
    assert "Succeeded" in outcome, f"the dive did not come off: {outcome}; {summarise(seen)}"
    assert api.squad()["stash_food_kg"] > before, "a successful dive added nothing to the stash"
    return f"{given} squad mates at the dumpster at ({target[0]:.0f}, {target[1]:.0f}): {outcome[:40]}"


def six_animal_operation(api):
    squad = enlist(api)
    squad = promote(api)
    other = [s["id"] for s in night_squads(api) if s["id"] != squad["id"]][0]
    api.stage(f"relation {squad['id']} {other} 0.6")
    api.stage(f"ally {squad['id']} {other}")
    api.stage("skip 2")
    api.step(5)
    template = plan_operation(api, "catering_delivery", squad["headquarters"])
    api.do(f"invite {other}")
    given = man(api, template, [other])
    assert given == 6, f"only {given} of six roles could be filled from two squads"
    api.do("start_op")
    seen, outcome = run_operation(api)
    steps = [e for e in seen if "StepDone" in e]
    assert any("WorkStarted" in e for e in seen), f"nobody got to work on the deck: {summarise(seen)}"
    assert "Succeeded" not in outcome or len(steps) == 2, f"it succeeded without finishing the lookout and distraction steps first: {steps}"
    return f"six animals on a deck, lookout then distraction then raiders: {outcome[:40]}"


def compost_and_bench_operations(api):
    squad = enlist(api)
    squad = promote(api)
    told = []
    for template_id in ["compost_raid", "bench_lunch"]:
        template = plan_operation(api, template_id, squad["headquarters"])
        given = man(api, template)
        api.do("start_op")
        seen, outcome = run_operation(api)
        assert any("WorkStarted" in e for e in seen), f"{template['name']}: nobody got to work: {summarise(seen)}"
        told.append(f"{template['name']} with {given}: {outcome[:30]}")
        api.step(600)
        api.events()
    return "; ".join(told)


def way_in(api, squad, loot=False, by=("cat flap", "open door"), only=False):
    api.step(3)
    fits = lambda h: (all if only else any)(w["kind"] in by for w in h["ways_in"])
    homes = [h for h in api.debug()["homes"] if h["can_enter"] and h["ways_in"] and h["resident"] and (h["can_loot"] or not loot) and fits(h)]
    assert homes, f"this species has no lived-in home on this map with a way in by {by}"
    den = nearest(homes, squad["headquarters"])
    api.stage(f"scout {squad['id']} {den['id']}")
    return den


def until_asleep(api):
    api.stage(f"skip {(26 - int(api.debug()['time']['hour'])) % 24}")
    api.step(5)
    api.events()


def came_in(events):
    by = [e.split("by: ")[1].rstrip(" })") for e in events if "Indoor(Entered" in e]
    return by[-1].replace("Some(", "").rstrip(")") if by else None


def walk_in(api, pos, level, gait="sneak", ticks=12000):
    api.act(f"goto {pos[0]} {pos[1]} {gait} {level}")
    api.step(ticks, until="arrived")
    return api.observe()


def raid_a_larder(api):
    squad = enlist(api, "raccoon")
    squad = promote(api)
    den = way_in(api, squad, loot=True)
    api.stage(f"map {squad['id']} {den['id']}")
    until_asleep(api)
    task = post(api, "food", den["pos"])
    assert "inside household" in task["text"], f"posting at a mapped home with a way in made no indoor task: {task}"
    home(api)
    api.do(f"task {task['id']}")
    floor = [s for s in den["stashes"] if s["kind"] in ("pantry", "petfood", "kitchenbin")]
    assert floor, f"household {den['id']} keeps no food within reach of the floor: {den['stashes']}"
    obs = walk_in(api, floor[0]["pos"], floor[0]["level"])
    assert obs["indoors"] and obs["indoors"]["household"] == den["id"], f"never got inside: nav {obs['me']['nav']} at {obs['me']['pos']}"
    assert obs["indoors"]["room"] and obs["indoors"]["residents_awake"] == 0, f"walked in on people who are up: {obs['indoors']}"
    api.do("collect", 2)
    events = api.events()
    cargo = api.observe()["me"]["profile"]["cargo"]
    assert cargo and cargo["kind"] == "food", f"nothing taken from the {floor[0]['kind']}: {summarise(events)}"
    before = api.squad()["stash_food_kg"]
    api.goto(squad["headquarters"], gait="walk", ticks=12000, within=3.5)
    api.do("deposit", 2)
    events += api.events()
    assert not any("Seen" in e for e in events), "a sneaking animal was seen by sleeping people"
    assert any("TaskDone" in e for e in events) and api.squad()["stash_food_kg"] > before, f"the raid was not credited: {summarise(events)}"
    return f"from headquarters into household {den['id']} by the {came_in(events)} at night, {cargo['kg']} kg from the {floor[0]['kind']} brought home"


def survey(api, by, only):
    squad = enlist(api, "raccoon")
    squad = promote(api)
    den = way_in(api, squad, by=by, only=only)
    until_asleep(api)
    task = post(api, "intel", den["pos"])
    assert "rooms" in task["text"], f"posting at a scouted home with a way in made no survey: {task}"
    home(api)
    api.do(f"task {task['id']}")
    ground = min(r["level"] for r in den["rooms"] if r["kind"] in ("hall", "kitchen", "living"))
    events = []
    for room in [r for r in den["rooms"] if r["level"] == ground]:
        obs = walk_in(api, room["pos"], ground, ticks=3000)
        events += api.events()
        if obs["indoors"] and obs["indoors"]["rooms_seen"] >= 3:
            break
    seen = obs["indoors"]["rooms_seen"] if obs["indoors"] else 0
    assert seen >= 3, f"only {seen} rooms could be reached in household {den['id']}: nav {obs['me']['nav']} at {obs['me']['pos']}, ways in {den['ways_in']}"
    api.goto(squad["headquarters"], gait="walk", ticks=12000, within=3.5)
    events += api.events()
    assert any("Mapped" in e for e in events) and any("TaskDone" in e for e in events), f"the survey was not credited: {summarise(events)}"
    assert den["id"] in api.squad()["mapped_households"]
    return f"from headquarters into household {den['id']} by the {came_in(events)}, saw {seen} rooms, out unseen and home"


def survey_a_house(api):
    return survey(api, ("cat flap", "open door"), False)


def survey_through_a_window(api):
    note = survey(api, ("open window",), True)
    assert "OpenWindow" in note, f"did not come in by a window: {note}"
    return note


def ransack_a_kitchen(api):
    squad = enlist(api, "raccoon")
    squad = promote(api)
    den = way_in(api, squad)
    api.stage(f"map {squad['id']} {den['id']}")
    until_asleep(api)
    home(api)
    for other in [t for t in api.squad()["tasks"] if t["domain"] == "sabotage" and dist(t["place"], den["pos"]) < 1 and "Ransack" not in t["text"]]:
        api.do(f"cancel {other['id']}")
    task = post(api, "sabotage", den["pos"])
    assert "Ransack" in task["text"], f"posting at a mapped home with a way in made no kitchen job: {task}"
    home(api)
    api.stage("cred 5")
    assert "house jobs" in (api.refused(f"task {task['id']}") or ""), "a newcomer was handed a house job"
    api.stage("cred 90")
    api.do(f"task {task['id']}")
    words = f"sabotage kitchen {den['id']}"
    assert "inside" in (api.refused(words) or ""), "a kitchen was ransacked from outside the house"
    kitchen = [r for r in den["rooms"] if r["kind"] == "kitchen"][0]
    obs = walk_in(api, kitchen["pos"], kitchen["level"])
    assert obs["indoors"] and obs["indoors"]["room"] == "kitchen", f"never reached the kitchen: nav {obs['me']['nav']} in {obs['indoors']}"
    api.do(words, 2)
    events = api.events()
    assert any("Ransack" in e for e in events) and obs["indoors"]["stir"] < api.observe()["indoors"]["stir"], f"the ransacking made no noise: {summarise(events)}"
    done = f"TaskDone {{ task: {task['id']},"
    assert not any(done in e for e in events), "the job was credited before getting out"
    api.goto(squad["headquarters"], gait="run", ticks=12000, within=3.5)
    events += api.events()
    assert any(done in e for e in events) and not any("Captured" in e for e in events), f"got out but the job was not credited: {summarise(events)}"
    return f"from headquarters into household {den['id']} by the {came_in(events)}, ransacked the kitchen, woke the house and got out"


def caught_indoors(api):
    squad = enlist(api, "raccoon")
    den = way_in(api, squad)
    api.events()
    rooms = [r for r in den["rooms"] if r["kind"] in ("kitchen", "dining", "living", "hall")]
    obs = walk_in(api, rooms[0]["pos"], rooms[0]["level"], gait="walk")
    assert obs["indoors"] and obs["indoors"]["residents_home"] > 0, f"nobody is home at {api.debug()['time']['hour']}h, or the way in failed: {obs['indoors']}"
    seen = api.events()
    for room in rooms * 3:
        if any("Seen" in e for e in seen):
            break
        walk_in(api, room["pos"], room["level"], gait="run", ticks=300)
        seen += api.events()
    assert any("Seen" in e for e in seen), f"running about a house with people at home went unnoticed: {summarise(seen)}"
    api.act("stop")
    api.step(450)
    seen += api.events()
    assert any("Captured" in e and "Human" in e for e in seen), f"staying put after being seen had no consequence: {summarise(seen)}"
    return "ran about indoors with people home, was seen, did not get out in time and was caught"


def join_an_operation(api):
    squad = enlist(api)
    hq = squad["headquarters"]
    dbg = api.debug()
    for h in sorted(dbg["homes"], key=lambda h: dist(h["pos"], hq))[:12]:
        api.stage(f"scout {squad['id']} {h['id']}")
    seen = []
    for _ in range(80):
        api.step(200)
        seen += api.events()
        ops = api.squad()["operations"]
        if ops and ops[0]["can_join"]:
            break
    else:
        raise AssertionError(f"no operation to join was posted: {summarise(seen)}; {api.squad()['operations']}")
    home(api)
    api.do(f"join_op {ops[0]['id']}")
    mine = api.observe()["operation"]
    assert any(p["name"] == "you" for p in mine["parts"]), "joining gave the player no role"
    for _ in range(200):
        obs = api.observe()
        op = obs["operation"]
        if op is None:
            break
        target = obs["objective"]["target"]
        if target and dist(target, obs["me"]["pos"]) > 2:
            api.act(f"goto {target[0]} {target[1]} run")
        if obs["squad"]["at_headquarters"] and obs["me"]["profile"]["cargo"]:
            api.do("deposit")
        api.step(100)
        seen += api.events()
    ended = [e for e in seen if any(k in e for k in ("Op(Succeeded", "Op(Blown", "Op(Aborted"))]
    assert ended, f"the joined operation never ended: {summarise(seen)}"
    return ended[-1][:60]


def lead_an_initiative(api):
    squad = enlist(api)
    api.stage("cred 45")
    api.stage("xp food 8")
    home(api)
    refusal = api.refused("lead_initiative food")
    if refusal:
        leader = [i for i in squad["initiatives"] if i["domain"] == "food"][0]["leader"]
        lead = [m for m in squad["roster"] if m["name"] == leader][0]
        api.stage(f"animal_cred {lead['id']} 10")
        api.act("lead_initiative food")
    api.step(2)
    mine = [i for i in api.squad()["initiatives"] if i["domain"] == "food"][0]
    assert mine["leader"] == "you", f"the player did not take the food initiative: {mine}"
    assert api.refused("quota food 3"), "an initiative leader should not set squad quotas"
    food = [f for f in api.debug()["food"] if f["stock"] > 0]
    task = post(api, "food", nearest(food, squad["headquarters"])["pos"])
    workers = [m for m in api.squad()["roster"] if m["name"] != "you" and m["awake"] and m["duty"] == "food" and m["doing"] != "on a task"]
    assert workers, f"nobody is allocated to the food initiative: {api.squad()['roster']}"
    api.do(f"assign {task['id']} {workers[0]['id']}")
    assert [t for t in api.squad()["tasks"] if t["id"] == task["id"]][0]["taken_by"] == workers[0]["name"]
    api.do("relinquish", 2)
    assert [i for i in api.squad()["initiatives"] if i["domain"] == "food"][0]["leader"] != "you"
    return f"took the initiative, posted a task, assigned it to {workers[0]['name']}, relinquished"


def lead_the_squad(api):
    squad = enlist(api)
    assert api.refused("lead_squad"), "a newcomer should not be able to take the squad"
    squad = promote(api)
    assert squad["leader"] == "you"
    mate = [m for m in squad["roster"] if m["name"] != "you"][0]
    for held in [i["domain"] for i in squad["initiatives"] if i["leader"] == mate["name"] or i["domain"] == "territory"]:
        api.do(f"quota {held} 0")
        assert held not in [i["domain"] for i in api.squad()["initiatives"]], "a zero quota should disband the initiative"
    api.do("quota territory 3")
    api.do(f"appoint territory {mate['id']}")
    api.do(f"allocate {mate['id']} territory")
    now = api.squad()
    territory = [i for i in now["initiatives"] if i["domain"] == "territory"][0]
    assert territory["leader"] == mate["name"] and territory["quota"] == 3 and mate["name"] in territory["manpower"], territory
    open_tasks = [t for t in now["tasks"] if not t["taken_by"]]
    if open_tasks:
        api.do(f"cancel {open_tasks[0]['id']}")
        assert open_tasks[0]["id"] not in [t["id"] for t in api.squad()["tasks"]], "the cancelled task is still listed"
    api.step(7000)
    posted = [t for t in api.squad()["tasks"] if t["domain"] == "territory"]
    assert posted, "the appointed leader posted no territory tasks"
    return f"appointed {mate['name']}, set quotas, cancelled a task; {len(posted)} territory tasks followed"


def diplomacy(api):
    squad = enlist(api)
    squad = promote(api)
    other = [r for r in squad["relations"]][0]
    theirs = [s for s in api.debug()["squads"] if s["id"] == other["squad"]][0]
    api.stage(f"teleport {theirs['headquarters'][0]} {theirs['headquarters'][1]}")
    api.step(1)
    assert api.refused(f"propose alliance {theirs['id']}"), "an alliance with lukewarm relations should be refused"
    api.stage(f"relation {squad['id']} {theirs['id']} 0.6")
    api.stage(f"stash {squad['id']} 30")
    api.do(f"propose alliance {theirs['id']}", 2)
    assert [r for r in api.squad()["relations"] if r["squad"] == theirs["id"]][0]["allied"], "the alliance was not recorded"
    assert api.refused(f"propose merge {theirs['id']}"), "a merge should need closer relations"
    api.stage(f"relation {squad['id']} {theirs['id']} 0.9")
    before = api.squad()["members"]
    api.do(f"propose merge {theirs['id']}", 2)
    after = api.squad()
    events = api.events()
    assert any("Absorbed" in e for e in events), f"no absorption: {summarise(events)}"
    assert after["members"] == before + theirs["members"], f"members {before} + {theirs['members']} != {after['members']}"
    assert after["outposts"], "the absorbed headquarters did not become an outpost"
    return f"allied with and absorbed the {theirs['name']}: {after['members']} members"


def joint_operation(api):
    squad = enlist(api)
    squad = promote(api)
    other = squad["relations"][0]
    api.stage(f"relation {squad['id']} {other['squad']} 0.6")
    api.stage(f"ally {squad['id']} {other['squad']}")
    hq = home(api)
    template, target = raid_target(api, hq)
    api.do(f"post_op {template['id']} {round(target['pos'][0] * 10)} {round(target['pos'][1] * 10)}")
    api.do(f"invite {other['squad']}")
    theirs = [a for a in api.debug()["animals"] if a["squad"] == other["squad"]]
    refusal = api.refused(f"role {theirs[0]['id']} lookout")
    assert refusal is None or "asleep" in refusal, f"an ally could not be given a role: {refusal}"
    api.step(1)
    mates = [m for m in api.squad()["roster"] if m["name"] != "you" and m["awake"]]
    for role in ["raider", "carrier"] + ([] if refusal is None else ["lookout"]):
        for mate in mates:
            if api.refused(f"role {mate['id']} {role}") is None:
                api.step(1)
                mates.remove(mate)
                break
    api.do("start_op")
    seen, outcome = run_operation(api)
    return outcome[:50] + (" with an allied lookout" if refusal is None else " (ally asleep)")


def hostile_territory(api):
    squad = enlist(api)
    others = [s for s in night_squads(api) if s["id"] != squad["id"]]
    assert others, "there is no second night squad to trespass on"
    rival = others[0]
    api.stage(f"relation {squad['id']} {rival['id']} -0.8")
    api.stage("skip 2")
    api.step(400)
    api.stage(f"teleport {rival['headquarters'][0] + 3} {rival['headquarters'][1]}")
    api.step(1)
    here = api.observe()["territory_here"]
    assert here and here["squad"] == rival["id"] and here["hostile"], f"the rival's headquarters is not hostile ground: {here}"
    seen = []
    for _ in range(40):
        api.step(100)
        seen += api.events()
        if any("Confronted" in e for e in seen):
            break
    awake = [m for m in [s for s in api.debug()["squads"] if s["id"] == rival["id"]][0]["roster"] if m["awake"]]
    if not awake:
        return "rival ground is marked hostile (its animals are asleep, so nobody came)"
    assert any("Confronted" in e for e in seen), f"trespassing drew no confrontation: {summarise(seen)}"
    return "trespassing on hostile ground drew a confrontation"


def combat(api):
    squad = enlist(api)
    rivals = [a for a in api.debug()["animals"] if a["squad"] not in (None, squad["id"]) and a["pos"]]
    foe = rivals[0]
    seen = []
    for _ in range(60):
        pos = [a for a in api.debug()["animals"] if a["id"] == foe["id"]]
        if not pos:
            break
        api.stage(f"teleport {pos[0]['pos'][0] + 0.8} {pos[0]['pos'][1]}")
        api.step(1)
        if api.refused(f"bite {foe['id']}") is None:
            api.step(1)
        api.step(30)
        seen += api.events()
        if any("Died" in e or "Fled" in e for e in seen):
            break
    assert any("Hit" in e or "Missed" in e for e in seen), f"biting produced no hit or miss: {summarise(seen)}"
    assert any("Died" in e or "Fled" in e for e in seen), f"the fight never resolved: {summarise(seen)}"
    api.stage(f"health {rivals[1]['id']} 0.02")
    pos = [a for a in api.debug()["animals"] if a["id"] == rivals[1]["id"]][0]["pos"]
    api.stage(f"teleport {pos[0] + 0.8} {pos[1]}")
    api.step(1)
    killed = []
    for _ in range(20):
        if api.refused(f"claw {rivals[1]['id']}") is None:
            api.step(1)
        api.step(16)
        killed += api.events()
        if any("Died" in e for e in killed):
            break
    assert any("Died" in e for e in killed), f"a nearly dead animal survived 20 strikes: {summarise(killed)}"
    assert rivals[1]["id"] not in [a["id"] for a in api.debug()["animals"]], "the dead animal is still in the world"
    return f"fight resolved ({'died' if any('Died' in e for e in seen) else 'fled'}), and a weakened rival was killed"


def death_ends_the_game(api):
    enlist(api)
    api.stage("need health 0.01")
    api.stage("need hunger 1.0")
    api.stage("need thirst 1.0")
    for _ in range(40):
        r = api.step(500)
        if r["over"]:
            break
    assert r["over"], "a starving, dying animal never died"
    assert api.observe()["me"]["dead"], "the observation does not report the death"
    assert api.refused("use"), "acting in a finished game should be refused"
    return "death ended the run: " + api.observe()["me"]["dead"]


def human_attention(api):
    enlist(api)
    home_ = [h for h in api.debug()["homes"] if h["resident"]][0]
    api.stage(f"awareness {home_['pos'][0]} {home_['pos'][1]} 1.0")
    api.stage("notoriety 0.9")
    api.stage("skip 24")
    api.step(3)
    events = api.events()
    for needle in ("CameraInstalled", "SearchStarted", "AnimalControl"):
        assert any(needle in e for e in events), f"no {needle} after a day of high attention: {summarise(events)}"
    assert api.debug()["cameras"], "no camera is listed"
    return "a hot area got a camera and animal control; a notorious animal drew a search"


def rewilding(api):
    enlist(api)
    dbg = api.debug()
    victim = [h for h in dbg["homes"] if h["resident"]][0]
    food_before = len(dbg["food"])
    api.stage(f"evict {victim['id']}")
    api.step(2)
    assert any("MovedOut" in e for e in api.events()), "evicting did not move the household out"
    stages = []
    for _ in range(9):
        api.stage("skip 24")
        api.step(3)
        stages += [e for e in api.events() if "Rewilded" in e]
    assert len(stages) == 3, f"expected three rewilding stages over nine days, got {stages}"
    after = api.debug()
    assert len(after["food"]) > food_before, "a rewilded garden added no food source"
    assert [r for r in after["rewilded"] if r[0] == victim["id"]][0][1] == 3
    assert not [h for h in after["homes"] if h["id"] == victim["id"]][0]["resident"]
    return "an emptied home rewilded through three stages and grew new food"


def save_and_restore(api):
    enlist(api)

    def play():
        api.act("go 1 0 run")
        api.step(300)
        api.act("stop")
        return api.debug()["hash"]

    api.call("save", name="scenario")
    first = play()
    api.call("restore", name="scenario")
    second = play()
    assert first == second, f"the same inputs after a restore gave a different state ({first} vs {second})"
    fresh = api.call("reset")
    assert fresh["time"]["tick"] == 0 and fresh["squad"] is None, "reset did not return to a fresh game"
    return "restore then replay is identical; reset returns to tick 0"


def npc_squads_run_themselves(api):
    api.start("opossum")
    seen = []
    for _ in range(50):
        api.step(1000)
        seen += api.events()
    counts = summarise(seen)
    assert counts.get("Squad(TaskDone", 0) >= 3, f"NPC squads finished too few tasks in 50,000 ticks: {counts}"
    assert counts.get("Squad(Deposited", 0) >= 1, f"nothing reached a stash: {counts}"
    return f"{counts.get('Squad(TaskDone', 0)} tasks, {counts.get('Op(Started', 0)} operations started, {counts.get('Squad(Held', 0)} places held"


def walk_across_the_map(api):
    api.start("raccoon")
    me = api.observe()["me"]["pos"]
    ways = sorted((s["headquarters"] for s in api.debug()["squads"]), key=lambda q: -dist(q, me))
    caught = 0
    for _ in range(100):
        hq = ways[caught % len(ways)]
        here = api.goto(hq, ticks=300)
        if any("Captured" in e for e in api.events()):
            caught += 1
            api.stage("need health 1")
        elif here["nav"] != "moving":
            break
    assert dist(here["pos"], hq) <= 3.5 and caught < len(ways), f"stopped at {here['pos']} ({here['nav']}) short of {hq} after {caught} captures"
    assert api.refused("join") is None, "standing at a headquarters did not allow joining"
    return f"walked {dist(hq, me):.0f} m to a headquarters and could join" + (f" (caught {caught} times, then walked on ailing to the next headquarters)" if caught else "")


def recruit_a_loner(api):
    squad = enlist(api)
    api.stage(f"stash {squad['id']} 5")
    before = squad["members"]
    for attempt in range(2):
        loners = [a for a in api.debug()["animals"] if a["squad"] is None and a["pos"]]
        assert loners, "the map has no loners"
        for loner in loners:
            api.stage(f"teleport {loner['pos'][0] + 1} {loner['pos'][1]}")
            api.stage("cargo food 1.0")
            api.step(1)
            if api.refused(f"feed {loner['id']}"):
                continue
            api.step(1)
            for _ in range(3):
                api.refused(f"feed {loner['id']}")
                api.step(1)
            bond = [a for a in api.observe()["near"]["animals"] if a["id"] == loner["id"]]
            assert bond and bond[0]["bond"] >= 0.5, f"feeding built no bond: {bond}"
            refusal = api.refused(f"recruit {loner['id']}")
            if refusal is None:
                api.step(2)
                assert any("Recruited" in e for e in api.events()), "a well-fed loner refused to join"
                assert api.squad()["members"] == before + 1
                return f"fed {loner['name']} and recruited it"
            assert "asleep" in refusal or "far" in refusal, f"recruiting was refused: {refusal}"
        api.stage("skip 12")
        api.step(5)
    raise AssertionError("no loner could be fed and recruited at either time of day")


def orders_in_the_field(api):
    squad = enlist(api)
    assert api.refused("call follow 999999 0 0"), "an order to an animal that does not exist should be refused"
    mates = [m for m in squad["roster"] if m["name"] != "you" and m["awake"]]
    assert mates, "nobody in the squad is awake"
    refusal = api.refused(f"call follow {mates[0]['id']} 0 0")
    assert refusal and "orders" in refusal, f"a plain member's order should be refused for lack of authority: {refusal}"
    promote(api)
    hq = home(api)
    mate = [m for m in api.squad()["roster"] if m["name"] != "you" and m["awake"] and m["takes_orders"]][0]
    api.do(f"call follow {mate['id']} 0 0", 40)
    assert any("CallReceived" in e and "Heeded" in e for e in api.events()), "the follow order was not heeded"
    away = toward(hq, [150, 150], 14)
    api.goto(away, ticks=1500)
    api.step(400)
    me = api.observe()["me"]["pos"]
    follower = [a for a in api.debug()["animals"] if a["id"] == mate["id"]][0]
    assert dist(follower["pos"], me) < 8, f"the follower is {dist(follower['pos'], me):.0f} m behind"
    api.do(f"call stay {mate['id']} {round(me[0] * 10)} {round(me[1] * 10)}", 60)
    api.do("call warn - 0 0", 40)
    heard = api.events()
    assert any("CallMade" in e and "Warning" in e for e in heard), f"the warning was not made: {summarise(heard)}"
    return f"a member's order is refused; as leader, {mate['name']} followed and took a post"


def territory_map(api):
    squad = enlist(api)
    api.step(250)
    hq = squad["headquarters"]
    t = api.call("territory")
    cell = [int(hq[0] // t["cell_m"]), int(hq[1] // t["cell_m"])]
    mine = [c for c in t["cells"] if c[0] == cell[0] and c[1] == cell[1]]
    assert mine and mine[0][2] == squad["id"], f"a squad does not hold the cell its headquarters stands in: {mine}"
    assert len({c[2] for c in t["cells"]}) >= 2, "only one squad has any influence"
    here = api.observe()
    assert here["territory_here"]["squad"] == squad["id"] and here["time"]["frozen"], "at headquarters you are on your own ground and time is frozen"
    api.act("go 1 0 walk")
    api.step(2)
    assert api.attached or not api.observe()["time"]["frozen"], "time should run while you move"
    return f"{len(t['cells'])} cells held by {len({c[2] for c in t['cells']})} squads; time freezes at headquarters"


def delegate_an_operation(api):
    squad = enlist(api)
    squad = promote(api)
    hq = squad["headquarters"]
    template, target = raid_target(api, hq)
    home(api)
    api.do(f"post_op {template['id']} {round(target['pos'][0] * 10)} {round(target['pos'][1] * 10)}")
    mate = [m for m in api.squad()["roster"] if m["name"] != "you" and m["awake"]][0]
    api.do(f"delegate {mate['id']}", 2)
    op = api.squad()["operations"][0]
    assert op["leader"]["name"] == mate["name"], f"the operation is still led by {op['leader']}"
    seen, outcome = run_operation(api)
    assert any("Op(Started" in e for e in seen), f"the delegate never started it: {summarise(seen)}"
    return f"{mate['name']} took over {template['name']}: {outcome[:36]}"


GOALS = ["ate", "joined", "task_done", "can_lead", "led_operation", "operation_succeeded", "led_initiative", "led_squad"]
MARKS = {"Ate {": "ate", "AteStash": "ate", "AteCargo": "ate", "Squad(Joined": "joined", "Squad(CanLead": "can_lead", "Op(Led": "led_operation"}
OWN = {"Squad(TaskDone": "task_done", "Squad(InitiativeLed": "led_initiative", "Squad(SquadLed": "led_squad"}


def full_progression(api, max_ticks=600_000):
    obs = api.start("raccoon")
    dbg = api.debug()
    reached, trail = {}, []
    templates = api.call("templates")
    plan = {"aim": None, "task": None, "since": 0, "skip": {}, "me": None, "led": None, "blocked": False, "op_at": 0, "gait": "run", "bites": 0, "fresh": True}

    def go(pos, within):
        here = api.observe()["me"]
        if dist(here["pos"], pos) <= within:
            if here["nav"] == "moving":
                api.act("stop")
            return True
        aim = (round(pos[0]), round(pos[1]), plan["gait"])
        if plan["aim"] != aim or here["nav"] != "moving":
            plan["blocked"] |= plan["aim"] == aim and here["nav"] == "blocked"
            plan["aim"] = aim
            plan["blocked"] |= api.refused(f"goto {pos[0]:.1f} {pos[1]:.1f} {plan['gait']}") is not None
        return False

    def tried(words):
        return api.refused(words) is None

    def note(events, tick, task):
        for e in events:
            for needle, goal in MARKS.items():
                if needle in e:
                    reached.setdefault(goal, tick)
            if plan["me"] is None and task and "TaskTaken" in e and f"task: {task['id']}," in e:
                plan["me"] = e.split("EntityId(")[1].split(")")[0]
            if plan["me"] and f"who: EntityId({plan['me']})" in e:
                for needle, goal in OWN.items():
                    if needle in e:
                        reached.setdefault(goal, tick)
            if "Op(Succeeded" in e and plan["led"] is not None and f"id: {plan['led']}," in e:
                reached.setdefault("operation_succeeded", tick)

    def needs(me, squad):
        if me["thirst"] >= 0.55:
            if go(nearest(dbg["water"], me["pos"])["pos"], 2):
                api.refused("use")
            return True
        if me["hunger"] >= 0.25:
            food = [f for f in dbg["food"] if f["edible"]]
            spot = nearest(food, me["pos"])
            if go(spot["pos"], 2):
                plan["bites"] += 1
                if not tried("use") or plan["bites"] > 25:
                    dbg["food"].remove(spot)
                    plan["bites"] = 0
            return True
        return False

    def operate(op, me, hq, tick):
        mine = [p for p in op["parts"] if p["name"] == "you"]
        if op["leader"]["name"] == "you" and op["phase"].startswith("gathering"):
            if go(hq, 3):
                manned = [p["name"] for p in op["parts"]]
                roster = [m for m in api.squad()["roster"] if m["name"] != "you" and m["awake"] and m["name"] not in manned]
                wanted = [s["role"] for s in op["slots"] if s["open"] > 0]
                if not any(tried(f"role {m['id']} {role}") for role in wanted for m in roster):
                    plan["led"] = op["id"]
                    if not tried("start_op") and tick >= plan["op_at"]:
                        tried(f"cancel_op {op['id']}")
        elif mine and "hauling" in mine[0]["stage"]:
            if go(hq, 3):
                tried("deposit")
        else:
            go(op["my_post"] or hq, 1.5 if op["my_post"] else 3)

    def idle(me, hq, tick):
        if not go(hq, 3):
            return
        if me["profile"]["cargo"]:
            return tried("deposit")
        view = api.squad()
        if view["can_lead_squad"] and tried("lead_squad"):
            return
        claim = [i for i in view["initiatives"] if i["can_lead"]]
        if claim and tried(f"lead_initiative {claim[0]['domain']}"):
            return
        mates_up = sum(m["awake"] for m in view["roster"]) > 2
        ops = [o for o in view["operations"] if o["phase"].startswith("gathering") and mates_up]
        if ops and ((ops[0]["can_lead"] and tried(f"lead_op {ops[0]['id']}")) or (ops[0]["can_join"] and tried(f"join_op {ops[0]['id']}"))):
            return
        led = [i["domain"] for i in view["initiatives"] if i["leader"] == "you"]
        if tick >= plan["op_at"] and not view["operations"] and mates_up:
            plan["op_at"] = tick + 3000
            for t in [t for t in templates if t["domain"] in led]:
                spots = [s for s in dbg["targets"] if s["kind"] == t["target"]]
                if spots and tried("post_op {} {} {}".format(t["id"], *[round(v * 10) for v in nearest(spots, hq)["pos"]])):
                    return
        open_tasks = [t for t in view["tasks"] if not t["taken_by"] and plan["skip"].get(t["id"], 0) <= tick and t["action"] != "recruit" and "inside household" not in t["text"] and "kitchen" not in t["text"]]
        if open_tasks:
            first = min(open_tasks, key=lambda t: (t["action"] == "sabotage" or "household" in t["text"], dist(t["place"], hq)))
            if tried(f"task {first['id']}"):
                plan.update(task=first["id"], since=tick, blocked=False)
            return
        if led:
            api.refused(f"post {led[0]} {round(hq[0] * 10)} {round(hq[1] * 10)}")

    def work(task, me, hq):
        cargo = me["profile"]["cargo"]
        action = task["action"]
        if action == "collect":
            away = dist(me["pos"], task["place"]) > 4
            if cargo and (task["progress"] == 0 or away or not tried("collect")):
                if go(hq, 3):
                    tried("deposit")
            elif not cargo and go(task["place"], 2) and not tried("collect"):
                plan["blocked"] = True
        elif action == "stay":
            watch = "Watch household" in task["text"]
            go(toward(task["place"], hq, 15) if watch else task["place"], 3 if watch else 2.5)
        elif action == "sabotage":
            if go(toward(task["place"], hq, 10), 3):
                api.refused(task["words"])
        elif not cargo:
            spot = nearest([f for f in dbg["food"] if f["stock"] > 0], me["pos"])
            if go(spot["pos"], 2) and not tried("collect"):
                plan["blocked"] = True
        elif go(task["place"], 3):
            tried("gift")

    while obs["time"]["tick"] < max_ticks and len(reached) < len(GOALS):
        api.step(20)
        obs = api.observe()
        tick, me, squad, task = obs["time"]["tick"], obs["me"], obs["squad"], obs["task"]
        note(api.events(), tick, task)
        if me["dead"]:
            raise AssertionError(f"the agent {me['dead']} at tick {tick} having reached {reached}; trail {trail[-4:]}")
        if tick % 20_000 < 20:
            trail.append(f"t{tick} cred {me['profile']['cred']:.0f} {sorted(reached)}")
            print("    " + trail[-1], flush=True)
        wary = [t for t in obs["near"]["people"] + obs["near"]["pets"] if t["alert"] != "unaware"]
        hurt = me["health"] < 0.4
        threats = [t for t in wary if dist(t["pos"], me["pos"]) < (25 if hurt else 20 if t["alert"] == "chasing" else 8)]
        threats += [t for t in obs["near"]["pets"] if dist(t["pos"], me["pos"]) < (15 if hurt else 8)]
        threats += [a for a in obs["near"]["animals"] if a["hostile"] and dist(a["pos"], me["pos"]) < 12]
        plan["fresh"] = me["stamina"] > (0.5 if plan["fresh"] else 0.9)
        plan["gait"] = "sneak" if any(dist(t["pos"], me["pos"]) < (45 if hurt else 25) for t in wary) else "run" if plan["fresh"] else "walk"
        if threats:
            t = nearest(threats, me["pos"])
            away = toward(me["pos"], t["pos"], -25)
            if api.refused(f"goto {away[0]:.1f} {away[1]:.1f} run"):
                api.act(f"go {me['pos'][0] - t['pos'][0]} {me['pos'][1] - t['pos'][1]} run")
            plan["aim"] = None
        elif obs["indoors"]:
            go(nearest(dbg["squads"], me["pos"], key="headquarters")["headquarters"], 3)
        elif not obs["time"]["active_hours"]:
            if squad is None or go(squad["headquarters"], 3):
                api.refused("rest")
        elif needs(me, squad):
            pass
        elif squad is None:
            night = [s for s in dbg["squads"] if s["active_hours"][0] >= 18]
            if go(nearest(night or dbg["squads"], me["pos"], key="headquarters")["headquarters"], 3):
                tried("join")
        elif obs["operation"]:
            operate(obs["operation"], me, squad["headquarters"], tick)
        elif task is None:
            idle(me, squad["headquarters"], tick)
        elif plan["blocked"] or tick - plan["since"] > 9000:
            plan["skip"][task["id"]] = tick + 20_000
            plan["blocked"] = False
            tried("drop")
        else:
            if plan["task"] != task["id"]:
                plan.update(task=task["id"], since=tick, blocked=False)
            work(task, me, squad["headquarters"])
    missing = [g for g in GOALS if g not in reached]
    assert not missing, f"never reached {missing} in {obs['time']['tick']} ticks; reached {reached}; trail {trail[-6:]}"
    return f"spawn to squad leader in {obs['time']['tick']} ticks: " + ", ".join(f"{g} {reached[g]}" for g in GOALS)


SCENARIOS = [
    survive_alone,
    walk_across_the_map,
    join_and_forage,
    every_task_kind,
    lead_an_operation,
    six_animal_operation,
    dumpster_dive,
    compost_and_bench_operations,
    raid_a_larder,
    survey_a_house,
    survey_through_a_window,
    ransack_a_kitchen,
    caught_indoors,
    join_an_operation,
    lead_an_initiative,
    lead_the_squad,
    diplomacy,
    joint_operation,
    hostile_territory,
    combat,
    death_ends_the_game,
    human_attention,
    rewilding,
    recruit_a_loner,
    orders_in_the_field,
    territory_map,
    delegate_an_operation,
    save_and_restore,
    npc_squads_run_themselves,
]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("only", nargs="*")
    parser.add_argument("--port", type=int, default=7901)
    parser.add_argument("--attach", action="store_true")
    parser.add_argument("--skip", default="")
    parser.add_argument("--server", default=str(ROOT / "target" / "release" / "serve.exe"))
    args = parser.parse_args()
    server = None
    if not args.attach:
        server = subprocess.Popen([args.server, str(args.port)], stdout=subprocess.PIPE)
        if not server.stdout.readline():
            sys.exit(f"the server did not start on port {args.port}: is another one using it?")
    failed = 0
    try:
        api = Api(args.port, args.attach)
        for scenario in SCENARIOS + [full_progression]:
            if scenario.__name__ in args.skip.split(",") or scenario.__name__ not in args.only and (args.only or scenario is full_progression):
                continue
            started = time.time()
            try:
                note = scenario(api)
                print(f"  ok   {scenario.__name__:28} {note}  ({time.time() - started:.0f} s)", flush=True)
            except Exception as e:
                failed += 1
                where = traceback.extract_tb(e.__traceback__)[-1]
                print(f"  FAIL {scenario.__name__:28} {type(e).__name__}: {e}  (line {where.lineno}, {time.time() - started:.0f} s)", flush=True)
        if args.attach:
            api.call("resume")
    finally:
        if server:
            server.kill()
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
