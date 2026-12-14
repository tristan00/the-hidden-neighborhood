//! Choosing what to do: the first row of the activity table whose conditions hold for this body,
//! where it takes the body (home, bed, den, food, water, a walk, the yard, the kerb, the kingdom's
//! meeting place), going there with the walker, and what happens on arrival (eating, drinking,
//! going indoors, going out of the neighbourhood).

use super::{def, names, Activity, Reaction, Target};
use crate::act;
use crate::body::nav::{Nav, Walker};
use crate::body::{Gait, Intent};
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::replay::rng::Rng;
use crate::world::Sim;

/// whether the local hour is inside [from, to), wrapping past midnight
pub fn in_hours(h: f64, w: [f64; 2]) -> bool {
    if w[0] <= w[1] {
        h >= w[0] && h < w[1]
    } else {
        h >= w[0] || h < w[1]
    }
}

/// seconds from now until the local hour reaches `h`
fn secs_until_hour(sim: &Sim, h: f64) -> f64 {
    (h - sim.clock.hour()).rem_euclid(Clock::day_secs() / Clock::hour_secs()) * Clock::hour_secs()
}

/// the day's draw for a routine with a share: the same all day for this body and row
fn todays(sim: &Sim, i: usize, row: usize) -> f64 {
    Rng::new(sim.agents[i].seed).fork(sim.clock.day() as u64).fork(row as u64).f()
}

fn holds(sim: &Sim, i: usize, k: usize, a: &Activity) -> bool {
    let ag = &sim.agents[i];
    let t = &ag.body.t;
    if !names(&a.who, &t.kind, &ag.role) {
        return false;
    }
    let now = sim.now();
    let ok = match a.when.as_str() {
        "threat" => ag.mind.threat.is_some() || now < ag.mind.hide_until,
        "inactive" => !t.active_at(sim.clock.sun()),
        "hours" => a.hours.is_some_and(|w| in_hours(sim.clock.hour(), w)),
        "need" => ag.vitals.need(&a.need) >= a.at,
        _ => true,
    };
    ok && a.days.as_ref().is_none_or(|d| d.contains(&sim.clock.weekday()))
        && a.share.is_none_or(|s| todays(sim, i, k) < s)
        && !(a.dry && sim.spec.weather.is_some_and(|w| w.rain))
}

/// the place an activity takes body i to, or None when there is none for it
fn target(sim: &mut Sim, i: usize, a: &Activity) -> Option<Target> {
    let ag = &sim.agents[i];
    let home = ag.home.map(|h| &sim.layer.homes[h]);
    let base = ag.base;
    let r = &def().roam;
    let mut rng = Rng::new(ag.seed).fork(sim.clock.tick);
    match a.target.as_str() {
        "home" | "bed" => home.map(|h| Target::Inside(h.building)),
        "den" => Some(Target::Point(ag.den.map_or(base, |d| sim.layer.dens[d].p))),
        "kerb" => home.map(|h| Target::Point(h.kerb)),
        "here" => Some(Target::Point(ag.body.p)),
        "yard" => {
            let h = home?;
            let ring = h.share.first().map(|x| geom::open_ring(x));
            (0..r.yard_m as usize + 1).find_map(|_| {
                let p = geom::add(h.door, [rng.range(-r.yard_m, r.yard_m), rng.range(-r.yard_m, r.yard_m)]);
                ring.as_ref().is_none_or(|ring| geom::inside(p, ring)).then_some(Target::Point(p))
            })
        }
        "roam" => {
            let nav = sim.nav.as_ref()?;
            (0..r.radius_m as usize).find_map(|_| {
                let p = geom::add(base, geom::mul(geom::heading(rng.range(-std::f64::consts::PI, std::f64::consts::PI)), rng.f() * r.radius_m));
                nav.cell_at(p).and_then(|c| nav.cost(&ag.body, c)).map(|_| Target::Point(p))
            })
        }
        "meet" => {
            let k = sim.layer.kingdoms.get(ag.kingdom?)?;
            let ring = geom::open_ring(k.rings.first()?);
            let n = ring.len().max(1) as f64;
            Some(Target::Point(ring.iter().fold([0.0, 0.0], |s, p| geom::add(s, geom::mul(*p, 1.0 / n)))))
        }
        "food" => act::find_food(sim, i).map(Target::Thing),
        "water" => act::find_water(sim, i),
        _ => None,
    }
}

fn point_of(sim: &Sim, t: &Target) -> Option<Pt> {
    match t {
        Target::None => None,
        Target::Point(p) => Some(*p),
        Target::Thing(k) => Some(sim.things[*k].p),
        Target::Inside(b) => door_of(sim, *b).map(|d| d.0),
    }
}

