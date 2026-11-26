//! `mechanics AREA.json... [--seed N]`: checks the game's mechanics on real places, in the one simulation, through
//! its commands only. Two parts:
//!
//! Controlled: the stealth measurements and the tasks run with the pets shut in and the neighbourhood's wild crew out
//! of the way (each would muddle a comparison); the pets have their own tests in the full neighbourhood.
//!
//! 1. **Stealth measurements.** Controlled experiments against the sim's own senses, the gardener of the garden
//!    stage (sitting in their chair) as the observer: seconds until the player is spotted by gait (still, sneak,
//!    walk, run, 9 m in front), by light (afternoon against the same spot at night), behind cover against in the
//!    open, footfall noise heard from behind (grass against paving or decking), and a dog smelling an animal it cannot
//!    see. Hard checks: still is never spotted before sneaking, sneaking never before walking, walking never before
//!    running; night is never quicker than day; cover hides; a harder surface is heard at least as far; a dog's nose
//!    finds what its eyes do not.
//! 2. **Mischief tasks.** Each played by a careful script on each place and scored: done or not, spotted, caught,
//!    times anyone heard it, food got, mess left, defences the household put up. Tasks: a seed raid sneaking and the
//!    same raid running; a bin tipped over and rummaged against the same bin's lid lifted quietly (a raccoon); a bed
//!    dug up at dusk (a squirrel), left for the owners to find while it sleeps; a decoy-assisted raid with a second mate keeping watch. Hard checks:
//!    sneaking is spotted no more than running; the quiet bin is heard less than the tipped one; the dug bed's mess is
//!    found and the household escalates; the squad raid gets more seeds unseen than the raid alone; and no two tasks
//!    have the same signature. Also a bbq's grill scraped and a pet bowl emptied at night: each gives food (they are
//!    left out of the signature check, a scraped grill playing much like a tipped bin).
//! 3. **Errands.** A trusted squad mate sent to scout reports the gardener where they sit and nobody where nobody is
//!    out; sent to forage it eats where there is food it eats and says so where there is none.
//! 4. **Sabotage.** Gnawing a home's garden lights and a night of noise each wear its patience down; the noise is
//!    heard at least as much; neither can be repeated at once.
//! 5. **A trick.** A raccoon tipping a bin night after night gets a bungee cord put on it; the cord stops it until
//!    lingering by bins has taught it to unhook one, and then the lid comes up.
//!
//! Exit 1 on a hard failure. The numbers per place are printed as a table.

use std::collections::BTreeSet;
use std::process::ExitCode;

use sim::calls::{CallKind, Errand};
use sim::humans::{JobKind, PeopleEvent, Posture, Presence, ThingKind};
use sim::map::{MapData, Vec2};
use sim::species::Species;
use sim::{Command, EntityId, EventKind, Gait, Movers, Sim, SimConfig};

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn add(a: Vec2, v: Vec2, k: f32) -> Vec2 {
    Vec2::new(a.x + v.x * k, a.y + v.y * k)
}

fn rot(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn norm(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y).max(1e-6);
    Vec2::new(v.x / l, v.y / l)
}

/// A place's level: its map after both phases, the plan, and the garden stage.
struct Level {
    name: String,
    map: MapData,
    g: mapgen::gamify::Gamified,
}

fn build(area: &area::Area, name: &str, when: &str, stage: &str, seed: u64) -> Result<Level, String> {
    let mut map = mapgen::gamify_area(area, seed).map_err(|e| e.to_string())?;
    let spec = place::PlanSpec { when: when.into(), residents: None, stage: stage.into(), days: 2 };
    let g = place::plan(&mut map, area.place.lat, area.place.lon, mapgen::surveyed_lots(area), &spec, seed)?;
    map.build_index();
    Ok(Level { name: name.into(), map, g })
}

/// The same level with every pet shut indoors (out of the plan): the controlled experiments and the task
/// comparisons measure one thing at a time; the pets have their own tests.
fn without_pets(l: &Level) -> Level {
    let mut g = l.g.clone();
    g.plan.pets.clear();
    for h in g.plan.households.iter_mut() {
        h.pets.clear();
    }
    Level { name: l.name.clone(), map: l.map.clone(), g }
}

/// The sim for one experiment: the level, the player at `at`, and the neighbourhood's wild crew taken out (they wander
/// into gardens and get chased, a free decoy that spoils a comparison; the squad mates a test recruits are its own).
fn sim_of(l: &Level, species: Species, at: Vec2) -> Result<Sim, String> {
    // At `at`, or the nearest open ground on the walk grid to it (a spot in a wall or a hedge does not start a sim).
    let grid = &l.g.plan.grid;
    let spots = std::iter::once(at).chain((1..=12).flat_map(|r| (0..12).map(move |k| add(at, rot(Vec2::new(1.0, 0.0), k as f32 * 30.0), r as f32 * 0.4))));
    let mut last = String::new();
    let mut made = None;
    for p in spots.filter(|p| *p == at || grid.walkable(*p)) {
        let mut map = l.map.clone();
        map.spawn = p;
        match Sim::new(SimConfig { seed: 7, species }, map, l.g.plan.clone()) {
            Ok(s) => {
                made = Some(s);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let mut sim = made.ok_or(last)?;
    let w = sim.world_mut_unlogged();
    for a in std::mem::take(&mut w.modules.crew.animals) {
        w.shared.bodies.remove(&a.id);
        w.shared.movers.drivers.remove(&a.id);
    }
    Ok(sim)
}

fn me(sim: &Sim) -> EntityId {
    sim.world().shared.player
}

fn pos(sim: &Sim, id: EntityId) -> Vec2 {
    sim.world().shared.bodies.get(&id).map_or(Vec2::new(0.0, 0.0), |b| b.pos)
}

/// A move command toward `to` at `gait` (none when there).
fn toward(sim: &Sim, to: Vec2, gait: Gait) -> Option<Command> {
    let d = &sim.world().shared.movers.drivers[&me(sim)];
    let i = Movers::toward(d, to, gait == Gait::Run, gait == Gait::Sneak);
    let m = i.dir.x.hypot(i.dir.y);
    (m > 1e-3).then(|| Command::Move { x: (i.dir.x * 1000.0).round() as i16, y: (i.dir.y * 1000.0).round() as i16, gait })
}

fn step(sim: &mut Sim, cmds: &[Command]) {
    let _ = sim.step(cmds);
}

/// Stand the player at `at` (an experiment's set-up: not a command).
fn put(sim: &mut Sim, at: Vec2) -> bool {
    let w = sim.world_mut_unlogged();
    let id = w.shared.player;
    match w.shared.movers.place(id, at) {
        Ok(p) => {
            if let Some(b) = w.shared.bodies.get_mut(&id) {
                b.pos = p;
            }
            true
        }
        Err(_) => false,
    }
}

/// The gardener (a person index) and their eyes.
fn gardener(sim: &Sim, l: &Level) -> Option<(usize, Vec2, Vec2)> {
    let g = l.g.gardener?;
    let h = &sim.world().modules.humans;
    let i = h.humans.iter().position(|p| p.resident == g)?;
    let (eye, _, look) = h.eye(&sim.world().shared, i);
    Some((i, eye, look))
}

/// Seconds until person `who` spots the player while the player keeps `gait` (pacing back and forth across the line
/// of sight, 1.5 m either side, turning only on arrival, so it is moving the whole time; still = no move). `None`
/// when not within `max_s`.
fn time_to_spot(sim: &mut Sim, who: usize, at: Vec2, across: Vec2, gait: Option<Gait>, max_s: f32) -> Option<f32> {
    if !put(sim, at) {
        return None;
    }
    let player = me(sim);
    let t0 = sim.tick();
    let n = (max_s * 20.0) as u64;
    let mut side = 1.0_f32;
    for _ in 0..n {
        let cmd = gait.and_then(|g| {
            let to = add(at, across, 1.0 * side);
            if dist(pos(sim, player), to) < 0.3 {
                side = -side;
            }
            toward(sim, add(at, across, 1.0 * side), g)
        });
        step(sim, &cmd.into_iter().collect::<Vec<_>>());
        let p = &sim.world().modules.humans.humans[who];
        if p.mind.awareness_of(player) >= sim::humans::SPOT {
            return Some((sim.tick() - t0) as f32 / 20.0);
        }
        if let Some((_, e)) = sim.world().modules.humans.events_since(t0).find(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == player)) {
            if trace() {
                println!("      (interrupted: {e:?} {})", sim.world().modules.humans.name_of(match e { PeopleEvent::Caught { who, .. } => *who, _ => player }));
            }
            return None;
        }
    }
    None
}

fn fmt(t: Option<f32>) -> String {
    t.map_or("never".into(), |s| format!("{s:.1}s"))
}

/// Rank for "spotted sooner": a time, or never (last).
fn later_or_never(a: Option<f32>, b: Option<f32>) -> bool {
    match (a, b) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(x), Some(y)) => x >= y - 0.05,
    }
}

