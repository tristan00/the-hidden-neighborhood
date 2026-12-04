use crate::core::ids::EntityId;
use crate::core::{Event, EventKind, DT};
use crate::map::{MapData, OpeningKind, Vec2};
use crate::motion::Mode;
use crate::species::{species_db, Reaction as SpReaction, Species};
use crate::world::{Movers, Shared};

use super::super::defence::Place;
use super::super::plan::{Chases, PetKind};
use super::super::senses::{hearing, sighting, smelling, Motion, Seen, SIGHT_RATE, SMELL_RATE};
use super::super::{dist, DefenseKind, HumansState, Knack, Life, Posture, Presence};
use super::schedule::{routine, set_pos, standing_height, walk_path};
use super::{kind_of, life, life_mut, mind, mind_mut, norm, plan_acts, pos_of, rotate_deg, say, secs, signed_deg, Animal, ChaseEnd, PeopleEvent, Reaction, StrikeStage, Who, CATCH_GAP_M, CATCH_M, INVESTIGATE_NOISE_M, NOTICE, SPOT, STUCK_S, WAYPOINT_M};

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

fn body_z(shared: &Shared, id: EntityId) -> f32 {
    shared.bodies.get(&id).map_or(0.0, |b| b.z)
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
            Animal { id: *id, pos: b.pos, z: b.z - st.plan.grid.height_at(b.pos), length_m, height_m: length_m * 0.6, motion, player: *id == shared.player }
        })
        .collect()
}

fn in_same_building(map: &MapData, inside: Option<u32>, pos: Vec2) -> bool {
    let Some(bi) = inside else { return false };
    map.buildings.get(bi as usize).is_some_and(|b| crate::map::point_in_polygon(pos, &b.footprint))
}

fn building_of(map: &MapData, pos: Vec2) -> Option<u32> {
    map.buildings.iter().position(|b| crate::map::point_in_polygon(pos, &b.footprint)).map(|i| i as u32)
}

fn indoor_wall_blocks(map: &MapData, bi: u32, a: Vec2, b: Vec2) -> bool {
    let Some(it) = map.interior_of(bi as usize) else { return false };
    it.walls.iter().any(|w| w.level == 0 && area::geom::seg_intersect(a, b, w.a, w.b).is_some())
}

pub(crate) fn clear_between(map: &MapData, a: Vec2, az: f32, b: Vec2, bz: f32, max_dz: f32) -> bool {
    if (az - bz).abs() > max_dz {
        return false;
    }
    let (ba, bb) = (building_of(map, a), building_of(map, b));
    if ba != bb {
        return false;
    }
    if let Some(bi) = ba {
        return !indoor_wall_blocks(map, bi, a, b);
    }
    if a.dist(b) < 0.05 {
        return true;
    }
    for bld in &map.buildings {
        let fp = &bld.footprint;
        for i in 0..fp.len() {
            if area::geom::seg_intersect(a, b, fp[i], fp[(i + 1) % fp.len()]).is_some() {
                return false;
            }
        }
    }
    for (fi, f) in map.fences.iter().enumerate() {
        let mut s = 0.0;
        for w in f.points.windows(2) {
            let len = w[0].dist(w[1]);
            if let Some((t, _)) = area::geom::seg_intersect(a, b, w[0], w[1]) {
                let hit = a + (b - a) * t;
                let top = map.ground_height(hit) + f.height;
                if top > az.min(bz) + 0.55 {
                    let along = s + w[0].dist(hit);
                    let gap = map.openings.iter().any(|o| o.fence as usize == fi && o.kind == OpeningKind::Gap && along >= o.s0 - 0.1 && along <= o.s1 + 0.1);
                    if !gap {
                        return false;
                    }
                }
            }
            s += len;
        }
    }
    true
}

fn mass_of(shared: &Shared, id: EntityId) -> f32 {
    shared.movers.drivers.get(&id).map_or(4.0, |d| d.traits().mass_kg)
}

fn face_entity(shared: &mut Shared, id: EntityId, dir: Vec2, dt: f32) {
    shared.movers.face(id, dir, dt);
    if shared.movers.is_parked(id) {
        if let Some(b) = shared.bodies.get_mut(&id) {
            b.heading = norm(dir);
        }
    }
}

fn push_pet(shared: &mut Shared, map: &MapData, id: EntityId, inside: Option<u32>, dir: Vec2, speed: f32, lift: f32) {
    let f = norm(dir);
    if !shared.movers.is_parked(id) {
        shared.movers.impulse(id, f, speed, lift);
        return;
    }
    let Some(bi) = inside else { return };
    let mut p = pos_of(shared, id);
    let step = (speed * 0.16).min(0.8) / 4.0;
    for _ in 0..4 {
        let next = p + f * step;
        if in_same_building(map, Some(bi), next) && !indoor_wall_blocks(map, bi, p, next) {
            p = next;
        } else {
            break;
        }
    }
    if let Some(b) = shared.bodies.get_mut(&id) {
        b.pos = p;
        b.z = standing_height(map, p, Some(bi));
    }
}

fn pet_caution(shared: &Shared, pet_id: EntityId, kind: PetKind, target: EntityId) -> f32 {
    let pet_m = mass_of(shared, pet_id).max(1.0);
    let tgt_m = mass_of(shared, target);
    let ratio = tgt_m / pet_m;
    let sp = species_of(shared, target);
    let react = sp.and_then(|s| species_db().get(s.data_id())).map(|d| if kind == PetKind::Cat { d.cats } else { d.dogs });
    match (kind, sp) {
        (PetKind::Cat, Some(Species::Skunk)) => 1.85,
        (PetKind::Dog, Some(Species::Skunk)) => 1.45,
        (PetKind::Cat, Some(Species::Badger)) => 1.65,
        (PetKind::Cat, Some(Species::Fox)) => 1.35,
        (PetKind::Cat, _) => match react {
            Some(SpReaction::Flee) if ratio < 0.4 => 0.55,
            _ => 1.0,
        },
        (PetKind::Dog, _) => match react {
            Some(SpReaction::Flee) => 0.6,
            Some(SpReaction::Bluff) => 1.15,
            _ => 1.0,
        },
    }
}

fn release_food_claim(st: &mut HumansState, who: EntityId) {
    for f in &mut st.dropped_food {
        if f.claimed_by == Some(who) {
            f.claimed_by = None;
        }
    }
}

