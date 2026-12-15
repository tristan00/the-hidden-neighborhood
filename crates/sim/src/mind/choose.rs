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
use crate::kingdom;
use crate::replay::rng::Rng;
use crate::world::{Noise, NoiseKind, Sim};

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
    if ag.mind.gave_up.get(&k).is_some_and(|until| now < *until) {
        return false;
    }
    let ok = match a.when.as_str() {
        "threat" => ag.mind.threat.is_some() || now < ag.mind.hide_until,
        "inactive" => !t.active_at(sim.clock.sun()),
        "hours" => a.hours.is_some_and(|w| in_hours(sim.clock.hour(), w)),
        "need" => ag.vitals.need(&a.need) >= a.at,
        "cargo" => ag.cargo > 0 && ag.kingdom.is_some(),
        "rally" => ag.mind.rally.is_some_and(|(_, u)| now < u),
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
        "den" => {
            // nearest of this animal's dens (core + secondary), else its base
            let nearest = ag
                .dens
                .iter()
                .filter_map(|&d| sim.layer.dens.get(d))
                .min_by(|a, b| geom::dist(ag.body.p, a.p).total_cmp(&geom::dist(ag.body.p, b.p)))
                .map(|d| d.p)
                .or_else(|| ag.den.and_then(|d| sim.layer.dens.get(d)).map(|d| d.p))
                .unwrap_or(base);
            Some(Target::Point(nearest))
        }
        "kerb" => home.map(|h| Target::Point(h.kerb)),
        "here" => Some(Target::Point(ag.body.p)),
        "yard" => {
            let h = home?;
            let ring = h.share.first().map(|x| geom::open_ring_slice(x));
            (0..r.yard_m as usize + 1).find_map(|_| {
                let p = geom::add(h.door, [rng.range(-r.yard_m, r.yard_m), rng.range(-r.yard_m, r.yard_m)]);
                ring.is_none_or(|ring| geom::inside(p, ring)).then_some(Target::Point(p))
            })
        }
        "roam" => {
            // a cell it can walk to, around its den or where it is when it has none
            let centre = ag.den.map_or(ag.body.p, |d| sim.layer.dens[d].p);
            let nav = sim.nav.as_ref()?;
            let cells = nav.reach_within(&ag.body, centre, r.radius_m);
            (!cells.is_empty()).then(|| Target::Point(nav.centre(cells[rng.below(cells.len())])))
        }
        "meet" => kingdom::seat_of(&sim.layer, ag.kingdom?).map(Target::Point),
        "stash" => {
            let full = ag.kingdom.and_then(|k| sim.kingdoms.get(k)).is_some_and(|s| s.stash >= kingdom::def().max_stash);
            if full && kingdom::can_bury(sim, i) {
                Some(Target::Point(ag.body.p))
            } else {
                ag.kingdom
                    .and_then(|k| kingdom::seat_of(&sim.layer, k))
                    .or_else(|| ag.den.and_then(|d| sim.layer.dens.get(d)).map(|d| d.p))
                    .map(Target::Point)
            }
        }
        "rival_stash" => (ag.cargo == 0).then(|| kingdom::find_rival_stash(sim, i)).flatten().map(Target::Point),
        "rally" => ag.mind.rally.filter(|(_, u)| sim.now() < *u).map(|(p, _)| Target::Point(p)),
        "border" => {
            // defend contested seat or overmark a smelled rival mark; else patrol an unmarked border vertex
            if let Some(p) = kingdom::rival_mark_near(sim, i) {
                return Some(Target::Point(p));
            }
            let ki = ag.kingdom?;
            let k = sim.layer.kingdoms.get(ki)?;
            let ring = geom::open_ring_slice(k.rings.first()?);
            if ring.is_empty() {
                return None;
            }
            let now = sim.now();
            let rad2 = kingdom::def().claim_radius_m * kingdom::def().claim_radius_m;
            let fresh: Vec<Pt> = ring
                .iter()
                .copied()
                .filter(|p| {
                    !sim.marks.iter().any(|m| {
                        if m.kingdom != ki {
                            return false;
                        }
                        let dx = m.p[0] - p[0];
                        let dy = m.p[1] - p[1];
                        dx * dx + dy * dy <= rad2 && m.strength(now) > 0.0
                    })
                })
                .collect();
            let pool = if fresh.is_empty() { ring } else { &fresh };
            Some(Target::Point(pool[rng.below(pool.len())]))
        }
        "food" => act::find_food(sim, i),
        "water" => act::find_water(sim, i),
        _ => None,
    }
}