struct Checks {
    failed: Vec<String>,
}

impl Checks {
    fn hard(&mut self, place: &str, ok: bool, what: String) {
        println!("    {} {what}", if ok { "ok  " } else { "FAIL" });
        if !ok {
            self.failed.push(format!("{place}: {what}"));
        }
    }
}

fn stealth(day: &Level, night: &Level, ck: &mut Checks) {
    println!("  stealth (the gardener watching; 9 m in front unless said):");
    let Some(chair) = day.g.chair else {
        println!("    (no garden stage here)");
        return;
    };
    let c = day.g.plan.things[chair as usize].pos;
    let f = norm(day.g.plan.things[chair as usize].facing);
    let grid0 = &day.g.plan.grid;
    // A standable spot in plain view in front of the chair, 6-10 m off (the gardener's focus).
    let across = rot(f, 90.0);
    // The whole pacing line (1 m either side) open and in sight, so only the gait changes between runs.
    let open_line = |p: Vec2| (-4..=4).all(|k| {
        let q = add(p, across, k as f32 * 0.25);
        grid0.walkable(q) && grid0.sight_clear(c, 1.1, q, 0.15, 0.4) && !day.map.is_blocked(q)
    });
    let Some(front) = [9.0_f32, 8.0, 10.0, 7.0, 6.0, 5.0, 4.0, 3.5, 3.0].iter().flat_map(|r| [0.0_f32, 10.0, -10.0, 20.0, -20.0, 30.0, -30.0].map(move |a| (*r, a))).map(|(r, a)| add(c, rot(f, a), r)).find(|p| open_line(*p) && sim_of(day, Species::Squirrel, *p).is_ok()) else {
        println!("    (no open spot 3-10 m in front of the chair)");
        return;
    };
    let mut times = Vec::new();
    for g in [None, Some(Gait::Sneak), Some(Gait::Walk), Some(Gait::Run)] {
        let mut sim = sim_of(day, Species::Squirrel, front).expect("checked standable");
        if g.is_none() {
            if let Some((who, eye, _)) = gardener(&sim, day) {
                let p = &sim.world().modules.humans.humans[who];
                println!("    the gardener: {:?}, {:?}, {:.1} m from the chair", p.presence, p.life.posture, dist(eye, c));
            }
        }
        let Some((who, _, _)) = gardener(&sim, day) else {
            println!("    (the gardener is not out)");
            return;
        };
        let t = time_to_spot(&mut sim, who, front, across, g, 20.0);
        times.push(t);
    }
    println!("    spotted after: still {}, sneak {}, walk {}, run {}", fmt(times[0]), fmt(times[1]), fmt(times[2]), fmt(times[3]));
    ck.hard(&day.name, later_or_never(times[0], times[1]) && later_or_never(times[1], times[2]) && later_or_never(times[2], times[3]), "the faster you move the sooner you are spotted".into());
    ck.hard(&day.name, times[3].is_some(), "running in plain view at 9 m is spotted".into());
    // Night: the same walk, the same spot, at 21:30 (the gardener is indoors at night: the observer is whoever is
    // out; with nobody out, nobody sees: that counts as never).
    let night_t = sim_of(night, Species::Squirrel, front).ok().and_then(|mut sim| {
        let h = &sim.world().modules.humans;
        let who = h.humans.iter().position(|p| p.presence == Presence::Outside && dist(pos(&sim, p.id), front) < 25.0)?;
        let at = pos(&sim, h.humans[who].id);
        let look = h.humans[who].life.facing;
        let spot = add(at, look, 9.0);
        time_to_spot(&mut sim, who, spot, rot(look, 90.0), Some(Gait::Walk), 20.0).or(Some(f32::INFINITY))
    });
    let night_t = night_t.filter(|t| t.is_finite());
    println!("    walking: day {}, night {}", fmt(times[2]), fmt(night_t));
    ck.hard(&day.name, later_or_never(night_t, times[2]), "the dark hides you at least as well as daylight".into());
    // Cover: a spot in front, as far, that the cover hides from the chair.
    let Ok(mut sim) = sim_of(day, Species::Squirrel, front) else { return };
    let Some((who, eye, _)) = gardener(&sim, day) else { return };
    let grid = &day.g.plan.grid;
    // A pacing line (1 m either side) hidden from the chair along its whole length.
    let hidden_line = |p: Vec2| (-4..=4).all(|k| {
        let q = add(p, across, k as f32 * 0.25);
        grid.walkable(q) && !grid.sight_clear(eye, 1.2, q, 0.35, 0.4) && !day.map.is_blocked(q)
    });
    let covered = (0..72).flat_map(|k| [6.0_f32, 8.0, 10.0, 12.0].map(move |r| (k, r))).map(|(k, r)| add(c, rot(f, (k as f32 - 36.0) * 2.5), r)).find(|p| hidden_line(*p));
    match covered {
        Some(p) => {
            let t = time_to_spot(&mut sim, who, p, across, Some(Gait::Walk), 15.0);
            println!("    walking behind cover {:.0} m off: spotted {}", dist(p, c), fmt(t));
            ck.hard(&day.name, t.is_none(), "cover hides a walking animal from the chair".into());
        }
        None => println!("    (no cover in front of the chair to test)"),
    }
    // Footfalls heard from behind: grass against a harder surface, 3.5 m behind the chair.
    let behind = |kind_hard: bool| -> Option<Vec2> {
        (0..36).flat_map(|k| [3.0_f32, 3.5, 4.0, 5.0].map(move |r| (k, r))).map(|(k, r)| add(c, rot(Vec2::new(-f.x, -f.y), (k as f32 - 18.0) * 3.0), r)).find(|p| {
            let s = sim::humans::senses::surface_noise(&day.map, *p);
            grid.walkable(*p) && if kind_hard { s >= 1.0 } else { s < 1.0 }
        })
    };
    let heard_at = |at: Vec2| -> Option<f32> {
        let mut sim = sim_of(day, Species::Squirrel, at).ok()?;
        let (who, _, _) = gardener(&sim, day)?;
        let id = sim.world().modules.humans.humans[who].id;
        put(&mut sim, at);
        let t0 = sim.tick();
        let mut side = 1.0_f32;
        for _ in 0..200u64 {
            if dist(pos(&sim, me(&sim)), add(at, across, 1.0 * side)) < 0.4 {
                side = -side;
            }
            let cmd = toward(&sim, add(at, across, 1.0 * side), Gait::Walk);
            step(&mut sim, &cmd.into_iter().collect::<Vec<_>>());
            if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Heard { who, .. } if *who == id)) {
                return Some((sim.tick() - t0) as f32 / 20.0);
            }
        }
        None
    };
    match (behind(false), behind(true)) {
        (Some(soft), Some(hard)) => {
            let (a, b) = (heard_at(soft), heard_at(hard));
            println!("    walking behind the chair: heard on grass {} ({:.1} m), on paving/decking {} ({:.1} m)", fmt(a), dist(soft, c), fmt(b), dist(hard, c));
            ck.hard(&day.name, later_or_never(a, b) || dist(hard, c) > dist(soft, c) + 0.6, "a hard surface is heard at least as soon as grass".into());
        }
        _ => println!("    (no grass and paving pair behind the chair)"),
    }

}

