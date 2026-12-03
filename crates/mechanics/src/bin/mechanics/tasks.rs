use std::collections::BTreeSet;
use std::process::ExitCode;

use area::geom::ring_offsets;
use mechanics::calls::{CallKind, Errand};
use mechanics::features::bin_positions;
use mechanics::tuning::tuning;
use mechanics::{Command, EventKind, Play};
use sim::humans::{JobKind, PeopleEvent, Presence, ThingKind};
use sim::map::{MapData, Solid, Vec2};
use sim::species::Species;
use sim::{EntityId, Gait, Movers, SimConfig, TICKS_PER_SECOND};

const TPS: u64 = TICKS_PER_SECOND as u64;

fn rot(v: Vec2, deg: f32) -> Vec2 { v.rot(deg.to_radians()) }
fn dir(from: Vec2, to: Vec2) -> Vec2 { (to - from).norm() }
fn secs_since(sim: &Play, t0: u64) -> f32 { (sim.tick() - t0) as f32 / TPS as f32 }
fn me(sim: &Play) -> EntityId { sim.world().shared.player }
fn pos(sim: &Play, id: EntityId) -> Vec2 { sim.world().shared.bodies.get(&id).map_or(Vec2::ZERO, |b| b.pos) }
fn step(sim: &mut Play, cmds: &[Command]) { let _ = sim.step(cmds); }
fn step_opt(sim: &mut Play, cmd: Option<Command>) { match cmd { Some(c) => step(sim, &[c]), None => step(sim, &[]) } }
fn idle(sim: &mut Play, ticks: u64) { for _ in 0..ticks { step(sim, &[]); } }
fn fmt(t: Option<f32>) -> String { t.map_or("never".into(), |s| format!("{s:.1}s")) }

fn on_ground(map: &MapData, solids: &[Solid], p: Vec2) -> bool {
    let z = map.ground_height(p);
    !solids.iter().any(|s| s.form.covers(p) && s.span(map, p).1 > z + 0.15)
}

pub struct Level {
    pub name: String,
    pub map: MapData,
    pub g: mapgen::gamify::Gamified,
}

pub fn build(area: &area::Area, name: &str, when: &str, stage: &str, seed: u64) -> Result<Level, String> {
    let mut map = mapgen::gamify_area(area, seed).map_err(|e| e.to_string())?;
    let spec = place::PlanSpec { when: when.into(), residents: None, stage: stage.into(), days: 2 };
    let g = place::plan(&mut map, area.place.lat, area.place.lon, mapgen::surveyed_lots(area), &spec, seed)?;
    map.build_index();
    Ok(Level { name: name.into(), map, g })
}

pub fn without_pets(l: &Level) -> Level {
    let mut g = l.g.clone();
    g.plan.pets.clear();
    g.plan.households.iter_mut().for_each(|h| h.pets.clear());
    Level { name: l.name.clone(), map: l.map.clone(), g }
}

pub fn sim_of(l: &Level, species: Species, at: Vec2) -> Result<Play, String> {
    let mut sim = play_with_crew(l, species, at)?;
    let crew = std::mem::take(&mut sim.modules.crew.animals);
    sim.modules.squads.squads.iter_mut().for_each(|s| s.members.clear());
    let w = sim.world_mut_unlogged();
    for a in crew {
        w.shared.bodies.remove(&a.id);
        w.shared.movers.drivers.remove(&a.id);
    }
    Ok(sim)
}

pub fn play_with_crew(l: &Level, species: Species, at: Vec2) -> Result<Play, String> {
    let grid = &l.g.plan.grid;
    let spots = std::iter::once(at).chain(ring_offsets(4.8, 0.4, 12).map(|o| at + o));
    let mut last = String::new();
    for p in spots.filter(|p| *p == at || grid.walkable(*p)) {
        let mut map = l.map.clone();
        map.spawn = p;
        match Play::new(SimConfig { seed: 7, species }, map, l.g.plan.clone()) {
            Ok(s) => return Ok(s),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

fn toward(sim: &Play, to: Vec2, gait: Gait) -> Option<Command> {
    let d = &sim.world().shared.movers.drivers[&me(sim)];
    let i = Movers::toward(d, to, gait == Gait::Run, gait == Gait::Sneak);
    (i.dir.len() > 1e-3).then(|| Command::Move { x: (i.dir.x * 1000.0).round() as i16, y: (i.dir.y * 1000.0).round() as i16, gait })
}

fn put(sim: &mut Play, at: Vec2) -> bool {
    let w = sim.world_mut_unlogged();
    let id = w.shared.player;
    let Ok(p) = w.shared.movers.place(id, at) else { return false };
    if let Some(b) = w.shared.bodies.get_mut(&id) { b.pos = p; }
    true
}

fn gardener(sim: &Play, l: &Level) -> Option<(usize, Vec2, Vec2)> {
    let g = l.g.gardener?;
    let h = &sim.world().modules.humans;
    let i = h.humans.iter().position(|p| p.resident == g)?;
    let (eye, _, look) = h.eye(&sim.world().shared, i);
    Some((i, eye, look))
}

fn refused_since(sim: &Play, t0: u64) -> Vec<String> {
    let id = me(sim);
    sim.world().modules.humans.events_since(t0)
        .filter_map(|(_, e)| if let PeopleEvent::Refused { animal, why } = e { (*animal == id).then(|| why.clone()) } else { None })
        .collect()
}

fn time_to_spot(sim: &mut Play, who: usize, at: Vec2, across: Vec2, gait: Option<Gait>, max_s: f32) -> Option<f32> {
    if !put(sim, at) { return None; }
    let (player, t0) = (me(sim), sim.tick());
    let mut side = 1.0_f32;
    for _ in 0..(max_s * TPS as f32) as u64 {
        let cmd = gait.and_then(|g| {
            if pos(sim, player).dist(at + across * side) < 0.3 { side = -side; }
            toward(sim, at + across * side, g)
        });
        step_opt(sim, cmd);
        let h = &sim.world().modules.humans;
        if h.humans[who].mind.awareness_of(player) >= sim::humans::SPOT
            || h.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == player))
        {
            return Some(secs_since(sim, t0));
        }
    }
    None
}

fn later_or_never(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) { (None, _) => true, (Some(_), None) => false, (Some(x), Some(y)) => x >= y - 0.05 }
}

pub struct Checks { pub failed: Vec<String> }

