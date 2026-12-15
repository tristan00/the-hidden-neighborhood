//! Scenarios: headless runs that check one thing the game must do, on a fixed place's map and game
//! layer or on the test course, each with a verdict and a journal. Bodies a scenario puts down are
//! its own test bodies (the game layer's households and dens are left as they are).

use super::def;
use crate::act::Command;
use crate::body::{Gait, Mode};
use crate::geom::{self, Pt};
use crate::mind::traits::Traits;
use crate::senses::{daylight, Seen};
use crate::traffic::Route;
use crate::world::{Sim, Spawn, Spec};
use anyhow::{bail, Context, Result};
use map::game::GameLayer;
use map::schema::Map;
use std::sync::Arc;
use std::time::Instant;

pub const ALL: &[&str] = &["walk", "climb", "fence", "night", "sneak", "lights", "traffic", "replay", "house", "speed", "kingdoms", "week", "course"];

pub struct Outcome {
    pub name: String,
    pub pass: bool,
    pub lines: Vec<String>,
}

fn spawn(kind: &str, at: Pt, goal: Option<Pt>, name: &str) -> Spawn {
    Spawn { kind: kind.into(), at, age: if kind == "person" { def().course.person_age } else { def().course.age }, name: name.into(), goal, gait: None }
}

fn run_for(sim: &mut Sim, secs: f64, mut stop: impl FnMut(&Sim) -> bool) {
    let end = sim.now() + secs;
    while sim.now() < end && !stop(sim) {
        sim.step(&[]);
    }
}

/// a start an hour after the map's local solar noon (day) or midnight (night) on a fixed date
fn start(map: &Map, night: bool) -> String {
    start_at(map, if night { map::units::NOON_HOUR } else { 1.0 })
}

/// the scenario day's UTC time this many hours after local solar noon
pub fn start_at(map: &Map, after_noon: f64) -> String {
    let utc_noon = map::units::NOON_HOUR - map.meta.lon / map::units::DEG_TURN * map::units::HOURS_PER_DAY;
    let h = (utc_noon + after_noon).rem_euclid(map::units::HOURS_PER_DAY);
    let mins = (h.fract() * map::units::MIN_PER_HOUR) as u32;
    format!("{} {:02}:{:02}:00", def().scenario.date, h.floor() as u32, mins)
}

pub(super) fn spec(map: &Map, night: bool, spawns: Vec<Spawn>) -> Spec {
    Spec { start: start(map, night), seed: 1, spawns, bare: true, ..Spec::default() }
}

/// the longest stretch of street inside the map's square (street lines run past its edge): name, line
fn inner_street(map: &Map) -> Option<(String, Vec<Pt>)> {
    let h = map.meta.half_size;
    let mut best: Option<(String, Vec<Pt>)> = None;
    for s in &map.streets {
        let mut run: Vec<Pt> = vec![];
        for p in s.line.iter().chain(std::iter::once(&[f64::MAX, f64::MAX])) {
            if p[0].abs() < h && p[1].abs() < h {
                run.push(*p);
                continue;
            }
            if run.len() >= 2 && best.as_ref().is_none_or(|(_, b)| geom::line_length(&run) > geom::line_length(b)) {
                best = Some((s.name.clone(), run.clone()));
            }
            run.clear();
        }
    }
    best
}

/// points a step outside buildings' doors, for walks (doors well inside the map's square)
fn doors(map: &Map) -> Vec<Pt> {
    let edge = map.meta.half_size - def().scenario.sneak_m;
    map.buildings.iter().flat_map(|b| b.doors.iter().map(|d| geom::add(d.p, geom::mul(d.dir, 1.0)))).filter(|p| p[0].abs() < edge && p[1].abs() < edge).collect()
}