/// a building's door the run's homes use (else its first mapped door): point and outward direction
fn door_of(sim: &Sim, b: usize) -> Option<(Pt, Pt)> {
    let home = sim.layer.homes.iter().find(|h| h.building == b);
    let doors = &sim.map.buildings.get(b)?.doors;
    match home {
        Some(h) => {
            let dir = doors.iter().min_by(|x, y| geom::dist(x.p, h.door).total_cmp(&geom::dist(y.p, h.door))).map_or([0.0, 0.0], |d| d.dir);
            Some((h.door, dir))
        }
        None => doors.first().map(|d| (d.p, d.dir)),
    }
}

/// put body i inside building b: on a bed when the building's interior has one, else just inside
/// its door
pub fn go_inside(sim: &mut Sim, i: usize, b: usize) {
    let bed = sim.map.interiors.iter().find(|x| x.building == b).and_then(|x| x.levels.iter().flat_map(|l| l.furniture.iter()).find(|f| f.kind == "bed").map(|f| f.p));
    let Some((door, dir)) = door_of(sim, b) else { return };
    let step = sim.agents[i].body.t.radius * 2.0 + crate::body::def().nav.cell_m;
    let p = bed.unwrap_or(geom::sub(door, geom::mul(dir, step)));
    let base = sim.solids.list.iter().find(|s| s.owner == crate::body::solids::Owner::Building(b)).map_or(sim.solids.ground(p), |s| s.base);
    let body = &mut sim.agents[i].body;
    body.p = p;
    body.z = base;
    body.indoor = Some(b);
    body.on = None;
}

/// take body i out of the building it is in, onto its door step
fn go_outside(sim: &mut Sim, i: usize) {
    let Some(b) = sim.agents[i].body.indoor else { return };
    let Some((door, dir)) = door_of(sim, b) else { return };
    let step = sim.agents[i].body.t.radius * 2.0 + crate::body::def().nav.cell_m;
    let p = geom::add(door, geom::mul(dir, step));
    let z = sim.solids.ground(p);
    let body = &mut sim.agents[i].body;
    body.p = p;
    body.z = z;
    body.indoor = None;
}

/// the points light shows at a building's windows at night: its window openings, else its door
pub fn windows(sim: &Sim, b: usize) -> Vec<(Pt, f64)> {
    let Some(bl) = sim.map.buildings.get(b) else { return vec![] };
    let ground = sim.solids.ground(bl.doors.first().map_or([0.0, 0.0], |d| d.p));
    let ring = bl.rings.first().map(|r| geom::open_ring(r)).unwrap_or_default();
    let v: Vec<(Pt, f64)> = bl
        .openings
        .iter()
        .filter(|o| o.kind == "window" && o.edge < ring.len())
        .map(|o| {
            let (a, c) = (ring[o.edge], ring[(o.edge + 1) % ring.len()]);
            (geom::add(a, geom::mul(geom::norm(geom::sub(c, a)), o.along)), ground + bl.base + o.sill + o.height * 0.5)
        })
        .collect();
    if v.is_empty() {
        bl.doors.iter().map(|d| (d.p, ground + d.height * 0.5)).collect()
    } else {
        v
    }
}

/// pick what body i does now
pub fn think(sim: &mut Sim, i: usize) {
    let now = sim.now();
    let table = &def().activity;
    let pick = (0..table.len()).find(|k| holds(sim, i, *k, &table[*k]));
    let m = &sim.agents[i].mind;
    let done = m.until.is_some_and(|u| now >= u) || (m.walker.is_none() && m.until.is_none());
    let (cur_act, cur_target) = (m.act, m.target.clone());
    let keep = match (pick, cur_act) {
        (Some(p), Some(c)) => p == c && !done || (p > c && !done),
        (None, _) => false,
        _ => false,
    };
    if keep {
        return;
    }
    let Some(p) = pick else {
        sim.agents[i].mind.act = None;
        return;
    };
    let a = &table[p];
    let Some(t) = target(sim, i, a) else {
        // nothing to go to: try the rows after it
        let next = (p + 1..table.len()).find(|k| holds(sim, i, *k, &table[*k]) && table[*k].target != a.target);
        if let Some(n) = next {
            if let Some(t) = target(sim, i, &table[n]) {
                start(sim, i, n, t);
            }
        }
        return;
    };
    if cur_act == Some(p) && cur_target.as_ref() == Some(&t) && !done {
        return;
    }
    start(sim, i, p, t);
}