/// The pets, in the full neighbourhood: a dog smells an animal it cannot see; a cat goes after an animal no bigger
/// than itself (a squirrel) and leaves a bigger one (a raccoon) be.
fn pets(day: &Level, ck: &mut Checks) {
    println!("  pets:");
    let grid = &day.g.plan.grid;
    // A dog's nose: an animal behind cover within its smell range.
    let Ok(sim) = sim_of(day, Species::Squirrel, day.map.spawn) else { return };
    let h = &sim.world().modules.humans;
    let dog = h.pets.iter().position(|p| p.kind == sim::humans::PetKind::Dog && p.presence == Presence::Outside);
    match dog {
        Some(di) => {
            let id = h.pets[di].id;
            let at = pos(&sim, id);
            let smell = h.plan.pets[h.pets[di].pet as usize].smell_m;
            let hidden = (0..72).map(|k| add(at, rot(Vec2::new(1.0, 0.0), k as f32 * 5.0), smell * 0.5)).find(|p| grid.walkable(*p) && !grid.sight_clear(at, 0.5, *p, 0.3, 0.3));
            if let Some(p) = hidden {
                let mut sim = sim_of(day, Species::Squirrel, p).unwrap();
                put(&mut sim, p);
                let mut aware = 0.0_f32;
                for _ in 0..200 {
                    step(&mut sim, &[]);
                    aware = aware.max(sim.world().modules.humans.pets[di].mind.awareness_of(me(&sim)));
                }
                println!("    a dog, the animal still and out of its sight {:.1} m off: awareness {aware:.2}", dist(p, at));
                ck.hard(&day.name, aware >= sim::humans::NOTICE, "a dog smells an animal it cannot see".into());
            }
        }
        None => println!("    (no dog out of doors at the start)"),
    }
    // A cat out of doors: a squirrel and a raccoon each stand still 2 m in front of it for 15 s.
    let Ok(sim) = sim_of(day, Species::Squirrel, day.map.spawn) else { return };
    let h = &sim.world().modules.humans;
    // A cat out of doors with nobody else out within 25 m (a person would catch the squirrel first: then the capture
    // rules move the clock on and the test is over).
    let people: Vec<Vec2> = h.humans.iter().filter(|p| p.presence == Presence::Outside).map(|p| pos(&sim, p.id)).collect();
    let cat = h.pets.iter().position(|p| p.kind == sim::humans::PetKind::Cat && p.presence == Presence::Outside && people.iter().all(|q| dist(*q, pos(&sim, p.id)) > 25.0));
    let Some(ci) = cat else {
        println!("    (no cat out of doors on its own at the start)");
        return;
    };
    let at = pos(&sim, h.pets[ci].id);
    let facing = h.pets[ci].life.facing;
    let Some(spot) = [0.0_f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0].iter().map(|a| add(at, rot(facing, *a), 2.0)).find(|p| grid.walkable(*p) && grid.sight_clear(at, 0.3, *p, 0.15, 0.2)) else {
        println!("    (no open ground in front of the cat)");
        return;
    };
    let mut chased = [false; 2];
    for (k, species) in [Species::Squirrel, Species::Raccoon].into_iter().enumerate() {
        let Ok(mut sim) = sim_of(day, species, spot) else { continue };
        put(&mut sim, spot);
        let t0 = sim.tick();
        let player = me(&sim);
        for _ in 0..300 {
            step(&mut sim, &[]);
        }
        let cat_id = sim.world().modules.humans.pets[ci].id;
        chased[k] = sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::ChaseStarted { who, animal } if *who == cat_id && *animal == player));
        if trace() {
            let h = &sim.world().modules.humans;
            let c = &h.pets[ci];
            let evs: Vec<String> = h.events_since(t0).filter(|(_, e)| matches!(e, PeopleEvent::Noticed { who, .. } | PeopleEvent::Spotted { who, .. } | PeopleEvent::Shooing { who, .. } | PeopleEvent::ActStarted { who, .. } if *who == cat_id)).map(|(_, e)| format!("{e:?}")).collect();
            println!("      cat {:?}: {:?} {:?} {:?} awareness {:.2}, at {:?}; {evs:?}", species, c.presence, c.life.posture, c.life.reaction, c.mind.awareness_of(player), pos(&sim, cat_id));
            let plan: Vec<String> = h.plan.pets[c.pet as usize].plan.iter().take(40).map(|a| format!("{}:{}", a.at_s, a.why)).collect();
            println!("        plan {plan:?}");
        }
    }
    println!("    a cat 2 m off: goes after a squirrel {}, after a raccoon {}", chased[0], chased[1]);
    ck.hard(&day.name, chased[0] && !chased[1], "a cat goes after a squirrel and leaves a raccoon be".into());
}

/// The result of one task run.
#[derive(Clone, Debug, Default)]
struct Run {
    done: bool,
    spotted: bool,
    caught: bool,
    heard: u32,
    food: f32,
    seeds: u32,
    mess: bool,
    found: bool,
    defences: u32,
    secs: f32,
}

impl Run {
    fn signature(&self) -> (bool, bool, bool, u32, u32, u32, bool, bool, u32) {
        (self.done, self.spotted, self.caught, (self.heard + 4) / 5, (self.food * 10.0) as u32, self.seeds / 3, self.mess, self.found, self.defences)
    }
}