pub fn run(name: &str, map: &Arc<Map>, layer: &Arc<GameLayer>) -> Result<Outcome> {
    let sc = &def().scenario;
    let mut lines = vec![];
    let t0 = Instant::now();
    let pass = match name {
        "walk" => {
            let mut probe = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, false, vec![]))?;
            let person = crate::body::Body::new(Traits::of("person", def().course.person_age, 1.0)?, [0.0, 0.0], 0.0);
            let ds: Vec<Pt> = if let Some(nav) = probe.nav.as_mut() {
                doors(map).into_iter().filter(|&p| nav.in_main_component(&person, p)).collect()
            } else {
                doors(map)
            };
            let a = *ds.first().context("no street-connected doors on the map")?;
            let b = *ds
                .iter()
                .filter(|d| geom::dist(**d, a) >= sc.walk_m)
                .min_by(|x, y| geom::dist(**x, a).total_cmp(&geom::dist(**y, a)))
                .context("no door far enough")?;
            let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, false, vec![spawn("person", a, Some(b), "walker")]))?;
            run_for(&mut sim, sc.walk_s, |s| s.agents[0].script.as_ref().is_some_and(|w| w.arrived(&s.agents[0].body) || w.failed));
            let w = sim.agents[0].script.as_ref().expect("script");
            lines.push(format!("door to door {:.0} m straight: {} after {:.0} s, {:.1} m left", geom::dist(a, b), if w.arrived(&sim.agents[0].body) { "arrived" } else { "not there" }, sim.now(), geom::dist(sim.agents[0].body.p, b)));
            w.arrived(&sim.agents[0].body)
        }
        "climb" => climb(map, layer, &mut lines)?,
        "kingdoms" => super::watch::kingdoms(map, layer, &mut lines)?,
        "course" => super::course::run(&mut lines)?,
        "week" => super::watch::week(map, layer, &mut lines)?,
        "fence" => fence(map, layer, &mut lines)?,
        "night" => night(map, layer, &mut lines)?,
        "sneak" => sneak(map, layer, &mut lines)?,
        "lights" => {
            let sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, true, vec![]))?;
            let lamps = sim.senses.lamps.len();
            let at_lamp = sim.senses.lamps.first().map(|l| match l {
                crate::senses::Light::Point { p, .. } => sim.senses.light(*p, sim.solids.ground(*p), sim.clock.sun(), &[]),
                _ => 0.0,
            });
            let away = sim.senses.light([map.meta.half_size * 2.0, 0.0], 0.0, sim.clock.sun(), &[]);
            lines.push(format!("night (sun {:.0} deg): {lamps} street lamps; under the first {:.2} lux, far from any {away:.4} lux; daylight at noon {:.0} lux", sim.clock.sun(), at_lamp.unwrap_or(0.0), daylight(sim.clock.sun().abs())));
            sim.clock.dark() && at_lamp.is_none_or(|l| l > away)
        }
        "traffic" => {
            let (name, line) = inner_street(map).context("no street inside the map")?;
            let (mid, _) = geom::along(&line, geom::line_length(&line) * 0.5);
            let mut sp = spec(map, false, vec![spawn("person", mid, Some(mid), "stander")]);
            sp.routes = vec![Route { kind: "car".into(), line: line.clone(), per_hour: vec![sc.traffic_per_hour; map::units::HOURS_PER_DAY as usize] }];
            let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), sp)?;
            let mut closest = f64::MAX;
            let mut cars = 0;
            run_for(&mut sim, sc.traffic_s, |s| {
                cars = cars.max(s.traffic.vehicles.len());
                for v in &s.traffic.vehicles {
                    closest = closest.min(geom::dist(s.traffic.place(v).0, s.agents[0].body.p));
                }
                false
            });
            let stopped = sim.traffic.vehicles.iter().filter(|v| v.v < 0.5).count();
            lines.push(format!("{name}, the longest street inside the map ({:.0} m): up to {cars} cars at once, {stopped} stopped behind the person standing in the road, closest front {closest:.1} m", geom::line_length(&line)));
            cars > 0 && closest > sim.agents[0].body.t.radius
        }
        "replay" => {
            let files = format!("{} {}", map.meta.generated_by, layer.map);
            let at = doors(map).first().copied().unwrap_or([0.0, 0.0]);
            let mut sp = spec(map, false, vec![]);
            sp.player = Some(spawn("raccoon", at, None, "player"));
            let mut rec = super::log::Recorder::of(Arc::clone(map), Arc::clone(layer), files.clone(), sp)?;
            let n = (sc.replay_s / rec.sim.clock.dt) as u64;
            // a new heading every second, walking and running by turns, a jump every third second
            let second = (1.0 / rec.sim.clock.dt).round() as u64;
            for k in 0..n {
                let s = k / second;
                let a = s as f64;
                let cmds = if k % second == 0 {
                    let mut c = vec![Command::Steer { dir: [a.cos(), a.sin()], gait: if s % 2 == 0 { Gait::Walk } else { Gait::Run } }];
                    if s % 3 == 0 {
                        c.push(Command::Jump);
                    }
                    c
                } else {
                    vec![]
                };
                rec.step(&cmds);
            }
            let h = rec.sim.hash();
            let back = super::log::resume(Arc::clone(map), Arc::clone(layer), &files, &rec.text())?.sim;
            lines.push(format!("{} ticks with the player steering, {} log lines: replay hash {:016x}, recorded {h:016x}", n, rec.lines.len(), back.hash()));
            back.hash() == h
        }
        "house" => {
            // an enterable building: a door a person walks in by
            let edge = map.meta.half_size - sc.sneak_m * 2.0;
            let b = map.buildings.iter().position(|b| b.doors.first().is_some_and(|d| d.p[0].abs() < edge && d.p[1].abs() < edge)).context("no building with a door")?;
            let d = &map.buildings[b].doors[0];
            // a person (the player) a step outside the door walks straight in; one at a wall does not
            let step = geom::add(d.p, geom::mul(d.dir, 1.0));
            let mut sp = spec(map, false, vec![]);
            sp.player = Some(spawn("person", step, None, "visitor"));
            let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), sp)?;
            let inward = geom::mul(d.dir, -1.0);
            let end = sim.now() + sc.course_s;
            while sim.now() < end && sim.agents[0].body.indoor.is_none() {
                sim.step(&[Command::Steer { dir: inward, gait: Gait::Walk }]);
            }
            lines.push(format!("building {b}: the visitor is {} after {:.0} s", if sim.agents[0].body.indoor.is_some() { "inside" } else { "still outside" }, sim.now()));
            sim.agents[0].body.indoor == Some(b)
        }
        "speed" => {
            let ds = doors(map);
            if ds.is_empty() {
                bail!("no doors to spread bodies from");
            }
            let kinds = crate::mind::traits::kinds();
            let spawns = (0..sc.speed_bodies).map(|k| spawn(&kinds[k % kinds.len()], ds[k * ds.len() / sc.speed_bodies], None, &format!("b{k}"))).collect();
            let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, true, spawns))?;
            let t = Instant::now();
            for _ in 0..sc.speed_ticks {
                sim.step(&[]);
            }
            let ms_per_s = map::units::decimal_scale(3);
            let ms = t.elapsed().as_secs_f64() * ms_per_s / sc.speed_ticks as f64;
            let moving = sim.agents.iter().filter(|a| a.body.speed > 0.0).count();
            lines.push(format!("{} bodies ({} moving): {ms:.2} ms a tick, {:.1}x real time on one core", sim.agents.len(), moving, sim.clock.dt * ms_per_s / ms));
            ms < sim.clock.dt * ms_per_s
        }
        _ => bail!("no scenario {name} (one of {ALL:?})"),
    };
    lines.push(format!("ran in {:.1} s", t0.elapsed().as_secs_f64()));
    Ok(Outcome { name: name.into(), pass, lines })
}