impl Checks {
    pub fn hard(&mut self, place: &str, ok: bool, what: String) {
        println!("    {} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok { self.failed.push(format!("{place}: {what}")); }
    }
}

fn alone_but_gardener(sim: &Play, l: &Level, p: Vec2) -> bool {
    let g = gardener(sim, l).map(|(who, _, _)| who);
    sim.world().modules.humans.humans.iter().enumerate().filter(|(i, h)| Some(*i) != g && h.presence == Presence::Outside).all(|(_, h)| pos(sim, h.id).dist(p) > 12.0)
}

fn stealth(day: &Level, night: &Level, ck: &mut Checks) {
    println!("  stealth (the gardener watching; 9 m in front unless said):");
    let Some(chair) = day.g.chair else { println!("    (no garden stage here)"); return; };
    let (c, f, grid) = (day.g.plan.things[chair as usize].pos, day.g.plan.things[chair as usize].facing.norm(), &day.g.plan.grid);
    let across = rot(f, 90.0);
    let open_line = |p: Vec2| (-4..=4).all(|k| { let q = p + across * (k as f32 * 0.25); grid.walkable(q) && grid.sight_clear(c, 1.1, q, 0.15, 0.4) && !day.map.is_blocked(q) });
    let Some(front) = [9.0_f32, 8.0, 10.0, 7.0, 6.0, 5.0, 4.0, 3.5, 3.0]
        .iter().flat_map(|r| [0.0_f32, 10.0, -10.0, 20.0, -20.0, 30.0, -30.0].map(move |a| c + rot(f, a) * *r))
        .find(|p| open_line(*p) && sim_of(day, Species::Squirrel, *p).is_ok_and(|sim| alone_but_gardener(&sim, day, *p)))
    else { println!("    (no open spot 3-10 m in front of the chair)"); return; };
    let mut times = Vec::new();
    for g in [None, Some(Gait::Sneak), Some(Gait::Walk), Some(Gait::Run)] {
        let mut sim = sim_of(day, Species::Squirrel, front).expect("checked standable");
        let Some((who, eye, _)) = gardener(&sim, day) else { println!("    (the gardener is not out)"); return; };
        if g.is_none() {
            let p = &sim.world().modules.humans.humans[who];
            println!("    the gardener: {:?}, {:?}, {:.1} m from the chair", p.presence, p.life.posture, eye.dist(c));
        }
        times.push(time_to_spot(&mut sim, who, front, across, g, 20.0));
    }
    println!("    spotted after: still {}, sneak {}, walk {}, run {}", fmt(times[0]), fmt(times[1]), fmt(times[2]), fmt(times[3]));
    ck.hard(&day.name, later_or_never(times[0], times[1]) && later_or_never(times[1], times[2]) && later_or_never(times[2], times[3]), "the faster you move the sooner you are spotted".into());
    ck.hard(&day.name, times[3].is_some(), "running in plain view at 9 m is spotted".into());
    let night_t = sim_of(night, Species::Squirrel, front).ok().and_then(|mut sim| {
        let h = &sim.world().modules.humans;
        let who = h.humans.iter().position(|p| p.presence == Presence::Outside && pos(&sim, p.id).dist(front) < 25.0)?;
        let (at, look) = (pos(&sim, h.humans[who].id), h.humans[who].life.facing);
        time_to_spot(&mut sim, who, at + look * 9.0, rot(look, 90.0), Some(Gait::Walk), 20.0).or(Some(f32::INFINITY))
    }).filter(|t| t.is_finite());
    println!("    walking: day {}, night {}", fmt(times[2]), fmt(night_t));
    ck.hard(&day.name, later_or_never(night_t, times[2]), "the dark hides you at least as well as daylight".into());
    let Ok(mut sim) = sim_of(day, Species::Squirrel, front) else { return };
    let Some((who, eye, _)) = gardener(&sim, day) else { return };
    let hidden_line = |p: Vec2| (-4..=4).all(|k| { let q = p + across * (k as f32 * 0.25); grid.walkable(q) && !grid.sight_clear(eye, 1.2, q, 0.35, 0.4) && !day.map.is_blocked(q) });
    match (0..72).flat_map(|k| [6.0_f32, 8.0, 10.0, 12.0].map(move |r| c + rot(f, (k as f32 - 36.0) * 2.5) * r)).find(|p| hidden_line(*p)) {
        Some(p) => {
            let t = time_to_spot(&mut sim, who, p, across, Some(Gait::Walk), 15.0);
            println!("    walking behind cover {:.0} m off: spotted {}", p.dist(c), fmt(t));
            ck.hard(&day.name, t.is_none(), "cover hides a walking animal from the chair".into());
        }
        None => println!("    (no cover in front of the chair to test)"),
    }
    let behind = |hard: bool| (0..36).flat_map(|k| [3.0_f32, 3.5, 4.0, 5.0].map(move |r| c + rot(-f, (k as f32 - 18.0) * 3.0) * r))
        .find(|p| grid.walkable(*p) && (sim::humans::senses::surface_noise(&day.map, *p) >= 1.0) == hard);
    let heard_at = |at: Vec2| -> Option<f32> {
        let mut sim = sim_of(day, Species::Squirrel, at).ok()?;
        let (who, _, _) = gardener(&sim, day)?;
        let id = sim.world().modules.humans.humans[who].id;
        put(&mut sim, at);
        let (t0, mut side) = (sim.tick(), 1.0_f32);
        for _ in 0..200u64 {
            if pos(&sim, me(&sim)).dist(at + across * side) < 0.4 { side = -side; }
            let cmd = toward(&sim, at + across * side, Gait::Walk);
            step_opt(&mut sim, cmd);
            if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Heard { who, .. } if *who == id)) {
                return Some(secs_since(&sim, t0));
            }
        }
        None
    };
    match (behind(false), behind(true)) {
        (Some(soft), Some(hard)) => {
            let (a, b) = (heard_at(soft), heard_at(hard));
            println!("    walking behind the chair: heard on grass {} ({:.1} m), on paving/decking {} ({:.1} m)", fmt(a), soft.dist(c), fmt(b), hard.dist(c));
            ck.hard(&day.name, later_or_never(a, b) || hard.dist(c) > soft.dist(c) + 0.6, "a hard surface is heard at least as soon as grass".into());
        }
        _ => println!("    (no grass and paving pair behind the chair)"),
    }
}

fn pets(day: &Level, ck: &mut Checks) {
    println!("  pets:");
    let grid = &day.g.plan.grid;
    let Ok(sim) = sim_of(day, Species::Squirrel, day.map.spawn) else { return };
    let h = &sim.world().modules.humans;
    match h.pets.iter().position(|p| p.kind == sim::humans::PetKind::Dog && p.presence == Presence::Outside) {
        Some(di) => {
            let (at, smell) = (pos(&sim, h.pets[di].id), h.plan.pets[h.pets[di].pet as usize].smell_m);
            if let Some(p) = (0..72).map(|k| at + rot(Vec2::new(1.0, 0.0), k as f32 * 5.0) * (smell * 0.5)).find(|p| grid.walkable(*p) && !grid.sight_clear(at, 0.5, *p, 0.3, 0.3)) {
                let mut sim = sim_of(day, Species::Squirrel, p).unwrap();
                put(&mut sim, p);
                let mut aware = 0.0_f32;
                for _ in 0..200 {
                    step(&mut sim, &[]);
                    aware = aware.max(sim.world().modules.humans.pets[di].mind.awareness_of(me(&sim)));
                }
                println!("    a dog, the animal still and out of its sight {:.1} m off: awareness {aware:.2}", p.dist(at));
                ck.hard(&day.name, aware >= sim::humans::NOTICE, "a dog smells an animal it cannot see".into());
            }
        }
        None => println!("    (no dog out of doors at the start)"),
    }
    let people: Vec<Vec2> = h.humans.iter().filter(|p| p.presence == Presence::Outside).map(|p| pos(&sim, p.id)).collect();
    let Some(ci) = h.pets.iter().position(|p| p.kind == sim::humans::PetKind::Cat && p.presence == Presence::Outside && people.iter().all(|q| q.dist(pos(&sim, p.id)) > 25.0)) else {
        println!("    (no cat out of doors on its own at the start)");
        return;
    };
    let (at, facing) = (pos(&sim, h.pets[ci].id), h.pets[ci].life.facing);
    let Some(spot) = [0.0_f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0].iter().map(|a| at + rot(facing, *a) * 2.0).find(|p| grid.walkable(*p) && grid.sight_clear(at, 0.3, *p, 0.15, 0.2)) else {
        println!("    (no open ground in front of the cat)");
        return;
    };
    let mut chased = [false; 2];
    for (k, species) in [Species::Squirrel, Species::Raccoon].into_iter().enumerate() {
        let Ok(mut sim) = sim_of(day, species, spot) else { continue };
        put(&mut sim, spot);
        let (t0, player) = (sim.tick(), me(&sim));
        idle(&mut sim, 300);
        let cat_id = sim.world().modules.humans.pets[ci].id;
        chased[k] = sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::ChaseStarted { who, animal } if *who == cat_id && *animal == player));
    }
    println!("    a cat 2 m off: goes after a squirrel {}, after a raccoon {}", chased[0], chased[1]);
    ck.hard(&day.name, chased[0] && !chased[1], "a cat goes after a squirrel and leaves a raccoon be".into());
}