fn start(sim: &mut Sim, i: usize, k: usize, t: Target) {
    let a = &def().activity[k];
    let inside_now = matches!(t, Target::Inside(b) if sim.agents[i].body.indoor == Some(b));
    if !inside_now && sim.agents[i].body.indoor.is_some() {
        go_outside(sim, i);
    }
    let gait = Gait::parse(&a.gait).unwrap_or(Gait::Walk);
    let goal = point_of(sim, &t);
    let name = sim.agents[i].name.clone();
    let from = sim.agents[i].body.p;
    let m = &mut sim.agents[i].mind;
    m.act = Some(k);
    m.until = None;
    m.walker = if inside_now { None } else { goal.map(|g| Walker::new(g, gait)) };
    m.target = Some(t);
    let d = goal.map_or(0.0, |g| geom::dist(from, g));
    sim.note(format!("{name}: {} ({d:.0} m)", a.name));
    if inside_now {
        arrive(sim, i);
    }
}

/// what happens when body i reaches the target of its activity
fn arrive(sim: &mut Sim, i: usize) {
    let now = sim.now();
    let Some(a) = sim.agents[i].mind.activity() else { return };
    let t = sim.agents[i].mind.target.clone();
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let mut stay = rng.range(a.secs[0], a.secs[1]);
    match (a.target.as_str(), t) {
        ("food", Some(Target::Thing(k))) => {
            if !act::eat(sim, i, k) {
                stay = 0.0;
            }
        }
        ("water", _) => {
            sim.agents[i].vitals.drink();
            let s = format!("{} drinks", sim.agents[i].name);
            sim.note(s);
        }
        (_, Some(Target::Inside(b))) => go_inside(sim, i, b),
        _ => {}
    }
    if a.away {
        let end = a.hours.map_or(stay, |w| secs_until_hour(sim, w[1]));
        sim.agents[i].present = false;
        stay = end;
    }
    let m = &mut sim.agents[i].mind;
    m.walker = None;
    m.until = Some(now + stay);
}

/// a body out of the neighbourhood comes back to its kerb when its time away is up
pub fn away(sim: &mut Sim, i: usize) {
    if sim.agents[i].mind.until.is_some_and(|u| sim.now() >= u) {
        let a = &mut sim.agents[i];
        a.present = true;
        a.mind.act = None;
        a.mind.until = None;
        a.mind.next_think = 0.0;
    }
}

/// the intent of body i this tick: its kind's defence, a reaction, the walk to its target, or rest
pub fn intent(sim: &mut Sim, i: usize, nav: &mut Nav, dt: f64) -> Intent {
    let now = sim.now();
    if now < sim.agents[i].mind.defence_until {
        return Intent::default();
    }
    if let Some(r) = sim.agents[i].mind.react.clone() {
        if let Some(it) = react(sim, i, &r, nav, dt) {
            return it;
        }
        sim.agents[i].mind.react = None;
    }
    let Some(mut w) = sim.agents[i].mind.walker.take() else { return Intent::default() };
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    match w.intent(&sim.agents[i].body, nav, dt, &mut rng) {
        Some(it) => {
            sim.agents[i].mind.walker = Some(w);
            it
        }
        None if w.failed => {
            let s = format!("{} gives up on {}", sim.agents[i].name, sim.activity_named(i));
            sim.note(s);
            let rest = def().roam.rest_s;
            let m = &mut sim.agents[i].mind;
            m.until = Some(now + rng.range(rest[0], rest[1]));
            Intent::default()
        }
        None => {
            arrive(sim, i);
            Intent::default()
        }
    }
}

/// carry out a reaction: watch, or go at the other body (shoo, chase, stalk, greet)
fn react(sim: &mut Sim, i: usize, r: &Reaction, nav: &mut Nav, dt: f64) -> Option<Intent> {
    let j = r.at as usize;
    if sim.now() > r.until || !sim.agents.get(j)?.present {
        return None;
    }
    let (me, them) = (sim.agents[i].body.p, sim.agents[j].body.p);
    let to = geom::sub(them, me);
    if r.does == "look" {
        sim.agents[i].body.yaw = geom::yaw_of(to);
        return Some(Intent::default());
    }
    if geom::len(to) <= def().threat.reach_m {
        return None;
    }
    let gait = match r.does.as_str() {
        "chase" => Gait::Run,
        "stalk" => Gait::Sneak,
        _ => Gait::Walk,
    };
    if r.does == "shoo" && sim.clock.tick % (crate::senses::def().sight.think_s / sim.clock.dt).max(1.0) as u64 == 0 {
        let s = &crate::senses::def().sound;
        let n = crate::world::Noise { p: me, indoor: sim.agents[i].body.indoor, db: s.vocal["shout"], t: sim.now(), by: sim.agents[i].id };
        sim.noises.push(n);
    }
    let mut w = sim.agents[i].mind.chase.take().unwrap_or_else(|| Walker::new(them, gait));
    w.goal = them;
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let it = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
    sim.agents[i].mind.chase = Some(w);
    it
}