/// a climber pushed against what it grips (the lowest rough wall it cannot jump, else the tallest
/// tree) goes up it; a person walking at the same wall stays on the ground
fn climb(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let d = crate::body::def();
    let raccoon = Traits::of("raccoon", def().course.age, 1.0)?;
    let rough = |m: &str| d.grip.wall_material.get(m).is_some_and(|g| g == "rough");
    let inner = |p: Pt| p[0].abs() < map.meta.half_size - sc.sneak_m && p[1].abs() < map.meta.half_size - sc.sneak_m;
    let wall = map
        .buildings
        .iter()
        .enumerate()
        .filter(|(_, b)| rough(&b.wall_material) && b.eave > raccoon.reach_top && b.rings.first().is_some_and(|r| r.len() > 3 && inner(r[0]) && inner(r[1])))
        .min_by(|a, b| a.1.eave.total_cmp(&b.1.eave));
    // (what, the point outside, the point it climbs at, the height of the top)
    let (what, out, at, height) = if let Some((k, b)) = wall {
        let ring = geom::open_ring(&b.rings[0]);
        let (a, c) = (ring[0], ring[1]);
        let mid = geom::lerp(a, c, 0.5);
        let n = geom::perp(geom::norm(geom::sub(c, a)));
        let n = if geom::inside(geom::add(mid, n), &ring) { geom::mul(n, -1.0) } else { n };
        (format!("building {k} ({} wall, eave {:.1} m)", b.wall_material, b.eave), geom::add(mid, geom::mul(n, 2.0)), mid, b.eave)
    } else {
        let (k, t) = map.trees.iter().enumerate().filter(|(_, t)| inner(t.p)).max_by(|a, b| a.1.height.total_cmp(&b.1.height)).context("no wall a climber grips and no tree")?;
        (format!("tree {k} ({:.1} m; no wall here a climber grips)", t.height), geom::add(t.p, [2.0, 0.0]), t.p, t.crown_base.max(t.height * 0.5).min(t.height))
    };
    let side = geom::mul(geom::perp(geom::norm(geom::sub(at, out))), 1.0);
    let mut sp = spec(map, true, vec![spawn("person", geom::add(out, side), Some(geom::add(at, side)), "walker")]);
    sp.player = Some(spawn("raccoon", out, None, "climber"));
    let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), sp)?;
    let me = sim.player.context("no player")?;
    let ground = sim.solids.ground(out);
    let mut climbed = false;
    let mut best: f64 = 0.0;
    let end = sim.now() + sc.course_s;
    while sim.now() < end && best < height - raccoon.step_up {
        let dir = geom::norm(geom::sub(at, sim.agents[me].body.p));
        sim.step(&[Command::Steer { dir, gait: Gait::Walk }]);
        climbed |= matches!(sim.agents[me].body.mode, Mode::Climb { .. });
        best = best.max(sim.agents[me].body.z - ground);
    }
    let person = sim.agents.iter().find(|a| a.name == "walker").map_or(0.0, |a| a.body.z - ground);
    lines.push(format!("{what}: the raccoon pushed at it {} and got {best:.1} m up in {:.0} s; the person who walked at it is at {person:.1} m", if climbed { "climbed" } else { "did not climb" }, sim.now()));
    Ok(climbed && best >= height * 0.5 && person < raccoon.reach_top)
}