#[derive(Clone, Debug, Default)]
pub struct Run {
    pub done: bool,
    pub spotted: bool,
    pub caught: bool,
    pub heard: u32,
    pub food: f32,
    pub seeds: u32,
    pub mess: bool,
    pub found: bool,
    pub defences: u32,
    pub secs: f32,
}

impl Run {
    fn signature(&self) -> (bool, bool, bool, u32, u32, u32, bool, bool, u32) {
        (self.done, self.spotted, self.caught, self.heard.div_ceil(5), (self.food * 10.0) as u32, self.seeds / 3, self.mess, self.found, self.defences)
    }
}

fn score(sim: &Play, t0: u64, at: Vec2, secs: f32, done: bool, seeds: u32, food: f32) -> Run {
    let (player, h) = (me(sim), &sim.world().modules.humans);
    let ev: Vec<&PeopleEvent> = h.events_since(t0).map(|(_, e)| e).collect();
    Run {
        done,
        spotted: ev.iter().any(|e| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == player)),
        caught: ev.iter().any(|e| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == player)) || sim.journal().iter().any(|e| e.tick >= t0 && matches!(e.kind, EventKind::Captured { .. })),
        heard: ev.iter().filter(|e| matches!(e, PeopleEvent::Heard { at: h, .. } if h.dist(at) <= 6.0)).count() as u32,
        food, seeds,
        mess: h.things.iter().any(|t| t.mess),
        found: ev.iter().any(|e| matches!(e, PeopleEvent::FoundMess { .. })),
        defences: sim.journal().iter().filter(|e| e.tick >= t0 && matches!(e.kind, EventKind::DefenceAdded { .. })).count() as u32,
        secs,
    }
}

fn watched(sim: &Play) -> bool {
    let player = me(sim);
    sim.world().modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(player) >= 0.2)
}

fn wait_while_watched(sim: &mut Play, pause_ticks: u64, resume: Option<Command>) {
    step(sim, &[Command::StopEating]);
    idle(sim, pause_ticks);
    if let Some(cmd) = resume {
        step(sim, &[cmd]);
    }
}

fn go(sim: &mut Play, to: Vec2, gait: Gait, max_s: f32, careful: bool) -> bool {
    let start = sim.tick();
    while secs_since(sim, start) < max_s {
        if pos(sim, me(sim)).dist(to) <= 0.25 { return true; }
        let cmd = if careful && watched(sim) { None } else { toward(sim, to, gait) };
        step_opt(sim, cmd);
    }
    false
}

fn work(sim: &mut Play, thing: u32, job: JobKind, max_s: f32, careful: bool) -> (bool, f32, u32) {
    let (player, t0) = (me(sim), sim.tick());
    let seeds0 = sim.world().modules.humans.things[thing as usize].seeds;
    let cmd = if job == JobKind::Eat { Command::Eat { thing } } else { Command::Job { thing, kind: job } };
    step(sim, &[cmd]);
    let mut done = false;
    while secs_since(sim, t0) < max_s {
        let h = &sim.world().modules.humans;
        if h.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Refused { animal, .. } if *animal == player)) { break; }
        if h.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::JobDone { animal, .. } | PeopleEvent::Emptied { animal, .. } if *animal == player)) || h.eating(player).is_none() {
            done = true;
            break;
        }
        if careful && watched(sim) {
            wait_while_watched(sim, 40, Some(cmd));
            continue;
        }
        step(sim, &[]);
    }
    let h = &sim.world().modules.humans;
    let food = h.events_since(t0).filter_map(|(_, e)| if let PeopleEvent::JobDone { animal, food, .. } = e { (*animal == player).then_some(*food) } else { None }).sum();
    (done, food, seeds0.saturating_sub(h.things[thing as usize].seeds) as u32)
}

fn stand_at(l: &Level, t: u32, from: Vec2) -> Vec2 {
    let th = &l.g.plan.things[t as usize];
    th.pos + dir(from, th.pos) * (th.radius_m + 0.2)
}

fn call(kind: CallKind, who: EntityId, at: Vec2) -> Command {
    Command::Call { kind, who: Some(who), x_dm: (at.x * 10.0).round() as i32, y_dm: (at.y * 10.0).round() as i32 }
}

fn mapgen_start(l: &Level, c: Vec2, f: Vec2) -> Vec2 {
    let g = &l.g.plan.grid;
    for ang in [0.0, 20.0, -20.0, 40.0, -40.0] {
        let back = rot(-f, ang);
        for d in [8.0, 7.0, 6.0, 5.0, 4.0] {
            let p = c + back * d;
            if g.walkable(p) && g.clear_walk(c + back * 2.3, p) { return p; }
        }
    }
    c - f * 3.0
}

