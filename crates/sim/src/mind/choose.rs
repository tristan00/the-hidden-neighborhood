use super::perceive::AgentIndex;
use super::{def, is_adult_role, names, Activity, Reaction, Target, RECOIL_S, STARTLE_S, WARY_BACK_S};
use crate::act;
use crate::body::nav::{Nav, Walker};
use crate::body::{Gait, Intent, Mode};
use crate::clock::Clock;
use crate::geom::{self, Pt};
use crate::kingdom;
use crate::replay::rng::Rng;
use crate::world::{CombatEvent, CombatEventKind, Noise, NoiseKind, Sim};

fn open_spot_clearance(solids: &crate::body::solids::Solids, p: Pt, z: f64, indoor: Option<usize>) -> bool {
    let probe_z = z + 0.6;
    let mut clear_dirs = 0u8;
    for dir in [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]] {
        let q = [p[0] + dir[0] * 1.2, p[1] + dir[1] * 1.2];
        if solids.clear(p, probe_z, q, probe_z, indoor) > 0.0 {
            clear_dirs += 1;
        }
    }
    clear_dirs >= 3
}

pub fn in_hours(h: f64, w: [f64; 2]) -> bool {
    if w[0] <= w[1] {
        h >= w[0] && h < w[1]
    } else {
        h >= w[0] || h < w[1]
    }
}

pub fn chronotype_h(seed: u64) -> f64 {
    let mut r = Rng::new(seed ^ 0xC412_0709);
    (r.f() + r.f() - 1.0) * 0.55
}

pub fn human_chronotype_h(seed: u64, role: &str) -> f64 {
    let mut r = Rng::new(seed ^ 0x4855_4D41);
    let tri = r.f() + r.f() - 1.0;
    let span = match role {
        "child" => 0.9,
        "senior" => 1.5,
        _ => 2.0,
    };
    tri * span
}

fn human_activity_window(seed: u64, role: &str, a: &Activity, day: i64, row: usize) -> Option<[f64; 2]> {
    let base = a.hours?;
    let mut r_day = Rng::new(seed ^ 0xD417_0901).fork(day as u64).fork(row as u64);
    let jitter = (r_day.f() + r_day.f() - 1.0) * 0.35;
    if a.pose == "sleep" {
        let chrono = human_chronotype_h(seed, role);
        let mut r_dur = Rng::new(seed ^ 0x51EE_9D02);
        let dur_delta = r_dur.f() * 1.75 - 0.75;
        let start = (base[0] + chrono + jitter).rem_euclid(24.0);
        let end = (base[1] + chrono + dur_delta + jitter).rem_euclid(24.0);
        return Some([start, end]);
    }
    if a.away || a.name.starts_with("work") {
        let mut r_shift = Rng::new(seed ^ 0x581F_7A03);
        let (start_off, end_off) = if role == "shift" {
            let off = r_shift.range(-3.0, 3.5);
            (off, off + r_shift.range(-0.5, 0.75))
        } else {
            let s_off = (r_shift.f() + r_shift.f() - 1.0) * 1.5;
            let e_off = s_off + (r_shift.f() + r_shift.f() - 1.0) * 0.9;
            (s_off, e_off)
        };
        return Some([
            (base[0] + start_off + jitter).rem_euclid(24.0),
            (base[1] + end_off + jitter).rem_euclid(24.0),
        ]);
    }
    let chrono = human_chronotype_h(seed, role) * 0.75;
    Some([
        (base[0] + chrono + jitter).rem_euclid(24.0),
        (base[1] + chrono + jitter).rem_euclid(24.0),
    ])
}

fn day_matches(ag: &crate::world::Agent, a: &Activity, weekday: u32) -> bool {
    let Some(days) = a.days.as_ref() else { return true };
    if ag.body.t.person && ag.role == "shift" && days.len() == 5 {
        let rot = ((weekday as u64 + (ag.seed % 7)) % 7) as u32;
        return rot < 5;
    }
    days.contains(&weekday)
}

pub fn active_for_agent(sun: f64, t: &crate::mind::traits::Traits, seed: u64) -> bool {
    if t.active[0] <= -89.0 && t.active[1] >= 89.0 {
        return true;
    }
    t.active_at(sun + chronotype_h(seed) * 5.0)
}

fn secs_until_hour(hour: f64, h: f64) -> f64 {
    (h - hour).rem_euclid(Clock::day_secs() / Clock::hour_secs()) * Clock::hour_secs()
}

fn todays(sim: &Sim, i: usize, row: usize) -> f64 {
    Rng::new(sim.agents[i].seed).fork(sim.clock.day() as u64).fork(row as u64).f()
}

fn slot_roll(sim: &Sim, i: usize, row: usize, shifted_h: f64) -> f64 {
    let slot = (sim.clock.day() * 8 + (shifted_h / 3.0).floor() as i64) as u64;
    Rng::new(sim.agents[i].seed).fork(slot).fork(row as u64).f()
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
    if a.target == "walk_dog" && ag.role == "dog" {
        return ag.home.is_some_and(|h| outdoor_walk_owner(sim, h).is_some());
    }
    if a.name == "roam" && ag.role == "cat" && ag.home.is_some() && sim.spec.weather.is_some_and(|w| w.rain) {
        return false;
    }
    if ag.home.is_some() && now < ag.sprayed_until && !matches!(a.target.as_str(), "home" | "bed") {
        return false;
    }
    let hour = sim.clock.hour();
    let day = sim.clock.day();
    let shifted_h = (hour + chronotype_h(ag.seed)).rem_euclid(24.0);
    let ok = match a.when.as_str() {
        "threat" => ag.mind.threat.is_some() || now < ag.mind.hide_until,
        "inactive" => !active_for_agent(sim.clock.sun(), t, ag.seed),
        "active" => active_for_agent(sim.clock.sun(), t, ag.seed),
        "hours" => {
            if ag.body.t.person {
                human_activity_window(ag.seed, &ag.role, a, day, k).is_some_and(|w| in_hours(hour, w))
            } else {
                a.hours.is_some_and(|w| in_hours(shifted_h, w))
            }
        }
        "active_hours" => a.hours.is_some_and(|w| {
            let h = if t.is_diurnal() { (sim.clock.hour() - 12.0).rem_euclid(24.0) } else { sim.clock.hour() };
            in_hours(h, w)
        }),
        "need" => {
            let attracted = a.name == "eat"
                && (t.can_fly || is_squirrel(&t.kind))
                && ag.vitals.hunger >= 0.08
                && sim.drops.iter().any(|dr| {
                    dr.by.is_some()
                        && geom::dist(dr.p, ag.body.p) <= 12.0
                        && dr.is_food()
                        && t.diet.iter().any(|x| *x == dr.item)
                });
            (ag.vitals.need(&a.need) >= a.at || attracted) && (a.name != "eat" || now >= ag.next_eat)
        }
        "cargo" => ag.cargo > 0 && ag.kingdom.is_some(),
        "lean_larder" => ag.cargo == 0
            && ag.kingdom.is_some_and(|ki| sim.kingdoms.get(ki).is_some_and(|s| s.stash < 4))
            && active_for_agent(sim.clock.sun(), t, ag.seed),
        "campaign" => kingdom::active_for_agent(sim, ag.id).is_some(),
        "rally" => ag.mind.rally.is_some_and(|(_, u)| now < u),
        _ => true,
    };
    if !ok || !day_matches(ag, a, sim.clock.weekday()) || (a.dry && sim.spec.weather.is_some_and(|w| w.rain)) {
        return false;
    }
    let role = ag.rank;
    match a.name.as_str() {
        "gather" => {
            if now < ag.next_gather {
                false
            } else if matches!(role, kingdom::Rank::Ruler | kingdom::Rank::Warden) {
                true
            } else {
                a.share.is_none_or(|s| todays(sim, i, k) < s)
            }
        }
        "forage" => role == kingdom::Rank::Member || todays(sim, i, k) < 0.4,
        _ => a.share.is_none_or(|s| {
            if !a.away && a.when == "hours" {
                slot_roll(sim, i, k, shifted_h) < s
            } else {
                todays(sim, i, k) < s
            }
        }),
    }
}

fn fan_out(anchor: Pt, id: u32, min_r: f64, max_r: f64) -> Pt {
    let ang = (id as f64) * 2.399_963_229_728_653;
    let r = min_r + ((id.wrapping_mul(2654435761) % 100) as f64 / 100.0) * (max_r - min_r);
    [anchor[0] + ang.cos() * r, anchor[1] + ang.sin() * r]
}

fn near_cover(sim: &Sim, p: Pt, rad: f64) -> bool {
    let mut found = false;
    sim.solids.for_each_near(p, rad, |k| {
        if found {
            return;
        }
        let s = sim.solids.get(k);
        if matches!(
            s.owner,
            crate::body::solids::Owner::Tree(_)
                | crate::body::solids::Owner::Barrier(_)
                | crate::body::solids::Owner::Building(_)
        ) {
            if p[0] >= s.bb[0] - rad && p[0] <= s.bb[2] + rad && p[1] >= s.bb[1] - rad && p[1] <= s.bb[3] + rad {
                found = true;
            }
        }
    });
    found
}

fn nearest_tree_trunk(sim: &Sim, p: Pt, max_d: f64, away_from: Option<Pt>) -> Option<(Pt, f64)> {
    let max2 = max_d * max_d;
    let threat_d = away_from.map(|tp| geom::dist(p, tp));
    let mut best: Option<(f64, Pt, f64)> = None;
    sim.solids.for_each_near(p, max_d, |k| {
        let s = sim.solids.get(k);
        if !matches!(s.owner, crate::body::solids::Owner::Tree(_)) || s.grip != "trunk" || s.top - s.base < 2.2 || s.perch <= 0.0 {
            return;
        }
        let crate::body::solids::Form::Disc { c, .. } = s.form else { return };
        let d2 = (c[0] - p[0]).powi(2) + (c[1] - p[1]).powi(2);
        if d2 > max2 || d2 < 0.25 {
            return;
        }
        let d = d2.sqrt();
        let penalty = match (away_from, threat_d) {
            (Some(tp), Some(td)) if geom::dist(c, tp) < td - 1.0 => 14.0,
            _ => 0.0,
        };
        let sc = d + penalty;
        if best.is_none_or(|(bs, _, _)| sc < bs) {
            best = Some((sc, c, d));
        }
    });
    best.map(|(_, c, d)| (c, d))
}

fn is_squirrel(kind: &str) -> bool {
    matches!(kind, "grey_squirrel" | "red_squirrel" | "fox_squirrel")
}

fn is_furtive(kind: &str) -> bool {
    matches!(kind, "brown_rat" | "european_hedgehog" | "virginia_opossum" | "striped_skunk" | "red_fox")
}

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

fn garden_clearance(p: Pt, rings: &[Vec<Pt>], surface: impl Fn(Pt) -> bool) -> bool {
    let inside = |q| rings.iter().filter(|ring| geom::inside(q, ring)).count() % 2 == 1;
    inside(p) && surface(p) && (0..8).all(|k| {
        let angle = k as f64 * std::f64::consts::FRAC_PI_4;
        let q = geom::add(p, [angle.cos() * 0.95, angle.sin() * 0.95]);
        inside(q) && surface(q)
    })
}

fn reachable_point(sim: &mut Sim, body: &crate::body::Body, p: Pt) -> Option<(Target, Option<Vec<Pt>>)> {
    if let Some(nav) = sim.nav.as_mut() {
        if !nav.can_reach(body, body.p, p) {
            return None;
        }
        return Some((Target::Point(nav.snap(body, p).unwrap_or(p)), None));
    }
    Some((Target::Point(p), None))
}

fn reachable_tree(sim: &mut Sim, body: &crate::body::Body, tree_p: Pt) -> Option<(Target, Option<Vec<Pt>>)> {
    if let Some(nav) = sim.nav.as_mut() {
        if !nav.can_reach(body, body.p, tree_p) {
            return None;
        }
    }
    Some((Target::Tree(tree_p), None))
}

fn pick_reachable_spot(nav: Option<&mut Nav>, body: &crate::body::Body, pool: &[Pt], near: Option<(Pt, f64)>, rng: &mut Rng) -> Option<(Target, Option<Vec<Pt>>)> {
    if pool.is_empty() {
        return None;
    }
    let mut near_idx: Vec<usize> = match near {
        Some((anchor, max_r)) => (0..pool.len()).filter(|&k| geom::dist(pool[k], anchor) <= max_r).collect(),
        None => vec![],
    };
    let use_near = !near_idx.is_empty();
    let count = if use_near { near_idx.len() } else { pool.len() };
    let tries = count.min(12);
    let mut nav = nav;
    let mut fallback: Option<Pt> = None;
    for _ in 0..tries {
        let raw = if use_near { pool[near_idx.swap_remove(rng.below(near_idx.len()))] } else { pool[rng.below(pool.len())] };
        let far_enough = geom::dist(body.p, raw) >= 6.0;
        let ok = nav.as_deref_mut().is_none_or(|n| n.can_reach(body, body.p, raw));
        if ok {
            let snapped = nav.as_deref().and_then(|n| n.snap(body, raw)).unwrap_or(raw);
            if far_enough {
                return Some((Target::Point(snapped), None));
            }
            fallback.get_or_insert(snapped);
        }
    }
    fallback.map(|p| (Target::Point(p), None))
}

fn outdoor_walk_owner(sim: &Sim, h_idx: usize) -> Option<usize> {
    sim.home_agents.get(h_idx)?.iter().copied().find(|&oi| {
        let o = &sim.agents[oi];
        o.body.t.person
            && o.present
            && o.body.indoor.is_none()
            && o.vitals.health > 0.0
            && o.mind.activity().is_some_and(|act| matches!(act.name.as_str(), "walk_dog_am" | "walk_dog_pm" | "errand" | "stroll" | "evening_walk"))
    })
}

fn dog_heel_spot(ow: &crate::world::Agent) -> Pt {
    let fwd = geom::heading(ow.body.yaw);
    let side = geom::perp(fwd);
    geom::add(geom::add(ow.body.p, geom::mul(fwd, DOG_LEAD_M)), geom::mul(side, DOG_SIDE_M))
}

const DOG_LEAD_M: f64 = 1.7;
const DOG_SIDE_M: f64 = 1.3;
const DOG_CATCH_UP_M: f64 = 1.6;

fn pick_bird_perch(sim: &Sim, p: Pt, away_from: Option<Pt>, rng: &mut Rng) -> Option<Pt> {
    let lim = sim.map.meta.half_size - 8.0;
    let mut cands: Vec<Pt> = Vec::new();
    for bi in 0..sim.map.buildings.len() {
        let Some(si) = sim.solids.building(bi) else { continue };
        let s = &sim.solids.list[si];
        if s.top >= 2.5 {
            let c = [(s.bb[0] + s.bb[2]) * 0.5, (s.bb[1] + s.bb[3]) * 0.5];
            if c[0].abs() < lim && c[1].abs() < lim && geom::dist(p, c) <= 65.0 {
                cands.push(c);
            }
        }
    }
    for tr in &sim.map.trees {
        if tr.crown > 0.0 && tr.p[0].abs() < lim && tr.p[1].abs() < lim && geom::dist(p, tr.p) <= 65.0 {
            cands.push(tr.p);
        }
    }
    for &(wp, _, _) in &sim.solids.wire_verts {
        if wp[0].abs() < lim && wp[1].abs() < lim && geom::dist(p, wp) <= 65.0 {
            cands.push(wp);
        }
    }
    if cands.is_empty() {
        let ang = match away_from {
            Some(tp) => geom::yaw_of(geom::sub(p, tp)),
            None => rng.range(-std::f64::consts::PI, std::f64::consts::PI),
        };
        let q = geom::add(p, geom::mul(geom::heading(ang), 24.0));
        return Some([q[0].clamp(-lim, lim), q[1].clamp(-lim, lim)]);
    }
    if let Some(tp) = away_from {
        cands.into_iter().max_by(|a, b| geom::dist(*a, tp).total_cmp(&geom::dist(*b, tp)))
    } else {
        Some(cands[rng.below(cands.len())])
    }
}