fn score(sim: &Sim, t0: u64, at: Vec2, secs: f32, done: bool, seeds: u32, food: f32) -> Run {
    let player = me(sim);
    let w = sim.world();
    let h = &w.modules.humans;
    let ev: Vec<&PeopleEvent> = h.events_since(t0).map(|(_, e)| e).collect();
    Run {
        done,
        spotted: ev.iter().any(|e| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == player)),
        caught: ev.iter().any(|e| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == player)) || w.shared.journal.iter().any(|e| e.tick >= t0 && matches!(e.kind, EventKind::Captured { .. })),
        // Noises heard from the task's own place (not the rest of the neighbourhood's goings-on).
        heard: ev.iter().filter(|e| matches!(e, PeopleEvent::Heard { at: h, .. } if dist(*h, at) <= 6.0)).count() as u32,
        food,
        seeds,
        mess: h.things.iter().any(|t| t.mess),
        found: ev.iter().any(|e| matches!(e, PeopleEvent::FoundMess { .. })),
        defences: w.shared.journal.iter().filter(|e| e.tick >= t0 && matches!(e.kind, EventKind::DefenceAdded { .. })).count() as u32,
        secs,
    }
}

fn trace() -> bool {
    std::env::var_os("MECH_TRACE").is_some()
}

/// Go to `to` at `gait`, waiting still while watched (`careful`). False on time out.
fn go(sim: &mut Sim, to: Vec2, gait: Gait, max_s: f32, careful: bool) -> bool {
    let start = sim.tick();
    while ((sim.tick() - start) as f32) / 20.0 < max_s {
        if dist(pos(sim, me(sim)), to) <= 0.25 {
            if trace() {
                println!("      go {:.1},{:.1} {gait:?}: arrived after {:.1} s", to.x, to.y, (sim.tick() - start) as f32 / 20.0);
            }
            return true;
        }
        let watched = careful && watched(sim);
        let cmd = if watched { None } else { toward(sim, to, gait) };
        step(sim, &cmd.into_iter().collect::<Vec<_>>());
    }
    if trace() {
        let p = pos(sim, me(sim));
        let d = &sim.world().shared.movers.drivers[&me(sim)];
        println!("      go {:.1},{:.1} {gait:?}: TIMED OUT at {:.1},{:.1} z{:.2} {:?} stalled {:.1}", to.x, to.y, p.x, p.y, d.body.pos.z, d.place, d.stalled);
    }
    false
}

/// Someone out of doors is getting aware of the player.
fn watched(sim: &Sim) -> bool {
    let player = me(sim);
    sim.world().modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(player) >= 0.2)
}

/// Do `job` on `thing` until it ends (or `max_s`); returns the food it gave and the seeds eaten.
fn work(sim: &mut Sim, thing: u32, job: JobKind, max_s: f32, careful: bool) -> (bool, f32, u32) {
    let player = me(sim);
    let t0 = sim.tick();
    let seeds0 = sim.world().modules.humans.things[thing as usize].seeds;
    let cmd = if job == JobKind::Eat { Command::Eat { thing } } else { Command::Job { thing, kind: job } };
    step(sim, &[cmd]);
    let mut done = false;
    while ((sim.tick() - t0) as f32) / 20.0 < max_s {
        let h = &sim.world().modules.humans;
        if h.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Refused { animal, .. } if *animal == player)) {
            break;
        }
        if h.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::JobDone { animal, .. } | PeopleEvent::Emptied { animal, .. } if *animal == player)) || h.eating(player).is_none() {
            done = true;
            break;
        }
        if careful && watched(sim) {
            step(sim, &[Command::StopEating]);
            // Keep still until the attention fades, then carry on.
            for _ in 0..40 {
                step(sim, &[]);
            }
            step(sim, &[cmd]);
            continue;
        }
        step(sim, &[]);
    }
    let h = &sim.world().modules.humans;
    if trace() {
        let why: Vec<String> = h.events_since(t0).filter_map(|(_, e)| if let PeopleEvent::Refused { animal, why } = e { (*animal == player).then(|| why.clone()) } else { None }).collect();
        println!("      work {} on {thing}: done {done} after {:.1} s; refused: {why:?}", job.name(), (sim.tick() - t0) as f32 / 20.0);
    }
    let food = h.events_since(t0).filter_map(|(_, e)| if let PeopleEvent::JobDone { animal, food, .. } = e { (*animal == player).then_some(*food) } else { None }).sum();
    let seeds = seeds0.saturating_sub(h.things[thing as usize].seeds) as u32;
    (done, food, seeds)
}

/// Where to stand to work on thing `t` (on its side away from `from`).
fn stand_at(l: &Level, t: u32, from: Vec2) -> Vec2 {
    let th = &l.g.plan.things[t as usize];
    add(th.pos, norm(Vec2::new(th.pos.x - from.x, th.pos.y - from.y)), th.radius_m + 0.2)
}