fn indoor_sight(map: &MapData, bi: u32, me: Vec2, look: Vec2, target: Vec2, motion: Motion) -> f32 {
    let d = dist(me, target);
    if d > 10.0 {
        return 0.0;
    }
    if let Some(it) = map.interior_of(bi as usize) {
        for w in &it.walls {
            if w.level == 0 && area::geom::seg_intersect(me, target, w.a, w.b).is_some() {
                return 0.0;
            }
        }
    }
    let dir = norm(target - me);
    let in_front = look.dot(dir) >= -0.1 || d <= 2.4;
    if !in_front {
        return 0.0;
    }
    let move_mul = match motion {
        Motion::Run => 1.5,
        Motion::Walk | Motion::Climb | Motion::Air => 1.1,
        Motion::Eating => 0.85,
        Motion::Sneak => 0.55,
        Motion::Still | Motion::Frozen => 0.35,
    };
    ((1.0 - d / 11.0).max(0.15) * move_mul).min(1.5)
}

fn start_strike(st: &mut HumansState, shared: &mut Shared, w: Who, target: EntityId, target_pos: Vec2) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    let me = pos_of(shared, k.id);
    let dir = norm(target_pos - me);
    let windup_s = if k.pet == Some(PetKind::Cat) { 0.44 } else { 0.42 };
    if let Who::Pet(pi) = w {
        st.pets[pi].last_hostile = tick;
        release_food_claim(st, k.id);
    }
    begin_reaction(st, shared, w, Reaction::Strike { target, dir, stage: StrikeStage::Windup, until: tick + secs(windup_s), hit: false });
    life_mut(st, w).facing = dir;
    face_entity(shared, k.id, dir, 0.25);
    say(st, tick, PeopleEvent::PetTelegraph { who: k.id, target, dir });
}

fn start_flee(st: &mut HumansState, shared: &mut Shared, pi: usize, from: Vec2, dur_s: f32) {
    let tick = shared.tick;
    let id = st.pets[pi].id;
    release_food_claim(st, id);
    st.pets[pi].life.reaction = Reaction::Flee { from, until: tick + secs(dur_s) };
    st.pets[pi].life.stuck_s = 0.0;
    st.pets[pi].life.last_d = f32::MAX;
    let calm = tick + secs(14.0);
    let p_id = shared.player;
    st.pets[pi].mind.done_with.insert(p_id, calm);
    say(st, tick, PeopleEvent::PetFled { who: id });
}

fn baseline_nerve(st: &HumansState, pi: usize) -> f32 {
    let plan = &st.plan.pets[st.pets[pi].pet as usize];
    if plan.kind == PetKind::Cat {
        (0.48 + 0.30 * plan.tendencies.territorial).clamp(0.40, 0.82)
    } else {
        (0.68 + 0.25 * plan.tendencies.territorial).clamp(0.60, 0.95)
    }
}

pub(crate) fn player_swipe(st: &mut HumansState, shared: &mut Shared, map: &MapData, dir: Vec2, power: f32) -> Option<(EntityId, bool, bool)> {
    let tick = shared.tick;
    let me = pos_of(shared, shared.player);
    let mz = body_z(shared, shared.player);
    let f = norm(dir);
    face_entity(shared, shared.player, f, 0.25);
    let mut best: Option<(f32, usize)> = None;
    for (i, pet) in st.pets.iter().enumerate() {
        if pet.presence == Presence::Away {
            continue;
        }
        let pos = pos_of(shared, pet.id);
        let pz = body_z(shared, pet.id);
        if !clear_between(map, me, mz, pos, pz, 0.85) {
            continue;
        }
        let to = pos - me;
        let d = to.len();
        let in_arc = d <= 0.45 || (d <= 1.55 && norm(to).dot(f) >= 0.25);
        if in_arc && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, i));
        }
    }
    let (_, pi) = best?;
    let pet_id = st.pets[pi].id;
    let pet_pos = pos_of(shared, pet_id);
    let pet_inside = st.pets[pi].life.inside;
    let push_dir = norm(pet_pos - me);
    let counter = matches!(st.pets[pi].life.reaction, Reaction::Strike { stage: StrikeStage::Windup | StrikeStage::Lunge, .. });
    let cat = st.pets[pi].kind == PetKind::Cat;
    let p_mass = mass_of(shared, shared.player);
    let pet_mass = mass_of(shared, pet_id).max(1.0);
    let mass_ratio = (p_mass / pet_mass).clamp(0.18, 2.2);
    let nerve_drop = power * mass_ratio.sqrt() * if cat { 0.95 } else { 0.65 } * if counter { 1.65 } else { 1.0 };
    let kb_spd = (if counter { 3.4 } else { 2.6 }) * mass_ratio.powf(0.45).clamp(0.28, 1.35);
    let kb_lift = if mass_ratio < 0.35 { 0.0 } else { (if cat { 1.15 } else { 0.75 }) * mass_ratio.min(1.2) };
    release_food_claim(st, pet_id);
    let p = &mut st.pets[pi];
    p.nerve = (p.nerve - nerve_drop).max(0.0);
    p.trust = (p.trust - 0.65).max(-1.0);
    p.stun_until = tick + secs((if counter { 0.80 } else { 0.45 }) * mass_ratio.sqrt().clamp(0.4, 1.25));
    p.last_hostile = tick;
    p.mind.awareness.insert(shared.player, 1.5);
    p.mind.done_with.remove(&shared.player);
    push_pet(shared, map, pet_id, pet_inside, push_dir, kb_spd, kb_lift);
    let fled = st.pets[pi].nerve <= 0.28;
    if fled {
        start_flee(st, shared, pi, me, 7.5);
    } else {
        let side = if (tick + pi as u64) % 2 == 0 { 1.0 } else { -1.0 };
        st.pets[pi].life.reaction = Reaction::Posture { target: shared.player, until: tick + secs(4.5), side, cycles: 0 };
    }
    say(st, tick, PeopleEvent::PetHit { who: pet_id, counter, fled });
    Some((pet_id, counter, fled))
}