fn secluded_spot(sim: &mut Sim, body: &crate::body::Body, center: Pt, id: u32, r0: f64, r1: f64) -> Option<(Target, Option<Vec<Pt>>)> {
    let people: Vec<Pt> = sim
        .agents
        .iter()
        .filter(|o| o.present && !o.sheltered && o.vitals.health > 0.0 && o.body.indoor.is_none() && o.body.t.person)
        .map(|o| o.body.p)
        .collect();
    let mut cands: Vec<(f64, Pt)> = (0..6)
        .map(|k| {
            let p = fan_out(center, id.wrapping_add(k * 7), r0, r1);
            let min_p = people.iter().map(|&q| geom::dist(p, q)).fold(f64::INFINITY, f64::min);
            (min_p, p)
        })
        .collect();
    cands.sort_by(|a, b| {
        let a_ok = a.0 >= 7.5;
        let b_ok = b.0 >= 7.5;
        b_ok.cmp(&a_ok).then_with(|| b.0.total_cmp(&a.0))
    });
    for (_, p) in cands {
        if let Some(hit) = reachable_point(sim, body, p) {
            return Some(hit);
        }
    }
    reachable_point(sim, body, center)
}

fn target(sim: &mut Sim, i: usize, a: &Activity, idx: &AgentIndex) -> Option<(Target, Option<Vec<Pt>>)> {
    let just = |t: Target| Some((t, None));
    let ag = &sim.agents[i];
    let home = ag.home.map(|h| &sim.layer.homes[h]);
    let base = ag.base;
    let r = &def().roam;
    let mut rng = Rng::new(ag.seed).fork(sim.clock.tick);
    match a.target.as_str() {
        "home" | "bed" => home.and_then(|h| just(Target::Inside(h.building))),
        "den" => {
            let body = ag.body.clone();
            if body.t.can_fly && body.indoor.is_none() {
                let away = if a.name == "flee" {
                    ag.mind.threat.and_then(|tid| sim.agents.get(tid as usize)).map(|o| o.body.p)
                } else {
                    None
                };
                if let Some(perch) = pick_bird_perch(sim, body.p, away, &mut rng) {
                    return just(Target::Point(perch));
                }
            }
            let mut cands: Vec<Pt> = ag.dens.iter().copied().chain(ag.den).filter_map(|d| sim.den_spot(d)).collect();
            if ag.role == "cat" {
                if let Some(h) = home {
                    cands.push(h.door);
                }
            }
            if cands.is_empty() {
                cands.push(base);
            }
            cands.sort_by(|a, b| geom::dist(body.p, *a).total_cmp(&geom::dist(body.p, *b)));
            if a.name == "flee" && body.t.can_grip("trunk") && body.indoor.is_none() {
                let threat_p = ag
                    .mind
                    .threat
                    .and_then(|tid| sim.agents.get(tid as usize))
                    .filter(|o| o.id != ag.id && !o.body.t.can_grip("trunk"))
                    .map(|o| o.body.p);
                if threat_p.is_some() || ag.mind.threat == Some(ag.id) {
                    let den_d = cands.first().map_or(f64::INFINITY, |d| geom::dist(body.p, *d));
                    if let Some((tree_p, tree_d)) = nearest_tree_trunk(sim, body.p, 26.0, threat_p) {
                        if tree_d + 6.0 < den_d || (ag.role == "cat" && tree_d < 16.0) {
                            if let Some(res) = reachable_tree(sim, &body, tree_p) {
                                return Some(res);
                            }
                        }
                    }
                }
            }
            cands.into_iter().find_map(|q| reachable_point(sim, &body, q))
        }
        "kerb" => home.and_then(|h| just(Target::Point(h.kerb))),
        "home_bin" => {
            let h_idx = ag.home?;
            let kerb = sim.layer.homes[h_idx].kerb;
            let bin_p = sim
                .home_things
                .get(h_idx)
                .into_iter()
                .flatten()
                .copied()
                .find_map(|k| {
                    let t = &sim.things[k];
                    (t.active && t.indoor.is_none() && t.kind == "home_bin").then_some(t.p)
                });
            let body = ag.body.clone();
            if let Some(bp) = bin_p {
                if let Some(res) = reachable_point(sim, &body, bp) {
                    return Some(res);
                }
            }
            just(Target::Point(kerb))
        }
        "seat" => {
            if sim.seat_spots.is_empty() {
                return None;
            }
            let body = ag.body.clone();
            let free: Vec<Pt> = sim
                .seat_spots
                .iter()
                .copied()
                .filter(|&p| {
                    let mut occ = false;
                    idx.for_each_within(p, 1.4, None, |j| {
                        if !occ && j != i && geom::dist(sim.agents[j].body.p, p) < 1.4 {
                            occ = true;
                        }
                    });
                    !occ
                })
                .collect();
            if free.is_empty() {
                return None;
            }
            pick_reachable_spot(sim.nav.as_mut(), &body, &free, Some((body.p, 120.0)), &mut rng)
        }
        "walk_dog" => {
            let h_idx = ag.home?;
            let kerb = sim.layer.homes[h_idx].kerb;
            let body = ag.body.clone();
            if body.t.person {
                let has_dog = sim.home_agents.get(h_idx).is_some_and(|members| {
                    members.iter().any(|&oi| {
                        let o = &sim.agents[oi];
                        o.role == "dog" && o.vitals.health > 0.0
                    })
                });
                if !has_dog {
                    return None;
                }
                return pick_reachable_spot(sim.nav.as_mut(), &body, &sim.walkway_spots, Some((kerb, 140.0)), &mut rng);
            }
            if ag.role == "dog" {
                if let Some(ow_i) = outdoor_walk_owner(sim, h_idx) {
                    let heel = dog_heel_spot(&sim.agents[ow_i]);
                    return reachable_point(sim, &body, heel).or_else(|| just(Target::Point(sim.agents[ow_i].body.p)));
                }
                return None;
            }
            None
        }
        "store" => {
            let body = ag.body.clone();
            let weekday = sim.clock.weekday();
            let hour = sim.clock.hour();
            if sim.open_stores.is_empty() {
                return pick_reachable_spot(sim.nav.as_mut(), &body, &sim.walkway_spots, Some((body.p, 160.0)), &mut rng);
            }
            let meal_time = in_hours(hour, [11.5, 14.5]) || in_hours(hour, [17.5, 20.5]);
            let open_list: Vec<(usize, Pt)> = sim
                .open_stores
                .iter()
                .filter(|s| s.is_open(weekday, hour) && (!meal_time || !rng.chance(0.45) || s.food))
                .map(|s| (s.building, s.door))
                .collect();
            let open_list = if open_list.is_empty() {
                sim.open_stores.iter().filter(|s| s.is_open(weekday, hour)).map(|s| (s.building, s.door)).collect()
            } else {
                open_list
            };
            if open_list.is_empty() {
                return None;
            }
            let doors: Vec<Pt> = open_list.iter().map(|(_, p)| *p).collect();
            let picked = pick_reachable_spot(sim.nav.as_mut(), &body, &doors, Some((body.p, 200.0)), &mut rng)?;
            if let (Target::Point(dp), _) = &picked {
                if let Some(&(bi, _)) = open_list.iter().min_by(|a, b| geom::dist(a.1, *dp).total_cmp(&geom::dist(b.1, *dp))) {
                    if sim.building_interior.get(bi).copied().flatten().is_some() && rng.chance(0.55) {
                        return just(Target::Inside(bi));
                    }
                }
            }
            Some(picked)
        }
        "neighbor" => {
            let me_p = ag.body.p;
            let body = ag.body.clone();
            let kerb = home.map(|h| h.kerb);
            let buddy = sim
                .agents
                .iter()
                .enumerate()
                .filter(|&(j, o)| {
                    j != i
                        && o.present
                        && o.body.indoor.is_none()
                        && o.vitals.health > 0.0
                        && (is_adult_role(&o.role) || o.role == "senior")
                        && geom::dist(o.body.p, me_p) <= 35.0
                })
                .min_by(|(_, a), (_, b)| geom::dist(a.body.p, me_p).total_cmp(&geom::dist(b.body.p, me_p)))
                .map(|(_, o)| o.body.p);
            if let Some(bp) = buddy {
                let dir = geom::norm(geom::sub(me_p, bp));
                let dir = if geom::len(dir) > 0.0 { dir } else { [1.0, 0.0] };
                let spot = geom::add(bp, geom::mul(dir, 1.6));
                if !sim.traffic.near_lane(spot, 2.5) && open_spot_clearance(&sim.solids, spot, sim.solids.ground(spot), None) {
                    if let Some(res) = reachable_point(sim, &body, spot) {
                        return Some(res);
                    }
                }
            }
            kerb.and_then(|k| just(Target::Point(k)))
        }
        "walkway" => {
            let body = ag.body.clone();
            pick_reachable_spot(sim.nav.as_mut(), &body, &sim.walkway_spots, Some((body.p, 160.0)), &mut rng)
                .or_else(|| pick_reachable_spot(sim.nav.as_mut(), &body, &sim.walkway_spots, None, &mut rng))
                .or_else(|| reachable_point(sim, &body, base))
        }
        "here" => just(Target::Point(ag.body.p)),
        "yard" => {
            let h_idx = ag.home?;
            let body = ag.body.clone();
            let play_child = a.name == "play" && ag.role == "child";
            if play_child {
                if let Some(play_p) = sim
                    .home_things
                    .get(h_idx)
                    .into_iter()
                    .flatten()
                    .copied()
                    .find_map(|k| {
                        let t = &sim.things[k];
                        (t.active && t.indoor.is_none() && t.kind == "play_set").then_some(t.p)
                    })
                {
                    if let Some(res) = reachable_point(sim, &body, play_p) {
                        return Some(res);
                    }
                }
            }
            let gardening = matches!(a.pose.as_str(), "water" | "rake");
            let layer = sim.layer.clone();
            let home = &layer.homes[h_idx];
            let garden = if home.garden.is_empty() { &home.share } else { &home.garden };
            let bounds = if gardening && !garden.is_empty() { Some(geom::bbox(garden.iter().flatten())) } else { None };
            let soil = |sim: &Sim, q| matches!(sim.senses.surfaces.at(q), "" | "grass" | "turf" | "bare" | "dirt" | "earth" | "soil" | "mulch" | "forest_floor" | "scrub");
            let tries = if gardening { 24 } else { r.yard_m as usize + 2 };
            (0..tries).find_map(|_| {
                let p = if let Some((lo, hi)) = bounds {
                    [rng.range(lo[0], hi[0]), rng.range(lo[1], hi[1])]
                } else {
                    geom::add(home.door, [rng.range(-r.yard_m, r.yard_m), rng.range(-r.yard_m, r.yard_m)])
                };
                if gardening {
                    if !garden_clearance(p, garden, |q| soil(sim, q)) {
                        return None;
                    }
                } else if home.share.first().is_some_and(|ring| !geom::inside(p, geom::open_ring_slice(ring))) {
                    return None;
                }
                let pz = sim.solids.ground(p);
                let probe = crate::body::solids::Probe {
                    r: body.t.radius,
                    z0: pz + body.t.step_up,
                    z1: pz + body.t.height,
                    squeeze: body.t.squeeze,
                    opens: body.t.person,
                    enter: false,
                    indoor: None,
                };
                if sim.solids.hit(p, &probe).is_some() || !open_spot_clearance(&sim.solids, p, pz, None) {
                    return None;
                }
                let result = reachable_point(sim, &body, p)?;
                if gardening {
                    if let Target::Point(q) = &result.0 {
                        if !garden_clearance(*q, garden, |x| soil(sim, x)) {
                            return None;
                        }
                    }
                }
                Some(result)
            })
        }
        "roam" => {
            let body = ag.body.clone();
            if body.t.can_fly && body.indoor.is_none() && rng.chance(0.55) {
                if let Some(perch) = pick_bird_perch(sim, body.p, None, &mut rng) {
                    return just(Target::Point(perch));
                }
            }
            let is_cat = ag.role == "cat";
            let anchor = if is_cat {
                ag.home.map_or(base, |h| sim.layer.homes[h].door)
            } else {
                ag.den.and_then(|d| sim.den_spot(d)).unwrap_or(body.p)
            };
            if is_squirrel(&body.t.kind) && body.on.is_none() && rng.chance(0.26) {
                if let Some((tp, _)) = nearest_tree_trunk(sim, body.p, 24.0, None) {
                    if let Some(res) = reachable_tree(sim, &body, tp) {
                        return Some(res);
                    }
                }
            }
            if is_cat && !sim.clock.dark() && body.on.is_none() && rng.chance(0.14) {
                if let Some((tp, _)) = nearest_tree_trunk(sim, body.p, 18.0, None) {
                    if let Some(res) = reachable_tree(sim, &body, tp) {
                        return Some(res);
                    }
                }
            }
            let radius = if is_cat {
                40.0
            } else {
                let mult = if matches!(body.t.kind.as_str(), "red_fox" | "stone_marten") { 1.2 } else { 1.0 };
                (r.radius_m * (body.t.walk / 0.75).clamp(0.55, 1.65) * mult).clamp(16.0, 58.0)
            };
            let cands = sim.nav.as_mut()?.sample_reachable(&body, body.p, radius, 8, &mut rng);
            let rw = kingdom::def().risk_weight_m;
            let arboreal = body.t.can_grip("trunk") && body.t.mass <= 7.0;
            let furtive = is_furtive(&body.t.kind);
            let road_shy = matches!(body.t.kind.as_str(), "european_hedgehog" | "eurasian_badger" | "striped_skunk" | "virginia_opossum");
            let rain = sim.spec.weather.is_some_and(|w| w.rain);
            let dark = sim.clock.dark();
            let sun = sim.clock.sun();
            let best = cands
                .into_iter()
                .map(|p| {
                    let anchor_w = if rain { 0.55 } else { 0.35 };
                    let mut sc = kingdom::spot_risk(sim, i, p) * rw + geom::dist(p, anchor) * anchor_w;
                    if sim.traffic.near_lane(p, if road_shy { 4.5 } else { 3.5 }) {
                        sc += if road_shy { 44.0 } else { 28.0 };
                    }
                    if arboreal && nearest_tree_trunk(sim, p, 5.5, None).is_some() {
                        sc -= 12.0;
                    }
                    if furtive || is_cat || rain {
                        if near_cover(sim, p, 4.0) {
                            sc -= if furtive { 10.0 } else { 8.0 };
                        }
                        if dark && furtive {
                            let lux = sim.senses.light(p, sim.solids.ground(p), sun, &[]) + sim.traffic.headlight_lux(p);
                            sc += lux.min(18.0) * 1.4;
                        }
                    }
                    (p, sc)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))?
                .0;
            just(Target::Point(best))
        }
        "meet" => {
            let body = ag.body.clone();
            let s = sim.kingdom_den(ag.kingdom?)?;
            secluded_spot(sim, &body, s, ag.id, 1.1, 2.3)
        }
        "stash" => {
            let body = ag.body.clone();
            let raw = ag.kingdom.and_then(|k| sim.kingdom_den(k)).or_else(|| ag.den.and_then(|d| sim.den_spot(d)))?;
            reachable_point(sim, &body, raw)
        }
        "campaign" => {
            let body = ag.body.clone();
            let p = kingdom::campaign_target_for(sim, i)?;
            reachable_point(sim, &body, p)
        }
        "rally" => {
            let body = ag.body.clone();
            let (p, _) = ag.mind.rally.filter(|(_, u)| sim.now() < *u)?;
            secluded_spot(sim, &body, p, ag.id, 1.0, 2.2)
        }
        "border" => {
            let body = ag.body.clone();
            let kd = kingdom::def();
            let ki = ag.kingdom?;
            let anchor = ag.den.and_then(|d| sim.layer.dens.get(d)).map_or(body.p, |d| d.p);
            let patrol2 = kd.patrol_m * kd.patrol_m;
            let mut pool: Vec<Pt> = kingdom::border_samples(sim, ki, &body)
                .into_iter()
                .filter(|&(faces_rival, sp)| {
                    let dx = sp[0] - anchor[0];
                    let dy = sp[1] - anchor[1];
                    !faces_rival && dx * dx + dy * dy <= patrol2
                })
                .map(|(_, sp)| sp)
                .collect();
            let nav = sim.nav.as_mut()?;
            pool.retain(|&sp| nav.can_reach(&body, body.p, sp));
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
        "forage_edge" => forage_stop(sim, i, &mut rng),
        "food" => act::find_food(sim, i).filter(|t| a.name != "forage" || !matches!(t, Target::Stash)).and_then(just),
        "water" => act::find_water(sim, i).and_then(just),
        _ => None,
    }
}

const FORAGE_COVER_M: f64 = 1.5;
const FORAGE_STEP_M: [f64; 2] = [1.0, 3.0];
const FORAGE_NUDGE_M: [f64; 2] = [1.5, 2.0];
const FORAGE_PERCH_M: f64 = 0.5;
const FORAGE_HOP_M: f64 = 1.8;
const FORAGE_STOPS: [usize; 2] = [5, 9];
const FORAGE_KINDS: [&str; 5] = ["shrub_forage", "compost", "garden_bed", "pet_bowl", "fruit_tree"];

fn forage_stop(sim: &mut Sim, i: usize, rng: &mut Rng) -> Option<(Target, Option<Vec<Pt>>)> {
    let ag = &sim.agents[i];
    let body = ag.body.clone();
    if body.t.can_fly || body.indoor.is_some() || body.z > sim.solids.ground(body.p) + FORAGE_PERCH_M {
        return None;
    }
    let anchor = ag.den.and_then(|d| sim.den_spot(d)).unwrap_or(ag.base);
    let radius = (def().roam.radius_m * (body.t.walk / 0.75).clamp(0.55, 1.65)).clamp(16.0, 58.0);
    let chaining = ag.mind.forage_left > 0 && ag.mind.activity().is_some_and(|a| a.target == "forage_edge");
    let (centre, reach) = if chaining { (body.p, FORAGE_STEP_M[1]) } else { (anchor, radius) };
    let mut cands: Vec<Pt> = sim
        .nav
        .as_mut()?
        .sample_reachable(&body, centre, reach, 16, rng)
        .into_iter()
        .filter(|&p| near_cover(sim, p, FORAGE_COVER_M) && (!chaining || geom::dist(p, body.p) >= FORAGE_STEP_M[0]))
        .map(|p| shrub_edge(sim, p, body.p))
        .collect();
    if !chaining {
        cands.extend(sim.food_things().iter().filter_map(|&k| {
            let t = &sim.things[k];
            let food = &sim.thing_def(k).food;
            (t.active
                && t.indoor.is_none()
                && (t.lid == 0 || t.tipped)
                && FORAGE_KINDS.contains(&t.kind.as_str())
                && body.t.diet.iter().any(|x| x == food)
                && geom::dist(t.p, anchor) <= radius)
                .then(|| shrub_edge(sim, t.p, body.p))
        }));
    }
    let rw = kingdom::def().risk_weight_m;
    let road_shy = matches!(body.t.kind.as_str(), "european_hedgehog" | "eurasian_badger" | "striped_skunk" | "virginia_opossum");
    let mut scored: Vec<(f64, Pt)> = cands
        .into_iter()
        .map(|p| {
            let mut sc = kingdom::spot_risk(sim, i, p) * rw + rng.range(0.0, 4.0);
            sc += if chaining { (geom::dist(p, body.p) - FORAGE_HOP_M).abs() } else { geom::dist(p, anchor) * 0.35 };
            if sim.traffic.near_lane(p, if road_shy { 4.5 } else { 3.5 }) {
                sc += if road_shy { 44.0 } else { 28.0 };
            }
            (sc, p)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let picked = scored.into_iter().take(4).find_map(|(_, p)| reachable_point(sim, &body, p))?;
    let m = &mut sim.agents[i].mind;
    m.forage_left = if chaining { m.forage_left - 1 } else { (rng.range(FORAGE_STOPS[0] as f64, FORAGE_STOPS[1] as f64 + 1.0) as u8).saturating_sub(1) };
    Some(picked)
}

fn shrub_edge(sim: &Sim, p: Pt, from: Pt) -> Pt {
    if !sim.senses.in_shrub(p) {
        return p;
    }
    let away = if geom::dist(p, from) > 0.1 { geom::norm(geom::sub(from, p)) } else { [1.0, 0.0] };
    (1..=SHRUB_EDGE_STEPS)
        .map(|k| geom::add(p, geom::mul(away, k as f64 * SHRUB_EDGE_STEP_M)))
        .find(|&q| !sim.senses.in_shrub(q))
        .map_or(p, |q| geom::add(q, geom::mul(away, SHRUB_EDGE_CLEAR_M)))
}

const SHRUB_EDGE_STEPS: usize = 16;
const SHRUB_EDGE_STEP_M: f64 = 0.25;
const SHRUB_EDGE_CLEAR_M: f64 = 0.35;

fn point_of(sim: &Sim, i: usize, t: &Target) -> Option<Pt> {
    match t {
        Target::None => None,
        Target::Point(p) | Target::Tree(p) => Some(*p),
        Target::Thing(k) => sim.things.get(*k).map(|x| x.p),
        Target::Drop(d) => sim.drops.get(*d).map(|x| x.p),
        Target::Stash => sim.agents[i].kingdom.and_then(|k| sim.kingdom_den(k)),
        Target::Inside(b) => door_of_for(sim, i, *b).map(|d| d.0),
    }
}

fn door_of_for(sim: &Sim, i: usize, b: usize) -> Option<(Pt, Pt)> {
    let doors = sim.map.buildings.get(b).map(|x| x.doors.as_slice()).unwrap_or(&[]);
    let agent_home = sim.agents.get(i).and_then(|a| a.home).and_then(|h| sim.layer.homes.get(h)).filter(|h| h.building == b);
    let home = agent_home.or_else(|| sim.building_home.get(b).copied().flatten().map(|h| &sim.layer.homes[h]));
    match home {
        Some(h) => {
            let dir = doors.iter().min_by(|x, y| geom::dist(x.p, h.door).total_cmp(&geom::dist(y.p, h.door))).map_or([0.0, 0.0], |d| d.dir);
            Some((h.door, dir))
        }
        None => doors.first().map(|d| (d.p, d.dir)),
    }
}

fn spot_inside(sim: &mut Sim, i: usize, b: usize, door: Pt) -> Option<Pt> {
    let radius = sim.agents[i].body.t.radius;
    let height = sim.agents[i].body.t.height;
    let base_z = sim.solids.building(b).map_or_else(|| sim.solids.ground(door), |idx| sim.solids.list[idx].base);
    let r_q = (radius * 20.0).round() as u32;
    let h_q = if height > 0.66 { 7 } else { (height * 10.0).round() as u32 };
    let key = (b, r_q, h_q);
    if !sim.floor_cache.contains_key(&key) {
        let built = sim.interior_level(b, base_z).and_then(|level| crate::body::indoor::Floor::new(level, radius, height));
        sim.floor_cache.insert(key, built);
    }
    let level = sim.interior_level(b, base_z)?;
    let floor = sim.floor_cache.get(&key)?.as_ref()?;
    let reach = crate::body::def().nav.snap_m;
    let from = floor.snap(door, reach)?;
    let occupied: Vec<(Pt, f64)> = sim
        .agents
        .iter()
        .enumerate()
        .filter(|&(j, a)| j != i && a.body.indoor == Some(b))
        .map(|(_, a)| (a.body.p, a.body.t.radius + radius))
        .collect();
    let taken = |p: Pt| {
        occupied.iter().any(|&(op, r)| {
            let dx = op[0] - p[0];
            let dy = op[1] - p[1];
            dx * dx + dy * dy <= r * r
        })
    };
    let sleeping = sim.agents[i].mind.activity().is_some_and(|a| a.target == "bed");
    let mut spots: Vec<Pt> = if sleeping { level.furniture.iter().filter(|f| f.kind == "bed").map(|f| f.p).collect() } else { vec![] };
    spots.sort_by(|x, y| geom::dist(*x, door).total_cmp(&geom::dist(*y, door)));
    for p in spots.into_iter().filter(|p| !taken(*p)) {
        if floor.snap(p, reach + crate::body::def().indoor.furniture_radius).is_some_and(|q| floor.connected(from, q)) {
            return Some(p);
        }
    }
    let mut rooms: Vec<Pt> = level.rooms.iter().filter_map(|r| r.rings.first()).map(|r| {
        let ring = geom::open_ring_slice(r);
        let n = ring.len().max(1) as f64;
        ring.iter().fold([0.0, 0.0], |s, q| geom::add(s, geom::mul(*q, 1.0 / n)))
    }).collect();
    rooms.sort_by(|x, y| geom::dist(*x, door).total_cmp(&geom::dist(*y, door)));
    rooms.into_iter().filter_map(|c| floor.snap(c, f64::INFINITY)).find(|q| !taken(*q) && floor.connected(from, *q))
}

pub fn go_inside(sim: &mut Sim, i: usize, b: usize) {
    let Some((door, dir)) = door_of_for(sim, i, b) else { return };
    let step = sim.agents[i].body.t.radius * 2.0 + crate::body::def().nav.cell_m;
    let p = spot_inside(sim, i, b, door).unwrap_or(geom::sub(door, geom::mul(dir, step)));
    let base = sim.solids.building(b).map_or_else(|| sim.solids.ground(p), |idx| sim.solids.list[idx].base);
    let body = &mut sim.agents[i].body;
    body.p = p;
    body.z = base;
    body.indoor = Some(b);
    body.on = None;
}

fn go_outside(sim: &mut Sim, i: usize) {
    sim.agents[i].mind.departure = None;
    let Some(b) = sim.agents[i].body.indoor else { return };
    let Some((door, dir)) = door_of_for(sim, i, b) else { return };
    let step = sim.agents[i].body.t.radius * 2.0 + crate::body::def().nav.cell_m;
    let p = geom::add(door, geom::mul(dir, step));
    let z = sim.solids.ground(p);
    let body = &mut sim.agents[i].body;
    body.p = p;
    body.z = z;
    if geom::len(dir) > 1e-4 {
        body.yaw = geom::yaw_of(dir);
    }
    body.indoor = None;
}

const EXIT_SPACING_S: f64 = 0.65;

fn wait_for_exit(sim: &mut Sim, i: usize, now: f64) -> bool {
    if sim.legacy_households {
        return false;
    }
    let a = &mut sim.agents[i];
    let Some(h) = a.home.map(|h| &sim.layer.homes[h]) else { return false };
    if a.body.indoor != Some(h.building) || a.mind.threat.is_some() || a.mind.react.is_some() || a.mind.investigate.is_some() {
        a.mind.departure = None;
        return false;
    }
    let Some(next) = sim.departures.get_mut(&(h.building, h.door.map(f64::to_bits))) else { return false };
    let at = *a.mind.departure.get_or_insert_with(|| {
        let at = next.max(now);
        *next = at + EXIT_SPACING_S;
        at
    });
    if now < at {
        return true;
    }
    a.mind.departure = None;
    false
}

pub fn think(sim: &mut Sim, i: usize, idx: &AgentIndex) {
    let now = sim.now();
    let table = &def().activity;
    let m = &sim.agents[i].mind;
    let going = m.act.filter(|_| !(m.until.is_some_and(|u| now >= u) || (m.walker.is_none() && m.until.is_none())));
    let mut exit_ready = false;
    for k in 0..table.len() {
        if !holds(sim, i, k, &table[k]) {
            continue;
        }
        if going == Some(k) {
            if table[k].name == "campaign" {
                if let Some(want) = kingdom::campaign_target_for(sim, i) {
                    let want_gait = kingdom::campaign_gait_for(sim, i);
                    let drifted = match sim.agents[i].mind.target {
                        Some(Target::Point(cur)) => geom::dist(cur, want) > 1.5,
                        _ => true,
                    };
                    let gait_changed = sim.agents[i].mind.walker.as_ref().is_some_and(|w| w.gait != want_gait);
                    if drifted || gait_changed {
                        let body = sim.agents[i].body.clone();
                        let goal = reachable_point(sim, &body, want);
                        if let Some((Target::Point(gp), _)) = goal {
                            let ag = &mut sim.agents[i];
                            ag.mind.target = Some(Target::Point(gp));
                            if let Some(w) = ag.mind.walker.as_mut() {
                                w.retarget(&ag.body, gp, want_gait);
                            } else {
                                ag.mind.walker = Some(Walker::new(gp, want_gait));
                            }
                        }
                    }
                }
            }
            return;
        }
        if !exit_ready && !matches!(table[k].target.as_str(), "home" | "bed") {
            if wait_for_exit(sim, i, now) {
                return;
            }
            exit_ready = true;
        }
        if let Some((t, path)) = target(sim, i, &table[k], idx) {
            start(sim, i, k, t, path, idx);
            return;
        }
        if matches!(table[k].target.as_str(), "border" | "food") && table[k].name != "eat" {
            sim.agents[i].mind.gave_up.insert(k, now + 60.0);
        } else if !matches!(table[k].name.as_str(), "flee" | "eat" | "drink" | "sleep") {
            sim.agents[i].mind.gave_up.insert(k, now + 15.0);
        }
    }
    let ag = &sim.agents[i];
    let wild_awake = ag.role.is_empty() && !ag.body.t.person && active_for_agent(sim.clock.sun(), &ag.body.t, ag.seed);
    let pausing = ag.mind.idle_pose.is_some() && ag.mind.walker.is_none() && ag.mind.until.is_some_and(|u| now < u);
    if wild_awake && pausing {
        return;
    }
    if let Some(k) = table.iter().position(|a| a.target == "forage_edge").filter(|_| wild_awake) {
        if let Some((t, path)) = target(sim, i, &table[k], idx) {
            start(sim, i, k, t, path, idx);
            return;
        }
        let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
        let body = sim.agents[i].body.clone();
        let nudge = (0..8).find_map(|_| {
            let a = rng.range(0.0, std::f64::consts::TAU);
            let r = rng.range(FORAGE_NUDGE_M[0], FORAGE_NUDGE_M[1]);
            reachable_point(sim, &body, [body.p[0] + a.cos() * r, body.p[1] + a.sin() * r])
        });
        if let Some((t, path)) = nudge {
            sim.agents[i].mind.forage_left = 0;
            start(sim, i, k, t, path, idx);
            return;
        }
        let pose = if rng.chance(0.5) { "sniff" } else { "eat" };
        let m = &mut sim.agents[i].mind;
        m.act = Some(k);
        m.walker = None;
        m.target = None;
        m.forage_left = 0;
        m.idle_pose = Some(pose);
        m.until = Some(now + rng.range(6.0, 12.0));
        return;
    }
    sim.agents[i].mind.act = None;
}

pub(crate) fn start_roam_to(sim: &mut Sim, i: usize, goal: Pt) -> bool {
    let Some(k) = def().activity.iter().position(|a| a.name == "roam") else { return false };
    let m = &mut sim.agents[i].mind;
    m.act = Some(k);
    m.until = None;
    m.idle_pose = None;
    m.walker = Some(Walker::new(goal, Gait::Walk));
    m.target = Some(Target::Point(goal));
    true
}

fn start(sim: &mut Sim, i: usize, k: usize, t: Target, path: Option<Vec<Pt>>, idx: &AgentIndex) {
    let a = &def().activity[k];
    sim.agents[i].sheltered = false;
    sim.agents[i].mind.idle_pose = None;
    let inside_now = matches!(t, Target::Inside(b) if sim.agents[i].body.indoor == Some(b));
    if !inside_now && sim.agents[i].body.indoor.is_some() {
        go_outside(sim, i);
    }
    let mut gait = if a.name == "campaign" {
        kingdom::campaign_gait_for(sim, i)
    } else {
        Gait::parse(&a.gait).unwrap_or(Gait::Walk)
    };
    let goal = point_of(sim, i, &t);
    let d = goal.map_or(0.0, |g| geom::dist(sim.agents[i].body.p, g));
    let ag = &sim.agents[i];
    if !ag.body.t.person && ag.role.is_empty() && gait == Gait::Walk {
        let wary = ag.mind.aware.iter().any(|(&id, &w)| {
            w >= 0.45 && sim.agents.get(id as usize).is_some_and(|o| o.body.t.person || o.role == "dog")
        });
        if wary && matches!(a.name.as_str(), "roam" | "eat" | "border_walk") {
            gait = Gait::Sneak;
        } else if (is_squirrel(&ag.body.t.kind) && ag.vitals.stamina > 0.45 && matches!(a.name.as_str(), "roam" | "eat" | "drink"))
            || (matches!(ag.body.t.kind.as_str(), "red_fox" | "stone_marten") && d > 24.0 && ag.vitals.stamina > 0.6 && matches!(a.name.as_str(), "roam" | "border_walk"))
        {
            gait = Gait::Run;
        }
    } else if ag.role == "cat" && sim.clock.dark() && gait == Gait::Walk && a.name == "roam" {
        if ag.mind.aware.iter().any(|(&id, &w)| w >= 0.35 && sim.agents.get(id as usize).is_some_and(|o| !o.body.t.person)) {
            gait = Gait::Sneak;
        }
    }
    let name = sim.agents[i].name.clone();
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
    if !(was_same && d < 1.5) {
        sim.note(format!("{name}: {} ({d:.0} m)", a.name));
    }
    if inside_now {
        arrive(sim, i, idx);
    }
}

fn pick_idle_pose(sim: &Sim, i: usize, act: &Activity, t: &Option<Target>, rng: &mut Rng, idx: &AgentIndex) -> Option<&'static str> {
    let ag = &sim.agents[i];
    if ag.body.t.person {
        return match act.name.as_str() {
            "chat" => {
                let p = ag.body.p;
                let mut has_buddy = false;
                idx.for_each_within(p, 2.6, None, |j| {
                    if !has_buddy && j != i {
                        let o = &sim.agents[j];
                        if o.body.t.person && geom::dist(o.body.p, p) <= 2.6 {
                            has_buddy = true;
                        }
                    }
                });
                if has_buddy {
                    None
                } else if rng.chance(0.55) {
                    Some("phone")
                } else {
                    Some("look")
                }
            }
            "stroll" | "errand" | "shop" | "bins" => {
                let roll = rng.f();
                if roll < 0.25 {
                    Some("look")
                } else if roll < 0.42 {
                    Some("phone")
                } else {
                    None
                }
            }
            _ => None,
        };
    }
    if act.name == "eat" {
        if let Some(Target::Thing(k)) = t {
            if ag.body.t.dig && sim.thing_defs.get(*k).is_some_and(|td| td.dig) {
                return Some("dig");
            }
        }
        return None;
    }
    if act.name == "roam" {
        if ag.role == "cat" {
            let roll = rng.f();
            return if !sim.clock.dark() && roll < 0.30 {
                Some("lie")
            } else if roll < 0.55 {
                Some("groom")
            } else if roll < 0.80 {
                Some("sit")
            } else {
                Some("look")
            };
        }
        let roll = rng.f();
        return if is_squirrel(&ag.body.t.kind) || matches!(ag.body.t.kind.as_str(), "raccoon" | "red_fox") {
            if roll < 0.25 {
                Some("groom")
            } else if roll < 0.52 {
                Some("look")
            } else if roll < 0.72 {
                Some("sit")
            } else {
                None
            }
        } else if roll < 0.35 {
            Some("look")
        } else if roll < 0.55 {
            Some("sit")
        } else {
            None
        };
    }
    if act.name == "border_walk" {
        return if rng.chance(0.55) { Some("look") } else { None };
    }
    if act.target == "forage_edge" {
        let roll = rng.f();
        return Some(if roll < 0.45 {
            "sniff"
        } else if roll < 0.75 && ag.body.t.dig {
            "dig"
        } else {
            "eat"
        });
    }
    None
}

pub fn face_away_from_wall(sim: &mut Sim, i: usize) {
    let a = &sim.agents[i];
    if !a.body.t.person || a.body.indoor.is_some() {
        return;
    }
    let p = a.body.p;
    let z = a.body.z + a.body.t.height * 0.72;
    let cur_yaw = a.body.yaw;
    let ahead = geom::add(p, geom::mul(geom::heading(cur_yaw), 3.4));
    if sim.solids.clear(p, z, ahead, z, None) > 0.0 {
        return;
    }
    let mut best: Option<(f64, f64, f64)> = None;
    for step in 1..16 {
        let ang = cur_yaw + std::f64::consts::TAU * (step as f64) / 16.0;
        let dir = geom::heading(ang);
        let far = geom::add(p, geom::mul(dir, 4.6));
        let mid = geom::add(p, geom::mul(dir, 2.4));
        let cone_clear = [ang - 0.4, ang + 0.4].into_iter().all(|a2| {
            let probe = geom::add(p, geom::mul(geom::heading(a2), 2.2));
            sim.solids.clear(p, z, probe, z, None) > 0.0
        });
        let score = if sim.solids.clear(p, z, far, z, None) > 0.0 {
            if cone_clear { 3.0 } else { 2.0 }
        } else if sim.solids.clear(p, z, mid, z, None) > 0.0 {
            1.0
        } else {
            0.0
        };
        let turn = geom::angle_gap(ang, cur_yaw).abs();
        if score > 0.0
            && best.is_none_or(|(bs, bt, _)| score > bs || ((score - bs).abs() < 1e-6 && turn < bt))
        {
            best = Some((score, turn, ang));
        }
    }
    if let Some((_, _, yaw)) = best {
        sim.agents[i].body.yaw = yaw;
    }
}

fn arrive(sim: &mut Sim, i: usize, idx: &AgentIndex) {
    let now = sim.now();
    let Some(a) = sim.agents[i].mind.activity() else {
        if let Some(Target::Inside(b)) = sim.agents[i].mind.target {
            let far_door = door_of_for(sim, i, b).map(|d| d.0).filter(|&dp| geom::dist(sim.agents[i].body.p, dp) > 2.8);
            if let Some(door) = far_door {
                sim.agents[i].mind.walker = Some(Walker::new(door, Gait::Run));
                return;
            }
            go_inside(sim, i, b);
            sim.agents[i].mind.target = None;
        }
        return;
    };
    let t = sim.agents[i].mind.target.clone();
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let mut stay = if a.name == "roam" && is_squirrel(&sim.agents[i].body.t.kind) {
        rng.range(6.0, 22.0)
    } else {
        rng.range(a.secs[0], a.secs[1])
    };
    sim.agents[i].mind.idle_pose = pick_idle_pose(sim, i, a, &t, &mut rng, idx);
    if a.name == "chat" {
        let p = sim.agents[i].body.p;
        let mut best: Option<(f64, Pt)> = None;
        idx.for_each_within(p, 2.6, None, |j| {
            if j == i {
                return;
            }
            let o = &sim.agents[j];
            if !o.body.t.person {
                return;
            }
            let d = geom::dist(o.body.p, p);
            if d <= 2.6 && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, o.body.p));
            }
        });
        if let Some((_, bp)) = best {
            sim.agents[i].body.yaw = geom::yaw_of(geom::sub(bp, p));
        } else {
            face_away_from_wall(sim, i);
        }
    } else {
        face_away_from_wall(sim, i);
    }
    match (a.target.as_str(), t) {
        ("food", Some(Target::Thing(k))) if a.name == "forage" => {
            if !act::carry_from_thing(sim, i, k) {
                stay = 0.0;
            }
        }
        ("food", Some(Target::Thing(k))) => {
            if !act::eat(sim, i, k) {
                stay = 0.0;
            } else if sim.agents[i].kingdom.is_some() && sim.things[k].food > 0 && sim.agents[i].vitals.hunger < 0.72 {
                let _ = act::carry_from_thing(sim, i, k);
            }
        }
        (_, Some(Target::Drop(d))) if a.name == "forage" => {
            if !act::carry_from_drop(sim, i, d) {
                stay = 0.0;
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
            if let Some(k) = sim.agents[i].kingdom {
                kingdom::stash_food(sim, i, act::StashAt::Seat(k));
            }
        }
        ("campaign", _) => {
            if sim.agents[i].cargo > 0 {
                if let Some(k) = sim.agents[i].kingdom {
                    kingdom::stash_food(sim, i, act::StashAt::Seat(k));
                }
            } else if let Some(rival) = kingdom::rival_stash_near(sim, i) {
                let _ = kingdom::raid_stash(sim, i, rival);
            }
        }
        ("border", _) => {}
        ("rally", _) => {
            sim.agents[i].mind.rally = None;
        }
        ("water", _) => {
            sim.agents[i].vitals.drink();
            let s = format!("{} drinks", sim.agents[i].name);
            sim.note(s);
        }
        ("den", _) if matches!(a.name.as_str(), "flee" | "sleep") => {
            if a.name == "flee" {
                stay = (sim.agents[i].mind.hide_until - now).max(stay);
            }
            let p = sim.agents[i].body.p;
            let underground = sim.solids.in_burrow(p, sim.agents[i].body.z)
                || sim.agents[i].body.z < sim.solids.ground(p) - 0.25;
            let elevated = sim.agents[i].dens.iter().any(|&di| {
                sim.layer.dens.get(di).is_some_and(|den| {
                    geom::dist(den.p, p) <= 2.5 && den.z.is_finite() && den.z > sim.solids.ground(den.p) + 0.8
                })
            });
            sim.agents[i].sheltered = underground || elevated || (kingdom::at_concealed_den(sim, i) && (a.name == "flee" || (sim.agents[i].seed % 100) < 55));
        }
        ("meet", _) => {
            sim.agents[i].next_gather = now + 6.0 * Clock::hour_secs();
            if let Some(k) = sim.agents[i].kingdom.filter(|&k| k < sim.kingdoms.len()) {
                let mult = if kingdom::ruler_nearby(sim, i) { 1.4 } else { 1.0 };
                sim.agents[i].mind.nerve = (sim.agents[i].mind.nerve + kingdom::def().greet_nerve * mult).min(1.0);
                let kin_here = kingdom::pack_allies(sim, i) >= 1;
                let fresh = sim.kingdoms[k].last_gather_at.is_none_or(|t| now - t >= 1800.0);
                let ruler_awake = kingdom::ruler_of(sim, k).is_some_and(|r| r.present && !r.sheltered && !kingdom::is_asleep(sim, r.id as usize));
                let led_here = !ruler_awake || sim.agents[i].rank == kingdom::Rank::Ruler || kingdom::ruler_nearby(sim, i);
                if kin_here && fresh && led_here {
                    sim.kingdoms[k].gatherings += 1;
                    sim.kingdoms[k].last_gather_at = Some(now);
                    let kname = kingdom::name_of(&sim.layer, k).to_string();
                    if ruler_awake {
                        let rname = kingdom::ruler_of(sim, k).map_or_else(|| sim.agents[i].name.clone(), |r| r.name.clone());
                        kingdom::chronicle(sim, "gather", format!("{rname} gathers {kname} at the den"));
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
                        kingdom::chronicle(sim, "gather", format!("{lead} leads {kname}'s gathering at the den"));
                    }
                }
            }
        }
        (_, Some(Target::Inside(b))) => go_inside(sim, i, b),
        _ => {}
    }
    if sim.agents[i].body.t.person
        && sim.agents[i].body.indoor.is_none()
        && matches!(a.name.as_str(), "shop" | "errand" | "bench_sit")
    {
        let p = sim.agents[i].body.p;
        let near_food = a.name == "bench_sit"
            || sim.open_stores.iter().any(|s| s.food && geom::dist(s.door, p) <= 4.5);
        let max_crumbs = (kingdom::def().max_drops / 2).max(4);
        if near_food
            && sim.drops.len() < max_crumbs
            && rng.chance(0.16)
            && !sim.traffic.near_lane(p, 2.5)
            && sim.drops.iter().all(|d| geom::dist(d.p, p) >= 12.0)
        {
            let off = geom::mul(geom::heading(sim.agents[i].body.yaw + 1.2), 0.7);
            let dp = geom::add(p, off);
            let dz = sim.solids.ground(dp);
            sim.drops.push(kingdom::Dropped {
                kind: crate::world::CargoKind::Food,
                p: dp,
                z: dz,
                kcal: 65.0,
                item: "scraps".into(),
                at: now,
                owner: None,
                by: None,
            });
        }
    }
    if a.away {
        let hour = sim.clock.hour();
        let end = if sim.agents[i].body.t.person {
            let act_idx = sim.agents[i].mind.act.unwrap_or(0);
            human_activity_window(sim.agents[i].seed, &sim.agents[i].role, a, sim.clock.day(), act_idx)
                .map_or(stay, |w| secs_until_hour(hour, w[1]))
        } else {
            let shifted_h = (hour + chronotype_h(sim.agents[i].seed)).rem_euclid(24.0);
            a.hours.map_or(stay, |w| secs_until_hour(shifted_h, w[1]))
        };
        sim.agents[i].present = false;
        stay = end;
    } else if a.when == "hours" && a.pose != "sleep" {
        if let Some(act_idx) = sim.agents[i].mind.act {
            let cool = stay + rng.range(900.0, 2100.0);
            sim.agents[i].mind.gave_up.insert(act_idx, now + cool);
        }
    }
    let m = &mut sim.agents[i].mind;
    m.walker = None;
    m.until = Some(now + stay);
}