fn seed_raid(l: &Level, gait: Gait, squad: bool) -> Option<Run> {
    let chair = l.g.chair?;
    let (c, f) = (l.g.plan.things[chair as usize].pos, l.g.plan.things[chair as usize].facing.norm());
    let start = mapgen_start(l, c, f);
    let mut sim = sim_of(l, Species::Squirrel, start).ok()?;
    let t0 = sim.tick();
    let front: Vec<u32> = l.g.pots.iter().filter(|p| p.1 == "front").map(|p| p.0).collect();
    let side = rot(f, 90.0);
    let (mut seeds, mut done) = (0, true);
    if squad {
        let decoy = sim.recruit_squad_mate("grey_squirrel", start + side * 0.9).ok()?;
        let lookout = sim.recruit_squad_mate("grey_squirrel", start - side * 0.9).ok()?;
        step(&mut sim, &[call(CallKind::Send(Errand::Stay), lookout, c - f * 5.0)]);
        let (_, eye, look) = gardener(&sim, l)?;
        let grid = &l.g.plan.grid;
        let lure_ok = |p: Vec2| grid.walkable(p) && grid.sight_clear(eye, 1.2, p, 0.15, 0.4) && !l.map.is_blocked(p);
        let lure_pts: Vec<(Vec2, Vec2)> = [65.0_f32, -65.0, 45.0, -45.0, 90.0, -90.0, 30.0, -30.0]
            .iter().flat_map(|a| [5.0_f32, 4.0, 6.5].map(|d| (rot(look, *a), eye + rot(look, *a) * d)))
            .filter(|(_, p)| lure_ok(*p)).collect();
        let lure = lure_pts.iter().find(|(d, _)| l.map.in_bounds(eye + *d * 14.0)).or_else(|| lure_pts.first()).map_or_else(|| eye + rot(look, 65.0) * 5.0, |(_, p)| *p);
        step(&mut sim, &[call(CallKind::Send(Errand::Decoy), decoy, lure)]);
        let ambush = (start.dist(c) > 5.5).then(|| [3.0_f32, 3.5, 4.0].into_iter().map(|d| c - f * d).find(|p| grid.walkable(*p) && !l.map.is_blocked(*p))).flatten();
        let mut chased = false;
        for _ in 0..(40 * TPS) {
            let cmd = ambush.filter(|p| pos(&sim, me(&sim)).dist(*p) > 0.5 && !watched(&sim)).and_then(|p| toward(&sim, p, Gait::Sneak));
            step_opt(&mut sim, cmd);
            let h = &sim.world().modules.humans;
            if h.humans.iter().any(|p| matches!(p.life.reaction, sim::humans::Reaction::Chase { target, .. } if target == decoy) && pos(&sim, p.id).dist(c) > 3.5) {
                chased = true;
                break;
            }
        }
        done &= chased;
        for &t in &front {
            if !go(&mut sim, stand_at(l, t, c), Gait::Run, 8.0, false) { continue; }
            let tt = sim.tick();
            step(&mut sim, &[Command::Eat { thing: t }]);
            let s0 = sim.world().modules.humans.things[t as usize].seeds;
            loop {
                step(&mut sim, &[]);
                let (w, me_id) = (sim.world(), me(&sim));
                let warned = sim.journal().iter().any(|e| e.tick >= tt && matches!(e.kind, EventKind::LookoutAlarm { who, .. } if who == lookout));
                let noticed = w.modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(me_id) >= sim::humans::NOTICE);
                if warned && noticed || noticed && gardener(&sim, l).is_some_and(|(_, eye, _)| eye.dist(c) < 3.0) || sim.tick() - tt > 20 * TPS { break; }
                if watched(&sim) {
                    wait_while_watched(&mut sim, 30, None);
                    if !watched(&sim) && sim.world().modules.humans.things[t as usize].seeds > 0 {
                        step(&mut sim, &[Command::Eat { thing: t }]);
                    }
                    continue;
                }
                if w.modules.humans.eating(me_id).is_none() { break; }
            }
            seeds += s0.saturating_sub(sim.world().modules.humans.things[t as usize].seeds) as u32;
            if sim.world().modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(me(&sim)) >= sim::humans::NOTICE) { break; }
        }
        step(&mut sim, &[Command::StopEating]);
        go(&mut sim, c - f * 6.0, Gait::Run, 15.0, false);
    } else {
        let careful = gait == Gait::Sneak;
        go(&mut sim, c - f * 3.0 + side * 2.5, gait, 60.0, careful);
        go(&mut sim, c + side * 2.6, gait, 30.0, careful);
        for &t in front.iter().take(2) {
            if !go(&mut sim, stand_at(l, t, c), gait, 10.0, careful) { done = false; break; }
            let (_, _, n) = work(&mut sim, t, JobKind::Eat, 15.0, careful);
            seeds += n;
            if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == me(&sim))) {
                done = false;
                break;
            }
        }
    }
    let mut r = score(&sim, t0, c, secs_since(&sim, t0), done && seeds > 0, seeds, seeds as f32 * 0.01);
    r.mess = false;
    Some(r)
}

fn approach_thing(l: &Level, ti: u32, from: Vec2) -> (Vec2, Vec2) {
    let (plan, solids) = (&l.g.plan, l.map.solids());
    let t = &plan.things[ti as usize];
    let free = |p: Vec2| plan.grid.walkable(p) && !l.map.is_blocked(p) && on_ground(&l.map, &solids, p) && !l.map.buildings.iter().any(|b| sim::map::point_in_polygon(p, &b.footprint));
    let clear = |a: Vec2, b: Vec2| {
        let side = dir(a, b).perp();
        if ![-0.3f32, 0.0, 0.3].into_iter().all(|s| { let (p, q) = (a + side * s, b + side * s); free(p) && free(q) && plan.grid.clear_walk(p, q) })
            || (l.map.ground_height(a) - l.map.ground_height(b)).abs() >= 0.15
        {
            return false;
        }
        let mid = (a + b) * 0.5;
        let z = l.map.ground_height(mid);
        let hit_solid = solids.iter().any(|s| s.form.gap(a, b).d < 0.3 && { let (lo, hi) = s.span(&l.map, mid); hi > z + 0.1 && lo < z + 0.5 });
        let hit_thing = plan.things.iter().enumerate().any(|(i, th)| i as u32 != ti && sim::map::dist_seg(th.pos, a, b) < th.radius_m + 0.3);
        !hit_solid && !hit_thing
    };
    let edge_pt = |d: Vec2| {
        if let Some(y) = t.from_yard.and_then(|yi| l.map.yard_objects.get(yi as usize)) {
            return sim::map::nearest_on_boundary(&y.outline, t.pos + d * 6.0).0 + d * 0.25;
        }
        t.pos + d * (t.radius_m + 0.25)
    };
    let mut cands: Vec<(Vec2, Vec2)> = (0..16).filter_map(|k| {
        let d = rot(Vec2::new(1.0, 0.0), k as f32 * 22.5);
        let at = edge_pt(d);
        if !free(at) { return None; }
        let start = [1.4f32, 1.0, 0.7].into_iter().map(|r| at + d * r).find(|p| clear(at, *p))?;
        Some((at, start))
    }).collect();
    cands.sort_by(|a, b| a.0.dist(from).total_cmp(&b.0.dist(from)));
    if let Some(pair) = cands.into_iter().next() { return pair; }
    let at = (0..16).map(|k| edge_pt(rot(Vec2::new(1.0, 0.0), k as f32 * 22.5))).filter(|p| free(*p)).min_by(|a, b| a.dist(from).total_cmp(&b.dist(from))).unwrap_or_else(|| stand_at(l, ti, from));
    (at, at)
}