pub(crate) fn player_threaten(st: &mut HumansState, shared: &mut Shared, map: &MapData, intimidate: f32) -> Vec<(EntityId, bool)> {
    let tick = shared.tick;
    let me = pos_of(shared, shared.player);
    let mz = body_z(shared, shared.player);
    let p_mass = mass_of(shared, shared.player);
    let mut results = Vec::new();
    for pi in 0..st.pets.len() {
        if st.pets[pi].presence == Presence::Away {
            continue;
        }
        let pet_id = st.pets[pi].id;
        let pos = pos_of(shared, pet_id);
        let pz = body_z(shared, pet_id);
        let d = dist(me, pos);
        if d > 6.0 || !clear_between(map, me, mz, pos, pz, 1.8) {
            continue;
        }
        if st.pets[pi].friendly() {
            release_food_claim(st, pet_id);
            st.pets[pi].life.reaction = Reaction::Greet { target: shared.player, until: tick + secs(3.5) };
            say(st, tick, PeopleEvent::PetGreeted { who: pet_id });
            results.push((pet_id, false));
            continue;
        }
        let repeat = if tick < st.pets[pi].last_threat + secs(3.0) { 0.45 } else { 1.0 };
        st.pets[pi].last_threat = tick;
        let prox = (1.3 - d / 6.5).clamp(0.4, 1.25);
        let cat = st.pets[pi].kind == PetKind::Cat;
        let caution = pet_caution(shared, pet_id, st.pets[pi].kind, shared.player);
        let mass_factor = (p_mass / mass_of(shared, pet_id).max(1.0)).sqrt().clamp(0.45, 1.6);
        let resist = if cat { 1.0 } else { 2.0 };
        let drop = (intimidate * prox * repeat * caution * mass_factor) / resist;
        st.pets[pi].nerve = (st.pets[pi].nerve - drop).max(0.0);
        st.pets[pi].mind.awareness.insert(shared.player, 1.2);
        if st.pets[pi].nerve <= 0.30 {
            start_flee(st, shared, pi, me, 7.0);
            results.push((pet_id, true));
        } else {
            let side = if (tick + pi as u64) % 2 == 0 { 1.0 } else { -1.0 };
            if matches!(st.pets[pi].life.reaction, Reaction::Posture { .. }) && st.pets[pi].nerve > 0.62 && caution <= 1.2 && d <= 2.4 {
                start_strike(st, shared, Who::Pet(pi), shared.player, me);
            } else {
                release_food_claim(st, pet_id);
                st.pets[pi].life.reaction = Reaction::Posture { target: shared.player, until: tick + secs(4.5), side, cycles: 0 };
                say(st, tick, if cat { PeopleEvent::Hissed { who: pet_id } } else { PeopleEvent::Barked { who: pet_id } });
            }
            results.push((pet_id, false));
        }
    }
    results
}

pub(crate) fn player_spray(st: &mut HumansState, shared: &mut Shared, map: &MapData) -> Vec<EntityId> {
    let tick = shared.tick;
    let me = pos_of(shared, shared.player);
    let mz = body_z(shared, shared.player);
    let mut hit = Vec::new();
    for pi in 0..st.pets.len() {
        if st.pets[pi].presence == Presence::Away {
            continue;
        }
        let pet_id = st.pets[pi].id;
        let pos = pos_of(shared, pet_id);
        let pz = body_z(shared, pet_id);
        if dist(me, pos) > 4.5 || !clear_between(map, me, mz, pos, pz, 1.6) {
            continue;
        }
        let pet_inside = st.pets[pi].life.inside;
        let away = norm(pos - me);
        st.pets[pi].nerve = 0.0;
        st.pets[pi].trust = (st.pets[pi].trust - 0.85).max(-1.0);
        st.pets[pi].stun_until = tick + secs(0.75);
        st.pets[pi].last_hostile = tick;
        push_pet(shared, map, pet_id, pet_inside, away, 3.2, 0.8);
        start_flee(st, shared, pi, me, 10.0);
        st.pets[pi].mind.done_with.insert(shared.player, tick + secs(30.0));
        say(st, tick, PeopleEvent::PetSprayed { who: pet_id });
        hit.push(pet_id);
    }
    hit
}