pub fn away(sim: &mut Sim, i: usize) {
    if sim.agents[i].mind.until.is_some_and(|u| sim.now() >= u) {
        let a = &mut sim.agents[i];
        a.present = true;
        a.mind.act = None;
        a.mind.until = None;
        a.mind.next_think = 0.0;
    }
}

pub fn intent(sim: &mut Sim, i: usize, nav: &mut Nav, idx: &AgentIndex, dt: f64) -> Intent {
    let now = sim.now();
    if now < sim.agents[i].mind.defence_until {
        return Intent::default();
    }
    let tending = sim.agents[i].mind.react.as_ref().is_some_and(|r| matches!(r.does.as_str(), "wait" | "settle" | "bring") && now < r.until);
    if tending {
        sim.agents[i].mind.investigate = None;
    }
    if let Some((inv_p, inv_in, until)) = sim.agents[i].mind.investigate {
        if now >= until {
            let m = &mut sim.agents[i].mind;
            m.investigate = None;
            m.walker = None;
            m.act = None;
            m.target = None;
            m.until = None;
            m.next_think = 0.0;
        } else if inv_in.is_none() && sim.agents[i].body.indoor.is_some() {
            go_outside(sim, i);
            let m = &mut sim.agents[i].mind;
            m.act = None;
            m.target = None;
            m.until = None;
            m.walker = None;
            return Intent::default();
        } else {
            let me_p = sim.agents[i].body.p;
            let to = geom::sub(inv_p, me_p);
            let dist = geom::len(to);
            if dist <= 2.2 {
                if dist > 0.05 {
                    sim.agents[i].body.yaw = geom::yaw_of(to);
                }
                sim.agents[i].mind.investigate = Some((inv_p, inv_in, until.min(now + 2.5)));
                return Intent::default();
            }
            if sim.agents[i].body.indoor.is_some() {
                return Intent { dir: geom::norm(to), gait: Some(Gait::Walk), jump: false, drop: false, enter: true };
            }
            let mut w = sim.agents[i].mind.walker.take().unwrap_or_else(|| Walker::new(inv_p, Gait::Walk));
            w.retarget(&sim.agents[i].body, inv_p, Gait::Walk);
            let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
            let res = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
            if w.failed {
                let m = &mut sim.agents[i].mind;
                m.investigate = None;
                m.walker = None;
                m.act = None;
                m.target = None;
                m.until = None;
                m.next_think = 0.0;
            } else {
                sim.agents[i].mind.walker = Some(w);
                if let Some(it) = res {
                    return it;
                }
            }
        }
    }
    if let Some(r) = sim.agents[i].mind.react.clone() {
        if let Some(it) = react(sim, i, &r, nav, dt) {
            return it;
        }
        if matches!(r.does.as_str(), "greet" | "chat") {
            sim.agents[i].mind.greet_until = now + kingdom::def().greet_cooldown_s;
        }
        sim.agents[i].mind.react = None;
        sim.agents[i].mind.chase = None;
    }
    if sim.agents[i].body.t.can_fly && sim.agents[i].body.indoor.is_none() {
        let fleeing = sim.agents[i].mind.threat.is_some();
        if let Some(gp) = sim.agents[i].mind.target.as_ref().and_then(|t| point_of(sim, i, t)) {
            let b = &sim.agents[i].body;
            let to = geom::sub(gp, b.p);
            let dist = geom::len(to);
            let in_flight = b.mode == Mode::Fly;
            if (fleeing && dist > 2.5) || in_flight || dist > 6.0 {
                let dir = if dist > 0.2 { geom::norm(to) } else { [0.0, 0.0] };
                if !in_flight && (fleeing || dist > 6.0) {
                    return Intent { dir, gait: Some(Gait::Run), jump: true, drop: false, enter: false };
                }
                if in_flight {
                    let drop = dist <= 3.5;
                    let climb = dist > 5.0 && b.z < sim.solids.ground(b.p) + 3.5;
                    return Intent { dir, gait: Some(Gait::Run), jump: climb, drop, enter: false };
                }
            }
            if dist <= 2.5 && b.mode == Mode::Ground && sim.agents[i].mind.until.is_none() {
                sim.agents[i].mind.walker = None;
                arrive(sim, i, idx);
                return Intent::default();
            }
        } else if sim.agents[i].body.mode == Mode::Fly {
            return Intent { dir: [0.0, 0.0], gait: Some(Gait::Run), jump: false, drop: true, enter: false };
        }
    }
    if sim.agents[i].role == "dog" && now >= sim.agents[i].mind.hide_until && sim.agents[i].mind.activity().is_some_and(|a| matches!(a.name.as_str(), "walk_dog_am" | "walk_dog_pm")) {
        if let Some(h_idx) = sim.agents[i].home {
            if let Some(ow_i) = outdoor_walk_owner(sim, h_idx) {
                let heel = dog_heel_spot(&sim.agents[ow_i]);
                let ow_speed = sim.agents[ow_i].body.speed;
                let me_p = sim.agents[i].body.p;
                let dist = geom::dist(me_p, heel);
                if dist <= 2.2 && ow_speed < 0.1 {
                    sim.agents[i].mind.idle_pose = Some("sniff");
                    sim.agents[i].mind.until = Some(now + 2.0);
                    return Intent::default();
                }
                sim.agents[i].mind.idle_pose = None;
                let gait = if dist > DOG_CATCH_UP_M { Gait::Run } else { Gait::Walk };
                let mut w = sim.agents[i].mind.walker.take().unwrap_or_else(|| Walker::new(heel, gait));
                w.retarget(&sim.agents[i].body, heel, gait);
                let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
                let res = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
                if !w.failed {
                    sim.agents[i].mind.walker = Some(w);
                    if let Some(it) = res {
                        return it;
                    }
                }
            }
        }
    }
    if let Some(Target::Tree(tp)) = sim.agents[i].mind.target {
        if sim.agents[i].role == "cat" && sim.agents[i].mind.threat.is_none() {
            sim.agents[i].mind.target = None;
        } else {
            let b = &sim.agents[i].body;
            let in_tree = (b.on.is_some_and(|k| matches!(sim.solids.get(k).owner, crate::body::solids::Owner::Tree(_)))
                || matches!(b.mode, Mode::Climb { solid, .. } if {
                    let s = sim.solids.get(solid);
                    matches!(s.owner, crate::body::solids::Owner::Tree(_)) && b.z >= s.top - 0.15
                }))
                && b.z > sim.solids.ground(b.p) + 1.2;
            if in_tree {
                if let Some(tid) = sim.agents[i].mind.threat {
                    if let Some(th) = sim.agents.get(tid as usize) {
                        let to = geom::sub(th.body.p, sim.agents[i].body.p);
                        if geom::len(to) > 0.1 {
                            sim.agents[i].body.yaw = geom::yaw_of(to);
                        }
                    }
                    if now >= sim.agents[i].next_call {
                        let s = &crate::senses::def().sound;
                        let a = &sim.agents[i];
                        let db = s.vocal.get(&a.body.t.kind).copied().unwrap_or(s.vocal["default"]);
                        let cue = crate::world::vocal_cue(&a.body.t.kind);
                        let n = Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Alarm, a.kingdom, Some(tid), cue);
                        sim.agents[i].next_call = now + 8.0;
                        sim.noises.push_back(n);
                    }
                }
                if sim.agents[i].mind.until.is_none() {
                    sim.agents[i].mind.walker = None;
                    arrive(sim, i, idx);
                    if sim.agents[i].mind.threat.is_some() {
                        sim.agents[i].mind.idle_pose = Some("look");
                    }
                }
                return Intent::default();
            }
            if matches!(b.mode, Mode::Climb { up: true, .. }) {
                let dir = geom::norm(geom::sub(tp, b.p));
                let dir = if geom::len(dir) > 0.0 { dir } else { geom::heading(b.yaw) };
                return Intent { dir, gait: Some(Gait::Walk), jump: true, drop: false, enter: false };
            }
        }
    }
    if let Mode::Climb { solid, normal, .. } = sim.agents[i].body.mode {
        let on_tree = sim.solids.list.get(solid).is_some_and(|s| matches!(s.owner, crate::body::solids::Owner::Tree(_)));
        if on_tree && !matches!(sim.agents[i].mind.target, Some(Target::Tree(_))) {
            let low = sim.agents[i].body.z <= sim.solids.ground(sim.agents[i].body.p) + 2.5;
            return Intent { dir: normal, gait: Some(Gait::Run), jump: false, drop: low, enter: false };
        }
    }
    let Some(mut w) = sim.agents[i].mind.walker.take() else { return Intent::default() };
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    match w.intent(&sim.agents[i].body, nav, dt, &mut rng) {
        Some(mut it) => {
            let b = &sim.agents[i].body;
            let fleeing = sim.agents[i].mind.threat.is_some();
            if !fleeing && b.indoor.is_none() && b.mode == Mode::Ground && geom::len(it.dir) > 0.0 {
                let on_lane = sim.traffic.near_lane(b.p, 2.2);
                if b.t.person || sim.agents[i].role == "dog" {
                    if !on_lane
                        && sim.traffic.lane_threat(b.p, 4.2, 22.0)
                        && sim.traffic.near_lane(geom::add(b.p, geom::mul(it.dir, 1.6)), 2.2)
                    {
                        sim.agents[i].mind.walker = Some(w);
                        return Intent::default();
                    }
                    if on_lane && sim.traffic.lane_threat(b.p, 3.8, 18.0) && sim.agents[i].vitals.can_run() {
                        it.gait = Some(Gait::Run);
                    }
                } else if sim.traffic.lane_threat(b.p, 3.8, 32.0) {
                    if on_lane {
                        it.gait = Some(Gait::Run);
                    } else if sim.traffic.near_lane(geom::add(b.p, geom::mul(it.dir, 1.6)), 2.2) {
                        sim.agents[i].mind.walker = Some(w);
                        return Intent::default();
                    }
                } else if on_lane && sim.agents[i].vitals.stamina > 0.25 {
                    it.gait = Some(Gait::Run);
                }
            }
            if !fleeing && b.indoor.is_none() && b.mode == Mode::Ground && geom::len(it.dir) > 0.0 {
                let me_p = b.p;
                let me_r = b.t.radius;
                let me_person = b.t.person;
                let search_r = if me_person { 5.5 } else { me_r + 1.4 };
                let mut push = [0.0, 0.0];
                let mut recoil_stop = false;
                idx.for_each_within(me_p, search_r, None, |j| {
                    if j == i {
                        return;
                    }
                    let o = &sim.agents[j];
                    if !o.present || o.sheltered || o.body.indoor.is_some() || o.vitals.health <= 0.0 {
                        return;
                    }
                    let dx = me_p[0] - o.body.p[0];
                    let dy = me_p[1] - o.body.p[1];
                    let d2 = dx * dx + dy * dy;
                    if d2 <= 1e-6 {
                        return;
                    }
                    let d = d2.sqrt();
                    if me_person && !o.body.t.person && o.role.is_empty() {
                        let is_skunk = o.body.t.kind.contains("skunk");
                        let avoid_r = if is_skunk { 5.5 } else { 3.2 };
                        if d < avoid_r {
                            let w_sep = (1.0 - d / avoid_r) * if is_skunk { 1.45 } else { 0.85 };
                            push[0] += (dx / d) * w_sep;
                            push[1] += (dy / d) * w_sep;
                            if is_skunk && d < 3.5 && geom::dot(it.dir, [-dx / d, -dy / d]) > 0.35 {
                                recoil_stop = true;
                            }
                        }
                        return;
                    }
                    let min_sep = me_r + o.body.t.radius + 0.48;
                    if d < min_sep {
                        let w_sep = (1.0 - d / min_sep) * 0.45;
                        push[0] += (dx / d) * w_sep;
                        push[1] += (dy / d) * w_sep;
                    }
                });
                let mut mound_avoid = false;
                if me_person {
                    let avoid_r = 2.6;
                    for db in &sim.solids.den_burrows {
                        if db.is_box {
                            continue;
                        }
                        let mut nearest_p: Option<(f64, Pt)> = None;
                        let mid = geom::lerp(db.mouth, db.chamber, 0.5);
                        for q in [db.mouth, mid, db.chamber]
                            .into_iter()
                            .chain(db.holes.iter().map(|&(hp, _)| hp))
                        {
                            let d = geom::dist(me_p, q);
                            if d < avoid_r && nearest_p.is_none_or(|(bd, _)| d < bd) {
                                nearest_p = Some((d, q));
                            }
                        }
                        if let Some((d, mp)) = nearest_p {
                            mound_avoid = true;
                            if d > 1e-4 {
                                let away = [(me_p[0] - mp[0]) / d, (me_p[1] - mp[1]) / d];
                                let k = 1.0 - d / avoid_r;
                                let into = geom::dot(it.dir, [-away[0], -away[1]]);
                                if into > 0.0 {
                                    let p0 = geom::perp(away);
                                    let side = if geom::dot(p0, it.dir).abs() > 0.05 {
                                        if geom::dot(p0, it.dir) >= 0.0 { 1.0 } else { -1.0 }
                                    } else if (sim.agents[i].id & 1) == 0 {
                                        1.0
                                    } else {
                                        -1.0
                                    };
                                    let tang = geom::mul(p0, side);
                                    let w_out = (into + 0.35) * (0.8 + k * 1.4);
                                    let w_tan = 0.9 + k * 1.1;
                                    push[0] += away[0] * w_out + tang[0] * w_tan;
                                    push[1] += away[1] * w_out + tang[1] * w_tan;
                                } else {
                                    let w_sep = k * 1.2;
                                    push[0] += away[0] * w_sep;
                                    push[1] += away[1] * w_sep;
                                }
                            } else {
                                let side = geom::perp(db.facing);
                                push[0] += side[0] * 1.8;
                                push[1] += side[1] * 1.8;
                            }
                        }
                    }
                }
                let cand_dir = if recoil_stop {
                    let plen = geom::len(push);
                    if plen > 1e-4 { geom::mul(push, 1.0 / plen) } else { [0.0, 0.0] }
                } else {
                    let plen = geom::len(push);
                    if plen > 0.0 {
                        let cap = plen.min(if mound_avoid { 1.8 } else if me_person { 0.95 } else { 0.45 });
                        let blended = geom::add(it.dir, geom::mul(push, cap / plen));
                        let blen = geom::len(blended);
                        if blen > 0.1 { geom::mul(blended, 1.0 / blen) } else { it.dir }
                    } else {
                        it.dir
                    }
                };
                if geom::len(cand_dir) > 0.0 && me_person && geom::len(push) > 0.0 {
                    let pz = b.z + 0.6;
                    if sim.solids.clear(me_p, pz, geom::add(me_p, geom::mul(cand_dir, 1.2)), pz, None) > 0.0 {
                        it.dir = if recoil_stop { geom::mul(cand_dir, 0.5) } else { cand_dir };
                    } else {
                        let perp = geom::perp(cand_dir);
                        let t_a = perp;
                        let t_b = geom::mul(perp, -1.0);
                        if sim.solids.clear(me_p, pz, geom::add(me_p, geom::mul(t_a, 1.2)), pz, None) > 0.0 {
                            it.dir = if recoil_stop { geom::mul(t_a, 0.5) } else { t_a };
                        } else if sim.solids.clear(me_p, pz, geom::add(me_p, geom::mul(t_b, 1.2)), pz, None) > 0.0 {
                            it.dir = if recoil_stop { geom::mul(t_b, 0.5) } else { t_b };
                        } else {
                            it.dir = [0.0, 0.0];
                        }
                    }
                    if recoil_stop {
                        it.gait = Some(Gait::Walk);
                    }
                } else {
                    it.dir = if recoil_stop {
                        it.gait = Some(Gait::Walk);
                        geom::mul(cand_dir, 0.5)
                    } else {
                        cand_dir
                    };
                }
            }
            sim.agents[i].mind.walker = Some(w);
            it
        }
        None if w.failed => {
            if let Some(Target::Inside(b)) = sim.agents[i].mind.target {
                let is_home = sim.agents[i].home.is_some_and(|h| sim.layer.homes[h].building == b);
                let wants_sleep = sim.agents[i].mind.activity().is_some_and(|a| a.pose == "sleep");
                let near_home = door_of_for(sim, i, b).is_some_and(|(dp, _)| geom::dist(sim.agents[i].body.p, dp) <= 10.0);
                if is_home && (wants_sleep || near_home) {
                    go_inside(sim, i, b);
                    arrive(sim, i, idx);
                    return Intent::default();
                }
            }
            face_away_from_wall(sim, i);
            let act_name = sim.activity_named(i);
            let urgent = matches!(act_name, "campaign" | "rally");
            let s = format!("{} gives up on {act_name}", sim.agents[i].name);
            sim.note(s);
            let rest = if urgent { [2.0, 4.0] } else { def().roam.rest_s };
            let retry = if urgent { 8.0 } else { def().roam.retry_s };
            let m = &mut sim.agents[i].mind;
            if let Some(a) = m.act.take() {
                m.gave_up.insert(a, now + retry);
            }
            m.target = None;
            m.until = Some(now + rng.range(rest[0], rest[1]));
            Intent::default()
        }
        None => {
            if let Some(Target::Tree(tp)) = sim.agents[i].mind.target {
                let b = &sim.agents[i].body;
                let on_tree = b.on.is_some_and(|k| matches!(sim.solids.get(k).owner, crate::body::solids::Owner::Tree(_)));
                if !on_tree && matches!(b.mode, Mode::Ground | Mode::Air) && w.tries < 60 {
                    let dir = geom::norm(geom::sub(tp, b.p));
                    if geom::len(dir) > 0.05 {
                        w.tries += 1;
                        let gait = w.gait;
                        sim.agents[i].mind.walker = Some(w);
                        return Intent { dir, gait: Some(gait), jump: true, drop: false, enter: false };
                    }
                }
            }
            arrive(sim, i, idx);
            Intent::default()
        }
    }
}