fn bin_raid(l: &Level, tip: bool) -> Option<Run> {
    let plan = &l.g.plan;
    let (bi, bin) = plan.things.iter().enumerate().find(|(_, t)| t.kind == ThingKind::TrashCan && t.property.is_some())?;
    let (at, approach) = approach_thing(l, bi as u32, plan.properties[bin.property? as usize].kerb);
    let mut sim = sim_of(l, Species::Raccoon, approach).ok()?;
    let t0 = sim.tick();
    if !go(&mut sim, at, Gait::Sneak, 30.0, false) { return Some(score(&sim, t0, bin.pos, 30.0, false, 0, 0.0)); }
    let open_ok = if tip { step(&mut sim, &[Command::Knock { thing: bi as u32 }]); true } else { work(&mut sim, bi as u32, JobKind::Lift, 6.0, false).0 };
    let (done, food, _) = if open_ok { work(&mut sim, bi as u32, JobKind::Rummage, 15.0, false) } else { (false, 0.0, 0) };
    go(&mut sim, approach, Gait::Run, 10.0, false);
    idle(&mut sim, TPS * 60 * 3);
    Some(score(&sim, t0, bin.pos, secs_since(&sim, t0), done, 0, food))
}

fn bed_dig(l: &Level) -> Option<Run> {
    let (plan, solids) = (&l.g.plan, l.map.solids());
    let start = plan.calendar.start_s as i64;
    let (m0, m1) = (86_400 + 7 * 3600 - start, 86_400 + 13 * 3600 - start);
    let keen = plan.residents.iter().flat_map(|r| {
        r.plan.iter().filter(|a| (m0..m1).contains(&(a.at_s as i64))).filter_map(move |a| {
            let p = match a.kind {
                sim::humans::ActKind::Stay { pos, inside: None, .. } => pos,
                sim::humans::ActKind::Sit { seat, .. } => plan.things.get(seat as usize)?.pos,
                _ => return None,
            };
            Some((a.at_s, r.property, p))
        })
    }).filter_map(|(at_s, prop, p)| {
        plan.things.iter().enumerate()
            .filter(|(_, t)| t.property == Some(prop) && matches!(t.kind, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) && (t.kind == ThingKind::RaisedBed || on_ground(&l.map, &solids, t.pos)))
            .map(|(i, t)| (t.pos.dist(p), i, t))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(d, i, t)| ((d > 10.0, at_s, (d * 10.0) as u32), i, t))
    }).min_by_key(|x| x.0).map(|(_, i, t)| (i, t));
    let bed = |k: ThingKind| plan.things.iter().enumerate().find(|(_, t)| t.kind == k && t.property.is_some() && (k == ThingKind::RaisedBed || on_ground(&l.map, &solids, t.pos)));
    let (ti, t) = keen.or_else(|| bed(ThingKind::RaisedBed)).or_else(|| bed(ThingKind::Pot))?;
    let prop = &plan.properties[t.property? as usize];
    let (at, start) = approach_thing(l, ti as u32, prop.back_door.unwrap_or(prop.front_door));
    let out = dir(t.pos, at);
    let mut sim = sim_of(l, Species::Squirrel, start).ok()?;
    let t0 = sim.tick();
    go(&mut sim, at, Gait::Sneak, 20.0, false);
    let (done, food, _) = work(&mut sim, ti as u32, JobKind::Dig, 15.0, false);
    if !done { return Some(score(&sim, t0, t.pos, secs_since(&sim, t0), false, 0, food)); }
    go(&mut sim, at + out * 12.0, Gait::Run, 15.0, false);
    for _ in 0..(TPS * 3600) {
        let s = &sim.world().shared;
        if !s.clock.is_active(s.species.active_hours()) { break; }
        step(&mut sim, &[]);
    }
    step(&mut sim, &[Command::SkipToActive]);
    { let w = sim.world_mut_unlogged(); let p = w.shared.player; w.shared.movers.park(p); }
    for _ in 0..(TPS * 3600 * 6) {
        step(&mut sim, &[]);
        if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::FoundMess { .. })) && sim.journal().iter().any(|e| e.tick >= t0 && matches!(e.kind, EventKind::DefenceAdded { .. })) {
            break;
        }
    }
    Some(score(&sim, t0, t.pos, secs_since(&sim, t0), done, 0, food))
}

fn errand(sim: &mut Play, mate: EntityId, errand: Errand, at: Vec2, max_s: f32) -> Option<EventKind> {
    let t0 = sim.tick();
    step(sim, &[call(CallKind::Send(errand), mate, at)]);
    while secs_since(sim, t0) < max_s {
        step(sim, &[]);
        if let Some(e) = sim.journal().iter().rev().take_while(|e| e.tick >= t0).find(|e| {
            matches!(e.kind, EventKind::CallDone { who, kind, .. } | EventKind::CallDropped { who, kind, .. } if who == mate && kind == CallKind::Send(errand))
                || matches!(e.kind, EventKind::CallFailed { .. })
        }) {
            return Some(e.kind.clone());
        }
    }
    None
}

fn walk_up(sim: &mut Play, id: EntityId, m: f32, max_s: f32, snap: bool) {
    let t0 = sim.tick();
    while pos(sim, me(sim)).dist(pos(sim, id)) > m && secs_since(sim, t0) < max_s {
        let cmd = toward(sim, pos(sim, id), Gait::Walk);
        step_opt(sim, cmd);
    }
    if snap && pos(sim, me(sim)).dist(pos(sim, id)) > m {
        put(sim, pos(sim, id) + Vec2::new(1.0, 0.0));
    }
}