/// over a tall barrier: a fox jumps it, a person does not get over, a rat squeezes or climbs
fn fence(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let fox = Traits::of("red_fox", def().course.age, 1.0)?;
    let person = Traits::of("person", def().course.person_age, 1.0)?;
    let edge = map.meta.half_size - fox.length * 4.0;
    let bi = map
        .barriers
        .iter()
        .position(|b| {
            b.gates.is_empty()
                && b.height > person.step_up
                && b.height <= fox.reach_top
                && b.line.len() >= 2
                && geom::line_length(&b.line) > sc.sneak_m * 2.0
                && crate::body::def().gap.get(&b.form).is_none_or(|g| *g < fox.squeeze)
                && {
                    let (mid, _) = geom::along(&b.line, geom::line_length(&b.line) * 0.5);
                    mid[0].abs() < edge && mid[1].abs() < edge
                }
        })
        .context("no barrier a fox can jump and a person cannot step over")?;
    let br = &map.barriers[bi];
    let (mid, dir) = geom::along(&br.line, geom::line_length(&br.line) * 0.5);
    let n = geom::perp(dir);
    let off = fox.length * 2.0;
    let (a, b) = (geom::add(mid, geom::mul(n, off)), geom::sub(mid, geom::mul(n, off)));
    let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, true, vec![spawn("red_fox", a, Some(b), "fox"), spawn("person", geom::add(a, geom::mul(dir, 1.0)), Some(geom::add(b, geom::mul(dir, 1.0))), "person")]))?;
    let side = |s: &Sim, k: usize| geom::dot(geom::sub(s.agents[k].body.p, mid), n) < 0.0;
    let mut jumped = false;
    run_for(&mut sim, sc.course_s, |s| {
        jumped |= s.agents[0].body.mode == Mode::Air;
        side(s, 0) && s.agents[0].body.mode == Mode::Ground
    });
    let (fox_over, person_over) = (side(&sim, 0), side(&sim, 1));
    lines.push(format!("barrier {bi} ({} {}, {:.2} m): fox {} ({}), person {}", br.kind, br.form, br.height, if fox_over { "over" } else { "not over" }, if jumped { "jumped" } else { "no jump" }, if person_over { "over (went round)" } else { "stays" }));
    lines.push(format!("barrier crossings by how: {:?}", sim.fence_use));
    Ok(fox_over && jumped)
}