fn seed_raid(l: &Level, gait: Gait, squad: bool) -> Option<Run> {
    let chair = l.g.chair?;
    let c = l.g.plan.things[chair as usize].pos;
    let f = norm(l.g.plan.things[chair as usize].facing);
    let start = mapgen_start(l, c, f);
    let mut sim = sim_of(l, Species::Squirrel, start).ok()?;
    let t0 = sim.tick();
    let front: Vec<u32> = l.g.pots.iter().filter(|p| p.1 == "front").map(|p| p.0).collect();
    let side = rot(f, 90.0);
    let mut seeds = 0;
    let mut done = true;
    if squad {
        // Two mates: one keeps watch behind the player, one draws the gardener off.
        let lookout_at = add(c, f, -5.0);
        let decoy = sim.recruit_squad_mate("grey_squirrel", "decoy", add(start, side, 0.9)).ok()?;
        let lookout = sim.recruit_squad_mate("grey_squirrel", "lookout", add(start, side, -0.9)).ok()?;
        // The decoy goes first, straight from the start (a player creeping in first is the one likely to be seen); the
        // lookout takes up its post behind the chair; the player goes in only once the gardener is drawn off.
        step(&mut sim, &[call(CallKind::Send(Errand::Stay), lookout, lookout_at)]);
        let (_, eye, look) = gardener(&sim, l)?;
        let lure = add(eye, rot(look, 65.0), 5.0);
        step(&mut sim, &[call(CallKind::Send(Errand::Decoy), decoy, lure)]);
        // Wait for the chase to take the gardener off.
        let mut chased = false;
        for _ in 0..(40 * 20) {
            step(&mut sim, &[]);
            let h = &sim.world().modules.humans;
            if h.humans.iter().any(|p| matches!(p.life.reaction, sim::humans::Reaction::Chase { target, .. } if target == decoy) && dist(pos(&sim, p.id), c) > 3.0) {
                chased = true;
                break;
            }
        }
        if trace() {
            let w = sim.world();
            let o = w.modules.calls.order_of(decoy).map(|o| format!("{} {:?} refuge {:.1},{:.1}", o.kind.name(), o.phase, o.flee_to.x, o.flee_to.y));
            let evs: Vec<String> = w.shared.journal.iter().filter(|e| matches!(e.kind, EventKind::CallReceived { .. } | EventKind::CallFailed { .. } | EventKind::CallDropped { .. })).map(|e| format!("{:?}", e.kind)).collect();
            println!("      decoy: lure {:.1},{:.1} chased {chased}; order {o:?}; calls {evs:?}", lure.x, lure.y);
            let me_id = me(&sim);
            let caught: Vec<String> = w.modules.humans.events.iter().filter(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } | PeopleEvent::Spotted { animal, .. } if *animal == me_id)).map(|(t, e)| format!("{:.1}s {e:?} by {}", (*t - t0) as f32 / 20.0, w.modules.humans.name_of(match e { PeopleEvent::Caught { who, .. } | PeopleEvent::Spotted { who, .. } => *who, _ => me_id }))).collect();
            println!("      start {:.1},{:.1}, chair {:.1},{:.1}; player events {caught:?}", start.x, start.y, c.x, c.y);
        }
        if !chased {
            done = false;
        }
        for &t in &front {
            if !go(&mut sim, stand_at(l, t, c), Gait::Run, 8.0, false) {
                continue;
            }
            // Eat until the lookout warns or the pot is empty.
            let tt = sim.tick();
            step(&mut sim, &[Command::Eat { thing: t }]);
            let s0 = sim.world().modules.humans.things[t as usize].seeds;
            loop {
                step(&mut sim, &[]);
                let w = sim.world();
                // Away when the lookout warns and someone is taking notice of the player (not merely near: a gardener
                // shooing the decoy from beside the chair is looking the other way).
                let warned = w.shared.journal.iter().any(|e| e.tick >= tt && matches!(e.kind, EventKind::LookoutAlarm { who, .. } if who == lookout));
                let me_id = me(&sim);
                let noticed = w.modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(me_id) >= sim::humans::NOTICE);
                if warned && noticed || noticed && gardener(&sim, l).is_some_and(|(_, eye, _)| dist(eye, c) < 3.0) || (sim.tick() - tt) > 20 * 20 {
                    break;
                }
                // Someone's eyes drifting this way: freeze (stop eating, keep still) until it fades, then carry on.
                if watched(&sim) {
                    step(&mut sim, &[Command::StopEating]);
                    for _ in 0..30 {
                        step(&mut sim, &[]);
                    }
                    if !watched(&sim) && sim.world().modules.humans.things[t as usize].seeds > 0 {
                        step(&mut sim, &[Command::Eat { thing: t }]);
                    }
                    continue;
                }
                if w.modules.humans.eating(me_id).is_none() {
                    break;
                }
            }
            seeds += s0.saturating_sub(sim.world().modules.humans.things[t as usize].seeds) as u32;
            if trace() {
                let h = &sim.world().modules.humans;
                let me_id = me(&sim);
                let refused: Vec<String> = h.events_since(tt).filter_map(|(_, e)| if let PeopleEvent::Refused { animal, why } = e { (*animal == me_id).then(|| why.clone()) } else { None }).collect();
                let aware: Vec<String> = h.humans.iter().filter(|p| p.mind.awareness_of(me_id) >= 0.2).map(|p| format!("{} {:.2}", h.name_of(p.id), p.mind.awareness_of(me_id))).collect();
                println!("      squad eat pot {t}: {} s, seeds {}, refused {refused:?}, aware of the player {aware:?}", (sim.tick() - tt) as f32 / 20.0, s0.saturating_sub(h.things[t as usize].seeds));
            }
            if sim.world().modules.humans.humans.iter().any(|p| p.presence == Presence::Outside && p.mind.awareness_of(me(&sim)) >= sim::humans::NOTICE) {
                break;
            }
        }
        step(&mut sim, &[Command::StopEating]);
        go(&mut sim, add(c, f, -6.0), Gait::Run, 15.0, false);
    } else {
        // Alone, at the front pots (in the gardener's view): sneaking or running in.
        let careful = gait == Gait::Sneak;
        go(&mut sim, add(add(c, f, -3.0), side, 2.5), gait, 60.0, careful);
        go(&mut sim, add(c, side, 2.6), gait, 30.0, careful);
        for &t in front.iter().take(2) {
            if !go(&mut sim, stand_at(l, t, c), gait, 10.0, careful) {
                done = false;
                break;
            }
            let (_, _, n) = work(&mut sim, t, JobKind::Eat, 15.0, careful);
            seeds += n;
            if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == me(&sim))) {
                done = false;
                break;
            }
        }
    }
    let secs = (sim.tick() - t0) as f32 / 20.0;
    if trace() {
        if let Some((gi, eye, look)) = gardener(&sim, l) {
            let p = &sim.world().modules.humans.humans[gi];
            let evs: Vec<String> = sim.world().modules.humans.events_since(t0).filter(|(_, e)| matches!(e, PeopleEvent::ActStarted { who, .. } | PeopleEvent::Noticed { who, .. } | PeopleEvent::Spotted { who, .. } if *who == p.id)).map(|(t, e)| format!("{:.1}s {e:?}", (*t - t0) as f32 / 20.0)).collect();
            println!("      gardener after the raid: {:?} {:?} {:?} at {:.1} m from the chair, looking {:.2},{:.2}; {evs:?}", p.presence, p.life.posture, p.life.reaction, dist(eye, c), look.x, look.y);
        }
    }
    let mut r = score(&sim, t0, c, secs, done && seeds > 0, seeds, seeds as f32 * 0.01);
    r.mess = false;
    Some(r)
}

fn call(kind: CallKind, who: EntityId, at: Vec2) -> Command {
    Command::Call { kind, who: Some(who), x_dm: (at.x * 10.0).round() as i32, y_dm: (at.y * 10.0).round() as i32, relay: false }
}

/// Behind the chair, as far back (up to 8 m) as the garden goes in a straight line.
fn mapgen_start(l: &Level, c: Vec2, f: Vec2) -> Vec2 {
    let g = &l.g.plan.grid;
    for ang in [0.0, 20.0, -20.0, 40.0, -40.0] {
        let back = rot(Vec2::new(-f.x, -f.y), ang);
        for d in [8.0, 7.0, 6.0, 5.0, 4.0] {
            let p = add(c, back, d);
            if g.walkable(p) && g.clear_walk(add(c, back, 2.3), p) {
                return p;
            }
        }
    }
    add(c, Vec2::new(-f.x, -f.y), 3.0)
}

/// A bin on a lived-in lot, at night (everyone home), approached from the street, and raided: tipped over and
/// rummaged (`tip`), or its lid lifted and rummaged quietly.
fn bin_raid(l: &Level, tip: bool) -> Option<Run> {
    let plan = &l.g.plan;
    let (bi, bin) = plan.things.iter().enumerate().find(|(_, t)| t.kind == ThingKind::TrashCan && t.property.is_some())?;
    let prop = &plan.properties[bin.property? as usize];
    let approach = add(bin.pos, norm(Vec2::new(prop.kerb.x - bin.pos.x, prop.kerb.y - bin.pos.y)), 2.5);
    let mut sim = sim_of(l, Species::Raccoon, approach).ok()?;
    let t0 = sim.tick();
    let at = stand_at(l, bi as u32, prop.kerb);
    if !go(&mut sim, at, Gait::Sneak, 30.0, false) {
        return Some(score(&sim, t0, bin.pos, 30.0, false, 0, 0.0));
    }
    let open_ok = if tip {
        step(&mut sim, &[Command::Knock { thing: bi as u32 }]);
        true
    } else {
        let (ok, _, _) = work(&mut sim, bi as u32, JobKind::Lift, 6.0, false);
        ok
    };
    let (done, food, _) = if open_ok { work(&mut sim, bi as u32, JobKind::Rummage, 15.0, false) } else { (false, 0.0, 0) };
    go(&mut sim, approach, Gait::Run, 10.0, false);
    // An hour on: does anybody come out to see?
    for _ in 0..(20 * 60 * 3) {
        step(&mut sim, &[]);
    }
    let secs = (sim.tick() - t0) as f32 / 20.0;
    Some(score(&sim, t0, bin.pos, secs, done, 0, food))
}

