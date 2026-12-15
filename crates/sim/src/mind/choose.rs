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
    let matches_who = if k < 64 { (ag.activity_mask & (1u64 << k)) != 0 } else { names(&a.who, &t.kind, &ag.role) };
    if !matches_who {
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
        "active_hours" => a.hours.is_some_and(|w| {
            let h = if t.is_diurnal() { (sim.clock.hour() - 12.0).rem_euclid(24.0) } else { sim.clock.hour() };
            in_hours(h, w)
        }),
        "need" => ag.vitals.need(&a.need) >= a.at && (a.name != "eat" || now >= ag.next_eat),
        "cargo" => ag.cargo > 0 && ag.kingdom.is_some(),
        "rally" => ag.mind.rally.is_some_and(|(_, u)| now < u),
        _ => true,
    };
    if !ok || !a.days.as_ref().is_none_or(|d| d.contains(&sim.clock.weekday())) || (a.dry && sim.spec.weather.is_some_and(|w| w.rain)) {
        return false;
    }
    let role = ag.society_role;
    match a.name.as_str() {
        "border_walk" => {
            let contested = ag.kingdom.is_some_and(|ki| kingdom::seat_contested(sim, ki).is_some());
            if now < ag.next_mark && !contested && kingdom::rival_mark_near(sim, i).is_none() {
                false
            } else if role == kingdom::SocietyRole::Warden || (role == kingdom::SocietyRole::Ruler && contested) {
                true
            } else {
                a.share.is_none_or(|s| todays(sim, i, k) < s)
            }
        }
        "latrine" if role == kingdom::SocietyRole::Warden => true,
        "gather" => {
            if now < ag.next_gather {
                false
            } else if matches!(role, kingdom::SocietyRole::Ruler | kingdom::SocietyRole::Warden) {
                true
            } else {
                a.share.is_none_or(|s| todays(sim, i, k) < s)
            }
        }
        "raid" => {
            let lean_larder = ag.kingdom.and_then(|ki| sim.kingdoms.get(ki)).is_some_and(|s| s.stash <= 2);
            if role == kingdom::SocietyRole::Forager && ag.vitals.hunger < 0.35 && !lean_larder {
                false
            } else {
                a.share.is_none_or(|s| todays(sim, i, k) < s)
            }
        }
        _ => a.share.is_none_or(|s| todays(sim, i, k) < s),
    }
}

/// in-bounds sidewalk / storefront / building-door spots for commercial & industrial pedestrians
pub fn walkway_spots(map: &map::schema::Map, layer: &map::game::GameLayer, half_size: f64, margin: f64) -> Vec<Pt> {
    let lim = half_size - margin;
    let mut pts: Vec<Pt> = layer
        .roads
        .walkways
        .iter()
        .filter_map(|w| {
            let mid = w.line.get(w.line.len() / 2).copied()?;
            (mid[0].abs() < lim && mid[1].abs() < lim).then_some(mid)
        })
        .collect();
    if pts.len() < 12 {
        pts.extend(layer.stores.iter().map(|s| s.door).filter(|p| p[0].abs() < lim && p[1].abs() < lim));
    }
    if pts.len() < 12 {
        pts.extend(
            map.buildings
                .iter()
                .filter_map(|b| b.doors.first())
                .map(|d| geom::add(d.p, geom::mul(d.dir, 1.5)))
                .filter(|p| p[0].abs() < lim && p[1].abs() < lim),
        );
    }
    pts
}

/// snap `p` onto a reachable walkable point for `body`, or None when unreachable
fn reachable_point(sim: &mut Sim, body: &crate::body::Body, p: Pt) -> Option<(Target, Option<Vec<Pt>>)> {
    if let Some(nav) = sim.nav.as_mut() {
        if !nav.can_reach(body, body.p, p) {
            return None;
        }
        return Some((Target::Point(nav.snap(body, p).unwrap_or(p)), None));
    }
    Some((Target::Point(p), None))
}