fn errands(day: &Level, ck: &mut Checks) {
    println!("  errands:");
    let Some(chair) = day.g.chair else { println!("    (no garden stage here)"); return; };
    let (c, f, grid) = (day.g.plan.things[chair as usize].pos, day.g.plan.things[chair as usize].facing.norm(), &day.g.plan.grid);
    let start = mapgen_start(day, c, f);
    let Ok(mut sim) = sim_of(day, Species::Squirrel, start) else { return };
    let beside = [90.0f32, -90.0, 135.0, -135.0, 180.0].iter().flat_map(|d| [0.8f32, 1.2, 1.6].map(|r| start + rot(f, *d) * r)).find(|p| grid.walkable(*p)).unwrap_or(start);
    let mate = match sim.recruit_squad_mate("grey_squirrel", beside) {
        Ok(m) => m,
        Err(e) => { ck.hard(&day.name, false, format!("a squad mate can be recruited ({e})")); return; }
    };
    idle(&mut sim, TPS);
    let report = |sim: &Play, t0: u64| sim.journal().iter().filter(|e| e.tick >= t0).find_map(|e| match e.kind { EventKind::ScoutReport { who, people, dogs } if who == mate => Some((people, dogs)), _ => None });
    let scout_m = tuning().calls.scout_m;
    let truth = |sim: &Play| {
        let at = pos(sim, mate);
        sim.world().modules.humans.humans.iter().filter(|p| p.presence == Presence::Outside && pos(sim, p.id).dist(at) <= scout_m).count() as u32
    };
    let outdoors: Vec<Vec2> = sim.world().modules.humans.humans.iter().filter(|p| p.presence == Presence::Outside).map(|p| pos(&sim, p.id)).collect();
    let empties: Vec<Vec2> = ring_offsets(60.0, 5.0, 16).map(|o| start + o).filter(|p| grid.walkable(*p) && outdoors.iter().all(|o| o.dist(*p) > 35.0) && p.dist(start) >= 25.0).take(3).collect();
    let t0 = sim.tick();
    let near = errand(&mut sim, mate, Errand::Scout, start + f * 2.0, 60.0);
    let (seen, real) = (report(&sim, t0), truth(&sim));
    println!("    scout by the gardener: {near:?}, report {seen:?}, really out {real}");
    ck.hard(&day.name, seen.is_some_and(|(p, _)| p >= 1 && p == real), "a scout sent where the gardener sits reports the people out there".into());
    if empties.is_empty() {
        println!("    (no empty spot within 60 m to scout)");
    } else {
        let mut ok = false;
        for at in &empties {
            walk_up(&mut sim, mate, 3.0, 60.0, false);
            let t1 = sim.tick();
            let far = errand(&mut sim, mate, Errand::Scout, *at, 120.0);
            let (none, real) = (report(&sim, t1), truth(&sim));
            println!("    scout {:.0} m off where nobody was out: {far:?}, report {none:?}, really out {real}", at.dist(start));
            if far.is_some() { ok = none.is_some_and(|(p, _)| p == real); break; }
        }
        ck.hard(&day.name, ok, "a scout sent away from people reports what is there".into());
    }
    let here = pos(&sim, mate);
    let diet = sim.modules.crew.animal(mate).map(|a| a.def().diet.clone()).unwrap_or_default();
    let spots = &sim.modules.crew.spots;
    let mut foods: Vec<Vec2> = spots.iter().filter(|s| s.items.iter().any(|d| diet.contains(d)) && grid.walkable(s.pos)).map(|s| s.pos).filter(|p| p.dist(here) <= 80.0).collect();
    foods.sort_by(|a, b| a.dist(here).total_cmp(&b.dist(here)));
    let food_at: Vec<Vec2> = spots.iter().filter(|s| s.items.iter().any(|d| diet.contains(d))).map(|s| s.pos).collect();
    let bare = ring_offsets(40.0, 4.0, 16).map(|o| here + o).find(|p| grid.walkable(*p) && food_at.iter().all(|s| s.dist(*p) > 12.0));
    if foods.is_empty() {
        println!("    (no food spot a squirrel eats within 80 m)");
    } else {
        let mut ate = false;
        for at in foods.iter().take(3) {
            walk_up(&mut sim, mate, 3.0, 60.0, true);
            let got = errand(&mut sim, mate, Errand::Forage, *at, 150.0);
            println!("    forage {:.0} m off at a food spot: {got:?}", at.dist(here));
            if matches!(got, Some(EventKind::CallDone { .. })) { ate = true; break; }
        }
        ck.hard(&day.name, ate, "a forager sent to food eats there".into());
    }
    if let Some(at) = bare {
        walk_up(&mut sim, mate, 3.0, 120.0, true);
        let got = errand(&mut sim, mate, Errand::Forage, at, 150.0);
        println!("    forage {:.0} m off where there is no food: {got:?}", at.dist(pos(&sim, mate)));
        ck.hard(&day.name, matches!(got, Some(EventKind::CallDropped { why: mechanics::calls::DropReason::NothingThere, .. })), "a forager sent where there is no food says so".into());
    }
}

struct OpRun { assigned: u32, posted: u32, worked: bool, outcome: &'static str, stashed_kg: f32, cred_change: f32, spotted: bool, secs: f32 }

fn squad_bin_run(l: &Level) -> Option<OpRun> {
    use mechanics::ops::{templates, OpEvent, Role};
    let grid = &l.g.plan.grid;
    let ti = templates().iter().position(|t| t.id == "bin_run")?;
    let quiet = |p: Vec2| l.g.plan.residents.iter().all(|r| r.start_pos.dist(p) > 12.0);
    let bin = l.g.plan.things.iter().filter(|p| p.kind == ThingKind::TrashCan).find(|b| quiet(b.pos) && [0.0f32, 90.0, 180.0, 270.0].into_iter().any(|deg| grid.walkable(b.pos + rot(Vec2::new(1.0, 0.0), deg) * 3.0)))?.pos;
    let home = (0..16).flat_map(|k| [12.0f32, 15.0, 9.0].map(move |r| bin + rot(Vec2::new(1.0, 0.0), k as f32 * 22.5) * r)).find(|p| grid.walkable(*p) && !l.map.is_blocked(*p))?;
    let mut sim = sim_of(l, Species::Raccoon, home).ok()?;
    let mates: Vec<EntityId> = (0..3u32).filter_map(|k| {
        let at = (0..12).map(|j| home + rot(Vec2::new(1.0, 0.0), (j * 30 + k * 120) as f32) * 1.5).find(|p| grid.walkable(*p)).unwrap_or(home);
        sim.recruit_squad_mate("raccoon", at).ok()
    }).collect();
    step(&mut sim, &[]);
    let op = sim.stage_op(ti, bin).ok()?;
    let (cred0, t0, j0) = (sim.modules.squads.me.cred, sim.tick(), sim.journal().len());
    for (&who, role) in mates.iter().zip([Role::Raider, Role::Lookout, Role::Carrier]) {
        step(&mut sim, &[Command::AssignRole { who, role: Some(role) }]);
    }
    step(&mut sim, &[Command::StartOp]);
    while sim.modules.ops.op(op).is_some_and(|r| !r.phase.is_over()) && sim.tick() - t0 < TPS * 300 { step(&mut sim, &[]); }
    let ev: Vec<OpEvent> = sim.journal()[j0..].iter().filter_map(|e| if let EventKind::Op(s) = &e.kind { Some(s.clone()) } else { None }).collect();
    let outcome = ev.iter().rev().find_map(|e| match e { OpEvent::Succeeded { .. } => Some("succeeded"), OpEvent::Blown { .. } => Some("blown"), OpEvent::Aborted { .. } => Some("aborted"), _ => None }).unwrap_or("still running");
    let player = me(&sim);
    let spotted = sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Spotted { animal, .. } if mates.contains(animal) || *animal == player));
    Some(OpRun {
        assigned: ev.iter().filter(|e| matches!(e, OpEvent::Assigned { .. })).count() as u32,
        posted: ev.iter().filter(|e| matches!(e, OpEvent::InPlace { .. })).count() as u32,
        worked: ev.iter().any(|e| matches!(e, OpEvent::WorkStarted { .. })),
        outcome,
        stashed_kg: sim.modules.squads.my_squad().map_or(0.0, |s| s.food_kg),
        cred_change: sim.modules.squads.me.cred - cred0,
        spotted,
        secs: secs_since(&sim, t0),
    })
}

fn thing_raid(l: &Level, kind: ThingKind, job: JobKind, species: Species) -> Option<Run> {
    let plan = &l.g.plan;
    let cands: Vec<(usize, &sim::humans::Thing)> = plan.things.iter().enumerate().filter(|(_, t)| t.kind == kind && t.property.is_some()).collect();
    let mut picked = None;
    for &(ti, t) in &cands {
        let prop = &plan.properties[t.property? as usize];
        let (at, start) = approach_thing(l, ti as u32, prop.back_door.unwrap_or(prop.front_door));
        if let Ok(sim) = sim_of(l, species, start) {
            let close = pos(&sim, me(&sim)).dist(start) <= 0.6;
            if close || picked.is_none() {
                picked = Some((ti, t, at, sim));
                if close { break; }
            }
        }
    }
    let (ti, t, at, mut sim) = picked?;
    let (out, t0) = (dir(t.pos, at), sim.tick());
    go(&mut sim, at, Gait::Sneak, 20.0, true);
    let arrived = pos(&sim, me(&sim)).dist(at) <= 0.6;
    let (done, food, _) = work(&mut sim, ti as u32, job, 20.0, true);
    if !done { println!("    ({} {}: arrived {arrived}, refused {:?})", job.name(), t.kind.name(), refused_since(&sim, t0)); }
    go(&mut sim, at + out * 10.0, Gait::Run, 15.0, false);
    idle(&mut sim, TPS * 60 * 2);
    Some(score(&sim, t0, t.pos, secs_since(&sim, t0), done, 0, food))
}

