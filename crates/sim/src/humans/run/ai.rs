use crate::core::ids::EntityId;
use crate::core::{Event, EventKind, DT};
use crate::map::{MapData, Vec2};
use crate::motion::Mode;
use crate::species::Species;
use crate::world::{Movers, Shared};

use super::super::defence::Place;
use super::super::plan::{Chases, PetKind};
use super::super::senses::{hearing, sighting, smelling, Motion, Seen, SIGHT_RATE, SMELL_RATE};
use super::super::{dist, HumansState, Knack, Life, Posture};
use super::schedule::{routine, set_pos, standing_height, walk_path};
use super::{kind_of, life, life_mut, mind, mind_mut, norm, plan_acts, pos_of, rotate_deg, say, secs, signed_deg, Animal, ChaseEnd, PeopleEvent, Reaction, Who, CATCH_GAP_M, CATCH_M, INVESTIGATE_NOISE_M, NOTICE, SPOT, STUCK_S, WAYPOINT_M};

pub(super) fn species_of(shared: &Shared, id: EntityId) -> Option<Species> {
    shared.movers.drivers.get(&id).and_then(|d| Species::ALL.into_iter().find(|s| s.data_id() == d.me().who.species))
}

fn motion_of(shared: &Shared, id: EntityId) -> (Motion, f32) {
    match shared.movers.drivers.get(&id) {
        Some(d) => {
            let m = match d.body.mode {
                Mode::Climbing { .. } => Motion::Climb,
                Mode::Airborne { .. } => Motion::Air,
                _ if d.speed < 0.05 => Motion::Still,
                _ => match d.gait {
                    crate::Gait::Sneak => Motion::Sneak,
                    crate::Gait::Run => Motion::Run,
                    _ => Motion::Walk,
                },
            };
            (m, d.traits().length_m())
        }
        None => (Motion::Air, 0.3),
    }
}