/// A raised bed (or a pot) dug up by a squirrel at dusk, the squirrel then sleeping through the night (the one way
/// past inactive hours): did the owners, out in their garden meanwhile, find the mess, and what did they do?
fn bed_dig(l: &Level) -> Option<Run> {
    let plan = &l.g.plan;
    // The lot of a household the plan has out of doors on it the next morning (07:00 to 13:00), soonest first.
    let start = plan.calendar.start_s as i64;
    let (m0, m1) = (86_400 + 7 * 3600 - start, 86_400 + 13 * 3600 - start);
    let keen = plan
        .residents
        .iter()
        .filter_map(|r| {
            r.plan
                .iter()
                .find(|a| (m0..m1).contains(&(a.at_s as i64)) && matches!(a.kind, sim::humans::ActKind::Stay { inside: None, .. } | sim::humans::ActKind::Sit { .. }))
                .map(|a| (a.at_s, r.property))
        })
        .filter(|(_, p)| plan.things.iter().any(|t| t.property == Some(*p) && matches!(t.kind, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost)))
        .min()
        .map(|(_, p)| p);
    let bed = |k: ThingKind, own: bool| plan.things.iter().enumerate().find(|(_, t)| t.kind == k && t.property.is_some() && (!own || t.property == keen));
    let (ti, t) = bed(ThingKind::RaisedBed, true).or_else(|| bed(ThingKind::Pot, true)).or_else(|| bed(ThingKind::Compost, true)).or_else(|| bed(ThingKind::RaisedBed, false)).or_else(|| bed(ThingKind::Pot, false))?;
    let prop = &plan.properties[t.property? as usize];
    let from = prop.back_door.unwrap_or(prop.front_door);
    let at = stand_at(l, ti as u32, from);
    let out = norm(Vec2::new(at.x - t.pos.x, at.y - t.pos.y));
    if trace() {
        println!("      bed: thing {ti} ({}) on property {:?} (planned-out lot {keen:?}) at {:.1},{:.1}", t.kind.name(), t.property, t.pos.x, t.pos.y);
        for r in plan.residents.iter().filter(|r| Some(r.property) == t.property) {
            for a in r.plan.iter().filter(|a| (a.at_s as i64) > 0 && matches!(a.kind, sim::humans::ActKind::Stay { inside: None, .. } | sim::humans::ActKind::Sit { .. })) {
                if let sim::humans::ActKind::Stay { pos, .. } = a.kind {
                    println!("        {} out at +{:.1} h at {:.1},{:.1} ({:.1} m): {}", r.name, a.at_s as f32 / 3600.0, pos.x, pos.y, dist(pos, t.pos), a.why);
                }
            }
        }
    }
    let mut sim = sim_of(l, Species::Squirrel, add(at, out, 2.0)).ok()?;
    let t0 = sim.tick();
    go(&mut sim, at, Gait::Sneak, 20.0, false);
    let (done, food, _) = work(&mut sim, ti as u32, JobKind::Dig, 15.0, false);
    go(&mut sim, add(at, out, 12.0), Gait::Run, 15.0, false);
    // Until the squirrel's day is over, then sleep to the next morning.
    for _ in 0..(20 * 3600) {
        let s = &sim.world().shared;
        if !s.clock.is_active(s.species.active_hours()) {
            break;
        }
        step(&mut sim, &[]);
    }
    step(&mut sim, &[Command::SkipToActive]);
    // The morning: the squirrel lies low (in its drey) while the owners are about.
    {
        let w = sim.world_mut_unlogged();
        let p = w.shared.player;
        w.shared.movers.park(p);
    }
    for _ in 0..(20 * 3600 * 6) {
        step(&mut sim, &[]);
        if sim.world().modules.humans.events_since(t0).any(|(_, e)| matches!(e, PeopleEvent::FoundMess { .. })) && sim.world().shared.journal.iter().any(|e| e.tick >= t0 && matches!(e.kind, EventKind::DefenceAdded { .. })) {
            break;
        }
    }
    let secs = (sim.tick() - t0) as f32 / 20.0;
    Some(score(&sim, t0, t.pos, secs, done, 0, food))
}

/// The neighbourhood's trust in the player raised to "known face" (an experiment's set-up: the calls that send one
/// animal on an errand need it; earning it is the cred tests' business, not these).
fn known_face(sim: &mut Sim) {
    let w = sim.world_mut_unlogged();
    w.modules.crew.cred = w.modules.crew.cred.max(30.0);
}

/// Send `mate` on `errand` to `at` and wait (up to `max_s`) for how it ends: done, dropped or failed.
fn errand(sim: &mut Sim, mate: EntityId, errand: Errand, at: Vec2, max_s: f32) -> Option<EventKind> {
    known_face(sim);
    let t0 = sim.tick();
    step(sim, &[call(CallKind::Send(errand), mate, at)]);
    while ((sim.tick() - t0) as f32) / 20.0 < max_s {
        step(sim, &[]);
        let end = sim.world().shared.journal.iter().rev().take_while(|e| e.tick >= t0).find(|e| {
            matches!(e.kind, EventKind::CallDone { who, kind, .. } | EventKind::CallDropped { who, kind, .. } if who == mate && kind == CallKind::Send(errand))
                || matches!(e.kind, EventKind::CallFailed { .. })
        });
        if let Some(e) = end {
            return Some(e.kind.clone());
        }
    }
    None
}

/// Walk up to within `m` metres of `id` (a mate to call), giving up after `max_s`.
fn walk_up(sim: &mut Sim, id: EntityId, m: f32, max_s: f32) {
    let t0 = sim.tick();
    while dist(pos(sim, me(sim)), pos(sim, id)) > m && ((sim.tick() - t0) as f32) / 20.0 < max_s {
        let cmd = toward(sim, pos(sim, id), Gait::Walk);
        step(sim, &cmd.into_iter().collect::<Vec<_>>());
    }
}