/// the place an activity takes body i to (plus an optional precomputed path), or None when there is none
fn target(sim: &mut Sim, i: usize, a: &Activity) -> Option<(Target, Option<Vec<Pt>>)> {
    let just = |t: Target| Some((t, None));
    let ag = &sim.agents[i];
    let home = ag.home.map(|h| &sim.layer.homes[h]);
    let base = ag.base;
    let r = &def().roam;
    let mut rng = Rng::new(ag.seed).fork(sim.clock.tick);
    match a.target.as_str() {
        "home" | "bed" => home.and_then(|h| just(Target::Inside(h.building))),
        "den" => {
            // nearest reachable of this animal's resolved den entrances (core + secondary)
            let body = ag.body.clone();
            let mut cands: Vec<Pt> = ag.dens.iter().copied().chain(ag.den).filter_map(|d| sim.den_spot(d)).collect();
            if cands.is_empty() {
                cands.push(base);
            }
            cands.sort_by(|a, b| geom::dist(body.p, *a).total_cmp(&geom::dist(body.p, *b)));
            cands.into_iter().find_map(|q| reachable_point(sim, &body, q))
        }
        "kerb" => home.and_then(|h| just(Target::Point(h.kerb))),
        "walkway" => {
            let pts = &sim.walkway_spots;
            if pts.is_empty() {
                return just(Target::Point(base));
            }
            let raw = pts[rng.below(pts.len())];
            let snapped = sim.nav.as_ref().and_then(|n| n.snap(&ag.body, raw)).unwrap_or(raw);
            just(Target::Point(snapped))
        }
        "here" => just(Target::Point(ag.body.p)),
        "yard" => {
            let h = home?;
            let ring = h.share.first().map(|x| geom::open_ring_slice(x));
            (0..r.yard_m as usize + 1).find_map(|_| {
                let p = geom::add(h.door, [rng.range(-r.yard_m, r.yard_m), rng.range(-r.yard_m, r.yard_m)]);
                ring.is_none_or(|ring| geom::inside(p, ring)).then_some((Target::Point(p), None))
            })
        }
        "roam" => {
            // a safe cell reachable from where it stands, biased gently toward its den
            let den_p = ag.den.and_then(|d| sim.den_spot(d)).unwrap_or(ag.body.p);
            let body = ag.body.clone();
            let cands = sim.nav.as_mut()?.sample_reachable(&body, body.p, r.radius_m, 4, &mut rng);
            let rw = kingdom::def().risk_weight_m;
            let best = cands
                .into_iter()
                .map(|p| (p, kingdom::spot_risk(sim, i, p) * rw + geom::dist(p, den_p) * 0.35))
                .min_by(|a, b| a.1.total_cmp(&b.1))?
                .0;
            just(Target::Point(best))
        }
        "meet" => {
            let body = ag.body.clone();
            let s = sim.kingdom_seat(ag.kingdom?)?;
            reachable_point(sim, &body, s)
        }
        "stash" => {
            let body = ag.body.clone();
            let k_opt = ag.kingdom;
            let seat = k_opt.and_then(|k| sim.kingdom_seat(k));
            let seat_stock = k_opt.and_then(|k| sim.kingdoms.get(k)).map_or(0, |s| s.stash);
            let far_from_seat = seat.is_none_or(|s| geom::dist(body.p, s) > 45.0);
            let well_stocked = seat_stock >= 4 || seat_stock >= kingdom::def().max_stash;
            // digging species scatter-cache in soft soil on friendly turf when far afield or when the seat larder is already stocked
            if (well_stocked || far_from_seat) && kingdom::on_friendly_turf(sim, i) && kingdom::can_bury(sim, i) {
                return just(Target::Point(body.p));
            }
            let raw = seat.or_else(|| ag.den.and_then(|d| sim.den_spot(d)))?;
            reachable_point(sim, &body, raw).or_else(|| (kingdom::on_friendly_turf(sim, i) && kingdom::can_bury(sim, i)).then_some((Target::Point(body.p), None)))
        }
        "rival_stash" => {
            if ag.cargo > 0 {
                return None;
            }
            let body = ag.body.clone();
            let s = kingdom::find_rival_stash(sim, i)?;
            reachable_point(sim, &body, s)
        }
        "rally" => {
            let body = ag.body.clone();
            let (p, _) = ag.mind.rally.filter(|(_, u)| sim.now() < *u)?;
            reachable_point(sim, &body, p)
        }
        "border" => {
            let body = ag.body.clone();
            let now = sim.now();
            let kd = kingdom::def();
            // defend contested seat or overmark a smelled rival mark; else patrol a reachable border point
            if let Some(p) = kingdom::rival_mark_near(sim, i) {
                if let Some(nav) = sim.nav.as_mut() {
                    if let Some(sp) = nav.snap(&body, p) {
                        if let Some(path) = nav.path(&body, body.p, sp) {
                            return Some((Target::Point(sp), Some(path)));
                        }
                    }
                }
            }
            let ki = ag.kingdom?;
            let rad2 = kd.claim_radius_m * kd.claim_radius_m;
            let anchor = ag.den.and_then(|d| sim.layer.dens.get(d)).map_or(body.p, |d| d.p);
            let patrol2 = kd.patrol_m * kd.patrol_m;
            let mut frontier_fresh: Vec<Pt> = vec![];
            let mut near_fresh: Vec<Pt> = vec![];
            let mut near_any: Vec<Pt> = vec![];
            let mut all_snapped: Vec<(f64, Pt)> = vec![];
            let life = kd.mark_hours * crate::clock::Clock::hour_secs();
            let samples = kingdom::border_samples(sim, ki, &body);
            // pre-filter samples by O(1) connected-component reachability so unreachable border points are skipped
            let reachable_samples: Vec<(bool, Pt)> = {
                let nav = sim.nav.as_mut()?;
                samples.into_iter().filter(|&(_, sp)| nav.can_reach(&body, body.p, sp)).collect()
            };
            for (faces_rival, sp) in reachable_samples {
                let dx = sp[0] - anchor[0];
                let dy = sp[1] - anchor[1];
                let d2 = dx * dx + dy * dy;
                let marked = sim.marks.iter().any(|m| {
                    if m.kingdom != ki {
                        return false;
                    }
                    let mx = m.p[0] - sp[0];
                    let my = m.p[1] - sp[1];
                    mx * mx + my * my <= rad2 && m.strength_with(now, life) > 0.0
                });
                if d2 <= patrol2 {
                    if !marked && kingdom::spot_risk(sim, i, sp) < 0.75 {
                        if faces_rival {
                            frontier_fresh.push(sp);
                        }
                        near_fresh.push(sp);
                    }
                    near_any.push(sp);
                }
                all_snapped.push((d2, sp));
            }
            let mut pool: Vec<Pt> = if !frontier_fresh.is_empty() {
                frontier_fresh
            } else if !near_fresh.is_empty() {
                near_fresh
            } else if !near_any.is_empty() {
                near_any
            } else {
                all_snapped.sort_by(|a, b| a.0.total_cmp(&b.0));
                all_snapped.into_iter().take(6).map(|(_, p)| p).collect()
            };
            let nav = sim.nav.as_mut()?;
            for _ in 0..4 {
                if pool.is_empty() {
                    break;
                }
                let idx = rng.below(pool.len());
                let cand = pool.swap_remove(idx);
                if let Some(path) = nav.path(&body, body.p, cand) {
                    return Some((Target::Point(cand), Some(path)));
                }
            }
            None
        }
        "food" => act::find_food(sim, i).and_then(just),
        "water" => act::find_water(sim, i).and_then(just),
        _ => None,
    }
}