pub(super) fn animals(st: &HumansState, shared: &Shared) -> Vec<Animal> {
    let people: std::collections::BTreeSet<EntityId> = st.humans.iter().map(|h| h.id).chain(st.pets.iter().map(|p| p.id)).collect();
    shared
        .bodies
        .iter()
        .filter(|(id, _)| !people.contains(id) && !shared.movers.is_parked(**id))
        .map(|(id, b)| {
            let (mut motion, length_m) = motion_of(shared, *id);
            if st.eating.contains_key(id) && matches!(motion, Motion::Still | Motion::Sneak) {
                motion = Motion::Eating;
            }
            if *id == shared.player && st.knows(*id, Knack::FreezeStill) && motion == Motion::Still {
                motion = Motion::Frozen;
            }
            Animal { id: *id, pos: b.pos, z: (b.z - st.plan.grid.height_at(b.pos)).max(0.0), length_m, height_m: length_m * 0.6, motion, player: *id == shared.player }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn perceive(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who, animals: &[Animal], noises: &[super::super::Noise], clock_s: u32) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let (posture, inside) = {
        let l = life(st, w);
        (l.posture, l.inside)
    };
    if matches!(posture, Posture::Away | Posture::InCar { .. }) {
        mind_mut(st, w).awareness.clear();
        return;
    }
    let asleep = plan_acts(st, w).get(life(st, w).act).is_some_and(|a| a.asleep);
    let indoors = inside.is_some();
    let me = pos_of(shared, k.id);
    let (eye_z, look) = {
        let l = life(st, w);
        let z = match l.posture {
            Posture::Sitting { .. } => k.height_m * 0.68,
            _ => k.height_m * if k.pet.is_some() { 0.9 } else { 0.93 },
        };
        (z, rotate_deg(l.facing, l.head_deg))
    };
    let vig = if tick < life(st, w).vigilant_until { k.rx.vigilant_gain } else { 1.0 };
    let gain = vig * k.rx.alert_gain * (1.0 + st.vigilance);
    let mut strongest: Option<(f32, EntityId, Vec2)> = None;
    for a in animals {
        let seen = Seen { pos: a.pos, mid_z: a.z + a.height_m * 0.5, top_z: a.z + a.height_m, length_m: a.length_m, motion: a.motion };
        let s = if indoors || asleep { 0.0 } else { sighting(&st.plan.grid, &k.senses, me, eye_z, look, &seen, st.light(map, clock_s, a.pos)).strength };
        let smell = if k.smell_m > 0.0 && !asleep { smelling(k.smell_m, indoors, me, a.pos) } else { 0.0 };
        let m = mind_mut(st, w);
        let aw = m.awareness.entry(a.id).or_insert(0.0);
        if s > 0.0 || smell > 0.0 {
            *aw = (*aw + (SIGHT_RATE * s + SMELL_RATE * smell) * gain * DT).min(1.5);
            m.unseen_s.insert(a.id, 0.0);
            if s > 0.0 && strongest.map_or(true, |(b, _, _)| s > b) {
                strongest = Some((s, a.id, a.pos));
            }
        } else {
            let u = m.unseen_s.entry(a.id).or_insert(0.0);
            *u += DT;
            if *u > 1.0 {
                *aw = (*aw - 0.25 * DT).max(0.0);
            }
        }
        if smell > 0.2 && s <= 0.0 && tick % secs(5.0) == 0 {
            say(st, tick, PeopleEvent::Smelled { who: k.id, animal: a.id });
        }
    }
    let mut loudest: Option<(f32, Vec2, f32)> = None;
    for n in noises {
        let h = hearing(&k.senses, indoors, me, n.pos, n.radius) * if asleep { 0.3 } else { 1.0 };
        if h <= 0.0 {
            continue;
        }
        if let Some(by) = n.by {
            let cap = NOTICE + 0.05;
            let m = mind_mut(st, w);
            let aw = m.awareness.entry(by).or_insert(0.0);
            if *aw < cap {
                *aw = (*aw + h * 0.8 * DT * if n.radius >= INVESTIGATE_NOISE_M { 8.0 } else { 1.0 }).min(cap);
            }
        }
        if loudest.map_or(true, |(b, ..)| h > b) {
            loudest = Some((h, n.pos, n.radius));
        }
    }
    if let Some((_, at, radius)) = loudest {
        if tick >= life(st, w).heard_at + secs(2.0) {
            life_mut(st, w).heard_at = tick;
            say(st, tick, PeopleEvent::Heard { who: k.id, at, radius_m: radius });
        }
        let idle = matches!(life(st, w).reaction, Reaction::Routine | Reaction::Look { .. });
        if indoors && !asleep && idle && radius >= INVESTIGATE_NOISE_M && k.rx.investigates_from_indoors {
            if let Who::Person(i) = w {
                let hh = st.humans[i].household;
                let prop = st.households.get(hh).and_then(|h| st.plan.properties.get(h.property)).cloned();
                if let Some(prop) = prop {
                    let door = [Some(prop.front_door), prop.back_door].into_iter().flatten().min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at))).unwrap_or(prop.front_door);
                    if dist(door, at) <= k.rx.investigate_m {
                        let id = k.id;
                        if let Ok(p) = shared.movers.place(id, door) {
                            set_pos(shared, id, p, norm(at - p));
                            life_mut(st, w).inside = None;
                            let path = st.plan.grid.find_path(p, at, 12.0, 8000).unwrap_or_else(|| vec![at]);
                            begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                            life_mut(st, w).anchor = me;
                            say(st, tick, PeopleEvent::Investigating { who: id, at });
                        }
                    }
                }
            }
        }
        if !indoors && !asleep && idle {
            if radius >= INVESTIGATE_NOISE_M && k.rx.investigates && dist(me, at) <= k.rx.investigate_m {
                let path = st.plan.grid.find_path(me, at, 12.0, 8000).unwrap_or_default();
                if !path.is_empty() {
                    begin_reaction(st, shared, w, Reaction::Investigate { at, path, arrived: None });
                    say(st, tick, PeopleEvent::Investigating { who: k.id, at });
                }
            } else {
                begin_reaction(st, shared, w, Reaction::Look { at, until: tick + secs(k.rx.look_s) });
            }
        }
    }
    if indoors || asleep {
        return;
    }
    for a in animals {
        let done_until = mind(st, w).done_with.get(&a.id).copied().unwrap_or(0);
        if tick < done_until {
            let m = mind_mut(st, w);
            let aw = m.awareness.entry(a.id).or_insert(0.0);
            *aw = aw.min(NOTICE * 0.9);
            continue;
        }
        let aw = mind(st, w).awareness_of(a.id);
        let busy = matches!(life(st, w).reaction, Reaction::Chase { .. } | Reaction::Shoo { .. });
        if aw >= SPOT && !busy {
            say(st, tick, PeopleEvent::Spotted { who: k.id, animal: a.id });
            if let Who::Person(i) = w {
                let hh = st.humans[i].household;
                let in_lot = st.households.get(hh).map(|h| h.property).and_then(|pi| st.plan.properties.get(pi)).is_some_and(|pr| crate::map::point_in_polygon(a.pos, &pr.outline));
                if in_lot {
                    let species = species_of(shared, a.id).unwrap_or(Species::Raccoon);
                    let _ = st.report_incident(&mut shared.journal, tick, hh, Place::Garden, species);
                }
            }
            let gives_chase = match k.rx.chases {
                Chases::Never => false,
                Chases::Always => true,
                Chases::UpTo { length_m } => a.length_m <= length_m,
            };
            if gives_chase && a.z <= k.rx.reach_z_m && dist(a.pos, me) <= k.rx.chase_max_m {
                begin_reaction(st, shared, w, Reaction::Chase { target: a.id, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: a.id });
            } else {
                begin_reaction(st, shared, w, Reaction::Shoo { at: a.pos, until: tick + secs(k.rx.shoo_s), target: a.id });
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: a.id });
            }
            return;
        }
        if aw >= NOTICE && matches!(life(st, w).reaction, Reaction::Routine) {
            say(st, tick, PeopleEvent::Noticed { who: k.id, animal: a.id });
            begin_reaction(st, shared, w, Reaction::Look { at: a.pos, until: tick + secs(k.rx.look_s) });
        }
    }
    if let Some((_, _, at)) = strongest {
        if let Reaction::Look { at: ref mut a, .. } = life_mut(st, w).reaction {
            *a = at;
        }
    }
}