/// 3. **Errands.** A trusted squad mate sent to scout and to forage: a scout sent where the gardener sits reports
///    the people there and one sent where nobody is out reports none; a forager sent to a place with food it eats
///    eats there, one sent where there is none says so.
fn errands(day: &Level, ck: &mut Checks) {
    println!("  errands:");
    let Some(chair) = day.g.chair else {
        println!("    (no garden stage here)");
        return;
    };
    let c = day.g.plan.things[chair as usize].pos;
    let f = norm(day.g.plan.things[chair as usize].facing);
    let start = mapgen_start(day, c, f);
    let Ok(mut sim) = sim_of(day, Species::Squirrel, start) else { return };
    known_face(&mut sim);
    let Ok(mate) = sim.recruit_squad_mate("grey_squirrel", "scout", add(start, rot(f, 90.0), 0.8)) else {
        ck.hard(&day.name, false, "a squad mate can be recruited".into());
        return;
    };
    for _ in 0..20 {
        step(&mut sim, &[]);
    }
    // What the scout said, and how many people were really out within its sight then (`calls::SCOUT_M`).
    let report = |sim: &Sim, t0: u64| {
        sim.world().shared.journal.iter().filter(|e| e.tick >= t0).find_map(|e| match e.kind {
            EventKind::ScoutReport { who, people, dogs } if who == mate => Some((people, dogs)),
            _ => None,
        })
    };
    let truth = |sim: &Sim| {
        let at = pos(sim, mate);
        sim.world().modules.humans.humans.iter().filter(|p| p.presence == Presence::Outside && dist(pos(sim, p.id), at) <= sim::calls::SCOUT_M).count() as u32
    };
    // Where nobody is out: a walkable spot near the start with no one out of doors within 35 m.
    let outdoors: Vec<Vec2> = sim.world().modules.humans.humans.iter().filter(|p| p.presence == Presence::Outside).map(|p| pos(&sim, p.id)).collect();
    let grid = &day.g.plan.grid;
    let empty = (1..=12)
        .flat_map(|r| (0..16).map(move |k| add(start, rot(Vec2::new(1.0, 0.0), k as f32 * 22.5), r as f32 * 5.0)))
        .find(|p| grid.walkable(*p) && outdoors.iter().all(|o| dist(*o, *p) > 35.0) && dist(*p, start) >= 25.0);
    let t0 = sim.tick();
    let near = errand(&mut sim, mate, Errand::Scout, add(start, f, 2.0), 60.0);
    let seen = report(&sim, t0);
    let real = truth(&sim);
    println!("    scout by the gardener: {near:?}, report {seen:?}, really out {real}");
    ck.hard(&day.name, seen.is_some_and(|(p, _)| p >= 1 && p == real), "a scout sent where the gardener sits reports the people out there".into());
    match empty {
        Some(at) => {
            let t1 = sim.tick();
            let far = errand(&mut sim, mate, Errand::Scout, at, 120.0);
            let none = report(&sim, t1);
            let real = truth(&sim);
            println!("    scout {:.0} m off where nobody was out: {far:?}, report {none:?}, really out {real}", dist(at, start));
            ck.hard(&day.name, none.is_some_and(|(p, _)| p == real) && real <= 1, "a scout sent away from people reports what is there".into());
        }
        None => println!("    (no empty spot within 60 m to scout)"),
    }
    // Forage: the nearest place with something a squirrel eats, and a place with nothing within reach.
    let here = pos(&sim, mate);
    let diet = sim.world().modules.crew.animals.iter().find(|a| a.id == mate).map(|a| a.def().diet.clone()).unwrap_or_default();
    let spots = &sim.world().modules.crew.spots;
    let mut foods: Vec<Vec2> = spots.iter().filter(|s| s.items.iter().any(|d| diet.contains(d)) && grid.walkable(s.pos)).map(|s| s.pos).filter(|p| dist(*p, here) <= 80.0).collect();
    foods.sort_by(|a, b| dist(*a, here).total_cmp(&dist(*b, here)));
    let food_at: Vec<Vec2> = spots.iter().filter(|s| s.items.iter().any(|d| diet.contains(d))).map(|s| s.pos).collect();
    let bare = (1..=10)
        .flat_map(|r| (0..16).map(move |k| add(here, rot(Vec2::new(1.0, 0.0), k as f32 * 22.5), r as f32 * 4.0)))
        .find(|p| grid.walkable(*p) && food_at.iter().all(|s| dist(*s, *p) > 12.0));
    if foods.is_empty() {
        println!("    (no food spot a squirrel eats within 80 m)");
    } else {
        // The nearest it can get to (a spot in a walled yard is out of its reach: the next one).
        let mut ate = false;
        for at in foods.iter().take(3) {
            walk_up(&mut sim, mate, 3.0, 60.0);
            let got = errand(&mut sim, mate, Errand::Forage, *at, 150.0);
            println!("    forage {:.0} m off at a food spot: {got:?}", dist(*at, here));
            if matches!(got, Some(EventKind::CallDone { .. })) {
                ate = true;
                break;
            }
        }
        ck.hard(&day.name, ate, "a forager sent to food eats there".into());
    }
    if let Some(at) = bare {
        walk_up(&mut sim, mate, 3.0, 120.0);
        let got = errand(&mut sim, mate, Errand::Forage, at, 150.0);
        println!("    forage {:.0} m off where there is no food: {got:?}", dist(at, pos(&sim, mate)));
        ck.hard(&day.name, matches!(got, Some(EventKind::CallDropped { why: sim::calls::DropReason::NothingThere, .. })), "a forager sent where there is no food says so".into());
    }
}

/// A thing of `kind` on a lived-in lot, approached from the street at the level's hour, and worked (`job`) by a
/// `species`: the bbq's grill scraped, the pet bowl emptied.
fn thing_raid(l: &Level, kind: ThingKind, job: JobKind, species: Species) -> Option<Run> {
    let plan = &l.g.plan;
    let (ti, t) = plan.things.iter().enumerate().find(|(_, t)| t.kind == kind && t.property.is_some())?;
    let prop = &plan.properties[t.property? as usize];
    let from = prop.back_door.unwrap_or(prop.front_door);
    // Open ground beside it (not over a roof or in a wall), on the side nearest the door, with room to come in from.
    let ring = |r: f32| (0..16).map(move |k| add(t.pos, rot(Vec2::new(1.0, 0.0), k as f32 * 22.5), r));
    let at = ring(t.radius_m + 0.25)
        .filter(|p| plan.grid.walkable(*p) && !l.map.buildings.iter().any(|b| sim::map::point_in_polygon(*p, &b.footprint)))
        .min_by(|a, b| dist(*a, from).total_cmp(&dist(*b, from)))
        .unwrap_or_else(|| stand_at(l, ti as u32, from));
    let out = norm(Vec2::new(at.x - t.pos.x, at.y - t.pos.y));
    let start = [3.0, 2.0, 1.2].into_iter().map(|k| add(at, out, k)).find(|p| plan.grid.walkable(*p) && plan.grid.clear_walk(at, *p)).unwrap_or(at);
    let mut sim = sim_of(l, species, start).ok()?;
    let t0 = sim.tick();
    go(&mut sim, at, Gait::Sneak, 20.0, true);
    let arrived = dist(pos(&sim, me(&sim)), at) <= 0.6;
    let (done, food, _) = work(&mut sim, ti as u32, job, 20.0, true);
    if !done {
        let me_id = me(&sim);
        let why: Vec<String> = sim.world().modules.humans.events_since(t0).filter_map(|(_, e)| if let PeopleEvent::Refused { animal, why } = e { (*animal == me_id).then(|| why.clone()) } else { None }).collect();
        println!("    ({} {}: arrived {arrived}, refused {why:?})", job.name(), t.kind.name());
    }
    go(&mut sim, add(at, out, 10.0), Gait::Run, 15.0, false);
    for _ in 0..(20 * 60 * 2) {
        step(&mut sim, &[]);
    }
    let secs = (sim.tick() - t0) as f32 / 20.0;
    Some(score(&sim, t0, t.pos, secs, done, 0, food))
}