pub(crate) fn player_greet(st: &mut HumansState, shared: &mut Shared, map: &MapData) -> Option<EntityId> {
    let tick = shared.tick;
    let me = pos_of(shared, shared.player);
    let mz = body_z(shared, shared.player);
    let pi = (0..st.pets.len())
        .filter(|&i| {
            let p = &st.pets[i];
            let pos = pos_of(shared, p.id);
            p.presence != Presence::Away && p.friendly() && dist(pos, me) <= 2.2 && clear_between(map, me, mz, pos, body_z(shared, p.id), 1.0)
        })
        .min_by(|&a, &b| dist(pos_of(shared, st.pets[a].id), me).total_cmp(&dist(pos_of(shared, st.pets[b].id), me)))?;
    let id = st.pets[pi].id;
    let dir = norm(me - pos_of(shared, id));
    st.pets[pi].trust = (st.pets[pi].trust + 0.15).min(1.0);
    st.pets[pi].life.reaction = Reaction::Greet { target: shared.player, until: tick + secs(4.0) };
    st.pets[pi].life.facing = dir;
    face_entity(shared, id, dir, 0.25);
    say(st, tick, PeopleEvent::PetGreeted { who: id });
    Some(id)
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
    if let Who::Pet(pi) = w {
        if tick < st.pets[pi].stun_until {
            return;
        }
        let me = pos_of(shared, k.id);
        let mz = body_z(shared, k.id);
        let busy_bait = matches!(st.pets[pi].life.reaction, Reaction::Flee { .. } | Reaction::Feed { .. } | Reaction::Strike { .. })
            || (st.pets[pi].last_hostile > 0 && tick < st.pets[pi].last_hostile + secs(5.0));
        if !busy_bait {
            if let Some((fi, pos)) = st
                .dropped_food
                .iter()
                .enumerate()
                .filter(|(_, f)| {
                    (f.claimed_by.is_none() || f.claimed_by == Some(k.id))
                        && dist(f.pos, me) <= 7.5
                        && f.inside == inside
                        && clear_between(map, me, mz, f.pos, f.z, 1.0)
                })
                .min_by(|(_, a), (_, b)| dist(a.pos, me).total_cmp(&dist(b.pos, me)))
                .map(|(i, f)| (i, f.pos))
            {
                st.dropped_food[fi].claimed_by = Some(k.id);
                begin_reaction(st, shared, w, Reaction::Feed { pos, until: tick + secs(10.0), eating: false });
                return;
            }
        }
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
        let underground = a.z < -0.15;
        let seen = Seen { pos: a.pos, mid_z: a.z.max(0.0) + a.height_m * 0.5, top_z: a.z.max(0.0) + a.height_m, length_m: a.length_m, motion: a.motion };
        let mut s = if asleep || underground {
            0.0
        } else if let Some(bi) = inside {
            if in_same_building(map, Some(bi), a.pos) {
                indoor_sight(map, bi, me, look, a.pos, a.motion)
            } else {
                0.0
            }
        } else {
            sighting(&st.plan.grid, &k.senses, me, eye_z, look, &seen, st.light(map, clock_s, a.pos)).strength
        };
        if s > 0.0 {
            let az = body_z(shared, a.id);
            let conceal = st.concealment_at(map, a.pos, az);
            s *= 1.0 - conceal;
            if conceal >= 0.85 && matches!(a.motion, Motion::Still | Motion::Frozen | Motion::Sneak) && dist(me, a.pos) > 2.5 {
                s = 0.0;
            }
        }
        let smell = if k.smell_m > 0.0 && !asleep { smelling(k.smell_m, indoors || underground, me, a.pos) } else { 0.0 };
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
        if indoors && !asleep && idle && in_same_building(map, inside, at) && dist(me, at) <= 12.0 {
            begin_reaction(st, shared, w, Reaction::Investigate { at, path: vec![at], arrived: None });
            say(st, tick, PeopleEvent::Investigating { who: k.id, at });
        } else if indoors && !asleep && idle && radius >= INVESTIGATE_NOISE_M && k.rx.investigates_from_indoors {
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
    if asleep {
        return;
    }
    let busy = matches!(
        life(st, w).reaction,
        Reaction::Chase { .. } | Reaction::Shoo { .. } | Reaction::Stalk { .. } | Reaction::Posture { .. } | Reaction::Strike { .. } | Reaction::Flee { .. } | Reaction::Feed { .. } | Reaction::Greet { .. }
    );
    for a in animals {
        if indoors && !in_same_building(map, inside, a.pos) {
            continue;
        }
        let az = body_z(shared, a.id);
        let mz = body_z(shared, k.id);
        let d_a = dist(a.pos, me);
        let playing_dead = a.player && st.player_defense == DefenseKind::PlayingDead;
        let done_until = mind(st, w).done_with.get(&a.id).copied().unwrap_or(0);
        let returning = matches!(life(st, w).reaction, Reaction::Return { .. });
        let encroaching = !busy
            && !playing_dead
            && clear_between(map, me, mz, a.pos, az, 1.2)
            && (st.eating.contains_key(&a.id) || (!returning && d_a <= 1.0 && tick >= done_until.saturating_sub(secs(4.0))));
        if tick < done_until && !encroaching {
            let m = mind_mut(st, w);
            let aw = m.awareness.entry(a.id).or_insert(0.0);
            *aw = aw.min(NOTICE * 0.9);
            continue;
        }
        if encroaching && tick < done_until {
            mind_mut(st, w).done_with.remove(&a.id);
        }
        let aw = mind(st, w).awareness_of(a.id);
        if aw >= SPOT && !busy {
            say(st, tick, PeopleEvent::Spotted { who: k.id, animal: a.id });
            match w {
                Who::Pet(pi) => {
                    if a.player && st.player_defense == DefenseKind::PlayingDead {
                        if dist(a.pos, me) <= 2.4 {
                            mind_mut(st, w).done_with.insert(a.id, tick + secs(18.0));
                            say(st, tick, PeopleEvent::PetLostInterest { who: k.id });
                        }
                        return;
                    }
                    if st.pets[pi].friendly() {
                        if dist(a.pos, me) <= 3.0 {
                            begin_reaction(st, shared, w, Reaction::Greet { target: a.id, until: tick + secs(3.5) });
                            say(st, tick, PeopleEvent::PetGreeted { who: k.id });
                        }
                        return;
                    }
                    let d = dist(a.pos, me);
                    let side = if (tick + pi as u64) % 2 == 0 { 1.0 } else { -1.0 };
                    let caution = pet_caution(shared, k.id, st.pets[pi].kind, a.id);
                    if st.pets[pi].nerve < 0.28 {
                        start_flee(st, shared, pi, a.pos, 6.0);
                        return;
                    }
                    match st.pets[pi].kind {
                        PetKind::Cat => {
                            if d <= 2.6 || caution >= 1.5 {
                                begin_reaction(st, shared, w, Reaction::Posture { target: a.id, until: tick + secs(5.0), side, cycles: 0 });
                                say(st, tick, PeopleEvent::Hissed { who: k.id });
                            } else {
                                begin_reaction(st, shared, w, Reaction::Stalk { target: a.id, until: tick + secs(6.0), side });
                            }
                        }
                        PetKind::Dog => {
                            say(st, tick, PeopleEvent::Barked { who: k.id });
                            if d <= 3.4 || caution >= 1.3 {
                                begin_reaction(st, shared, w, Reaction::Posture { target: a.id, until: tick + secs(5.0), side, cycles: 0 });
                            } else {
                                begin_reaction(st, shared, w, Reaction::Chase { target: a.id, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: a.id });
                            }
                        }
                    }
                    return;
                }
                Who::Person(i) => {
                    let hh = st.humans[i].household;
                    let in_lot = st.households.get(hh).map(|h| h.property).and_then(|pi| st.plan.properties.get(pi)).is_some_and(|pr| crate::map::point_in_polygon(a.pos, &pr.outline));
                    if in_lot && hh < st.households.len() {
                        let species = species_of(shared, a.id).unwrap_or(Species::Raccoon);
                        let _ = st.report_incident(&mut shared.journal, tick, hh, Place::Garden, species);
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
            }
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

fn camera_facing(map: &MapData, prop_idx: usize, pos: Vec2) -> Vec2 {
    if let Some(f) = map.detail_of(prop_idx).and_then(|d| d.facing).or_else(|| map.facing_of(pos)).filter(|f| f.len() > 1e-4) {
        return norm(f);
    }
    if let Some((q, _)) = map
        .buildings
        .iter()
        .map(|b| crate::map::nearest_on_boundary(&b.footprint, pos))
        .filter(|(_, d)| *d <= 4.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
    {
        return norm(pos - q);
    }
    if let Some((_, _, q, _)) = map.nearest_road_segment(pos) {
        return norm(q - pos);
    }
    Vec2::new(1.0, 0.0)
}

pub(super) fn step_cameras(st: &mut HumansState, shared: &mut Shared, map: &MapData, animals: &[Animal], clock_s: u32) {
    let tick = shared.tick;
    let cooldown = secs(3.0);
    for (ci, prop) in map.props.iter().enumerate() {
        if prop.kind != crate::map::PropKind::Fixture(area::FixtureKind::Camera) {
            continue;
        }
        let cam_pos = prop.pos;
        let facing = camera_facing(map, ci, cam_pos);
        for a in animals {
            if a.z < -0.15 {
                continue;
            }
            let d = dist(cam_pos, a.pos);
            if d > 18.0 {
                continue;
            }
            let dir = norm(a.pos - cam_pos);
            if d > 2.5 && facing.dot(dir) < 0.74 {
                continue;
            }
            if !st.plan.grid.sight_clear(cam_pos, 3.4, a.pos, a.z.max(0.0) + a.height_m * 0.6, 0.3) {
                continue;
            }
            let az = body_z(shared, a.id);
            let conceal = st.concealment_at(map, a.pos, az);
            if conceal >= 0.85 && matches!(a.motion, Motion::Still | Motion::Frozen | Motion::Sneak) {
                continue;
            }
            let vis = (1.0 - d / 20.0).max(0.15) * st.light(map, clock_s, a.pos).max(0.55) * (1.0 - conceal);
            if vis < 0.25 {
                continue;
            }
            let recent = st.events.iter().rev().take_while(|(t, _)| tick.saturating_sub(*t) < cooldown).any(|(_, e)| {
                matches!(e, PeopleEvent::CameraSpotted { camera, animal } if *camera == ci as u32 && *animal == a.id)
            });
            if recent {
                continue;
            }
            say(st, tick, PeopleEvent::CameraSpotted { camera: ci as u32, animal: a.id });
            st.vigilance = (st.vigilance + 0.03).min(1.0);
            for hi in 0..st.humans.len() {
                if st.humans[hi].presence == Presence::Away {
                    continue;
                }
                let asleep = plan_acts(st, Who::Person(hi)).get(st.humans[hi].life.act).is_some_and(|act| act.asleep);
                if asleep {
                    continue;
                }
                let hp = pos_of(shared, st.humans[hi].id);
                if dist(hp, cam_pos) > 35.0 {
                    continue;
                }
                let aw = st.humans[hi].mind.awareness.entry(a.id).or_insert(0.0);
                *aw = (*aw + 0.55).min(1.2);
                st.humans[hi].mind.unseen_s.insert(a.id, 0.0);
                if st.humans[hi].presence == Presence::Outside && dist(hp, a.pos) <= 25.0 && matches!(st.humans[hi].life.reaction, Reaction::Routine) {
                    begin_reaction(st, shared, Who::Person(hi), Reaction::Look { at: a.pos, until: tick + secs(4.0) });
                }
            }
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
    if !matches!(re, Reaction::Routine | Reaction::Look { .. }) {
        if let Posture::Sitting { .. } = l.posture {
            l.posture = Posture::Standing;
            l.rise_left = k.rx.rise_s;
        }
    }
    l.reaction = re;
    l.stuck_s = 0.0;
    l.last_d = f32::MAX;
}

fn look_toward(st: &mut HumansState, shared: &mut Shared, w: Who, at: Vec2) {
    let k = kind_of(st, w);
    let me = pos_of(shared, k.id);
    let l = life_mut(st, w);
    let dir = norm(at - me);
    let sitting = matches!(l.posture, Posture::Sitting { .. });
    if !sitting {
        let b = signed_deg(l.facing, dir).clamp(-260.0 * DT, 260.0 * DT);
        l.facing = rotate_deg(l.facing, b);
    }
    let facing = l.facing;
    let want = signed_deg(facing, dir);
    let limit = if sitting { k.senses.head_turn_deg + 35.0 } else { k.senses.head_turn_deg };
    let rate = 180.0 * DT;
    l.head_deg += (want.clamp(-limit, limit) - l.head_deg).clamp(-rate, rate);
    if !sitting {
        face_entity(shared, k.id, facing, DT);
    }
}

pub(super) fn follow(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, run: bool) -> bool {
    follow_gait(st, shared, w, path, run, false)
}

fn follow_gait(st: &mut HumansState, shared: &mut Shared, w: Who, path: &mut Vec<Vec2>, run: bool, sneak: bool) -> bool {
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
    let need_route = person || (dist(here, goal) > 1.8 && !st.plan.grid.height_clear(here, goal)) || life(st, w).stuck_s >= 0.45;
    let to = if need_route {
        if life(st, w).route_goal.is_none_or(|p| dist(p, goal) > 0.01) {
            let budget = if person { 60_000 } else { 8_000 };
            let route = st.plan.grid.find_path(here, goal, if person { 30.0 } else { 15.0 }, budget).unwrap_or_default();
            let l = life_mut(st, w);
            l.route_goal = Some(goal);
            l.route = route;
        }
        let l = life_mut(st, w);
        while l.route.first().is_some_and(|p| dist(here, *p) <= WAYPOINT_M) {
            l.route.remove(0);
        }
        match l.route.first().copied() {
            Some(to) => to,
            None if person => {
                l.speed = 0.0;
                l.stuck_s += DT;
                shared.movers.steer(id, Default::default());
                return false;
            }
            None => goal,
        }
    } else {
        goal
    };
    let d = dist(here, to);
    let input = shared.movers.drivers.get(&id).map(|dr| Movers::toward(dr, to, run, sneak)).unwrap_or_default();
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
    let (mut p, mut done) = walk_path(from, path, speed * DT);
    let inside = life(st, w).inside;
    let map = shared.movers.world.map();
    if let Some(bi) = inside {
        if !in_same_building(map, Some(bi), p) || indoor_wall_blocks(map, bi, from, p) {
            p = from;
            path.clear();
            done = true;
        }
    }
    let l = life_mut(st, w);
    l.speed = dist(from, p) / DT;
    if dist(from, p) > 1e-4 {
        l.facing = norm(p - from);
    }
    let f = l.facing;
    set_pos(shared, id, p, f);
    let z = standing_height(shared.movers.world.map(), p, inside);
    if let Some(body) = shared.bodies.get_mut(&id) {
        body.z = z;
    }
    done
}

pub(super) fn react(st: &mut HumansState, shared: &mut Shared, map: &MapData, w: Who, animals: &[Animal]) {
    let tick = shared.tick;
    let k = kind_of(st, w);
    if let Who::Pet(pi) = w {
        if tick < st.pets[pi].stun_until {
            life_mut(st, w).speed = 0.0;
            return;
        }
        if matches!(st.pets[pi].life.reaction, Reaction::Routine) {
            let base = baseline_nerve(st, pi);
            let n = &mut st.pets[pi].nerve;
            if *n < base {
                *n = (*n + 0.025 * DT).min(base);
            }
        }
    }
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
                let done = if life(st, w).inside.is_some() {
                    glide(st, shared, w, &mut path, k.walk)
                } else {
                    follow(st, shared, w, &mut path, false)
                };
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
        Reaction::Stalk { target, until, side } => {
            let me = pos_of(shared, k.id);
            let mz = body_z(shared, k.id);
            let Some(a) = animals.iter().find(|a| a.id == target).copied() else {
                go_back(st, shared, w);
                return;
            };
            let d = dist(me, a.pos);
            let dz = (body_z(shared, target) - mz).abs();
            if d > 8.0 || dz > 1.3 {
                go_back(st, shared, w);
                return;
            }
            if a.player && st.player_defense == DefenseKind::PlayingDead && d <= 2.4 {
                mind_mut(st, w).done_with.insert(target, tick + secs(18.0));
                say(st, tick, PeopleEvent::PetLostInterest { who: k.id });
                go_back(st, shared, w);
                return;
            }
            let caution = k.pet.map_or(1.0, |pk| pet_caution(shared, k.id, pk, target));
            if d <= 2.2 || st.eating.contains_key(&target) || (caution >= 1.5 && d <= 3.0) {
                begin_reaction(st, shared, w, Reaction::Posture { target, until: tick + secs(4.5), side, cycles: 0 });
                say(st, tick, if k.pet == Some(PetKind::Cat) { PeopleEvent::Hissed { who: k.id } } else { PeopleEvent::Barked { who: k.id } });
                return;
            }
            if a.motion == Motion::Run && caution <= 0.85 {
                begin_reaction(st, shared, w, Reaction::Chase { target, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: target });
                return;
            }
            let to = norm(a.pos - me);
            let perp = Vec2::new(-to.y, to.x) * side;
            let goal = me + norm(to * 0.65 + perp * 0.75) * 1.6;
            let mut step = vec![goal];
            if life(st, w).inside.is_some() {
                let _ = glide(st, shared, w, &mut step, k.walk * 0.65);
            } else {
                let _ = follow_gait(st, shared, w, &mut step, false, true);
            }
            look_toward(st, shared, w, a.pos);
            if tick >= until {
                if d <= 4.8 {
                    begin_reaction(st, shared, w, Reaction::Posture { target, until: tick + secs(4.0), side: -side, cycles: 0 });
                } else {
                    go_back(st, shared, w);
                }
            }
        }
        Reaction::Posture { target, until, side, cycles } => {
            let me = pos_of(shared, k.id);
            let mz = body_z(shared, k.id);
            let Some(a) = animals.iter().find(|a| a.id == target).copied() else {
                go_back(st, shared, w);
                return;
            };
            let d = dist(me, a.pos);
            let az = body_z(shared, target);
            let dz = (az - mz).abs();
            let nerve = match w {
                Who::Pet(pi) => st.pets[pi].nerve,
                Who::Person(_) => 1.0,
            };
            if let Who::Pet(pi) = w {
                if nerve < 0.28 {
                    start_flee(st, shared, pi, a.pos, 6.5);
                    return;
                }
            }
            if d > 5.8 {
                let calm = tick + secs(6.0);
                mind_mut(st, w).done_with.insert(target, calm);
                go_back(st, shared, w);
                return;
            }
            if a.player && st.player_defense == DefenseKind::PlayingDead {
                look_toward(st, shared, w, a.pos);
                life_mut(st, w).speed = 0.0;
                if d <= 2.4 && tick >= until.saturating_sub(secs(3.2)) {
                    mind_mut(st, w).done_with.insert(target, tick + secs(18.0));
                    say(st, tick, PeopleEvent::PetLostInterest { who: k.id });
                    go_back(st, shared, w);
                } else if d > 1.7 {
                    let mut step = vec![a.pos];
                    if life(st, w).inside.is_some() {
                        let _ = glide(st, shared, w, &mut step, k.walk * 0.6);
                    } else {
                        let _ = follow_gait(st, shared, w, &mut step, false, true);
                    }
                }
                return;
            }
            let cat = k.pet == Some(PetKind::Cat);
            let caution = k.pet.map_or(1.0, |pk| pet_caution(shared, k.id, pk, target));
            let strike_r = if cat { 1.65 / caution.clamp(1.0, 1.6) } else { 1.95 / caution.clamp(1.0, 1.35) };
            let meddling = st.eating.contains_key(&target) && d <= 4.5;
            if (d <= strike_r || meddling) && clear_between(map, me, mz, a.pos, az, 0.85) && nerve >= 0.32 {
                if d <= strike_r {
                    start_strike(st, shared, w, target, a.pos);
                } else {
                    begin_reaction(st, shared, w, Reaction::Chase { target, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                    say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: target });
                }
                return;
            }
            if a.motion == Motion::Run && d > 2.2 && nerve >= 0.52 && caution <= 1.05 && (!cat || a.length_m < 0.55) {
                begin_reaction(st, shared, w, Reaction::Chase { target, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: target });
                return;
            }
            let to = norm(a.pos - me);
            let perp = Vec2::new(-to.y, to.x) * side;
            let ideal = if cat { 2.1 * caution.clamp(0.85, 1.45) } else { 2.3 * caution.clamp(0.9, 1.3) };
            let radial = (d - ideal).clamp(-0.6, 0.6);
            let goal = me + norm(perp * 0.85 + to * radial) * 1.1;
            let mut step = vec![goal];
            if life(st, w).inside.is_some() {
                let _ = glide(st, shared, w, &mut step, k.walk * 0.7);
            } else {
                let _ = follow_gait(st, shared, w, &mut step, false, cat);
            }
            look_toward(st, shared, w, a.pos);
            let l = life_mut(st, w);
            l.shouting = (tick % 32) == 0;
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
                if cycles < 2 && d <= 3.8 && dz <= 1.0 {
                    life_mut(st, w).reaction = Reaction::Posture { target, until: tick + secs(2.8), side: -side, cycles: cycles + 1 };
                } else {
                    let calm = tick + secs(k.rx.shooed_calm_s.max(10.0));
                    mind_mut(st, w).done_with.insert(target, calm);
                    go_back(st, shared, w);
                }
            }
        }
        Reaction::Strike { target, mut dir, stage, until, hit } => {
            let me = pos_of(shared, k.id);
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let cat = k.pet == Some(PetKind::Cat);
            match stage {
                StrikeStage::Windup => {
                    life_mut(st, w).speed = 0.0;
                    let left = until.saturating_sub(tick);
                    if left > 6 {
                        if let Some(a) = tgt {
                            dir = norm(a.pos - me);
                        }
                    }
                    life_mut(st, w).facing = dir;
                    face_entity(shared, k.id, dir, DT * 2.0);
                    if tick >= until {
                        let (lunge_spd, lift, dur_s) = if cat { (5.2, 1.35, 0.26) } else { (5.6, 0.85, 0.30) };
                        shared.movers.impulse(k.id, dir, lunge_spd, lift);
                        life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Lunge, until: tick + secs(dur_s), hit: false };
                        say(st, tick, PeopleEvent::PetLunge { who: k.id, target, dir });
                    } else {
                        life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Windup, until, hit };
                    }
                }
                StrikeStage::Lunge => {
                    if shared.movers.is_parked(k.id) {
                        if let Some(bi) = life(st, w).inside {
                            let spd = if cat { 5.2 } else { 5.6 };
                            let next = me + dir * (spd * DT);
                            if in_same_building(map, Some(bi), next) && !indoor_wall_blocks(map, bi, me, next) {
                                if let Some(b) = shared.bodies.get_mut(&k.id) {
                                    b.pos = next;
                                    b.z = standing_height(map, next, Some(bi));
                                }
                            }
                        }
                    }
                    face_entity(shared, k.id, dir, DT * 2.0);
                    let me = pos_of(shared, k.id);
                    let mz = body_z(shared, k.id);
                    if !hit {
                        if let Some(a) = tgt {
                            let to = a.pos - me;
                            let d = to.len();
                            let reach = if cat { 1.05 } else { 1.35 };
                            let az = body_z(shared, target);
                            let in_arc = d <= 0.55 || (d <= reach && norm(to).dot(dir) >= 0.55);
                            if in_arc && clear_between(map, me, mz, a.pos, az, 0.75) {
                                if a.player && st.player_defense == DefenseKind::Curled {
                                    let pet_inside = life(st, w).inside;
                                    push_pet(shared, map, k.id, pet_inside, -dir, 3.0, 0.9);
                                    say(st, tick, PeopleEvent::PetQuilled { who: k.id });
                                    if let Who::Pet(pi) = w {
                                        st.pets[pi].nerve = (st.pets[pi].nerve - 0.55).max(0.0);
                                        st.pets[pi].stun_until = tick + secs(0.9);
                                        if st.pets[pi].nerve <= 0.30 {
                                            start_flee(st, shared, pi, a.pos, 7.5);
                                            return;
                                        }
                                    }
                                    life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Recover, until: tick + secs(0.85), hit: true };
                                    return;
                                }
                                let heavy = !cat;
                                let scale = (mass_of(shared, k.id) / mass_of(shared, target).max(0.4)).sqrt().clamp(0.65, 1.35);
                                shared.movers.impulse(target, dir, (if heavy { 3.5 } else { 2.7 }) * scale, if heavy { 1.0 } else { 0.75 });
                                say(st, tick, PeopleEvent::PetStruck { who: k.id, target, heavy });
                                life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Recover, until: tick + secs(if cat { 0.75 } else { 0.80 }), hit: true };
                                return;
                            }
                        }
                    }
                    if tick >= until {
                        if !hit {
                            say(st, tick, PeopleEvent::PetWhiffed { who: k.id, target });
                        }
                        life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Recover, until: tick + secs(if cat { 0.70 } else { 0.75 }), hit };
                    } else {
                        life_mut(st, w).reaction = Reaction::Strike { target, dir, stage: StrikeStage::Lunge, until, hit };
                    }
                }
                StrikeStage::Recover => {
                    life_mut(st, w).speed = 0.0;
                    if let Some(a) = tgt {
                        look_toward(st, shared, w, a.pos);
                    }
                    if tick >= until {
                        let nerve = match w {
                            Who::Pet(pi) => st.pets[pi].nerve,
                            Who::Person(_) => 1.0,
                        };
                        if let (Who::Pet(pi), Some(a)) = (w, tgt) {
                            if nerve < 0.28 {
                                start_flee(st, shared, pi, a.pos, 6.5);
                                return;
                            }
                            if dist(me, a.pos) > 4.2 {
                                go_back(st, shared, w);
                                return;
                            }
                        }
                        let side = if tick % 2 == 0 { 1.0 } else { -1.0 };
                        life_mut(st, w).reaction = Reaction::Posture { target, until: tick + secs(2.4), side, cycles: 1 };
                    }
                }
            }
        }
        Reaction::Flee { from, until } => {
            let me = pos_of(shared, k.id);
            let away = norm(me - from);
            let anchor = life(st, w).anchor;
            let to_home = anchor - me;
            let goal = if to_home.len() > 2.5 && norm(to_home).dot(away) > 0.1 {
                anchor
            } else {
                me + away * 6.0
            };
            let mut step = vec![goal];
            if life(st, w).inside.is_some() {
                let _ = glide(st, shared, w, &mut step, k.walk * 1.6);
            } else {
                let _ = follow(st, shared, w, &mut step, true);
            }
            if tick >= until || dist(me, from) >= 11.0 {
                go_back(st, shared, w);
            }
        }
        Reaction::Feed { pos, until, eating } => {
            let me = pos_of(shared, k.id);
            let food_idx = st.dropped_food.iter().position(|f| dist(f.pos, pos) <= 1.2 && (f.claimed_by.is_none() || f.claimed_by == Some(k.id)));
            if food_idx.is_none() {
                release_food_claim(st, k.id);
                go_back(st, shared, w);
                return;
            }
            if !eating {
                let mut step = vec![pos];
                if life(st, w).inside.is_some() {
                    let _ = glide(st, shared, w, &mut step, k.walk);
                } else {
                    let _ = follow(st, shared, w, &mut step, false);
                }
                if dist(me, pos) <= 0.85 {
                    life_mut(st, w).reaction = Reaction::Feed { pos, until: tick + secs(4.0), eating: true };
                    say(st, tick, PeopleEvent::PetFed { who: k.id });
                } else if tick >= until {
                    release_food_claim(st, k.id);
                    go_back(st, shared, w);
                }
            } else {
                life_mut(st, w).speed = 0.0;
                look_toward(st, shared, w, pos);
                if tick >= until {
                    if let Some(idx) = food_idx {
                        st.dropped_food.remove(idx);
                    }
                    if let Who::Pet(pi) = w {
                        st.pets[pi].trust = (st.pets[pi].trust + 0.55).min(1.0);
                        st.pets[pi].mind.awareness.clear();
                    }
                    go_back(st, shared, w);
                }
            }
        }
        Reaction::Greet { target, until } => {
            let me = pos_of(shared, k.id);
            let Some(a) = animals.iter().find(|a| a.id == target).copied() else {
                go_back(st, shared, w);
                return;
            };
            let d = dist(me, a.pos);
            if d > 5.0 || tick >= until {
                go_back(st, shared, w);
                return;
            }
            if d > 1.35 {
                let mut step = vec![a.pos];
                if life(st, w).inside.is_some() {
                    let _ = glide(st, shared, w, &mut step, k.walk);
                } else {
                    let _ = follow(st, shared, w, &mut step, false);
                }
                look_toward(st, shared, w, a.pos);
            } else {
                life_mut(st, w).speed = 0.0;
                look_toward(st, shared, w, a.pos);
            }
        }
        Reaction::Chase { target, began, origin, mut last_seen, mut last_pos, mut path, mut replan } => {
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let me = pos_of(shared, k.id);
            let mz = body_z(shared, k.id);
            let inside_b = life(st, w).inside;
            if let Some(a) = tgt {
                let dir = norm(a.pos - me);
                let underground = a.z < -0.15;
                let seen = Seen { pos: a.pos, mid_z: a.z.max(0.0) + a.height_m * 0.5, top_z: a.z.max(0.0) + a.height_m, length_m: a.length_m, motion: a.motion };
                let light = st.light(map, shared.clock.seconds_of_day(), a.pos);
                let sees = if underground {
                    false
                } else if let Some(bi) = inside_b {
                    in_same_building(map, Some(bi), a.pos) && indoor_sight(map, bi, me, dir, a.pos, a.motion) > 0.0
                } else {
                    sighting(&st.plan.grid, &k.senses, me, k.height_m * 0.9, dir, &seen, light).strength > 0.0
                };
                let smells = !underground && k.smell_m > 0.0 && dist(me, a.pos) <= k.smell_m * 0.6;
                if sees || smells {
                    last_seen = tick;
                    last_pos = a.pos;
                }
            }
            if k.pet.is_some() {
                if let Some(a) = tgt {
                    if a.player && st.player_defense == DefenseKind::PlayingDead {
                        let side = if tick % 2 == 0 { 1.0 } else { -1.0 };
                        begin_reaction(st, shared, w, Reaction::Posture { target, until: tick + secs(3.0), side, cycles: 0 });
                        return;
                    }
                    let d = dist(a.pos, me);
                    let az = body_z(shared, target);
                    let dz = (az - mz).abs();
                    let strike_r = if k.pet == Some(PetKind::Cat) { 1.75 } else { 1.95 };
                    if d <= strike_r && clear_between(map, me, mz, a.pos, az, 0.85) {
                        start_strike(st, shared, w, target, a.pos);
                        return;
                    }
                    if dz > 1.0 && d <= 2.8 {
                        let side = if tick % 2 == 0 { 1.0 } else { -1.0 };
                        begin_reaction(st, shared, w, Reaction::Posture { target, until: tick + secs(3.0), side, cycles: 0 });
                        return;
                    }
                }
            }
            let reach = k.rx.reach_z_m;
            let near = |a: &Animal| dist(a.pos, me) <= CATCH_M || shared.movers.gap(k.id, a.id).is_some_and(|g| g <= CATCH_GAP_M);
            let caught = k.pet.is_none() && tgt.is_some_and(|a| near(&a) && a.z <= reach.min(1.0));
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
                    if let Some(a) = tgt {
                        let away = a.pos + norm(a.pos - me) * 0.7;
                        if let Ok(p) = shared.movers.place(target, away) {
                            if let Some(b) = shared.bodies.get_mut(&target) {
                                b.pos = p;
                            }
                        }
                        if a.player {
                            shared.journal.push(Event { tick, kind: EventKind::PlayerCaught { by: k.id } });
                        }
                    }
                    mind_mut(st, w).done_with.insert(target, tick + secs(k.rx.caught_calm_s.max(2.5)));
                }
                say(st, tick, PeopleEvent::ChaseEnded { who: k.id, animal: target, why });
                mind_mut(st, w).awareness.insert(target, 0.5);
                let l = life_mut(st, w);
                l.vigilant_until = tick + secs(k.rx.vigilant_s);
                if k.pet.is_some() {
                    go_back(st, shared, w);
                } else {
                    l.reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                    l.speed = 0.0;
                    say(st, tick, PeopleEvent::Shooing { who: k.id, animal: target });
                }
                return;
            }
            if tick >= replan || path.is_empty() {
                path = if inside_b.is_some() || k.pet == Some(PetKind::Cat) {
                    vec![last_pos]
                } else {
                    st.plan.grid.find_path(me, last_pos, 10.0, 6000).unwrap_or_default()
                };
                replan = tick + 8;
            }
            if path.is_empty() {
                if k.pet.is_some() {
                    go_back(st, shared, w);
                } else {
                    life_mut(st, w).reaction = Reaction::Shoo { at: last_pos, until: tick + secs(k.rx.shoo_s), target };
                }
                return;
            }
            if inside_b.is_some() {
                glide(st, shared, w, &mut path, k.walk * 1.45);
            } else {
                follow(st, shared, w, &mut path, true);
            }
            let l = life_mut(st, w);
            l.head_deg = 0.0;
            l.reaction = Reaction::Chase { target, began, origin, last_seen, last_pos, path, replan };
        }
        Reaction::Shoo { at, until, target } => {
            let me = pos_of(shared, k.id);
            let tgt = animals.iter().find(|a| a.id == target).copied();
            let focus = tgt.map_or(at, |a| a.pos);
            look_toward(st, shared, w, focus);
            let mut moved = false;
            if let Some(a) = tgt {
                let d = dist(me, a.pos);
                let meddling = st.eating.contains_key(&target);
                let cooled = mind(st, w).done_with.get(&target).is_some_and(|&t| t > tick);
                let bold_close = (meddling && d <= 8.0) || (!cooled && d <= 3.0);
                if bold_close && a.z <= k.rx.reach_z_m {
                    begin_reaction(st, shared, w, Reaction::Chase { target, began: tick, origin: me, last_seen: tick, last_pos: a.pos, path: Vec::new(), replan: tick });
                    say(st, tick, PeopleEvent::ChaseStarted { who: k.id, animal: target });
                    return;
                } else if d <= 6.5 && d > 2.8 && !matches!(k.rx.chases, Chases::Never) {
                    let step = me + norm(a.pos - me) * 1.4;
                    let mut adv = vec![step];
                    let _ = follow(st, shared, w, &mut adv, false);
                    moved = true;
                }
            }
            let l = life_mut(st, w);
            if !moved {
                l.speed = 0.0;
            }
            l.shouting = (tick % 20) == 0;
            if tick >= until {
                let still_close = tgt.is_some_and(|a| dist(me, a.pos) <= 4.5);
                if still_close {
                    life_mut(st, w).reaction = Reaction::Shoo { at: focus, until: tick + secs(1.5), target };
                } else {
                    let calm = tick + secs(k.rx.shooed_calm_s);
                    let m = mind_mut(st, w);
                    let d = m.done_with.entry(target).or_insert(0);
                    *d = (*d).max(calm);
                    go_back(st, shared, w);
                }
            }
        }
        Reaction::Return { mut path } => {
            let done = if life(st, w).inside.is_some() {
                glide(st, shared, w, &mut path, k.walk)
            } else {
                follow(st, shared, w, &mut path, false)
            };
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
        Reaction::Look { at, .. } | Reaction::Shoo { at, .. } | Reaction::Investigate { at, .. } | Reaction::Feed { pos: at, .. } => Some(*at),
        Reaction::Chase { last_pos, .. } => Some(*last_pos),
        _ => None,
    }
}

fn go_back(st: &mut HumansState, shared: &mut Shared, w: Who) {
    let tick = shared.tick;
    let id = kind_of(st, w).id;
    release_food_claim(st, id);
    let here = pos_of(shared, id);
    let anchor = life(st, w).anchor;
    let mut path = if dist(here, anchor) < 0.3 {
        Vec::new()
    } else if life(st, w).inside.is_some() {
        vec![anchor]
    } else {
        st.plan.grid.find_path(here, anchor, 15.0, 12000).unwrap_or_default()
    };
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