fn begin_reaction(st: &mut HumansState, shared: &mut Shared, w: Who, re: Reaction) {
    let k = kind_of(st, w);
    let here = pos_of(shared, k.id);
    let l = life_mut(st, w);
    if matches!(l.reaction, Reaction::Routine) {
        l.anchor = here;
    }
    if matches!(re, Reaction::Chase { .. } | Reaction::Investigate { .. } | Reaction::Shoo { .. }) {
        if let Posture::Sitting { .. } = l.posture {
            l.posture = Posture::Standing;
            l.rise_left = k.rx.rise_s;
        }
    }
    l.reaction = re;
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
}

fn look_toward(st: &mut HumansState, shared: &Shared, w: Who, at: Vec2) {
    let k = kind_of(st, w);
    let me = pos_of(shared, k.id);
    let l = life_mut(st, w);
    let dir = norm(at - me);
    let sitting = matches!(l.posture, Posture::Sitting { .. });
    if !sitting {
        let b = signed_deg(l.facing, dir).clamp(-200.0 * DT, 200.0 * DT);
        l.facing = rotate_deg(l.facing, b);
    }
    let want = signed_deg(l.facing, dir);
    let limit = if sitting { k.senses.head_turn_deg + 35.0 } else { k.senses.head_turn_deg };
    let rate = 160.0 * DT;
    l.head_deg += (want.clamp(-limit, limit) - l.head_deg).clamp(-rate, rate);
}