fn sabotage(night: &Level, ck: &mut Checks) {
    use mechanics::sabotage::SabotageKind;
    println!("  sabotage:");
    let plan = &night.g.plan;
    let Some((h, door)) = sim_of(night, Species::Raccoon, night.map.spawn).ok().and_then(|sim| {
        sim.world().modules.humans.households.iter().enumerate().find_map(|(h, hh)| {
            ring_offsets(12.0, 1.0, 24).filter(|o| o.len() >= 5.5).map(|o| hh.center + o).find(|p| plan.grid.walkable(*p)).map(|p| (h, p))
        })
    }) else { println!("    (no household with open ground within reach)"); return; };
    let Ok(mut sim) = sim_of(&without_pets(night), Species::Raccoon, door) else { return };
    let heard = |sim: &Play, t0: u64| sim.world().modules.humans.events_since(t0).filter(|(_, e)| matches!(e, PeopleEvent::Heard { at, .. } if at.dist(door) <= 6.0)).count();
    let tol = |sim: &Play| sim.modules.sabotage.homes[h].tolerance;
    let mut quiet_loud = Vec::new();
    for kind in [SabotageKind::GnawLights, SabotageKind::NightNoise] {
        let (t0, before) = (sim.tick(), tol(&sim));
        let ok = sim.step(&[Command::Sabotage { kind, household: h as u32 }]);
        let after = tol(&sim);
        if let Err(e) = &ok { println!("    {}: {e}", kind.label()); }
        let again = sim.step(&[Command::Sabotage { kind, household: h as u32 }]);
        idle(&mut sim, TPS * 20);
        let n = heard(&sim, t0);
        println!("    {}: {}, patience {before} -> {after}, heard {n} times", kind.label(), if ok.is_ok() { "done" } else { "refused" });
        ck.hard(&night.name, ok.is_ok() && after < before, format!("{} wears the household's patience down", kind.label()));
        quiet_loud.push(n);
        ck.hard(&night.name, again.is_err(), format!("{} cannot be done again at once", kind.label()));
    }
    ck.hard(&night.name, quiet_loud[1] >= quiet_loud[0], format!("a night of noise is heard at least as much as gnawing the lights ({} vs {})", quiet_loud[1], quiet_loud[0]));
}

fn bungee_trick(night: &Level, ck: &mut Checks) {
    println!("  trick (unhook a bungee cord):");
    let l = without_pets(night);
    let plan = &l.g.plan;
    let has_out = |prop: u32| plan.residents.iter().any(|r| r.property == prop && r.plan.iter().any(|a| matches!(a.kind, sim::humans::ActKind::Stay { inside: None, .. } | sim::humans::ActKind::Sit { .. } | sim::humans::ActKind::Walk { inside: None, .. })));
    let Some((bi, bin)) = plan.things.iter().enumerate()
        .find(|(i, t)| t.kind == ThingKind::TrashCan && t.property.is_some_and(has_out) && { let (at, near) = approach_thing(&l, *i as u32, plan.properties[t.property.unwrap() as usize].kerb); at.dist(near) > 0.2 })
        .or_else(|| plan.things.iter().enumerate().find(|(_, t)| t.kind == ThingKind::TrashCan && t.property.is_some_and(has_out)))
        .or_else(|| plan.things.iter().enumerate().find(|(_, t)| t.kind == ThingKind::TrashCan && t.property.is_some()))
    else { println!("    (no household bin here)"); return; };
    let prop = &plan.properties[bin.property.unwrap() as usize];
    let (at, near) = approach_thing(&l, bi as u32, prop.kerb);
    let bins: Vec<Vec2> = bin_positions(&l.map, plan).collect();
    let away = ring_offsets(40.0, 1.0, 16).filter(|o| o.len() >= 7.5).map(|o| bin.pos + o)
        .find(|p| plan.grid.walkable(*p) && bins.iter().all(|q| q.dist(*p) > mechanics::tricks::NEAR_M + 2.0)).unwrap_or(near);
    let Ok(mut sim) = sim_of(&l, Species::Raccoon, near) else { return };
    let bi = bi as u32;
    let hh = sim.world().modules.humans.household_of_thing(bi);
    let corded = |sim: &Play| hh.is_some_and(|h| sim.world().modules.humans.defences.has(h, sim::humans::defence::Defence::BinBungee));
    let mut nights = 0;
    while !corded(&sim) && nights < 4 {
        nights += 1;
        go(&mut sim, at, Gait::Sneak, 30.0, false);
        let _ = sim.step(&[Command::Knock { thing: bi }]);
        work(&mut sim, bi, JobKind::Rummage, 15.0, false);
        if !go(&mut sim, away, Gait::Run, 20.0, false) { put(&mut sim, away); }
        sim.skip_hours(8.0);
        step(&mut sim, &[Command::SkipToActive]);
    }
    if !corded(&sim) {
        println!("    no bungee cord after {nights} nights of tipped bins");
        ck.hard(&night.name, false, "a household puts a bungee cord on a bin raided night after night".into());
        return;
    }
    println!("    the household put a bungee cord on the bin after {nights} night(s); already learned to unhook one: {}", sim.modules.tricks.knows("unhook_bungee"));
    if !go(&mut sim, at, Gait::Sneak, 30.0, false) { put(&mut sim, at); }
    let t0 = sim.tick();
    let (lifted_before, _, _) = work(&mut sim, bi, JobKind::Lift, 6.0, false);
    let refused = refused_since(&sim, t0);
    println!("    lift without the trick: {lifted_before} {refused:?}");
    let mut learned = false;
    for _ in 0..(TPS * 120) {
        step(&mut sim, &[]);
        if sim.modules.tricks.knows("unhook_bungee") { learned = true; break; }
    }
    let (lifted_after, _, _) = if learned { work(&mut sim, bi, JobKind::Lift, 6.0, false) } else { (false, 0.0, 0) };
    println!("    learned to unhook it: {learned} after {:.0} s by the bin; lift with the trick: {lifted_after}", secs_since(&sim, t0));
    ck.hard(&night.name, !lifted_before && refused.iter().any(|w| w.contains("bungee")), "the bungee cord stops a raccoon that has not learned the trick".into());
    ck.hard(&night.name, learned && lifted_after, "lingering by bins teaches the trick, and with it the lid comes up".into());
}