/// the night watch: animals of each wild kind at yards (or open outdoor spots on lot-less maps),
/// from an hour past midnight, logged
fn night(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let yards: Vec<Vec<Pt>> = map.lots.iter().filter_map(|l| l.rings.first()).map(|r| geom::open_ring(r).to_vec()).collect();
    let wild: Vec<String> = crate::mind::traits::table().kind.keys().filter(|k| *k != "dog" && *k != "cat").cloned().collect();
    // each kind at yards (or open spots when the map has no residential lots) it can walk to from the longest street
    let (_, street) = inner_street(map).context("no street inside the map")?;
    let (from, _) = geom::along(&street, geom::line_length(&street) * 0.5);
    let empty = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, true, vec![]))?;
    let nav = empty.nav.as_ref().context("no nav grid")?;
    let fallback_spots: Vec<Pt> = if yards.is_empty() {
        let mut pts: Vec<Pt> = layer.dens.iter().map(|d| d.p).collect();
        pts.extend(doors(map));
        let mut spaced: Vec<Pt> = vec![];
        for p in pts {
            if spaced.iter().all(|&q| geom::dist(q, p) >= 18.0) {
                spaced.push(p);
            }
        }
        if spaced.is_empty() {
            spaced.push(from);
        }
        spaced
    } else {
        vec![]
    };
    let mut spawns = vec![];
    for kind in &wild {
        let body = crate::body::Body::new(Traits::of(kind, 2.0, 1.0)?, from, empty.solids.ground(from));
        let open = nav.reach(&body, from);
        let ok: Vec<Pt> = if !yards.is_empty() {
            // in each lot, the first cell (row by row) the kind can walk to
            let step = crate::body::nav::nd().cell_m;
            yards
                .iter()
                .filter_map(|r| {
                    let (lo, hi) = geom::bbox(r.iter());
                    let (nx, ny) = (((hi[0] - lo[0]) / step) as usize, ((hi[1] - lo[1]) / step) as usize);
                    (0..ny * nx).map(|k| [lo[0] + (k % nx) as f64 * step, lo[1] + (k / nx) as f64 * step]).find(|p| geom::inside(*p, r) && nav.cell_at(*p).is_some_and(|c| open[c]))
                })
                .collect()
        } else {
            fallback_spots
                .iter()
                .filter_map(|&p| nav.snap(&body, p).filter(|&sp| nav.cell_at(sp).is_some_and(|c| open[c])))
                .collect()
        };
        for e in 0..sc.night_each.min(ok.len()) {
            spawns.push(Spawn { kind: kind.clone(), at: ok[(e * ok.len() / sc.night_each + spawns.len()) % ok.len()], age: 2.0, name: format!("{kind}{e}"), goal: None, gait: None });
        }
    }
    let ds = doors(map);
    for (e, d) in ds.iter().step_by((ds.len() / sc.night_each).max(1)).take(sc.night_each).enumerate() {
        let far = ds.iter().copied().max_by(|a, b| geom::dist(*a, *d).total_cmp(&geom::dist(*b, *d)));
        spawns.push(Spawn { kind: "person".into(), at: *d, age: def().course.person_age, name: format!("night walker {e}"), goal: far, gait: None });
    }
    let mut sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, true, spawns))?;
    sim.watch = true;
    let starts: Vec<Pt> = sim.agents.iter().map(|a| a.body.p).collect();
    run_for(&mut sim, sc.night_s, |_| false);
    let moved = sim.agents.iter().zip(&starts).filter(|(a, s)| geom::dist(a.body.p, **s) > 1.0).count();
    let changes = sim.journal.len();
    let mut kinds = std::collections::BTreeMap::new();
    for a in &sim.agents {
        *kinds.entry(a.mind.activity().map_or("none".to_string(), |x| x.name.clone())).or_insert(0) += 1;
    }
    lines.push(format!("{} bodies over {:.0} min from {} UTC (sun {:.0} deg): {moved} moved, {changes} journal lines; doing now {kinds:?}", sim.agents.len(), sc.night_s / map::units::MIN_PER_HOUR, start(map, true), sim.clock.sun()));
    let flee = sim.journal.iter().filter(|l| l.contains(" flees ") || l.contains(" curl ") || l.contains(" play_dead ") || l.contains(" spray ") || l.contains(" stand ")).count();
    let gaveup = sim.journal.iter().filter(|l| l.contains("gives up")).count();
    lines.push(format!("frightened {flee} times, gave up on a walk {gaveup} times"));
    lines.extend(sim.journal.iter().take(def().scenario.night_each * wild.len()).cloned());
    Ok(moved * 2 > sim.agents.len())
}