fn emit_dog_bark(sim: &mut Sim, i: usize, target_id: Option<u32>) {
    let now = sim.now();
    if now < sim.agents[i].next_call {
        return;
    }
    let s = &crate::senses::def().sound;
    let db = s.vocal.get("dog").copied().unwrap_or(85.0);
    let a = &sim.agents[i];
    let close = target_id.and_then(|t| sim.agents.get(t as usize)).is_some_and(|o| geom::dist(o.body.p, a.body.p) <= super::perceive::DOG_CLOSE_M);
    let n = Noise::new(a.body.p, a.body.indoor, db, now, a.id, NoiseKind::Alarm, a.kingdom, target_id, "bark");
    sim.agents[i].next_call = now + if close { DOG_CLOSE_BARK_S } else { 7.0 };
    sim.noises.push_back(n);
}

fn tend_den(sim: &mut Sim, i: usize, r: &Reaction, nav: &mut Nav, dt: f64) -> Option<Intent> {
    if sim.now() > r.until {
        return None;
    }
    let di = sim.agents[i].den?;
    let den = sim.layer.dens.get(di)?;
    let me = sim.agents[i].body.p;
    let fl = geom::len(den.facing);
    let f = if fl > 1e-4 { geom::mul(den.facing, 1.0 / fl) } else { [1.0, 0.0] };
    let goal = if r.does == "wait" {
        let front = geom::add(den.p, geom::mul(f, WAIT_AHEAD_M));
        let side = geom::mul(geom::perp(f), WAIT_SIDE_M);
        let (a, b) = (geom::add(front, side), geom::sub(front, side));
        if geom::dist(me, a) <= geom::dist(me, b) { a } else { b }
    } else {
        den.p
    };
    let gap = if r.does == "wait" { WAIT_GAP_M } else { 0.4 };
    if geom::dist(me, goal) > gap {
        let mut w = sim.agents[i].mind.walker.take().filter(|w| geom::dist(w.goal, goal) <= 0.5).unwrap_or_else(|| Walker::new(goal, Gait::Walk));
        w.retarget(&sim.agents[i].body, goal, Gait::Walk);
        let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
        let res = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
        if w.failed {
            sim.agents[i].mind.walker = None;
            return Some(Intent::default());
        }
        sim.agents[i].mind.walker = Some(w);
        return Some(res.unwrap_or_default());
    }
    sim.agents[i].mind.walker = None;
    if r.does == "settle" && !sim.agents[i].doing.is_some_and(|(n, _)| n == "curl") {
        act::begin_action(sim, i, "curl");
    }
    let look_at = if r.does == "wait" { sim.agents.get(r.at as usize).filter(|o| o.present).map(|o| o.body.p) } else { Some(sim.layer.dens[di].p) };
    if let Some(t) = look_at {
        let to = geom::sub(t, me);
        if geom::len(to) > 1e-3 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
    }
    Some(Intent::default())
}