fn point_of(sim: &Sim, i: usize, t: &Target) -> Option<Pt> {
    match t {
        Target::None => None,
        Target::Point(p) => Some(*p),
        Target::Thing(k) => sim.things.get(*k).map(|x| x.p),
        Target::Drop(d) => sim.drops.get(*d).map(|x| x.p),
        Target::Stash => sim.agents[i].kingdom.and_then(|k| sim.kingdom_seat(k)),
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
    // let an unthreatened animal finish walking to a dropped bait / peace-offering morsel
    if matches!(m.target, Some(Target::Drop(_))) && m.walker.is_some() && m.threat.is_none() && now >= m.hide_until {
        return;
    }
    let going = m.act.filter(|_| !(m.until.is_some_and(|u| now >= u) || (m.walker.is_none() && m.until.is_none())));
    for k in 0..table.len() {
        if !holds(sim, i, k, &table[k]) {
            continue;
        }
        if going == Some(k) {
            return;
        }
        if let Some((t, path)) = target(sim, i, &table[k]) {
            start(sim, i, k, t, path);
            return;
        }
        // back off briefly when a border patrol or raid search has no reachable target
        if matches!(table[k].target.as_str(), "border" | "rival_stash") {
            sim.agents[i].mind.gave_up.insert(k, now + 60.0);
        }
    }
    sim.agents[i].mind.act = None;
}

fn start(sim: &mut Sim, i: usize, k: usize, t: Target, path: Option<Vec<Pt>>) {
    let a = &def().activity[k];
    sim.agents[i].sheltered = false;
    let inside_now = matches!(t, Target::Inside(b) if sim.agents[i].body.indoor == Some(b));
    if !inside_now && sim.agents[i].body.indoor.is_some() {
        go_outside(sim, i);
    }
    let gait = Gait::parse(&a.gait).unwrap_or(Gait::Walk);
    let goal = point_of(sim, i, &t);
    let name = sim.agents[i].name.clone();
    let from = sim.agents[i].body.p;
    let was_same = sim.agents[i].mind.act == Some(k);
    let m = &mut sim.agents[i].mind;
    m.act = Some(k);
    m.until = None;
    m.walker = if inside_now {
        None
    } else {
        goal.map(|g| match path {
            Some(p) => Walker::with_path(g, gait, p),
            None => Walker::new(g, gait),
        })
    };
    m.target = Some(t);
    let d = goal.map_or(0.0, |g| geom::dist(from, g));
    if !(was_same && d < 1.5) {
        sim.note(format!("{name}: {} ({d:.0} m)", a.name));
    }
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
            } else if sim.agents[i].kingdom.is_some() && sim.things[k].food > 0 && sim.agents[i].vitals.hunger < 0.72 {
                // nourished kingdom member carries a spare portion home to stash at the seat or bury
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
                if kingdom::raid_stash(sim, i, rival, true) {
                    // cool down raiding briefly so a single raider carries loot home instead of emptying a larder in seconds
                    if let Some(act_idx) = sim.agents[i].mind.act {
                        sim.agents[i].mind.gave_up.insert(act_idx, now + def().roam.retry_s);
                    }
                }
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
        ("den", _) if matches!(a.name.as_str(), "flee" | "sleep") => {
            if a.name == "flee" {
                // lay low inside/beside the den until fear passes instead of restarting flee every tick
                stay = (sim.agents[i].mind.hide_until - now).max(stay);
            }
            // concealed dens shelter animals out of sight; open shelters (under/bed) remain visible
            sim.agents[i].sheltered = kingdom::at_concealed_den(sim, i);
        }
        ("meet", _) => {
            // attend one gathering per active shift so kin socialize briefly and then disperse
            sim.agents[i].next_gather = now + 6.0 * Clock::hour_secs();
            if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
                let mult = if kingdom::ruler_nearby(sim, i) { 1.4 } else { 1.0 };
                sim.agents[i].mind.nerve = (sim.agents[i].mind.nerve + kingdom::def().greet_nerve * mult).min(1.0);
                let kin_here = kingdom::pack_allies(sim, i) >= 1;
                let fresh = sim.kingdoms[k].last_gather_at.is_none_or(|t| now - t >= 1800.0);
                let ruler_awake = kingdom::ruler_of(sim, k).is_some_and(|r| r.present && !r.sheltered && !kingdom::is_asleep(sim, r.id as usize));
                let led_here = !ruler_awake || sim.agents[i].society_role == kingdom::SocietyRole::Ruler || kingdom::ruler_nearby(sim, i);
                if kin_here && fresh && led_here {
                    sim.kingdoms[k].gatherings += 1;
                    sim.kingdoms[k].last_gather_at = Some(now);
                    let kname = kingdom::name_of(&sim.layer, k).to_string();
                    if ruler_awake {
                        let rname = kingdom::ruler_of(sim, k).map_or_else(|| sim.agents[i].name.clone(), |r| r.name.clone());
                        kingdom::chronicle(sim, "gather", format!("{rname} gathers {kname} at the seat"));
                    } else {
                        let p2 = kingdom::def().pack_m * kingdom::def().pack_m;
                        let p = sim.agents[i].body.p;
                        let lead = sim
                            .agents
                            .iter()
                            .filter(|o| {
                                o.present
                                    && !o.sheltered
                                    && o.vitals.health > 0.0
                                    && o.kingdom == Some(k)
                                    && (o.body.p[0] - p[0]).powi(2) + (o.body.p[1] - p[1]).powi(2) <= p2
                            })
                            .max_by(|a, b| a.prestige.cmp(&b.prestige).then(b.id.cmp(&a.id)))
                            .map_or_else(|| sim.agents[i].name.clone(), |o| o.name.clone());
                        kingdom::chronicle(sim, "gather", format!("{lead} leads {kname}'s gathering at the seat"));
                    }
                }
            }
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
    if sim.now() > r.until || !sim.agents.get(j).is_some_and(|o| o.present && !o.sheltered) {
        return None;
    }
    let (me, them) = (sim.agents[i].body.p, sim.agents[j].body.p);
    let to = geom::sub(them, me);
    if r.does == "look" {
        sim.agents[i].body.yaw = geom::yaw_of(to);
        return Some(Intent::default());
    }
    if r.does == "warn" {
        let kd = kingdom::def();
        // stand-off ends peacefully if the rival steps off our ward/claimed turf
        if sim.agents[i].kingdom.is_some_and(|k| !kingdom::defends_at(sim, k, them)) {
            return None;
        }
        let dist = geom::len(to);
        // if the intruder pushes right into our face, drop warn so perceive escalates to chase
        if dist <= kd.warn_close_m {
            return None;
        }
        sim.agents[i].body.yaw = geom::yaw_of(to);
        sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.warn_nerve_per_s * dt).max(0.0);
        if sim.agents[j].mind.nerve < kd.flee_nerve && sim.agents[j].has_mind {
            // rival backs down cleanly from the warning without a violent skirmish
            let me_id = sim.agents[i].id;
            let now = sim.now();
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + def().threat.hide_s * 0.5;
            return None;
        }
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
        let n = Noise::new(me, sim.agents[i].body.indoor, s.vocal["shout"], sim.now(), sim.agents[i].id, NoiseKind::Action, sim.agents[i].kingdom, None, "chatter");
        sim.noises.push_back(n);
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
            let victim_p = sim.agents[j].body.p;
            let victim_k = sim.agents[j].kingdom;
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.contact_nerve * ratio * nerve_mult).max(0.0);
            sim.agents[j].vitals.hurt(kd.contact_hurt * ratio.min(1.0) * dmg_mult);
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + th.hide_s;
            sim.agents[i].mind.aware.remove(&them_id);
            if let Some(vk) = victim_k {
                kingdom::record_danger(sim, vk, victim_p, now + th.shun_h * Clock::hour_secs(), 1.1);
            }
            kingdom::adjust_trust(sim, j, me_id, -kd.grudge_trust_loss);
            let dropped = kingdom::drop_food(sim, j, "knocked loose");
            if !already_fleeing {
                kingdom::record_skirmish(sim, i, j);
            }
            if dropped {
                kingdom::chronicle(sim, "skirmish", format!("{me_name} strikes {them_name} and knocks food loose"));
            } else {
                kingdom::chronicle(sim, "skirmish", format!("{me_name} strikes {them_name}"));
            }
        }
        "shoo" => {
            let me_id = sim.agents[i].id;
            let s = &crate::senses::def().sound;
            let n = Noise::new(sim.agents[i].body.p, sim.agents[i].body.indoor, s.vocal["shout"], now, me_id, NoiseKind::Action, sim.agents[i].kingdom, None, "chatter");
            sim.noises.push_back(n);
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + th.hide_s;
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.contact_nerve).max(0.0);
            if let Some(vk) = sim.agents[j].kingdom {
                let vp = sim.agents[j].body.p;
                kingdom::record_danger(sim, vk, vp, now + th.shun_h * Clock::hour_secs(), 1.0);
            }
        }
        "greet" => {
            let same_k = sim.agents[i].kingdom.is_some() && sim.agents[i].kingdom == sim.agents[j].kingdom;
            let friendly = kingdom::attitude(sim, i, sim.agents[j].id) == kingdom::Attitude::Greeting;
            if same_k || friendly {
                kingdom::greet_kin(sim, i, j);
                let (me_name, them_name) = (sim.agents[i].name.clone(), sim.agents[j].name.clone());
                sim.note(format!("{me_name} greets {them_name}"));
            }
        }
        _ => {}
    }
}