/// 4. **Sabotage.** At night by a home: gnawing the garden lights (quiet) and a night of noise (loud) each wear the
///    household's patience down, the noise is heard at least as much as the gnawing, and the same scheme cannot be
///    done again at once.
fn sabotage(night: &Level, ck: &mut Checks) {
    use sim::sabotage::SabotageKind;
    println!("  sabotage:");
    let plan = &night.g.plan;
    // A household at home, with a door to stand by.
    // A household, and a spot out of doors within reach of its home (`sabotage::REACH` of its centre).
    let probe = sim_of(night, Species::Raccoon, night.map.spawn).ok();
    let Some((h, door)) = probe.as_ref().and_then(|sim| {
        sim.world().modules.humans.households.iter().enumerate().find_map(|(h, hh)| {
            let c = hh.center;
            (6..=12).flat_map(|r| (0..24).map(move |k| add(c, rot(Vec2::new(1.0, 0.0), k as f32 * 15.0), r as f32))).find(|p| plan.grid.walkable(*p)).map(|p| (h, p))
        })
    }) else {
        println!("    (no household with open ground within reach)");
        return;
    };
    let Ok(mut sim) = sim_of(&without_pets(night), Species::Raccoon, door) else { return };
    let heard = |sim: &Sim, t0: u64| sim.world().modules.humans.events_since(t0).filter(|(_, e)| matches!(e, PeopleEvent::Heard { at, .. } if dist(*at, door) <= 6.0)).count();
    let tol = |sim: &Sim| sim.world().modules.sabotage.homes[h].tolerance;
    let mut quiet_loud = Vec::new();
    for kind in [SabotageKind::GnawLights, SabotageKind::NightNoise] {
        let (t0, before) = (sim.tick(), tol(&sim));
        let ok = sim.step(&[Command::Sabotage { kind, household: h as u32 }]);
        if let Err(e) = &ok {
            println!("    {}: {e}", kind.label());
        }
        for _ in 0..(20 * 20) {
            step(&mut sim, &[]);
        }
        let n = heard(&sim, t0);
        println!("    {}: {}, patience {before} -> {}, heard {n} times", kind.label(), if ok.is_ok() { "done" } else { "refused" }, tol(&sim));
        ck.hard(&night.name, ok.is_ok() && tol(&sim) < before, format!("{} wears the household's patience down", kind.label()));
        quiet_loud.push(n);
        let again = sim.step(&[Command::Sabotage { kind, household: h as u32 }]);
        ck.hard(&night.name, again.is_err(), format!("{} cannot be done again at once", kind.label()));
    }
    ck.hard(&night.name, quiet_loud[1] >= quiet_loud[0], format!("a night of noise is heard at least as much as gnawing the lights ({} vs {})", quiet_loud[1], quiet_loud[0]));
}

/// 5. **A trick.** A raccoon tips a bin over night after night until the household, finding the mess in the morning,
///    puts a bungee cord on the lid; the cord then stops it lifting the lid, until it has lingered by bins long enough
///    to learn to unhook it, when the lid comes up.
fn bungee_trick(night: &Level, ck: &mut Checks) {
    println!("  trick (unhook a bungee cord):");
    let l = without_pets(night);
    let plan = &l.g.plan;
    // A household bin standing where the map has a bin (lingering by bins is how the trick is learned).
    let Some((bi, bin)) = plan.things.iter().enumerate().find(|(_, t)| {
        t.kind == ThingKind::TrashCan && t.property.is_some() && l.map.props.iter().any(|p| p.kind == sim::map::PropKind::Bin && dist(p.pos, t.pos) <= 1.5)
    }) else {
        println!("    (no household bin on a mapped bin here)");
        return;
    };
    let prop = &plan.properties[bin.property.unwrap() as usize];
    let out = norm(Vec2::new(prop.kerb.x - bin.pos.x, prop.kerb.y - bin.pos.y));
    let near = add(bin.pos, out, 2.5);
    // Where it spends the days: well away from any bin (lingering by bins is how the trick is learned).
    let bins: Vec<Vec2> = l.map.props.iter().filter(|q| q.kind == sim::map::PropKind::Bin).map(|q| q.pos).collect();
    let away = (8..=40)
        .flat_map(|r| (0..16).map(move |k| add(bin.pos, rot(out, k as f32 * 22.5), r as f32)))
        .find(|p| plan.grid.walkable(*p) && bins.iter().all(|q| dist(*q, *p) > sim::tricks::NEAR_M + 2.0))
        .unwrap_or(near);
    let Ok(mut sim) = sim_of(&l, Species::Raccoon, near) else { return };
    let bi = bi as u32;
    let at = stand_at(&l, bi, prop.kerb);
    let hh = sim.world().modules.humans.household_of_thing(bi);
    let corded = |sim: &Sim| hh.is_some_and(|h| sim.world().modules.humans.defences.has(h, sim::humans::defence::Defence::BinBungee));
    let mut nights = 0;
    while !corded(&sim) && nights < 4 {
        nights += 1;
        go(&mut sim, at, Gait::Sneak, 30.0, false);
        let tipped = sim.step(&[Command::Knock { thing: bi }]).is_ok();
        let (rummaged, _, _) = work(&mut sim, bi, JobKind::Rummage, 15.0, false);
        if !go(&mut sim, away, Gait::Run, 20.0, false) {
            put(&mut sim, away);
        }
        if trace() {
            println!("      night {nights}: tipped {tipped}, rummaged {rummaged}, mess {}", sim.world().modules.humans.things[bi as usize].mess);
        }
        // Sleep through the day; the household finds the mess while it does.
        for _ in 0..(20 * 3600 * 3) {
            let s = &sim.world().shared;
            if !s.clock.is_active(s.species.active_hours()) {
                break;
            }
            step(&mut sim, &[]);
        }
        step(&mut sim, &[Command::SkipToActive]);
    }
    if !corded(&sim) {
        println!("    no bungee cord after {nights} nights of tipped bins");
        ck.hard(&night.name, false, "a household puts a bungee cord on a bin raided night after night".into());
        return;
    }
    println!("    the household put a bungee cord on the bin after {nights} night(s); already learned to unhook one: {}", sim.world().modules.tricks.knows("unhook_bungee"));
    go(&mut sim, at, Gait::Sneak, 30.0, false);
    let t0 = sim.tick();
    let me_id = me(&sim);
    // Stand the bin back up if it is still over (the cord is on the lid of a standing bin).
    let (lifted_before, _, _) = work(&mut sim, bi, JobKind::Lift, 6.0, false);
    let refused: Vec<String> = sim.world().modules.humans.events_since(t0).filter_map(|(_, e)| if let PeopleEvent::Refused { animal, why } = e { (*animal == me_id).then(|| why.clone()) } else { None }).collect();
    println!("    lift without the trick: {lifted_before} {refused:?}");
    // Linger by the bin until the trick is learned (two minutes at most).
    let mut learned = false;
    for _ in 0..(20 * 120) {
        step(&mut sim, &[]);
        if sim.world().modules.tricks.knows("unhook_bungee") {
            learned = true;
            break;
        }
    }
    let (lifted_after, _, _) = if learned { work(&mut sim, bi, JobKind::Lift, 6.0, false) } else { (false, 0.0, 0) };
    println!("    learned to unhook it: {learned} after {:.0} s by the bin; lift with the trick: {lifted_after}", (sim.tick() - t0) as f32 / 20.0);
    ck.hard(&night.name, !lifted_before && refused.iter().any(|w| w.contains("bungee")), "the bungee cord stops a raccoon that has not learned the trick".into());
    ck.hard(&night.name, learned && lifted_after, "lingering by bins teaches the trick, and with it the lid comes up".into());
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
            Err(e) => {
                ck.failed.push(format!("{name}: {e}"));
                continue;
            }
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
        let _ = Posture::Standing;
    }
    println!();
    if ck.failed.is_empty() {
        println!("mechanics: all hard checks passed ({} task runs)", table.len());
        ExitCode::SUCCESS
    } else {
        println!("mechanics: {} hard checks failed:", ck.failed.len());
        for f in &ck.failed {
            println!("  {f}");
        }
        ExitCode::from(1)
    }
}