pub fn cli(args: &[String]) -> ExitCode {
    let seed: u64 = args.iter().position(|a| a == "--seed").and_then(|i| args.get(i + 1)).and_then(|s| s.parse().ok()).unwrap_or(mapgen::DEFAULT_SEED);
    let paths: Vec<&String> = args.iter().filter(|a| a.ends_with(".json")).collect();
    if paths.is_empty() {
        eprintln!("usage: mechanics AREA.json... [--seed N]");
        return ExitCode::from(2);
    }
    let mut ck = Checks { failed: Vec::new() };
    let mut table: Vec<(String, String, Run)> = Vec::new();
    for path in paths {
        let name = std::path::Path::new(path).file_stem().map_or(path.clone(), |s| s.to_string_lossy().into_owned());
        let area = match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| area::Area::from_json(&t).map_err(|e| e.to_string())) {
            Ok(a) => a,
            Err(e) => { ck.failed.push(format!("{name}: {e}")); continue; }
        };
        println!("{name}:");
        let t = std::time::Instant::now();
        let (day, night, dusk) = match (build(&area, &name, "2026-05-16T14:00", "garden", seed), build(&area, &name, "2026-05-16T21:30", "life", seed), build(&area, &name, "2026-05-16T17:50", "life", seed)) {
            (Ok(a), Ok(b), Ok(d)) => (a, b, d),
            (a, b, d) => {
                let e = [a.err(), b.err(), d.err()].into_iter().flatten().next().unwrap_or_default();
                println!("  level: {e}");
                ck.failed.push(format!("{name}: level: {e}"));
                continue;
            }
        };
        println!("  levels built in {:.1} s: {} people, {} pets, {} things", t.elapsed().as_secs_f64(), day.g.plan.residents.len(), day.g.plan.pets.len(), day.g.plan.things.len());
        let (calm_day, calm_night, calm_dusk) = (without_pets(&day), without_pets(&night), without_pets(&dusk));
        stealth(&calm_day, &calm_night, &mut ck);
        pets(&day, &mut ck);
        errands(&calm_day, &mut ck);
        sabotage(&night, &mut ck);
        println!("  squad operation (bin run at night, led by the player):");
        match squad_bin_run(&calm_night) {
            Some(r) => {
                println!("    assigned {}, posted {}, worked {}, {} after {:.0} s, stashed {:.1} kg, cred {:+.1}, spotted {}", r.assigned, r.posted, r.worked, r.outcome, r.secs, r.stashed_kg, r.cred_change, r.spotted);
                ck.hard(&name, r.assigned >= 3, format!("the squad takes the roles its leader gives ({} assigned)", r.assigned));
                ck.hard(&name, r.posted >= 1 && r.worked, "the squad reaches its posts and the raider gets to work".into());
                ck.hard(&name, matches!(r.outcome, "succeeded" | "blown"), format!("the operation plays out to an outcome ({})", r.outcome));
                ck.hard(&name, r.outcome != "succeeded" || (r.stashed_kg > 0.0 && r.cred_change > 0.0), "a success puts the haul in the stash and earns the leader cred".into());
            }
            None => println!("    (not set up here: no quiet bin)"),
        }
        bungee_trick(&night, &mut ck);
        println!("  tasks:");
        let tasks: Vec<(&str, Option<Run>)> = vec![
            ("seed raid, sneaking", seed_raid(&calm_day, Gait::Sneak, false)),
            ("seed raid, running", seed_raid(&calm_day, Gait::Run, false)),
            ("seed raid, decoy + lookout", seed_raid(&calm_day, Gait::Sneak, true)),
            ("bin tipped and rummaged", bin_raid(&calm_night, true)),
            ("bin lid lifted, rummaged", bin_raid(&calm_night, false)),
            ("bed dug up at dusk", bed_dig(&calm_dusk)),
            ("bbq grill scraped", thing_raid(&calm_night, ThingKind::Bbq, JobKind::Rummage, Species::Raccoon)),
            ("pet bowl emptied", thing_raid(&calm_night, ThingKind::PetBowl, JobKind::Eat, Species::Raccoon)),
        ];
        println!("    {:<30} {:>5} {:>7} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>8} {:>6}", "task", "done", "spotted", "caught", "heard", "food", "seeds", "mess", "found", "defences", "secs");
        for (n, r) in &tasks {
            match r {
                Some(r) => {
                    println!("    {n:<30} {:>5} {:>7} {:>6} {:>5} {:>5.2} {:>5} {:>5} {:>5} {:>8} {:>6.0}", r.done, r.spotted, r.caught, r.heard, r.food, r.seeds, r.mess, r.found, r.defences, r.secs);
                    table.push((name.clone(), n.to_string(), r.clone()));
                }
                None => println!("    {n:<30} (not set up here: no such thing on this map)"),
            }
        }
        let get = |k: &str| tasks.iter().find(|(n, _)| *n == k).and_then(|(_, r)| r.clone());
        if let (Some(s), Some(r)) = (get("seed raid, sneaking"), get("seed raid, running")) {
            ck.hard(&name, !s.spotted || r.spotted, "sneaking is spotted no more than running".into());
        }
        if let (Some(t), Some(q)) = (get("bin tipped and rummaged"), get("bin lid lifted, rummaged")) {
            ck.hard(&name, q.heard <= t.heard && !q.mess && t.mess, format!("the lifted lid is heard no more than the tipped bin ({} vs {}) and leaves no mess", q.heard, t.heard));
            ck.hard(&name, t.done || q.done, "a raccoon gets into a bin one way or the other".into());
        }
        if let Some(d) = get("bed dug up at dusk") {
            ck.hard(&name, d.done && d.mess, "a squirrel digs up the bed and leaves a mess".into());
            ck.hard(&name, d.found && d.defences > 0, "the owners find the mess and put up a defence".into());
        }
        if let (Some(a), Some(s)) = (get("seed raid, sneaking"), get("seed raid, decoy + lookout")) {
            ck.hard(&name, s.seeds > a.seeds || (s.seeds == a.seeds && !s.spotted && a.spotted) || !s.spotted && s.seeds >= 6, format!("the squad raid gets more seeds unseen than the raid alone ({} vs {})", s.seeds, a.seeds));
        }
        for k in ["bbq grill scraped", "pet bowl emptied"] {
            if let Some(r) = get(k) {
                ck.hard(&name, r.done && r.food > 0.0, format!("{k}: a raccoon gets food from it ({:.2})", r.food));
            }
        }
        let sigs: Vec<_> = tasks.iter().filter(|(n, _)| !["bbq grill scraped", "pet bowl emptied"].contains(n)).filter_map(|(n, r)| r.as_ref().map(|r| (n, r.signature()))).collect();
        let distinct: BTreeSet<_> = sigs.iter().map(|(_, s)| *s).collect();
        ck.hard(&name, distinct.len() == sigs.len(), format!("every task plays differently ({} distinct of {})", distinct.len(), sigs.len()));
    }
    println!();
    if ck.failed.is_empty() {
        println!("mechanics: all hard checks passed ({} task runs)", table.len());
        ExitCode::SUCCESS
    } else {
        println!("mechanics: {} hard checks failed:", ck.failed.len());
        ck.failed.iter().for_each(|f| println!("  {f}"));
        ExitCode::from(1)
    }
}