fn point_of(sim: &Sim, i: usize, t: &Target) -> Option<Pt> {
    match t {
        Target::None => None,
        Target::Point(p) => Some(*p),
        Target::Thing(k) => sim.things.get(*k).map(|x| x.p),
        Target::Drop(d) => sim.drops.get(*d).map(|x| x.p),
        Target::Stash => sim.agents[i].kingdom.and_then(|k| kingdom::seat_of(&sim.layer, k)),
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

/// where body i stands inside building b (GAM263): a sleeper on the nearest bed no one else lies
/// on, others at the free spot of a room nearest the door; either reached from the door over the
/// ground storey's floor (crates/sim/src/body/indoor.rs). None when the building has no interior or
/// nothing is reachable.
fn spot_inside(sim: &mut Sim, i: usize, b: usize, door: Pt) -> Option<Pt> {
    let radius = sim.agents[i].body.t.radius;
    let height = sim.agents[i].body.t.height;
    let key = (b, (radius * 1000.0).round() as u32, (height * 1000.0).round() as u32);
    if !sim.floor_cache.contains_key(&key) {
        let built = sim.interior_level(b).and_then(|level| crate::body::indoor::Floor::new(level, radius, height));
        sim.floor_cache.insert(key, built);
    }
    let level = sim.interior_level(b)?;
    let floor = sim.floor_cache.get(&key)?.as_ref()?;
    let reach = crate::body::def().nav.snap_m;
    let from = floor.snap(door, reach)?;
    let taken = |p: Pt| sim.agents.iter().enumerate().any(|(j, a)| j != i && a.body.indoor == Some(b) && geom::dist(a.body.p, p) <= a.body.t.radius + radius);
    let sleeping = sim.agents[i].mind.activity().is_some_and(|a| a.target == "bed");
    let mut spots: Vec<Pt> = if sleeping { level.furniture.iter().filter(|f| f.kind == "bed").map(|f| f.p).collect() } else { vec![] };
    spots.sort_by(|x, y| geom::dist(*x, door).total_cmp(&geom::dist(*y, door)));
    for p in spots.into_iter().filter(|p| !taken(*p)) {
        // a bed is lain on from beside it: the free floor next to it must be reachable
        if floor.snap(p, reach + crate::body::def().indoor.furniture_radius).is_some_and(|q| floor.path(from, q).is_some()) {
            return Some(p);
        }
    }
    let mut rooms: Vec<Pt> = level.rooms.iter().filter_map(|r| r.rings.first()).map(|r| {
        let ring = geom::open_ring_slice(r);
        let n = ring.len().max(1) as f64;
        ring.iter().fold([0.0, 0.0], |s, q| geom::add(s, geom::mul(*q, 1.0 / n)))
    }).collect();
    rooms.sort_by(|x, y| geom::dist(*x, door).total_cmp(&geom::dist(*y, door)));
    rooms.into_iter().filter_map(|c| floor.snap(c, f64::INFINITY)).find(|q| !taken(*q) && floor.path(from, *q).is_some())
}

/// put body i inside building b: at its spot inside (a free bed for a sleeper, a room otherwise),
/// else just inside its door
pub fn go_inside(sim: &mut Sim, i: usize, b: usize) {
    let Some((door, dir)) = door_of(sim, b) else { return };
    let step = sim.agents[i].body.t.radius * 2.0 + crate::body::def().nav.cell_m;
    let p = spot_inside(sim, i, b, door).unwrap_or(geom::sub(door, geom::mul(dir, step)));
    let base = sim.solids.building(b).map_or_else(|| sim.solids.ground(p), |idx| sim.solids.list[idx].base);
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

/// pick what body i does now: the first row of the table that holds and has somewhere to go, unless
/// the body reaches its current activity first and is still at it
pub fn think(sim: &mut Sim, i: usize) {
    let now = sim.now();
    let table = &def().activity;
    let m = &sim.agents[i].mind;
    let going = m.act.filter(|_| !(m.until.is_some_and(|u| now >= u) || (m.walker.is_none() && m.until.is_none())));
    for k in 0..table.len() {
        if !holds(sim, i, k, &table[k]) {
            continue;
        }
        if going == Some(k) {
            return;
        }
        if let Some(t) = target(sim, i, &table[k]) {
            start(sim, i, k, t);
            return;
        }
    }
    sim.agents[i].mind.act = None;
}

fn start(sim: &mut Sim, i: usize, k: usize, t: Target) {
    let a = &def().activity[k];
    let inside_now = matches!(t, Target::Inside(b) if sim.agents[i].body.indoor == Some(b));
    if !inside_now && sim.agents[i].body.indoor.is_some() {
        go_outside(sim, i);
    }
    let gait = Gait::parse(&a.gait).unwrap_or(Gait::Walk);
    let goal = point_of(sim, i, &t);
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
            } else if sim.agents[i].kingdom.is_some() && sim.agents[i].vitals.hunger < a.at {
                // satisfied kingdom member carries a spare portion home to stash at the seat
                let _ = act::carry_from_thing(sim, i, k);
            }
        }
        (_, Some(Target::Drop(d))) => {
            if !act::eat_drop(sim, i, d) {
                stay = 0.0;
            }
        }
        ("food", Some(Target::Stash)) => {
            if !kingdom::eat_from_stash(sim, i) {
                stay = 0.0;
            }
        }
        ("stash", _) => {
            kingdom::stash_food(sim, i);
        }
        ("rival_stash", _) => {
            if let Some(rival) = kingdom::rival_stash_near(sim, i) {
                kingdom::raid_stash(sim, i, rival, true);
            } else {
                stay = 0.0;
            }
        }
        ("border", _) => {
            kingdom::deposit_mark(sim, i);
        }
        ("rally", _) => {
            sim.agents[i].mind.rally = None;
            if let Some(k) = sim.agents[i].kingdom {
                let rival_here = sim.marks.iter().any(|m| m.kingdom != k && geom::dist(m.p, sim.agents[i].body.p) <= kingdom::def().contest_m);
                if rival_here {
                    kingdom::deposit_mark(sim, i);
                }
            }
        }
        ("water", _) => {
            sim.agents[i].vitals.drink();
            let s = format!("{} drinks", sim.agents[i].name);
            sim.note(s);
        }
        ("den", _) if a.name == "flee" => {
            // lay low inside/beside the den until fear passes instead of restarting flee every tick
            stay = (sim.agents[i].mind.hide_until - now).max(stay);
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
        if r.does == "greet" {
            sim.agents[i].mind.greet_until = now + kingdom::def().greet_cooldown_s;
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
            let retry = def().roam.retry_s;
            let m = &mut sim.agents[i].mind;
            m.until = Some(now + rng.range(rest[0], rest[1]));
            if let Some(a) = m.act {
                m.gave_up.insert(a, now + retry);
            }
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
        if matches!(r.does.as_str(), "chase" | "stalk") && sim.now() < sim.agents[i].next_contact {
            sim.agents[i].body.yaw = geom::yaw_of(to);
            return Some(Intent::default());
        }
        resolve_contact(sim, i, j, &r.does);
        return None;
    }
    let gait = match r.does.as_str() {
        "chase" => Gait::Run,
        "stalk" => Gait::Sneak,
        _ => Gait::Walk,
    };
    if r.does == "shoo" && sim.clock.tick % (crate::senses::def().sight.think_s / sim.clock.dt).max(1.0) as u64 == 0 {
        let s = &crate::senses::def().sound;
        let n = Noise { p: me, indoor: sim.agents[i].body.indoor, db: s.vocal["shout"], t: sim.now(), by: sim.agents[i].id, kind: NoiseKind::Action, kingdom: sim.agents[i].kingdom, threat: None, cue: "chatter" };
        sim.noises.push(n);
    }
    let mut w = sim.agents[i].mind.chase.take().unwrap_or_else(|| Walker::new(them, gait));
    w.goal = them;
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let it = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
    if w.failed {
        sim.agents[i].mind.aware.remove(&r.at);
        sim.agents[i].mind.chase = None;
        return None;
    }
    sim.agents[i].mind.chase = Some(w);
    it
}

/// what happens when a reacting body catches up within reach_m of its target
fn resolve_contact(sim: &mut Sim, i: usize, j: usize, does: &str) {
    let now = sim.now();
    let kd = kingdom::def();
    let th = &def().threat;
    match does {
        "chase" | "stalk" => {
            if now < sim.agents[i].next_contact {
                return;
            }
            sim.agents[i].next_contact = now + kd.contact_cooldown_s;
            let (dmg_mult, nerve_mult) = kingdom::resolve_defence_on_hit(sim, i, j);
            if dmg_mult <= 0.0 {
                return;
            }
            let ratio = sim.agents[i].body.t.mass / sim.agents[j].body.t.mass.max(f64::EPSILON);
            let (me_id, them_id) = (sim.agents[i].id, sim.agents[j].id);
            let (me_name, them_name) = (sim.agents[i].name.clone(), sim.agents[j].name.clone());
            let already_fleeing = sim.agents[j].mind.threat.is_some();
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.contact_nerve * ratio * nerve_mult).max(0.0);
            sim.agents[j].vitals.hurt(kd.contact_hurt * ratio.min(1.0) * dmg_mult);
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + th.hide_s;
            sim.agents[i].mind.aware.remove(&them_id);
            let dropped = kingdom::drop_food(sim, j, "knocked loose");
            if !already_fleeing {
                kingdom::record_skirmish(sim, i, j);
            }
            if dropped {
                sim.note(format!("{me_name} strikes {them_name} and knocks food loose"));
            } else {
                sim.note(format!("{me_name} strikes {them_name}"));
            }
        }
        "shoo" => {
            let me_id = sim.agents[i].id;
            let s = &crate::senses::def().sound;
            let n = Noise { p: sim.agents[i].body.p, indoor: sim.agents[i].body.indoor, db: s.vocal["shout"], t: now, by: me_id, kind: NoiseKind::Action, kingdom: sim.agents[i].kingdom, threat: None, cue: "chatter" };
            sim.noises.push(n);
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + th.hide_s;
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.contact_nerve).max(0.0);
        }
        "greet" => {
            if sim.agents[i].kingdom.is_some() && sim.agents[i].kingdom == sim.agents[j].kingdom {
                kingdom::greet_kin(sim, i, j);
                let (me_name, them_name) = (sim.agents[i].name.clone(), sim.agents[j].name.clone());
                sim.note(format!("{me_name} greets {them_name}"));
            }
        }
        _ => {}
    }
}