pub(super) fn follow(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, run: bool) -> bool {
    let id = kind_of(st, w).id;
    let person = matches!(w, Who::Person(_));
    if shared.movers.is_parked(id) {
        let here = pos_of(shared, id);
        if let Ok(p) = shared.movers.place(id, here) {
            set_pos(shared, id, p, life(st, w).facing);
        }
    }
    let here = pos_of(shared, id);
    while path.first().is_some_and(|q| dist(here, *q) <= WAYPOINT_M && (!person || st.plan.grid.height_clear(here, *q))) {
        path.remove(0);
        let l = life_mut(st, w);
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
    }
    let Some(&goal) = path.first() else {
        life_mut(st, w).speed = 0.0;
        return true;
    };
    if life(st, w).stuck_s >= STUCK_S {
        let l = life_mut(st, w);
        l.route_goal = None;
        l.stuck_s = 0.0;
        l.last_d = f32::MAX;
        st.route_replans += 1;
    }
    let to = if person {
        if life(st, w).route_goal.is_none_or(|p| dist(p, goal) > 0.01) {
            let route = st.plan.grid.find_path(here, goal, 30.0, 60_000).unwrap_or_default();
            let l = life_mut(st, w);
            l.route_goal = Some(goal);
            l.route = route;
        }
        let l = life_mut(st, w);
        while l.route.first().is_some_and(|p| dist(here, *p) <= WAYPOINT_M) {
            l.route.remove(0);
        }
        let Some(&to) = l.route.first() else {
            l.speed = 0.0;
            l.stuck_s += DT;
            shared.movers.steer(id, Default::default());
            return false;
        };
        to
    } else {
        goal
    };
    let d = dist(here, to);
    let input = shared.movers.drivers.get(&id).map(|dr| Movers::toward(dr, to, run, false)).unwrap_or_default();
    shared.movers.steer(id, input);
    let speed = shared.movers.drivers.get(&id).map_or(0.0, |dr| dr.speed);
    let l = life_mut(st, w);
    l.speed = speed;
    if d > 1e-3 {
        l.facing = norm(to - here);
    }
    if d >= l.last_d - 0.005 {
        l.stuck_s += DT;
    } else {
        l.stuck_s = 0.0;
    }
    l.last_d = l.last_d.min(d);
    path.is_empty()
}

pub(super) fn glide(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, speed: f32) -> bool {
    let id = kind_of(st, w).id;
    shared.movers.park(id);
    let from = pos_of(shared, id);
    let (p, done) = walk_path(from, path, speed * DT);
    let l = life_mut(st, w);
    l.speed = dist(from, p) / DT;
    if dist(from, p) > 1e-4 {
        l.facing = norm(p - from);
    }
    let f = l.facing;
    set_pos(shared, id, p, f);
    let z = standing_height(shared.movers.world.map(), p, life(st, w).inside);
    if let Some(body) = shared.bodies.get_mut(&id) {
        body.z = z;
    }
    done
}