fn bring_to(sim: &mut Sim, i: usize, r: &Reaction, nav: &mut Nav, dt: f64) -> Option<Intent> {
    let j = r.at as usize;
    if sim.now() > r.until || !sim.agents.get(j).is_some_and(|o| o.present) {
        return None;
    }
    let (me, them) = (sim.agents[i].body.p, sim.agents[j].body.p);
    let to = geom::sub(them, me);
    if geom::len(to) <= BRING_STOP_M + sim.agents[j].body.t.radius {
        sim.agents[i].mind.walker = None;
        sim.agents[i].body.yaw = geom::yaw_of(to);
        return Some(Intent::default());
    }
    let gait = if geom::len(to) > BRING_RUN_M { Gait::Run } else { Gait::Walk };
    let mut w = sim.agents[i].mind.walker.take().unwrap_or_else(|| Walker::new(them, gait));
    w.retarget(&sim.agents[i].body, them, gait);
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let res = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
    if w.failed {
        sim.agents[i].mind.walker = None;
        return Some(Intent { dir: geom::norm(to), gait: Some(gait), jump: false, drop: false, enter: false });
    }
    sim.agents[i].mind.walker = Some(w);
    Some(res.unwrap_or_default())
}

const BRING_STOP_M: f64 = 1.1;
const DOG_CLOSE_BARK_S: f64 = 2.0;
const BRING_RUN_M: f64 = 5.0;