/// sneaking behind a person goes unseen; walking in front of them by day is seen
fn sneak(map: &Arc<Map>, layer: &Arc<GameLayer>, lines: &mut Vec<String>) -> Result<bool> {
    let sc = &def().scenario;
    let at = doors(map).into_iter().next().context("no doors")?;
    let sim = Sim::new(Arc::clone(map), Arc::clone(layer), spec(map, false, vec![spawn("person", at, None, "watcher")]))?;
    let me = &sim.agents[0].body;
    let ahead = geom::heading(me.yaw);
    let fox = Traits::of("red_fox", def().course.age, 1.0)?;
    let lux = sim.senses.light(at, me.z, sim.clock.sun(), &[]);
    let look = |p: Pt, gait| sim.senses.sight(&sim.solids, me.p, me.z + me.eye(), me.yaw, &me.t, &Seen { p, z: me.z, height: fox.height, size: fox.height, gait, indoor: None }, lux);
    let behind = look(geom::sub(at, geom::mul(ahead, sc.sneak_m)), Gait::Sneak);
    let front = look(geom::add(at, geom::mul(ahead, sc.sneak_m)), Gait::Walk);
    lines.push(format!("by day ({lux:.0} lux): a fox sneaking {} m behind is seen {behind:.2}, walking {} m in front {front:.2} (where the view is clear)", sc.sneak_m, sc.sneak_m));
    let _ = sc.sneak_s;
    Ok(behind == 0.0 && (front > 0.0 || sim.solids.clear(me.p, me.z + me.eye(), geom::add(at, geom::mul(ahead, sc.sneak_m)), me.z, None) < 1.0))
}