pub(super) fn react(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who, animals: &[Animal]) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    if life(st, w).rise_left > 0.0 {
        let focus = reaction_focus(life(st, w));
        let l = life_mut(st, w);
        l.rise_left -= DT;
        l.speed = 0.0;
        if let Some(at) = focus {
            look_toward(st, shared, w, at);
        }
        return;
    }
    let reaction = life(st, w).reaction.clone();
    match reaction {
        Reaction::Routine => routine(st, shared, w),
        Reaction::Look { at, until } => {
            look_toward(st, shared, w, at);
            life_mut(st, w).speed = 0.0;
            if tick >= until {
                life_mut(st, w).reaction = Reaction::Routine;
            }
        }
        Reaction::Investigate { at, mut path, arrived } => match arrived {
            None => {
                let done = follow(st, shared, w, &mut path, false);
                let l = life_mut(st, w);
                l.head_deg *= 0.9;
                l.reaction = Reaction::Investigate { at, path, arrived: done.then_some(tick) };
            }
            Some(t0) => {
                let l = life_mut(st, w);
                l.speed = 0.0;
                let s = (tick - t0) as f32 * DT;
                l.head_deg = (s * 1.6).sin() * 60.0;
                if s >= k.rx.investigate_s {
                    go_back(st, shared, w);
                }
            }
        },
        Reaction::Chase { target, began, origin, mut last_seen, mut last_pos, mut path, mut replan } => {
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let me = pos_of(shared, k.id);
            if let Some(a) = tgt {
                let dir = norm(a.pos - me);
                let seen = Seen { pos: a.pos, mid_z: a.z + a.height_m * 0.5, top_z: a.z + a.height_m, length_m: a.length_m, motion: a.motion };
                let light = st.light(map, shared.clock.seconds_of_day(), a.pos);
                let sees = sighting(&st.plan.grid, &k.senses, me, k.height_m * 0.9, dir, &seen, light).strength > 0.0;
                let smells = k.smell_m > 0.0 && dist(me, a.pos) <= k.smell_m * 0.6;
                if sees || smells {
                    last_seen = tick;
                    last_pos = a.pos;
                }
            }
            let reach = k.rx.reach_z_m;
            let near = |a: &Animal| dist(a.pos, me) <= CATCH_M || shared.movers.gap(k.id, a.id).is_some_and(|g| g <= CATCH_GAP_M);
            let caught = tgt.is_some_and(|a| near(&a) && a.z <= reach.min(1.0));
            let lost = (tick - last_seen) as f32 * DT > k.rx.chase_lost_s;
            let too_long = (tick - began) as f32 * DT > k.rx.chase_max_s;
            let too_far = dist(me, origin) > k.rx.chase_max_m;
            let out_of_reach = tgt.is_some_and(|a| a.z > reach && dist(a.pos, me) < 2.5);
            let end = if caught {
                Some(ChaseEnd::Caught)
            } else if out_of_reach {
                Some(ChaseEnd::OutOfReach)
            } else if lost {
                Some(ChaseEnd::Lost)
            } else if too_far {
                Some(ChaseEnd::TooFar)
            } else if too_long {
                Some(ChaseEnd::TooLong)
            } else {
                None
            };
            if let Some(why) = end {
                if why == ChaseEnd::Caught {
                    say(st, tick, PeopleEvent::Caught { who: k.id, animal: target });
                    if tgt.is_some_and(|a| a.player) {
                        shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by: k.id } });
                    }
                    mind_mut(st, w).done_with.insert(target, tick + secs(k.rx.caught_calm_s));
                }
                say(st, tick, PeopleEvent::ChaseEnded { who: k.id, animal: target, why });
                mind_mut(st, w).awareness.insert(target, 0.5);
                let l = life_mut(st, w);
                l.vigilant_until = tick + secs(k.rx.vigilant_s);
                l.reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                l.speed = 0.0;
                say(st, tick, PeopleEvent::Shooing { who: k.id, animal: target });
                return;
            }
            if tick >= replan || path.is_empty() {
                path = if k.pet == Some(PetKind::Cat) {
                    vec![last_pos]
                } else {
                    st.plan.grid.find_path(me, last_pos, 10.0, 6000).unwrap_or_default()
                };
                replan = tick + 8;
            }
            if path.is_empty() {
                life_mut(st, w).reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                return;
            }
            follow(st, shared, w, &mut path, true);
            let l = life_mut(st, w);
            l.head_deg = 0.0;
            l.reaction = Reaction::Chase { target, began, origin, last_seen, last_pos, path, replan };
        }
        Reaction::Shoo { at, until, target } => {
            look_toward(st, shared, w, at);
            let l = life_mut(st, w);
            l.speed = 0.0;
            l.shouting = (tick % 20) == 0;
            if l.shouting {
                let e = match k.pet {
                    Some(PetKind::Dog) => Some(PeopleEvent::Barked { who: k.id }),
                    Some(PetKind::Cat) => Some(PeopleEvent::Hissed { who: k.id }),
                    None => None,
                };
                if let Some(e) = e {
                    say(st, tick, e);
                }
            }
            if tick >= until {
                let calm = tick + secs(k.rx.shooed_calm_s);
                let m = mind_mut(st, w);
                let d = m.done_with.entry(target).or_insert(0);
                *d = (*d).max(calm);
                go_back(st, shared, w);
            }
        }
        Reaction::Return { mut path } => {
            let done = follow(st, shared, w, &mut path, false);
            let l = life_mut(st, w);
            l.head_deg *= 0.85;
            if done {
                l.reaction = Reaction::Routine;
                l.speed = 0.0;
                say(st, tick, PeopleEvent::BackToRoutine { who: k.id });
            } else {
                l.reaction = Reaction::Return { path };
            }
        }
    }
}

fn reaction_focus(l: &Life) -> Option<Vec2> {
    match &l.reaction {
        Reaction::Look { at, .. } | Reaction::Shoo { at, .. } | Reaction::Investigate { at, .. } => Some(*at),
        Reaction::Chase { last_pos, .. } => Some(*last_pos),
        _ => None,
    }
}

fn go_back(st: &mut HumansState, shared: &mut Shared, w: Who) {
    let tick = shared.tick;
    let id = kind_of(st, w).id;
    let here = pos_of(shared, id);
    let anchor = life(st, w).anchor;
    let mut path = if dist(here, anchor) < 0.3 { Vec::new() } else { st.plan.grid.find_path(here, anchor, 15.0, 12000).unwrap_or_default() };
    if let Some(last) = path.last_mut() {
        *last = anchor;
    }
    let l = life_mut(st, w);
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
    if path.is_empty() {
        l.reaction = Reaction::Routine;
        say(st, tick, PeopleEvent::BackToRoutine { who: id });
    } else {
        l.reaction = Reaction::Return { path };
    }
}