const WAIT_AHEAD_M: f64 = 0.45;
const WAIT_SIDE_M: f64 = 0.8;
const WAIT_GAP_M: f64 = 0.35;

fn react(sim: &mut Sim, i: usize, r: &Reaction, nav: &mut Nav, dt: f64) -> Option<Intent> {
    if matches!(r.does.as_str(), "wait" | "settle") {
        return tend_den(sim, i, r, nav, dt);
    }
    if r.does == "bring" {
        return bring_to(sim, i, r, nav, dt);
    }
    let j = r.at as usize;
    if !sim.agents.get(j).is_some_and(|o| o.present && !o.sheltered) {
        return None;
    }
    let (me, them) = (sim.agents[i].body.p, sim.agents[j].body.p);
    let to = geom::sub(them, me);
    if sim.now() > r.until {
        if matches!(r.does.as_str(), "chase" | "stalk") && geom::len(to) <= 10.0 {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.investigate = Some((them, sim.agents[j].body.indoor, sim.now() + 4.0));
        }
        return None;
    }
    let at_animal = !sim.agents[j].body.t.person;
    if matches!(r.does.as_str(), "look" | "chat" | "greet")
        && sim.traffic.lane_threat(me, 3.2, 20.0)
        && (!at_animal || sim.traffic.near_lane(me, 1.8))
    {
        return None;
    }
    if r.does == "look" {
        if geom::len(to) > 1e-4 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
        return Some(Intent::default());
    }
    if matches!(r.does.as_str(), "recoil" | "wary") {
        let dist = geom::len(to);
        if dist > 1e-4 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
        let hold = if r.does == "wary" { WARY_BACK_S } else { RECOIL_S - STARTLE_S };
        if r.until - sim.now() > hold {
            return Some(Intent::default());
        }
        if dist < 7.0 && dist > 1e-4 {
            let back = geom::mul(to, -1.0 / dist);
            let z = sim.agents[i].body.z + 0.6;
            let side_a = geom::perp(back);
            let side_b = geom::mul(side_a, -1.0);
            let ordered_sides = if (sim.agents[i].id & 1) == 0 { [side_a, side_b] } else { [side_b, side_a] };
            for dir in [back, ordered_sides[0], ordered_sides[1]] {
                let probe = geom::add(me, geom::mul(dir, 2.2));
                if sim.solids.clear(me, z, probe, z, sim.agents[i].body.indoor) > 0.0
                    && !sim.traffic.lane_threat(probe, 2.2, 16.0)
                {
                    return Some(Intent { dir, gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
                }
            }
        }
        return Some(Intent::default());
    }
    if r.does == "greet" {
        let dist = geom::len(to);
        if dist > 5.5 {
            return None;
        }
        if dist > 1e-4 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
        if dist > 1.55 {
            return Some(Intent {
                dir: geom::mul(to, 1.0 / dist),
                gait: Some(Gait::Walk),
                jump: false,
                drop: false,
                enter: false,
            });
        }
        resolve_contact(sim, i, j, "greet");
        return None;
    }
    if r.does == "chat" {
        let dist = geom::len(to);
        if dist > 2.6 || dist < 0.7 {
            return None;
        }
        sim.agents[i].body.yaw = geom::yaw_of(to);
        if sim.clock.tick % (4.0 / sim.clock.dt).max(1.0) as u64 == (i as u64 % 20) {
            let db = crate::senses::def().sound.vocal.get("person").copied().unwrap_or(60.0);
            let n = Noise::new(me, sim.agents[i].body.indoor, db, sim.now(), sim.agents[i].id, NoiseKind::Action, None, None, "chatter");
            sim.noises.push_back(n);
        }
        return Some(Intent::default());
    }
    if r.does == "bark" {
        let dist = geom::len(to);
        if dist > 18.0 {
            return None;
        }
        sim.agents[i].body.yaw = geom::yaw_of(to);
        emit_dog_bark(sim, i, Some(r.at));
        if sim.agents[j].role.is_empty() && !sim.agents[j].body.t.person {
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kingdom::def().warn_nerve_per_s * 1.4 * dt).max(0.0);
        }
        return Some(Intent::default());
    }
    if matches!(r.does.as_str(), "warn" | "chase" | "stalk") {
        if let Mode::Climb { solid, normal, .. } = sim.agents[i].body.mode {
            sim.agents[i].mind.telegraph_until = 0.0;
            let on_tree = sim.solids.list.get(solid).is_some_and(|s| matches!(s.owner, crate::body::solids::Owner::Tree(_)));
            let low = sim.agents[i].body.z <= sim.solids.ground(sim.agents[i].body.p) + 2.5;
            return Some(Intent { dir: normal, gait: Some(Gait::Run), jump: false, drop: !on_tree || low, enter: false });
        }
        let on_tree_top = sim.agents[i].body.on.is_some_and(|k| matches!(sim.solids.get(k).owner, crate::body::solids::Owner::Tree(_)));
        if sim.agents[i].body.mode != Mode::Ground || on_tree_top {
            sim.agents[i].mind.telegraph_until = 0.0;
            return Some(Intent::default());
        }
    }
    if r.does == "warn" {
        let kd = kingdom::def();
        if sim.agents[i].kingdom.is_some_and(|k| !kingdom::defends_at(sim, k, them)) {
            return None;
        }
        let dist = geom::len(to);
        let me_z = sim.agents[i].body.z + sim.agents[i].body.t.height;
        let them_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5;
        let has_los = sim.solids.opaque_clear(me, me_z, them, them_z);
        if dist > 5.5 || !has_los {
            return None;
        }
        if dist > 1e-4 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
        let territorial_fighter = sim.agents[i].role == "cat"
            || sim.agents[i].role == "dog"
            || matches!(
                sim.agents[i].body.t.kind.as_str(),
                "raccoon" | "red_fox" | "eurasian_badger" | "stone_marten"
            );
        if dist <= 2.4 && territorial_fighter && sim.agents[j].body.t.mass > sim.agents[i].body.t.mass * def().threat.outsized_ratio {
            let now = sim.now();
            let th = &def().threat;
            let m = &mut sim.agents[i].mind;
            m.telegraph_until = 0.0;
            m.tire_of(r.at, now, th.habituate_s);
            m.threat = Some(r.at);
            m.hide_until = now + th.retreat_s;
            return None;
        }
        if dist <= 2.4 && territorial_fighter && sim.agents[j].vitals.health > 0.0 && sim.agents[i].vitals.health >= 0.35 {
            let now = sim.now();
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.react = Some(Reaction { does: "chase".into(), at: r.at, until: now + 12.0 });
            return Some(Intent::default());
        }
        if dist <= kd.warn_close_m && !territorial_fighter {
            return None;
        }
        sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.warn_nerve_per_s * dt).max(0.0);
        if sim.agents[j].mind.nerve < kd.flee_nerve && sim.agents[j].has_mind {
            let me_id = sim.agents[i].id;
            let now = sim.now();
            sim.agents[j].mind.threat = Some(me_id);
            sim.agents[j].mind.hide_until = now + def().threat.hide_s * 0.5;
            return None;
        }
        return Some(Intent::default());
    }
    let now = sim.now();
    let dist = geom::len(to);
    let dz = (sim.agents[j].body.z - sim.agents[i].body.z).abs();
    if matches!(r.does.as_str(), "chase" | "stalk") {
        let kd = kingdom::def();
        let aw = sim.agents[i].mind.aware.get(&r.at).copied().unwrap_or(0.0);
        if sim.agents[j].vitals.health <= 0.0 || dist > 18.0 {
            sim.agents[i].mind.telegraph_until = 0.0;
            return None;
        }
        if r.does == "chase" && dist > 6.5 && aw < 0.25 {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.investigate = Some((them, sim.agents[j].body.indoor, now + 4.0));
            return None;
        }
        if sim.agents[i].vitals.health < 0.35 || sim.agents[i].mind.nerve < kd.flee_nerve * 0.75 {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.threat = Some(r.at);
            sim.agents[i].mind.hide_until = now + def().threat.hide_s * 0.5;
            sim.push_combat_event(CombatEvent {
                tick: sim.clock.tick,
                attacker: i,
                target: Some(j),
                pos: me,
                z: sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5,
                kind: CombatEventKind::Flee,
            });
            return None;
        }
        let strike_reach = crate::body::melee_reach(&sim.agents[i].body.t, &sim.agents[j].body.t);
        let min_standoff = (strike_reach * 0.72)
            .max(sim.agents[i].body.t.radius + sim.agents[j].body.t.radius + 0.04)
            .min(strike_reach * 0.79);
        let v_reach = sim.agents[i].body.t.height + sim.agents[j].body.t.height + 0.15;
        let face_yaw = if dist > 1e-4 { geom::yaw_of(to) } else { sim.agents[i].body.yaw };
        let snout_len = (sim.agents[i].body.t.length * 0.52).max(0.38);
        let head_probe = geom::add(me, geom::mul(geom::heading(face_yaw), snout_len));
        let head_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.6;
        let wall_ahead = sim.solids.clear(me, head_z, head_probe, head_z, sim.agents[i].body.indoor) <= 0.0;
        if wall_ahead {
            let back = geom::mul(geom::heading(face_yaw), -1.0);
            let side = geom::mul(geom::perp(back), if (i & 1) == 0 { 1.0 } else { -1.0 });
            let move_dir = geom::norm(geom::add(geom::mul(back, 0.65), geom::mul(side, 0.75)));
            sim.agents[i].body.yaw = face_yaw;
            return Some(Intent { dir: move_dir, gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
        }
        if now < sim.agents[i].next_contact {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].body.yaw = face_yaw;
            let dir_to = if dist > 1e-4 { geom::mul(to, 1.0 / dist) } else { geom::heading(face_yaw) };
            let side = if ((i as u64 ^ (now as u64 / 2)) & 1) == 0 { 1.0 } else { -1.0 };
            let perp = geom::mul(geom::perp(dir_to), side);
            let move_dir = if dist < min_standoff.max(strike_reach * 0.92) {
                geom::norm(geom::add(geom::mul(dir_to, -0.8), geom::mul(perp, 0.6)))
            } else if dist > strike_reach * 1.65 {
                dir_to
            } else {
                perp
            };
            return Some(Intent { dir: move_dir, gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
        }
        let eye_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.65;
        let low_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.30;
        let target_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.55;
        let target_low_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.30;
        let clear_los = sim.solids.opaque_clear(me, eye_z, them, target_z)
            && sim.solids.opaque_clear(me, low_z, them, target_low_z)
            && sim.solids.clear(me, eye_z, them, target_z, sim.agents[i].body.indoor) > 0.25
            && sim.solids.clear(me, low_z, them, target_low_z, sim.agents[i].body.indoor) > 0.25;
        if dz <= v_reach && (sim.agents[i].mind.telegraph_until > 0.0 || dist <= strike_reach + 0.15) && dist <= strike_reach + 0.45 && clear_los {
            sim.agents[i].body.yaw = face_yaw;
            if sim.agents[i].mind.telegraph_until <= 0.0 {
                sim.agents[i].mind.telegraph_until = now + def().threat.telegraph_s;
                sim.push_combat_event(CombatEvent {
                    tick: sim.clock.tick,
                    attacker: i,
                    target: Some(j),
                    pos: me,
                    z: sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5,
                    kind: CombatEventKind::Warn,
                });
                return Some(Intent::default());
            }
            if now < sim.agents[i].mind.telegraph_until {
                if dist < min_standoff && dist > 1e-4 {
                    return Some(Intent { dir: geom::mul(to, -0.45 / dist), gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
                }
                if dist > strike_reach && dist > 1e-4 {
                    return Some(Intent { dir: geom::mul(to, 0.75 / dist), gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
                }
                return Some(Intent::default());
            }
            sim.agents[i].mind.telegraph_until = 0.0;
            let push_dir = if dist > 1e-4 { geom::mul(to, 1.0 / dist) } else { geom::heading(sim.agents[i].body.yaw) };
            sim.agents[i].body.vel = geom::add(sim.agents[i].body.vel, geom::mul(push_dir, 1.4));
            let ang_ok = dist < 1e-4 || geom::angle_gap(face_yaw, sim.agents[i].body.yaw).abs() <= 45.0_f64.to_radians();
            if dist <= strike_reach && dz <= v_reach && ang_ok && clear_los {
                resolve_contact(sim, i, j, &r.does);
                let tgt_dead = sim.agents[j].vitals.health <= 0.0;
                let tgt_ai_fled = sim.agents[j].has_mind && sim.agents[j].mind.nerve < kd.flee_nerve;
                if tgt_dead || tgt_ai_fled {
                    if tgt_ai_fled {
                        sim.push_combat_event(CombatEvent {
                            tick: sim.clock.tick,
                            attacker: i,
                            target: Some(j),
                            pos: sim.agents[j].body.p,
                            z: sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5,
                            kind: CombatEventKind::Flee,
                        });
                    }
                    return None;
                }
                sim.agents[i].mind.react = Some(Reaction { does: r.does.clone(), at: r.at, until: now + 12.0 });
                return Some(Intent::default());
            }
            sim.agents[i].next_contact = now + kd.contact_cooldown_s;
            sim.push_combat_event(CombatEvent {
                tick: sim.clock.tick,
                attacker: i,
                target: Some(j),
                pos: geom::add(me, geom::mul(push_dir, strike_reach.min(0.45))),
                z: sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5,
                kind: CombatEventKind::Whiff,
            });
            return Some(Intent::default());
        } else if !clear_los || dist > strike_reach + 0.65 {
            sim.agents[i].mind.telegraph_until = 0.0;
        }
    } else if r.does == "shoo" && dist <= SHOO_CLOSE_M {
        if !super::perceive::in_own_garden(sim, i, them) {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.tire_of(r.at, now, def().threat.habituate_s);
            return None;
        }
        let me_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.65;
        let them_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5;
        if sim.solids.clear(me, me_z, them, them_z, sim.agents[i].body.indoor) <= 0.0 {
            sim.agents[i].mind.react = None;
            sim.agents[i].mind.telegraph_until = 0.0;
            face_away_from_wall(sim, i);
            return None;
        }
        if dist > 0.05 {
            sim.agents[i].body.yaw = geom::yaw_of(to);
        }
        let reach = def().threat.reach_m;
        if sim.agents[j].body.t.defence == "spray" && dist <= SHOO_BACK_OFF_M && dist > reach * 0.8 {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.react = Some(Reaction { does: "recoil".into(), at: r.at, until: now + RECOIL_S });
            super::perceive::shout_at(sim, i, r.at, now);
            let s = format!("{} backs away from {}", sim.agents[i].name, sim.agents[j].name);
            sim.note(s);
            return Some(Intent::default());
        }
        if now < sim.agents[i].next_contact {
            return Some(Intent::default());
        }
        if sim.agents[i].mind.telegraph_until <= 0.0 {
            sim.agents[i].mind.telegraph_until = now + def().threat.telegraph_s;
            super::perceive::shout_at(sim, i, r.at, now);
            sim.push_combat_event(CombatEvent {
                tick: sim.clock.tick,
                attacker: i,
                target: Some(j),
                pos: me,
                z: sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5,
                kind: CombatEventKind::Warn,
            });
            return Some(Intent::default());
        }
        if now < sim.agents[i].mind.telegraph_until {
            return Some(Intent::default());
        }
        sim.agents[i].mind.telegraph_until = 0.0;
        let keep = if sim.agents[j].body.t.defence == "spray" { SHOO_BACK_OFF_M } else { 0.0 };
        let lunge = (dist - keep).clamp(0.0, SHOO_LUNGE_M);
        if lunge > 0.05 && dist > 1e-4 {
            let dir = geom::mul(to, 1.0 / dist);
            sim.agents[i].body.vel = geom::add(sim.agents[i].body.vel, geom::mul(dir, lunge / SHOO_LUNGE_S));
        }
        resolve_contact(sim, i, j, "shoo");
        return Some(Intent::default());
    } else if r.does == "shoo" {
        let th = &def().threat;
        let from = sim.agents[i].mind.engaged.filter(|e| e.at == r.at).map_or(me, |e| e.from);
        let keep_on = super::perceive::in_own_garden(sim, i, them)
            && super::perceive::in_view(sim, &sim.agents[i], &sim.agents[j])
            && geom::dist(from, me) < th.shoo_follow_m;
        if !keep_on {
            sim.agents[i].mind.telegraph_until = 0.0;
            sim.agents[i].mind.tire_of(r.at, now, th.habituate_s);
            return None;
        }
        let stride = (8.0 / sim.clock.dt).max(1.0) as u64;
        if (sim.clock.tick + sim.agents[i].id as u64 * 17).is_multiple_of(stride) {
            let s = &crate::senses::def().sound;
            let n = Noise::new(me, sim.agents[i].body.indoor, s.vocal["shout"], now, sim.agents[i].id, NoiseKind::Alarm, sim.agents[i].kingdom, Some(r.at), "shout");
            sim.noises.push_back(n);
        }
        sim.agents[i].body.yaw = geom::yaw_of(to);
        return Some(Intent { dir: geom::mul(to, 1.0 / dist), gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
    }
    let gait = match r.does.as_str() {
        "chase" => Gait::Run,
        "stalk" => Gait::Sneak,
        _ => Gait::Walk,
    };
    if r.does == "chase" && sim.agents[i].role == "dog" {
        if sim.agents[j].body.z > sim.agents[i].body.z + 1.5 {
            emit_dog_bark(sim, i, Some(r.at));
            sim.agents[i].mind.react = Some(Reaction { does: "bark".into(), at: r.at, until: sim.now() + 8.0 });
            sim.agents[i].body.yaw = geom::yaw_of(to);
            return Some(Intent::default());
        }
        emit_dog_bark(sim, i, Some(r.at));
    }
    if matches!(r.does.as_str(), "chase" | "stalk") && dist <= 4.0 && dist > 1e-4 {
        let strike_reach = crate::body::melee_reach(&sim.agents[i].body.t, &sim.agents[j].body.t);
        let min_standoff = (strike_reach * 0.72)
            .max(sim.agents[i].body.t.radius + sim.agents[j].body.t.radius + 0.04)
            .min(strike_reach * 0.79);
        if dist <= min_standoff {
            sim.agents[i].body.yaw = geom::yaw_of(to);
            let dir_to = geom::mul(to, 1.0 / dist);
            let side = if (sim.agents[i].id & 1) == 0 { 1.0 } else { -1.0 };
            let flank = geom::mul(geom::perp(dir_to), side);
            return Some(Intent { dir: flank, gait: Some(Gait::Walk), jump: false, drop: false, enter: false });
        }
        let me_z = sim.agents[i].body.z + sim.agents[i].body.t.height * 0.5;
        let them_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5;
        if sim.solids.clear(me, me_z, them, them_z, None) > 0.0 {
            let chase_gait = if r.does == "chase" && dist <= 1.25 { Gait::Walk } else { gait };
            return Some(Intent { dir: geom::mul(to, 1.0 / dist), gait: Some(chase_gait), jump: false, drop: false, enter: false });
        }
    }
    let mut w = sim.agents[i].mind.chase.take().unwrap_or_else(|| Walker::new(them, gait));
    w.retarget(&sim.agents[i].body, them, gait);
    let mut rng = Rng::new(sim.agents[i].seed).fork(sim.clock.tick);
    let it = w.intent(&sim.agents[i].body, nav, dt, &mut rng);
    if w.failed || it.is_none() {
        sim.agents[i].mind.chase = None;
        sim.agents[i].mind.telegraph_until = 0.0;
        let now = sim.now();
        if matches!(r.does.as_str(), "chase" | "stalk") {
            sim.agents[i].mind.chase_blocked = Some((r.at, now + 25.0));
        }
        if sim.agents[i].role == "dog" && dist <= 15.0 {
            emit_dog_bark(sim, i, Some(r.at));
            sim.agents[i].mind.react = Some(Reaction { does: "bark".into(), at: r.at, until: now + 8.0 });
            sim.agents[i].body.yaw = geom::yaw_of(to);
            return Some(Intent::default());
        }
        if sim.agents[i].role == "cat" && sim.agents[j].body.z > sim.agents[i].body.z + 1.5 {
            sim.agents[i].mind.react = Some(Reaction { does: "look".into(), at: r.at, until: now + 6.0 });
            sim.agents[i].body.yaw = geom::yaw_of(to);
            return Some(Intent::default());
        }
        if r.does == "chase" && sim.agents[i].kingdom.is_some() && dist <= 5.5 {
            sim.agents[i].mind.react = Some(Reaction { does: "warn".into(), at: r.at, until: now + 6.0 });
            sim.agents[i].body.yaw = geom::yaw_of(to);
            return Some(Intent::default());
        }
        return None;
    }
    sim.agents[i].mind.chase = Some(w);
    it
}

fn contact_names(a: &crate::world::Agent, b: &crate::world::Agent) -> (String, String) {
    let label = |x: &crate::world::Agent| {
        if x.name.is_empty() {
            format!("the {}", x.body.t.kind.replace('_', " "))
        } else {
            x.name.clone()
        }
    };
    let me = label(a);
    let mut them = label(b);
    if me == them {
        them = format!("another {}", b.body.t.kind.replace('_', " "));
    }
    (me, them)
}

const SHOO_CLOSE_M: f64 = 3.5;
const SHOO_BACK_OFF_M: f64 = 2.2;
const SHOO_LUNGE_M: f64 = 1.1;
const SHOO_LUNGE_S: f64 = 0.45;
const SHOO_REST_S: f64 = 1.6;

fn resolve_contact(sim: &mut Sim, i: usize, j: usize, does: &str) {
    if i == j {
        return;
    }
    let now = sim.now();
    let tick = sim.clock.tick;
    let kd = kingdom::def();
    let th = &def().threat;
    match does {
        "chase" | "stalk" => {
            if now < sim.agents[i].next_contact {
                return;
            }
            sim.agents[i].next_contact = now + kd.contact_cooldown_s;
            sim.agents[i].attack_until = now + 0.45;
            let to = geom::sub(sim.agents[j].body.p, sim.agents[i].body.p);
            let push_dir = if geom::len(to) > 1e-4 { geom::norm(to) } else { geom::heading(sim.agents[i].body.yaw) };
            sim.agents[i].body.yaw = geom::yaw_of(push_dir);
            let (dmg_mult, nerve_mult) = kingdom::resolve_defence_on_hit(sim, i, j);
            if dmg_mult <= 0.0 {
                sim.push_combat_event(CombatEvent {
                    tick,
                    attacker: i,
                    target: Some(j),
                    pos: sim.agents[j].body.p,
                    z: sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5,
                    kind: CombatEventKind::Stun,
                });
                return;
            }
            let ratio = sim.agents[i].body.t.mass / sim.agents[j].body.t.mass.max(f64::EPSILON);
            let skill_dmg = sim.agents[i].skills.combat_damage_mult();
            let skill_nerve = sim.agents[i].skills.combat_nerve_mult();
            let early_mult = if Some(j) == sim.player && now < 120.0 { 0.65 } else { 1.0 };
            let me_id = sim.agents[i].id;
            let (me_name, them_name) = contact_names(&sim.agents[i], &sim.agents[j]);
            let already_fleeing = sim.agents[j].mind.threat.is_some();
            let victim_p = sim.agents[j].body.p;
            let victim_z = sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5;
            let victim_k = sim.agents[j].kingdom;
            sim.agents[j].mind.nerve = (sim.agents[j].mind.nerve - kd.contact_nerve * ratio * nerve_mult * skill_nerve).max(0.0);
            sim.agents[j].vitals.hurt(kd.contact_hurt * ratio.sqrt().clamp(0.5, 2.5) * dmg_mult * skill_dmg * early_mult);
            sim.agents[j].hit_until = now + 0.45;
            sim.agents[j].body.vel = geom::add(sim.agents[j].body.vel, geom::mul(push_dir, 2.6 * ratio.clamp(0.5, 1.5)));
            sim.agents[j].mind.aware.insert(me_id, 2.0);
            sim.push_combat_event(CombatEvent {
                tick,
                attacker: i,
                target: Some(j),
                pos: victim_p,
                z: victim_z,
                kind: CombatEventKind::Hit,
            });
            let hit_cue = if !sim.agents[j].body.t.person {
                "yelp"
            } else if sim.agents[i].role == "dog" {
                "bark"
            } else {
                ""
            };
            if !hit_cue.is_empty() {
                let by_id = if hit_cue == "yelp" { sim.agents[j].id } else { sim.agents[i].id };
                sim.noises.push_back(Noise::new(victim_p, sim.agents[j].body.indoor, 76.0, now, by_id, NoiseKind::Alarm, None, Some(me_id), hit_cue));
            }
            sim.train_skill(i, crate::skills::Skill::Combat, 1.8);
            sim.train_skill(j, crate::skills::Skill::Combat, 0.8);
            if sim.agents[j].has_mind && (sim.agents[j].mind.nerve < kd.flee_nerve || sim.agents[j].vitals.health < 0.35) {
                sim.agents[j].mind.threat = Some(me_id);
                sim.agents[j].mind.hide_until = now + th.hide_s;
            }
            if let Some(vk) = victim_k {
                let mult = if sim.agents[i].role.is_empty() && !sim.agents[i].body.t.person { 0.25 } else { 1.0 };
                kingdom::record_danger(sim, vk, victim_p, now + th.shun_h * mult * Clock::hour_secs(), 1.1);
            }
            kingdom::adjust_trust(sim, j, me_id, -kd.grudge_trust_loss);
            let victim_defending = now < sim.agents[j].mind.defence_until;
            let victim_broken = sim.agents[j].vitals.health < 0.45 || sim.agents[j].mind.nerve < kd.flee_nerve;
            let victim_fleeing = already_fleeing || (sim.agents[j].has_mind && sim.agents[j].mind.threat.is_some());
            let heavy_stagger = !victim_defending && (victim_broken || victim_fleeing || (ratio >= 1.25 && dmg_mult >= 1.0));
            let dropped = if heavy_stagger {
                kingdom::drop_food(sim, j, "knocked loose")
            } else {
                false
            };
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
            let (me_id, them_id) = (sim.agents[i].id, sim.agents[j].id);
            let s = &crate::senses::def().sound;
            let n = Noise::new(sim.agents[i].body.p, sim.agents[i].body.indoor, s.vocal["shout"], now, me_id, NoiseKind::Alarm, sim.agents[i].kingdom, Some(them_id), "shout");
            sim.noises.push_back(n);
            let max_shoo_r = if sim.agents[i].body.t.person {
                (th.reach_m + 0.35).max(0.85) + sim.agents[i].body.t.radius + sim.agents[j].body.t.radius
            } else {
                crate::body::melee_reach(&sim.agents[i].body.t, &sim.agents[j].body.t)
            };
            let reach = geom::dist(sim.agents[i].body.p, sim.agents[j].body.p) <= max_shoo_r;
            let strike = !sim.agents[j].body.t.person && reach && now >= sim.agents[i].next_contact;
            sim.agents[i].next_contact = now + SHOO_REST_S;
            if strike {
                sim.agents[i].attack_until = now + 0.45;
                let (dmg_mult, _) = kingdom::resolve_defence_on_hit(sim, i, j);
                if dmg_mult > 0.0 {
                    let to = geom::sub(sim.agents[j].body.p, sim.agents[i].body.p);
                    let push_dir = if geom::len(to) > 1e-4 { geom::norm(to) } else { geom::heading(sim.agents[i].body.yaw) };
                    let mass_scale = (2.5 / sim.agents[j].body.t.mass.max(0.25)).clamp(0.6, 1.8);
                    sim.agents[j].vitals.hurt(0.18 * mass_scale * dmg_mult);
                    sim.agents[j].hit_until = now + 0.45;
                    sim.agents[j].body.vel = geom::add(sim.agents[j].body.vel, geom::mul(push_dir, 3.0));
                    sim.push_combat_event(CombatEvent {
                        tick,
                        attacker: i,
                        target: Some(j),
                        pos: sim.agents[j].body.p,
                        z: sim.agents[j].body.z + sim.agents[j].body.t.height * 0.5,
                        kind: CombatEventKind::Hit,
                    });
                }
            }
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
                let (me_name, them_name) = contact_names(&sim.agents[i], &sim.agents[j]);
                sim.note(format!("{me_name} greets {them_name}"));
            } else if sim.agents[i].role == "dog" || sim.agents[i].role == "cat" {
                let cool = now + kd.greet_cooldown_s;
                sim.agents[i].mind.greet_until = cool;
                if j < sim.agents.len() {
                    sim.agents[j].mind.greet_until = cool;
                }
                let (me_name, them_name) = contact_names(&sim.agents[i], &sim.agents[j]);
                if sim.agents[i].role == "cat" && sim.agents[j].body.t.person {
                    sim.note(format!("{me_name} rubs past {them_name}"));
                } else {
                    sim.note(format!("{me_name} greets {them_name}"));
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Spec, Spawn};

    #[test]
    fn garden_tasks_leave_space_for_tools_and_avoid_paths_and_buildings() {
        let garden = vec![
            vec![[0.,0.], [8.,0.], [8.,8.], [0.,8.]],
            vec![[3.,3.], [5.,3.], [5.,5.], [3.,5.]],
        ];
        let soil = |q: Pt| q[0] < 6.0;
        assert!(garden_clearance([1.5, 1.5], &garden, soil));
        for p in [[0.4, 1.5], [4., 4.], [2.4, 4.], [5.5, 1.5], [7., 2.]] {
            assert!(!garden_clearance(p, &garden, soil));
        }
    }

    #[test]
    fn resolve_contact_ignores_self_and_disambiguates_names() {
        let map = map::schema::Map::default();
        let layer = map::game::GameLayer::default();
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 11,
            player: Some(Spawn { kind: "raccoon".into(), at: [0.0, 0.0], age: 2.0, name: "Bandit".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "raccoon".into(), at: [0.4, 0.0], age: 2.0, name: "Bandit".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let h0 = sim.agents[0].vitals.health;
        resolve_contact(&mut sim, 0, 0, "chase");
        assert_eq!(sim.agents[0].vitals.health, h0);
        assert!(sim.chronicle.is_empty());

        resolve_contact(&mut sim, 0, 1, "chase");
        let strikes: Vec<_> = sim.chronicle.iter().filter(|e| e.text.contains("strikes")).collect();
        assert_eq!(strikes.len(), 1);
        assert_ne!(strikes[0].text, "Bandit strikes Bandit");
        assert!(strikes[0].text.starts_with("Bandit strikes another raccoon"));
    }

    #[test]
    fn cat_gives_pre_strike_telegraph_and_early_bite_never_oneshots_stone_marten() {
        let map = map::schema::Map::default();
        let layer = map::game::GameLayer::default();
        let spec = Spec {
            start: "2026-06-15 23:00:00".into(),
            seed: 13,
            bare: true,
            player: Some(Spawn { kind: "stone_marten".into(), at: [0.55, 0.0], age: 2.0, name: "Sable".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.0, 0.0], age: 3.0, name: "Milo".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let cat = 0;
        let player = sim.player.expect("player");
        let pid = sim.agents[player].id;
        sim.agents[cat].role = "cat".into();
        sim.agents[cat].mind.aware.insert(pid, 2.0);
        sim.agents[cat].mind.react = Some(Reaction { does: "chase".into(), at: pid, until: sim.now() + 12.0 });
        let mut saw_warn = false;
        let mut saw_hiss_pose = false;
        for _ in 0..16 {
            sim.step(&[]);
            saw_warn |= sim.combat_events.iter().any(|e| e.attacker == cat && e.kind == crate::CombatEventKind::Warn);
            saw_hiss_pose |= sim.agents[cat].pose(sim.now()).0 == "hiss";
            assert_eq!(sim.agents[player].vitals.health, 1.0, "must stay within pre-strike telegraph window during first 0.8s");
        }
        assert!(saw_warn && saw_hiss_pose, "cat must emit Warn and hiss pose during pre-strike telegraph");
        let mut saw_hit = false;
        for _ in 0..20 {
            sim.step(&[]);
            saw_hit |= sim.combat_events.iter().any(|e| e.attacker == cat && e.target == Some(player) && e.kind == crate::CombatEventKind::Hit);
        }
        assert!(saw_hit, "cat should strike after telegraph window completes");
        assert!(sim.agents[player].vitals.health > 0.85, "early cat bite must leave stone marten well alive to react, hp={}", sim.agents[player].vitals.health);
    }

    #[test]
    fn cat_cannot_hit_across_wide_gap_or_bin_cover() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 20.0;
        let layer = map::game::GameLayer::default();
        let spec = Spec {
            start: "2026-06-15 09:30:00".into(),
            seed: 19,
            bare: true,
            player: Some(Spawn { kind: "red_squirrel".into(), at: [1.4, 0.0], age: 2.0, name: "Nut".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [0.0, 0.0], age: 3.0, name: "Tabby".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim = Sim::new(map.clone(), layer.clone(), spec).expect("sim");
        let cat = 0;
        let player = sim.player.expect("player");
        let pid = sim.agents[player].id;
        sim.agents[cat].role = "cat".into();
        sim.agents[cat].mind.aware.insert(pid, 2.0);
        sim.agents[cat].mind.react = Some(Reaction { does: "chase".into(), at: pid, until: sim.now() + 12.0 });
        for _ in 0..4 {
            sim.step(&[]);
        }
        assert_eq!(sim.agents[player].vitals.health, 1.0, "cat still separated by open gap must deal zero damage");
        assert!(!sim.combat_events.iter().any(|e| e.attacker == cat && e.target == Some(player) && e.kind == crate::CombatEventKind::Hit));

        map.props.push(map::schema::Prop {
            kind: "wheelie_bin".into(),
            p: [0.35, 0.0],
            yaw: 0.0,
            height: 1.05,
            text: String::new(),
            source: String::new(),
            inferred: false,
            attrs: Default::default(),
            filled_by: String::new(),
        });
        let spec2 = Spec {
            start: "2026-06-15 09:30:00".into(),
            seed: 20,
            bare: true,
            player: Some(Spawn { kind: "red_squirrel".into(), at: [0.75, 0.0], age: 2.0, name: "Nut".into(), goal: None, gait: None }),
            spawns: vec![Spawn { kind: "cat".into(), at: [-0.05, 0.0], age: 3.0, name: "Tabby".into(), goal: None, gait: None }],
            ..Spec::default()
        };
        let mut sim2 = Sim::new(map, layer, spec2).expect("sim2");
        let cat2 = 0;
        let player2 = sim2.player.expect("player2");
        let pid2 = sim2.agents[player2].id;
        sim2.agents[cat2].role = "cat".into();
        sim2.agents[cat2].mind.aware.insert(pid2, 2.0);
        sim2.agents[cat2].mind.react = Some(Reaction { does: "chase".into(), at: pid2, until: sim2.now() + 12.0 });
        for _ in 0..25 {
            sim2.step(&[]);
        }
        assert_eq!(sim2.agents[player2].vitals.health, 1.0, "wheelie bin between cat and squirrel must block hits");
    }

    #[test]
    fn human_schedules_have_individual_bedtime_and_shift_variation() {
        let acts = &def().activity;
        let sleep_idx = acts.iter().position(|a| a.name == "sleep" && a.hours.is_some()).expect("sleep");
        let senior_idx = acts.iter().position(|a| a.name == "sleep_senior").expect("sleep_senior");
        let shift_idx = acts.iter().position(|a| a.name == "work_shift").expect("work_shift");

        let span = |vals: &[f64]| -> f64 {
            let mut best = 0.0f64;
            for &a in vals {
                for &b in vals {
                    let d = (a - b).abs();
                    best = best.max(d.min(24.0 - d));
                }
            }
            best
        };

        let commuter_beds: Vec<f64> = (1u64..=40)
            .map(|s| human_activity_window(s * 7919, "commuter", &acts[sleep_idx], 0, sleep_idx).unwrap()[0])
            .collect();
        let senior_beds: Vec<f64> = (1u64..=40)
            .map(|s| human_activity_window(s * 7919, "senior", &acts[senior_idx], 0, senior_idx).unwrap()[0])
            .collect();
        let shift_starts: Vec<f64> = (1u64..=40)
            .map(|s| human_activity_window(s * 7919, "shift", &acts[shift_idx], 0, shift_idx).unwrap()[0])
            .collect();

        assert!(span(&commuter_beds) > 2.5, "commuter bedtimes should vary across individuals, span={}", span(&commuter_beds));
        assert!(span(&senior_beds) > 2.0, "senior bedtimes should vary across individuals, span={}", span(&senior_beds));
        assert!(span(&shift_starts) > 4.0, "shift start times should stagger across workers, span={}", span(&shift_starts));

        let mut map = map::schema::Map::default();
        let layer = map::game::GameLayer::default();
        let spec = Spec {
            start: "2026-06-15 10:00:00".into(),
            seed: 5,
            bare: true,
            spawns: (0..14)
                .map(|k| Spawn { kind: "person".into(), at: [k as f64 * 2.0, 0.0], age: 30.0, name: format!("W{k}"), goal: None, gait: None })
                .collect(),
            ..Spec::default()
        };
        let _ = &mut map;
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        for ag in &mut sim.agents {
            ag.role = "shift".into();
        }
        let working_day0 = sim.agents.iter().filter(|ag| day_matches(ag, &acts[shift_idx], 0)).count();
        assert!(working_day0 > 0 && working_day0 < sim.agents.len(), "shift workers should have rotating days off, working={working_day0}");
    }

    #[test]
    fn housed_human_never_sleeps_outdoors_when_path_home_fails() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 40.0;
        map.buildings.push(map::schema::Building {
            id: 0,
            rings: vec![vec![[-10.0, -10.0], [-4.0, -10.0], [-4.0, -4.0], [-10.0, -4.0], [-10.0, -10.0]]],
            base: 0.0,
            eave: 4.0,
            ridge: 5.0,
            levels: 1.0,
            doors: vec![map::schema::Door { p: [-4.0, -7.0], dir: [1.0, 0.0], kind: "entry".into(), width: 1.0, height: 2.1, inferred: false, filled_by: String::new() }],
            ..Default::default()
        });
        let mut layer = map::game::GameLayer::default();
        layer.homes.push(map::game::Home {
            building: 0,
            door: [-4.0, -7.0],
            kerb: [-2.0, -7.0],
            ..Default::default()
        });
        let spec = Spec {
            start: "2026-06-15 23:30:00".into(),
            seed: 19,
            bare: true,
            spawns: vec![
                Spawn { kind: "person".into(), at: [-2.0, -7.0], age: 35.0, name: "Near".into(), goal: None, gait: None },
                Spawn { kind: "person".into(), at: [25.0, 25.0], age: 35.0, name: "Far".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let sleep_idx = def().activity.iter().position(|a| a.name == "sleep" && a.hours.is_some()).expect("sleep");
        for i in [0usize, 1usize] {
            sim.agents[i].home = Some(0);
            sim.agents[i].mind.act = Some(sleep_idx);
            sim.agents[i].mind.target = Some(Target::Inside(0));
            let mut w = Walker::new([-4.0, -7.0], Gait::Walk);
            w.failed = true;
            sim.agents[i].mind.walker = Some(w);
        }
        let mut nav = sim.nav.take().expect("nav");
        let idx = AgentIndex::build(&sim.agents, 12.0, 50.0, sim.map.buildings.len());
        let _ = intent(&mut sim, 0, &mut nav, &idx, 0.05);
        let _ = intent(&mut sim, 1, &mut nav, &idx, 0.05);
        sim.nav = Some(nav);

        assert_eq!(sim.agents[0].body.indoor, Some(0), "near-home person should step inside to sleep");
        assert!(sim.agents[1].body.indoor.is_some() || sim.agents[1].pose(sim.now()).0 != "sleep", "housed person must never sleep outdoors on the ground");
    }

    #[test]
    fn outdoor_human_shout_does_not_pull_indoor_apartment_residents_outside() {
        let mut map = map::schema::Map::default();
        map.meta.half_size = 40.0;
        map.buildings.push(map::schema::Building {
            id: 0,
            rings: vec![vec![[-12.0, -12.0], [-4.0, -12.0], [-4.0, -4.0], [-12.0, -4.0], [-12.0, -12.0]]],
            base: 0.0,
            eave: 16.0,
            ridge: 17.0,
            levels: 5.0,
            units: Some(12),
            doors: vec![map::schema::Door { p: [-4.0, -8.0], dir: [1.0, 0.0], kind: "entry".into(), width: 1.0, height: 2.1, inferred: false, filled_by: String::new() }],
            ..Default::default()
        });
        let mut layer = map::game::GameLayer::default();
        layer.homes.push(map::game::Home {
            building: 0,
            door: [-4.0, -8.0],
            kerb: [-2.0, -8.0],
            ..Default::default()
        });
        let mut spawns = vec![Spawn { kind: "person".into(), at: [-1.0, -8.0], age: 30.0, name: "Shouter".into(), goal: None, gait: None }];
        for k in 0..6 {
            spawns.push(Spawn { kind: "person".into(), at: [-8.0, -8.0], age: 30.0 + k as f64, name: format!("Res{k}"), goal: None, gait: None });
        }
        let spec = Spec {
            start: "2026-06-15 18:00:00".into(),
            seed: 23,
            bare: true,
            spawns,
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        for i in 1..=6 {
            sim.agents[i].home = Some(0);
            go_inside(&mut sim, i, 0);
            sim.agents[i].body.z = (i as f64 - 1.0) * 3.0;
            sim.agents[i].mind.next_think = 0.0;
        }
        let shouter_id = sim.agents[0].id;
        sim.noises.push_back(Noise::new([-1.0, -8.0], None, 76.0, sim.now(), shouter_id, NoiseKind::Action, None, None, "chatter"));
        for _ in 0..10 {
            sim.step(&[]);
        }
        for i in 1..=6 {
            assert!(sim.agents[i].mind.investigate.is_none(), "indoor resident {i} should not investigate an outdoor human shout");
            assert_eq!(sim.agents[i].body.indoor, Some(0), "indoor resident {i} should stay inside");
        }
    }

    #[test]
    fn alley_human_shout_alerts_dog_and_dog_bites_are_dangerous_to_skunk() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let map = map::schema::Map::default();
        let layer = map::game::GameLayer::default();
        let spec = Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 41,
            bare: true,
            player: Some(Spawn { kind: "striped_skunk".into(), at: [1.0, 0.0], age: 2.0, name: "Stinky".into(), goal: None, gait: None }),
            spawns: vec![
                Spawn { kind: "person".into(), at: [0.0, 0.0], age: 34.0, name: "Walker".into(), goal: None, gait: None },
                Spawn { kind: "dog".into(), at: [8.0, 0.0], age: 3.0, name: "Rex".into(), goal: None, gait: None },
            ],
            ..Spec::default()
        };
        let mut sim = Sim::new(map, layer, spec).expect("sim");
        let person = 0usize;
        let dog = 1usize;
        let skunk = sim.player.expect("player");
        let skunk_id = sim.agents[skunk].id;
        let person_id = sim.agents[person].id;
        sim.agents[dog].role = "dog".into();
        sim.agents[person].mind.aware.insert(skunk_id, 2.0);
        sim.agents[dog].mind.next_think = 0.0;

        sim.agents[skunk].next_defence = 0.0;
        resolve_contact(&mut sim, person, skunk, "shoo");
        assert!(sim.agents[skunk].vitals.health < 1.0, "the first blow lands before the skunk can answer");
        assert!(!sim.pending_sprays.is_empty(), "a skunk struck with its spray ready winds up its musk");
        sim.clock.tick += (kingdom::def().spray_windup_s / sim.clock.dt).ceil() as u64;
        kingdom::release_sprays(&mut sim);
        assert!(sim.agents[person].hit_until > sim.now(), "the striking human must flinch from the musk");
        sim.agents[skunk].vitals.health = 1.0;
        sim.agents[skunk].body.vel = [0.0, 0.0];
        sim.agents[skunk].next_defence = sim.now() + 30.0;
        sim.agents[person].next_contact = 0.0;
        sim.agents[person].mind.aware.insert(skunk_id, 2.0);
        resolve_contact(&mut sim, person, skunk, "shoo");
        assert!(sim.agents[skunk].vitals.health < 0.90, "human shoo at close range must hurt skunk, hp={}", sim.agents[skunk].vitals.health);
        assert!(sim.agents[skunk].body.vel[0] > 0.5, "human shoo must knock skunk back, vx={}", sim.agents[skunk].body.vel[0]);
        assert!(sim.agents[person].mind.aware.contains_key(&skunk_id), "human shoo must not erase awareness of intruder");

        sim.agents[dog].mind.aware.clear();
        sim.noises.push_back(Noise::new([0.0, 0.0], None, 76.0, sim.now(), person_id, NoiseKind::Alarm, None, Some(skunk_id), "shout"));
        sim.step(&[]);
        assert!(sim.agents[dog].mind.aware.get(&skunk_id).copied().unwrap_or(0.0) >= 1.0, "human alarm shout must alert nearby dog");

        sim.agents[skunk].vitals.health = 1.0;
        sim.agents[skunk].next_defence = sim.now() + 30.0;
        sim.agents[dog].next_contact = 0.0;
        resolve_contact(&mut sim, dog, skunk, "chase");
        let dmg = 1.0 - sim.agents[skunk].vitals.health;
        assert!(dmg >= 0.16, "early dog bite must deal >= 0.16 damage to skunk, got {dmg}");
        for _ in 0..5 {
            sim.agents[dog].next_contact = 0.0;
            resolve_contact(&mut sim, dog, skunk, "chase");
        }
        assert!(sim.agents[skunk].vitals.health <= 0.0, "six dog bites must kill skunk, hp={}", sim.agents[skunk].vitals.health);
    }
}
